use axum::{Json, Router, routing::post};
use rustmation_db::{ai, team, users};

use super::*;

const COLLECTION: &str = "news-and-repository";

fn embed(prompt: &str, include_input: bool) -> Node {
    node(
        "embed",
        "ai.embed",
        json!({
            "credential":Uuid::nil(), "model":"fixture-embeddings", "prompt":prompt,
            "includeInput":include_input,
        }),
    )
}

fn index(source: &str) -> FlowDefinition {
    let mut preparers = match source {
        "html" => vec![node(
            "html",
            "core.htmlToMarkdown",
            json!({"html":"{{ $json.body }}"}),
        )],
        "file" => vec![
            node("file", "core.textFile", json!({"operation":"write"})),
            node("read", "core.textFile", json!({"operation":"read"})),
        ],
        _ => unreachable!(),
    };
    let text = if source == "html" {
        "{{ $json.markdown }}"
    } else {
        "{{ $json.text }}"
    };
    let mut nodes = vec![node("start", "trigger.start", Value::Null)];
    nodes.append(&mut preparers);
    nodes.extend([
        node(
            "document",
            "core.set",
            json!({"assignments":[
            {"name":"sourceId","value":"{{ $run.input.sourceId }}"},
            {"name":"sourceUri","value":"{{ $run.input.sourceUri }}"},
            {"name":"title","value":"{{ $run.input.title }}"},
            {"name":"metadata","value":"{{ $run.input.metadata }}"},
            {"name":"text","value":text},
        ],"keepOnlySet":true}),
        ),
        node(
            "chunks",
            "ai.documentChunks",
            json!({"chunkTokens":16,"overlapTokens":4}),
        ),
        embed("{{ $json.text }}", true),
        node(
            "store",
            "ai.vectorStore",
            json!({"collection":COLLECTION,"operation":"replaceDocuments"}),
        ),
    ]);
    let edges = nodes
        .windows(2)
        .map(|pair| Edge::new(&pair[0].id, &pair[1].id))
        .collect();
    FlowDefinition { nodes, edges }
}

fn retriever() -> FlowDefinition {
    FlowDefinition {
        nodes: vec![
            node(
                "start",
                "trigger.subflow",
                json!({
                    "description":"Find two matching news and repository excerpts",
                    "inputSchema":{"type":"object","properties":{"query":{"type":"string","maxLength":500}},
                    "required":["query"]}
                }),
            ),
            embed("{{ $json.query }}", false),
            node(
                "search",
                "ai.vectorStore",
                json!({"collection":COLLECTION,"operation":"search","limit":2}),
            ),
        ],
        edges: vec![Edge::new("start", "embed"), Edge::new("embed", "search")],
    }
}

async fn vector_ids(pool: &PgPool, source: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT id FROM ai_vectors WHERE tenant_id = $1 AND collection = $2 AND source_id = $3 ORDER BY id")
        .bind(DEFAULT_TENANT_ID).bind(COLLECTION).bind(source).fetch_all(pool).await.unwrap()
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres with optional pgvector extension (just test-db)"]
async fn indexes_html_and_markdown_replaces_stale_chunks_and_retrieves_via_subflow(pool: PgPool) {
    let pgvector: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_available_extensions WHERE name = 'vector')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    if !pgvector {
        return;
    }
    sqlx::query("CREATE EXTENSION vector")
        .execute(&pool)
        .await
        .unwrap();
    let (address, fixture) = listen_fixture(Router::new().route(
        "/v1/embeddings",
        post(|Json(body): Json<Value>| async move {
            let inputs = body["input"].as_array().unwrap();
            assert!((1..=32).contains(&inputs.len()));
            let data: Vec<_> = inputs
                .iter()
                .enumerate()
                .map(|(index, input)| {
                    let text = input.as_str().unwrap();
                    let embedding = if text.contains("compass") {
                        [1.0, 0.0]
                    } else {
                        [0.0, 1.0]
                    };
                    json!({"index":index, "embedding":embedding})
                })
                .collect();
            Json(json!({"data":data,"usage":{"prompt_tokens":inputs.len()}}))
        }),
    ))
    .await;
    let resolver = TestAiCredential(format!("http://{address}/v1"));
    let registry = Registry::with_builtins(&BuiltinOptions {
        enable_vector_store: true,
        binary_store: Some(Arc::new(rustmation_integrations::PostgresBinaryStore(
            pool.clone(),
        ))),
        ..Default::default()
    });
    let run = async |run: queue::ClaimedRun| {
        let claim = run.claim();
        let outcome = super::super::run(&pool, &registry, LIMITS, run, &resolver)
            .await
            .unwrap();
        if outcome == Outcome::Succeeded {
            queue::finish(&pool, claim, RunStatus::Succeeded, None)
                .await
                .unwrap();
        }
        outcome
    };

    let article = |html: &str| {
        json!({"sourceId":"article-1","sourceUri":"https://news.example.test/rust",
        "title":"Rust news","metadata":{"topic":"rust"},"body":html})
    };
    let old = article(&format!(
        "<article><h1>Rust News</h1><p>{}</p></article>",
        "obsolete compass ".repeat(45)
    ));
    let first = start(&pool, index("html"), old.clone()).await;
    let first_id = first.id;
    assert_eq!(run(first).await, Outcome::Succeeded);
    let original_ids = vector_ids(&pool, "article-1").await;
    assert!(original_ids.len() > 1);
    assert_eq!(
        run(start(&pool, index("html"), old).await).await,
        Outcome::Succeeded
    );
    assert_eq!(vector_ids(&pool, "article-1").await, original_ids);

    let repo = json!({"sourceId":"repo-readme","sourceUri":"https://git.example.test/team/docs/README.md",
        "title":"README","metadata":{"topic":"rust"},"text":"# Repository\nRust documentation."});
    assert_eq!(
        run(start(&pool, index("file"), repo).await).await,
        Outcome::Succeeded
    );
    assert_eq!(vector_ids(&pool, "repo-readme").await.len(), 1);

    let one_chunk = queue::port_items(&pool, DEFAULT_TENANT_ID, first_id, "store", MAIN)
        .await
        .unwrap()
        .remove(0);
    let incomplete = FlowDefinition {
        nodes: vec![
            node("start", "trigger.start", Value::Null),
            node(
                "store",
                "ai.vectorStore",
                json!({"collection":COLLECTION,"operation":"replaceDocuments"}),
            ),
        ],
        edges: vec![Edge::new("start", "store")],
    };
    let attempt = start(&pool, incomplete, one_chunk).await;
    let claim = attempt.claim();
    assert!(
        matches!(run(attempt).await, Outcome::Failed(message) if message.contains("requires every chunk"))
    );
    queue::finish(&pool, claim, RunStatus::Failed, Some("incomplete document"))
        .await
        .unwrap();
    assert_eq!(vector_ids(&pool, "article-1").await, original_ids);

    let updated = article("<article><p>Corrected compass story.</p></article>");
    assert_eq!(
        run(start(&pool, index("html"), updated).await).await,
        Outcome::Succeeded
    );
    let current_ids = vector_ids(&pool, "article-1").await;
    assert_eq!(current_ids.len(), 1);
    assert!(original_ids.contains(&current_ids[0]));

    let retrieval = retriever();
    let contract =
        rustmation_triggers::subflow::Trigger::parse(&retrieval.nodes[0].config).unwrap();
    assert!(
        contract
            .validate_item(&json!({"query":"🧀".repeat(500)}))
            .is_ok()
    );
    assert!(
        contract
            .validate_item(&json!({"query":"🧀".repeat(501)}))
            .is_err()
    );
    let tool = save_subflow_test(&pool, &retrieval).await;
    let mut parent = call_definition(tool, true);
    parent.nodes[1].config["mapping"] = json!([{"name":"query","value":"{{ $json.query }}"}]);
    let query = start(&pool, parent, json!({"query":"compass"})).await;
    let query_id = query.id;
    assert_eq!(run(query).await, Outcome::Suspended);
    assert_eq!(
        run(queue::claim_next(&pool, "retrieval-tool")
            .await
            .unwrap()
            .unwrap())
        .await,
        Outcome::Succeeded
    );
    assert_eq!(
        run(queue::claim_next(&pool, "retrieval-parent")
            .await
            .unwrap()
            .unwrap())
        .await,
        Outcome::Succeeded
    );
    let result = queue::port_items(&pool, DEFAULT_TENANT_ID, query_id, "call", MAIN)
        .await
        .unwrap();
    let matches = result[0]["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 2);
    assert_eq!(matches[0]["rank"], 1);
    assert_eq!(matches[0]["id"], current_ids[0]);
    assert_eq!(
        matches[0]["metadata"]["sourceUri"],
        "https://news.example.test/rust"
    );
    assert_eq!(
        matches[0]["metadata"]["excerpt"],
        "Corrected compass story."
    );
    assert_eq!(matches[1]["rank"], 2);
    assert_eq!(matches[1]["metadata"]["sourceId"], "repo-readme");
    assert!(!result[0].to_string().contains("obsolete"));

    let owner = users::create(
        &pool,
        DEFAULT_TENANT_ID,
        "editor@example.test",
        "Editor",
        "fixture",
    )
    .await
    .unwrap()
    .id;
    let other = team::create_tenant(&pool, owner, "other-news", "Other tenant")
        .await
        .unwrap()
        .unwrap();
    assert!(
        ai::find_vectors(&pool, other, COLLECTION, &[1.0, 0.0], &json!({}), 2)
            .await
            .unwrap()
            .is_empty()
    );
    println!(
        "Replaced {} old article chunks with one stable ID. A fixed sub-flow returned two ranked, tenant-scoped excerpts.",
        original_ids.len()
    );
    fixture.abort();
}
