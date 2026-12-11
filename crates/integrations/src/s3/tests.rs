use std::collections::BTreeMap;

use axum::{
    Router,
    body::{Body, Bytes},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, put},
};
use futures_util::{StreamExt, stream};
use rustmation_credentials::{CredentialResolver, ResolveError, SecretFields};
use rustmation_db::{DEFAULT_TENANT_ID, flows, queue};
use rustmation_nodes::{BuiltinOptions, NodeResult, RunInfo};

use super::*;
use crate::PostgresBinaryStore;

const KEY: &str = "fixtures/http.bin";

struct TestCredential(String);

#[async_trait]
impl CredentialResolver for TestCredential {
    async fn resolve(&self, _: Uuid) -> Result<Resolved, ResolveError> {
        Ok(Resolved {
            kind: "s3".into(),
            public: BTreeMap::from([
                ("baseUrl".into(), self.0.clone()),
                ("bucket".into(), "rustmation-test".into()),
                ("region".into(), "us-east-1".into()),
            ]),
            secrets: SecretFields::from_strings(BTreeMap::from([
                ("accessKeyId".into(), "rustmation-test".into()),
                ("secretAccessKey".into(), "rustmation-test-secret".into()),
            ])),
        })
    }
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db); RUSTMATION_TEST_S3_URL enables the S3 leg"]
async fn http_files_reach_s3_and_raw_http_without_base64(pool: PgPool) {
    let s3_url = std::env::var("RUSTMATION_TEST_S3_URL").ok();
    let tenant = DEFAULT_TENANT_ID;
    let flow = flows::save(
        &pool,
        tenant,
        flows::Save {
            id: None,
            name: "HTTP file transfer",
            definition: &Default::default(),
            enabled: false,
            settings: None,
            credentials: &[],
            registrations: &[],
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id;
    let id = queue::enqueue(
        &pool,
        tenant,
        flow,
        queue::Start::new("manual", queue::RunMode::Manual),
        &json!({}),
        None,
    )
    .await
    .unwrap()
    .unwrap();
    queue::claim_next(&pool, "transfer-test")
        .await
        .unwrap()
        .unwrap();
    let run_id = id.to_string();
    let test_data = Bytes::from(b"\0\xffK\xc3\xa4se\n".repeat(90_000));
    let server = Router::new()
        .route(
            "/file",
            get({
                let data = test_data.clone();
                move || async move { ([("content-type", "application/octet-stream")], data) }
            }),
        )
        .route(
            "/receive",
            put({
                let data = test_data.clone();
                move |headers: HeaderMap, body: Bytes| async move {
                    assert_eq!(headers["content-type"], "application/octet-stream");
                    assert_eq!(headers["content-length"], data.len().to_string());
                    assert_eq!(body, data);
                    StatusCode::NO_CONTENT
                }
            }),
        )
        .route(
            "/too-large",
            get(|| async {
                // Empty chunks are avoided so the client must enforce the streaming cap
                // even without a Content-Length header.
                let chunk = Bytes::from(vec![0; 1024 * 1024]);
                Body::from_stream(stream::iter(
                    (0..65).map(move |_| Ok::<_, std::io::Error>(chunk.clone())),
                ))
            }),
        )
        .route(
            "/truncated",
            get(|| async {
                let first = stream::once(async { Ok(Bytes::from_static(b"first bytes")) });
                let broken = stream::once(async {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    Err(std::io::Error::other("connection interrupted"))
                });
                Body::from_stream(first.chain(broken))
            }),
        )
        .route(
            "/partial",
            get(|| async { (StatusCode::PARTIAL_CONTENT, "a partial file").into_response() }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let listener = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });

    let credentials = TestCredential(s3_url.clone().unwrap_or_default());
    let mut registry = Registry::with_builtins(&BuiltinOptions {
        binary_store: Some(Arc::new(PostgresBinaryStore(pool.clone()))),
        ..Default::default()
    });
    super::register(&mut registry, pool.clone());
    let run = async |kind: &str, config: Value, input: Value, tenant| {
        let output = registry
            .get(kind)
            .unwrap()
            .execute(NodeContext {
                node_id: "fixture",
                config: &config,
                inputs: PortItems::from([("main".into(), vec![input])]),
                run: RunInfo {
                    run_id: &run_id,
                    tenant_id: Some(tenant),
                    manual: true,
                    input: &Value::Null,
                    variables: &Value::Null,
                },
                resumed: false,
                credentials: &credentials,
                collect_item_errors: false,
                cancellation: Default::default(),
                node_outputs: None,
                lineage: None,
                ai: None,
            })
            .await?;
        let NodeResult::Output(mut ports) = output else {
            panic!("expected output")
        };
        Ok::<_, NodeError>(ports.remove("main").unwrap().remove(0))
    };
    let download = |path| json!({"url": format!("{base}/{path}"), "responseFormat": "binary"});
    let file = run("core.http", download("file"), json!({}), tenant)
        .await
        .unwrap();
    assert_eq!(file["status"], 200);
    assert_eq!(file["headers"]["content-type"], "application/octet-stream");
    assert_eq!(file["binary"]["size"], test_data.len());
    assert!(file.get("body").is_none());
    assert!(file.to_string().len() < 512);
    let error = run("core.textFile", json!({}), file.clone(), tenant)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("file is not valid UTF-8"));

    let upload = json!({"url": format!("{base}/receive"), "method": "PUT", "bodyType": "binary"});
    let error = run("core.http", upload.clone(), file.clone(), Uuid::new_v4())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("binary object not found"));
    let ack = run("core.http", upload, file.clone(), tenant)
        .await
        .unwrap();
    assert_eq!(ack["status"], 204);
    if s3_url.is_some() {
        let ack = run(
            "integration.s3",
            json!({
                "operation": "upload", "key": KEY, "credential": Uuid::nil(),
            }),
            file,
            tenant,
        )
        .await
        .unwrap();
        assert_eq!(ack["size"], test_data.len());
        let credential = credentials.resolve(Uuid::nil()).await.unwrap();
        let s3 = store(&credential).unwrap();
        let object = s3.get(&Path::from(KEY)).await.unwrap();
        assert_eq!(object.bytes().await.unwrap(), test_data);
        s3.delete(&Path::from(KEY)).await.unwrap();
        println!(
            "S3 round trip verified: {} bytes, HTTP output contained only a reference",
            test_data.len()
        );
    }

    for (path, message) in [
        ("truncated", "could not read binary source"),
        ("too-large", "64 MiB"),
        ("partial", "206"),
    ] {
        let error = run("core.http", download(path), json!({}), tenant)
            .await
            .unwrap_err();
        assert!(error.to_string().contains(message), "{path}: {error}");
    }
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM binary_objects WHERE tenant_id = $1 AND run_id = $2",
    )
    .bind(tenant)
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 1, "failed downloads must not leave staged files");

    let text = "Käse & Kaffee — Київ\n今週";
    let text_file = run(
        "core.textFile",
        json!({"operation": "write"}),
        json!({"text": format!("\u{feff}{text}")}),
        tenant,
    )
    .await
    .unwrap();
    assert_eq!(
        run("core.textFile", json!({}), text_file, tenant)
            .await
            .unwrap(),
        json!({"text": text})
    );
    listener.abort();
}
