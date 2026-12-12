use axum::body::Bytes;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::{TryStreamExt, stream};
use wormation_db::binary;
use wormation_integrations::PostgresBinaryStore;

use super::*;

const KIND: &str = "core.fileConvert";
const TENANT: Uuid = DEFAULT_TENANT_ID;
const MIB: usize = 1024 * 1024;
const FILE_LIMITS: Limits = Limits {
    max_node_output_bytes: 16 * MIB,
    ..LIMITS
};

fn registry(pool: &PgPool) -> Registry {
    Registry::with_builtins(&BuiltinOptions {
        binary_store: Some(Arc::new(PostgresBinaryStore(pool.clone()))),
        ..Default::default()
    })
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn unicode_documents_and_full_size_non_utf8_bytes_round_trip(pool: PgPool) {
    let document =
        json!([{"city": "Wörms", "greeting": "مرحبا"}, {"city": "東京", "greeting": "你好"}]);
    let data = b"\x00\xff\xfe\x80".repeat(MIB / 4);
    let encoded = STANDARD.encode(&data);
    let definition = FlowDefinition {
        nodes: vec![
            node("start", "trigger.start", Value::Null),
            node(
                "write-json",
                KIND,
                json!({"operation":"writeJson", "value":"{{ $json.document }}"}),
            ),
            node("read-json", KIND, json!({"operation":"readJson"})),
            node(
                "decode",
                KIND,
                json!({"operation":"decodeBase64", "base64":"{{ $json.base64 }}"}),
            ),
            node("encode", KIND, json!({"operation":"encodeBase64"})),
            node("decode-again", KIND, json!({"operation":"decodeBase64"})),
        ],
        edges: vec![
            Edge::new("start", "write-json"),
            Edge::new("write-json", "read-json"),
            Edge::new("start", "decode"),
            Edge::new("decode", "encode"),
            Edge::new("encode", "decode-again"),
        ],
    };
    let run = start(
        &pool,
        definition,
        json!({"document": document, "base64": encoded}),
    )
    .await;
    let run_id = run.id;
    assert_eq!(
        run_once(&pool, &registry(&pool), FILE_LIMITS, run).await,
        Outcome::Succeeded
    );
    let read = queue::port_items(&pool, TENANT, run_id, "read-json", MAIN)
        .await
        .unwrap();
    assert_eq!(read, [json!({"value": document})]);
    let result = queue::port_items(&pool, TENANT, run_id, "encode", MAIN)
        .await
        .unwrap();
    assert_eq!(result[0]["base64"].as_str(), Some(encoded.as_str()));
    let result = queue::port_items(&pool, TENANT, run_id, "decode-again", MAIN)
        .await
        .unwrap();
    let file = result[0]["binary"]["id"].as_str().unwrap().parse().unwrap();
    let chunks = binary::chunks(&pool, TENANT, file)
        .try_collect::<Vec<_>>()
        .await
        .unwrap();
    assert_eq!(chunks.concat(), data);
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn conversion_rejects_malformed_oversized_and_foreign_run_inputs(pool: PgPool) {
    let registry = registry(&pool);
    let single = |operation: &str| {
        let mut conversion = node("convert", KIND, json!({"operation": operation}));
        conversion.settings.on_error = OnError::ErrorOutput;
        FlowDefinition {
            nodes: vec![node("start", "trigger.start", Value::Null), conversion],
            edges: vec![Edge::new("start", "convert")],
        }
    };
    let run = start(
        &pool,
        single("decodeBase64"),
        json!([
            {"base64":"Zg"},
            {"base64":"!!!!"},
            {"base64": "A".repeat(4 * MIB.div_ceil(3) + 4)},
            {"base64": STANDARD.encode(vec![0; MIB + 1])},
        ]),
    )
    .await;
    let run_id = run.id;
    assert_eq!(
        run_once(&pool, &registry, FILE_LIMITS, run).await,
        Outcome::Succeeded
    );
    assert_errors(
        &pool,
        run_id,
        &["invalid Base64", "invalid Base64", "1,398,104", "1 MiB"],
    )
    .await;
    assert_no_files(&pool, run_id).await;

    let run = start(
        &pool,
        single("writeJson"),
        json!([
            {"content": "x".repeat(MIB)}
        ]),
    )
    .await;
    let run_id = run.id;
    assert_eq!(
        run_once(&pool, &registry, FILE_LIMITS, run).await,
        Outcome::Succeeded
    );
    assert_errors(&pool, run_id, &["generated document exceeds 1 MiB"]).await;
    assert_no_files(&pool, run_id).await;

    // Allocate IDs first so the same read run can exercise both local and foreign references.
    let mut definition = single("writeJson");
    definition.nodes[1].config["value"] = json!(r#"{"greeting":"hallo {{ literal }}"}"#);
    let origin = start(&pool, definition, json!({})).await;
    let origin_id = origin.id;
    assert_eq!(
        run_once(&pool, &registry, LIMITS, origin).await,
        Outcome::Succeeded
    );
    let result = queue::port_items(&pool, TENANT, origin_id, "convert", MAIN)
        .await
        .unwrap();
    let foreign = &result[0]["binary"];
    let foreign_id = foreign["id"].as_str().unwrap().parse().unwrap();
    let chunks = binary::chunks(&pool, TENANT, foreign_id)
        .try_collect::<Vec<_>>()
        .await
        .unwrap();
    assert_eq!(chunks.concat(), br#"{"greeting":"hallo {{ literal }}"}"#);
    let mut definition = single("readJson");
    definition.nodes[1].config = json!({"operation":"readJson", "binaryId":"{{ $json.id }}"});
    let mut run = start(&pool, definition, json!({})).await;
    let malformed = binary::write(
        &pool,
        TENANT,
        run.id,
        stream::iter([Ok(Bytes::from_static(b"{\"foo\":]"))]),
    )
    .await
    .unwrap();
    let wrong_shape = binary::write(
        &pool,
        TENANT,
        run.id,
        stream::iter([Ok(Bytes::from_static(b"[1]"))]),
    )
    .await
    .unwrap();
    let run_id = run.id;
    run.input.0 = json!([foreign, {"id": malformed.id}, {"id": wrong_shape.id}]);
    assert_eq!(
        run_once(&pool, &registry, LIMITS, run).await,
        Outcome::Succeeded
    );
    assert_errors(
        &pool,
        run_id,
        &[
            "not found in this execution",
            "invalid JSON",
            "array of objects",
        ],
    )
    .await;
}

async fn assert_no_files(pool: &PgPool, run: Uuid) {
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM binary_objects WHERE tenant_id = $1 AND run_id = $2",
    )
    .bind(TENANT)
    .bind(run)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(count, 0);
}

async fn assert_errors(pool: &PgPool, run: Uuid, expected: &[&str]) {
    let items = queue::port_items(pool, TENANT, run, "convert", MAIN)
        .await
        .unwrap();
    assert!(items.is_empty());
    let items = queue::port_items(pool, TENANT, run, "convert", ERROR_PORT)
        .await
        .unwrap();
    assert_eq!(items.len(), expected.len());
    for (item, expected) in items.iter().zip(expected) {
        assert!(item["error"].as_str().unwrap().contains(expected), "{item}");
    }
}
