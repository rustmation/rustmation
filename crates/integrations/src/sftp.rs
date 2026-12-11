use std::sync::Arc;

use async_trait::async_trait;
use futures_util::TryStreamExt;
use russh::{
    client,
    keys::{HashAlg, PublicKeyOrCertificate},
};
use russh_sftp::client::SftpSession;
use rustmation_credentials::Resolved;
use rustmation_db::{PgPool, Uuid, binary};
use rustmation_expr::render_string;
use rustmation_nodes::{
    CredentialField, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems, Registry,
};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

struct Sftp(PgPool);
struct HostKey(String);

impl client::Handler for HostKey {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(key.public_key().fingerprint(HashAlg::Sha256).to_string() == self.0)
    }
}

pub fn register(registry: &mut Registry, pool: PgPool) {
    registry.register(Arc::new(Sftp(pool)));
}

async fn connect(credential: &Resolved) -> Result<(client::Handle<HostKey>, SftpSession), String> {
    let host = super::field(credential, "host")?;
    let port = super::port(credential, 22)?;
    let user = super::field(credential, "username")?;
    let password = credential
        .secrets
        .get("password")
        .ok_or("missing SFTP password")?;
    let fingerprint = super::field(credential, "fingerprint")?;
    let config = Arc::new(client::Config {
        inactivity_timeout: Some(super::TIMEOUT),
        ..Default::default()
    });
    tokio::time::timeout(super::TIMEOUT, async {
        let mut ssh = client::connect(config, (host, port), HostKey(fingerprint.into()))
            .await
            .map_err(|error| error.to_string())?;
        let auth = ssh
            .authenticate_password(user, password)
            .await
            .map_err(|error| error.to_string())?;
        if !auth.success() {
            return Err("SFTP authentication failed".into());
        }
        let channel = ssh
            .channel_open_session()
            .await
            .map_err(|error| error.to_string())?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|error| error.to_string())?;
        let sftp = SftpSession::new(channel.into_stream())
            .await
            .map_err(|error| error.to_string())?;
        Ok((ssh, sftp))
    })
    .await
    .map_err(|_| "SFTP connection timed out")?
}

pub async fn test(credential: &Resolved) -> Result<(), String> {
    let (_ssh, session) = connect(credential).await?;
    session
        .canonicalize(".")
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}

async fn upload(
    pool: &PgPool,
    session: &SftpSession,
    tenant: Uuid,
    id: Uuid,
    path: &str,
) -> Result<i64, String> {
    let size = binary::size(pool, tenant, id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or("binary object not found")?;
    let temporary = format!("{path}.rustmation-{}", Uuid::new_v4());
    let result = async {
        let mut file = session
            .create(temporary.as_str())
            .await
            .map_err(|error| error.to_string())?;
        let mut source = binary::chunks(pool, tenant, id);
        let mut copied = 0i64;
        while let Some(bytes) = source.try_next().await.map_err(|error| error.to_string())? {
            copied += bytes.len() as i64;
            file.write_all(&bytes)
                .await
                .map_err(|error| error.to_string())?;
        }
        if copied != size {
            return Err("binary object disappeared during transfer".into());
        }
        file.close().await.map_err(|error| error.to_string())?;
        session
            .rename(temporary.as_str(), path)
            .await
            .map_err(|error| error.to_string())?;
        Ok(size)
    }
    .await;
    if result.is_err() {
        let _ = session.remove_file(temporary.as_str()).await;
    }
    result
}

#[async_trait]
impl Node for Sftp {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            kind: "integration.sftp".into(),
            display_name: "SFTP".into(),
            category: "Integrations".into(),
            description: "Transfer files over SSH using a pinned host key and binary references."
                .into(),
            icon: "folder-lock".into(),
            inputs: vec!["main".into()],
            outputs: vec!["main".into()],
            dynamic_outputs: false,
            trigger: false,
            config_schema: json!({"fields":[
                {"name":"credential","label":"SFTP credential","type":"credential","required":true},
                {"name":"operation","label":"Operation","type":"select","default":"download",
                 "options":[{"value":"download","label":"Download"},{"value":"upload","label":"Upload"},{"value":"delete","label":"Delete"}]},
                {"name":"path","label":"Remote path","type":"string","expression":true,"required":true},
                {"name":"binaryId","label":"Binary object ID","type":"string","expression":true,"default":"{{ $json.binary.id }}",
                 "showIf":{"field":"operation","values":["upload"]}}
            ]}),
            credentials: &[CredentialField {
                field: "credential",
                types: &["sftp"],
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
        let credential = super::credential(&ctx, "sftp").await?;
        let (_ssh, session) = connect(&credential)
            .await
            .map_err(|error| NodeError::Execution(credential.secrets.redact(&error)))?;
        let path = ctx.config["path"]
            .as_str()
            .ok_or_else(|| NodeError::Config("remote path required".into()))?;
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
                let path = render_string(path, &scope).map_err(|error| error.to_string())?;
                if path.is_empty() || path.len() > 4096 || path.contains('\0') {
                    return Err("remote path must have 1 to 4096 bytes without a NUL".into());
                }
                match operation {
                    "download" => {
                        let file = session
                            .open(path.as_str())
                            .await
                            .map_err(|error| error.to_string())?;
                        let source = ReaderStream::with_capacity(file, 64 * 1024)
                            .map_err(|error| error.to_string());
                        let saved = binary::write(&self.0, tenant, run, source)
                            .await
                            .map_err(|error| error.to_string())?;
                        Ok(json!({"path": path, "binary": saved}))
                    }
                    "upload" => {
                        let reference =
                            render_string(reference, &scope).map_err(|error| error.to_string())?;
                        let id = reference
                            .parse()
                            .map_err(|_| "binary object reference is invalid")?;
                        let size = upload(&self.0, &session, tenant, id, &path).await?;
                        Ok(json!({"path":path, "size":size}))
                    }
                    "delete" => {
                        session
                            .remove_file(path.as_str())
                            .await
                            .map_err(|error| error.to_string())?;
                        Ok(json!({"path":path, "deleted":true}))
                    }
                    _ => Err("select an SFTP operation".into()),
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
