use std::sync::Arc;

use async_trait::async_trait;
use futures_util::TryStreamExt;
use object_store::{
    ClientOptions, ObjectStore, ObjectStoreExt, WriteMultipart,
    aws::{AmazonS3, AmazonS3Builder},
    client::{HttpClient, HttpConnector},
    path::Path,
};
use rustmation_credentials::Resolved;
use rustmation_db::{PgPool, Uuid, binary};
use rustmation_expr::render_string;
use rustmation_nodes::{
    CredentialField, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems, Registry,
};
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

struct S3(PgPool);

pub fn register(registry: &mut Registry, pool: PgPool) {
    registry.register(Arc::new(S3(pool)));
}

#[derive(Debug)]
struct DirectHttp(reqwest::Client);

impl HttpConnector for DirectHttp {
    fn connect(&self, _: &ClientOptions) -> object_store::Result<HttpClient> {
        Ok(HttpClient::new(self.0.clone()))
    }
}

fn store(credential: &Resolved) -> Result<AmazonS3, String> {
    let endpoint = super::field(credential, "baseUrl")?;
    let parsed = reqwest::Url::parse(endpoint).map_err(|_| "invalid S3 endpoint")?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err("invalid S3 endpoint".into());
    }
    let access = credential
        .secrets
        .get("accessKeyId")
        .ok_or("missing S3 access key ID")?;
    let secret = credential
        .secrets
        .get("secretAccessKey")
        .ok_or("missing S3 secret access key")?;
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(super::TIMEOUT)
        .build()
        .map_err(|_| "could not initialize S3 HTTP client")?;
    let mut store = AmazonS3Builder::new()
        .with_endpoint(endpoint.trim_end_matches('/'))
        .with_region(super::field(credential, "region")?)
        .with_bucket_name(super::field(credential, "bucket")?)
        .with_access_key_id(access)
        .with_secret_access_key(secret)
        .with_allow_http(parsed.scheme() == "http")
        .with_http_connector(DirectHttp(http));
    if let Some(token) = credential.secrets.get("sessionToken") {
        store = store.with_token(token);
    }
    store
        .build()
        .map_err(|error| credential.secrets.redact(&error.to_string()))
}

pub async fn test(credential: &Resolved) -> Result<(), String> {
    store(credential)?
        .list(None)
        .try_next()
        .await
        .map_err(|error| credential.secrets.redact(&error.to_string()))?;
    Ok(())
}

async fn upload(
    pool: &PgPool,
    store: &AmazonS3,
    path: &Path,
    tenant: Uuid,
    id: Uuid,
) -> Result<i64, String> {
    let size = binary::size(pool, tenant, id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or("binary object not found")?;
    if size == 0 {
        store
            .put(path, Vec::new().into())
            .await
            .map_err(|error| error.to_string())?;
        return Ok(0);
    }
    let upload = store
        .put_multipart(path)
        .await
        .map_err(|error| error.to_string())?;
    let mut upload = WriteMultipart::new(upload);
    let mut read = binary::chunks(pool, tenant, id);
    let transfer = async {
        let mut copied = 0i64;
        while let Some(bytes) = read.try_next().await.map_err(|error| error.to_string())? {
            copied += bytes.len() as i64;
            upload.put(bytes);
            upload
                .wait_for_capacity(1)
                .await
                .map_err(|error| error.to_string())?;
        }
        if copied != size {
            return Err("binary object disappeared during transfer".into());
        }
        Ok::<_, String>(())
    }
    .await;
    if let Err(error) = transfer {
        let _ = upload.abort().await;
        return Err(error);
    }
    upload.finish().await.map_err(|error| error.to_string())?;
    Ok(size)
}

#[async_trait]
impl Node for S3 {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            kind: "integration.s3".into(),
            display_name: "S3 Storage".into(),
            category: "Integrations".into(),
            description: "Transfer objects between an S3 bucket and durable binary references."
                .into(),
            icon: "brand:s3".into(),
            inputs: vec!["main".into()],
            outputs: vec!["main".into()],
            dynamic_outputs: false,
            trigger: false,
            config_schema: json!({"fields":[
                {"name":"credential","label":"S3 credential","type":"credential","required":true},
                {"name":"operation","label":"Operation","type":"select","default":"download",
                 "options":[{"value":"download","label":"Download"},{"value":"upload","label":"Upload"},{"value":"delete","label":"Delete"}]},
                {"name":"key","label":"Object key","type":"string","expression":true,"required":true},
                {"name":"binaryId","label":"Binary object ID","type":"string","expression":true,"default":"{{ $json.binary.id }}",
                 "showIf":{"field":"operation","values":["upload"]}}
            ]}),
            credentials: &[CredentialField {
                field: "credential",
                types: &["s3"],
                required: true,
            }],
        }
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let tenant = ctx
            .run
            .tenant_id
            .ok_or_else(|| NodeError::Execution("tenant required".into()))?;
        let run = ctx
            .run
            .run_id
            .parse()
            .map_err(|_| NodeError::Execution("execution ID required".into()))?;
        let credential = super::credential(&ctx, "s3").await?;
        let store = store(&credential).map_err(NodeError::Config)?;
        let key = ctx.config["key"]
            .as_str()
            .ok_or_else(|| NodeError::Config("object key required".into()))?;
        let operation = ctx.config["operation"].as_str().unwrap_or("download");
        let reference = ctx.config["binaryId"]
            .as_str()
            .unwrap_or("{{ $json.binary.id }}");
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut output = Vec::new();
        let mut errors = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let scope = scope.item(item, &items, index);
            let result: Result<Value, String> = async {
                let key = render_string(key, &scope).map_err(|error| error.to_string())?;
                if key.is_empty() || key.len() > 1024 {
                    return Err("object key must be 1 to 1024 bytes".into());
                }
                let path = Path::parse(key).map_err(|error| error.to_string())?;
                match operation {
                    "download" => {
                        let result = store.get(&path).await.map_err(|error| error.to_string())?;
                        if result.meta.size > binary::MAX_BYTES as u64 {
                            return Err("S3 object exceeds 64 MiB".into());
                        }
                        let source = result.into_stream().map_err(|error| error.to_string());
                        let saved = binary::write(&self.0, tenant, run, source)
                            .await
                            .map_err(|error| error.to_string())?;
                        Ok(json!({"key": path.as_ref(), "binary": saved}))
                    }
                    "upload" => {
                        let reference =
                            render_string(reference, &scope).map_err(|error| error.to_string())?;
                        let id = reference
                            .parse()
                            .map_err(|_| "binary object reference is invalid")?;
                        let size = upload(&self.0, &store, &path, tenant, id).await?;
                        Ok(json!({"key":path.as_ref(), "size":size}))
                    }
                    "delete" => {
                        store
                            .delete(&path)
                            .await
                            .map_err(|error| error.to_string())?;
                        Ok(json!({"key":path.as_ref(), "deleted":true}))
                    }
                    _ => Err("select an S3 operation".into()),
                }
            }
            .await;
            match result {
                Ok(item) => output.push(item),
                Err(error) => {
                    ctx.item_error(&mut errors, index, item, credential.secrets.redact(&error))?
                }
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([("main".into(), output)]),
            errors,
        ))
    }
}
