use super::{Outcome, execute_parallel, start_with_settings, states};
use rustmation_db::{DEFAULT_TENANT_ID, RunStatus, Uuid, queue, retention::FlowSettings};
use rustmation_engine::FlowDefinition;
use rustmation_nodes::{BuiltinOptions, MAIN, Registry};
use serde_json::{Value, json};
use sqlx::PgPool;

const FLOW: &str = include_str!("fixtures/bookmark-sync.json");

fn bookmark(id: u32, slug: &str, title: &str) -> Value {
    json!({"id": id, "url": format!("https://example.test/{slug}"), "title": title})
}

fn comparable(row: &Value) -> Value {
    json!({"url": row["url"], "title": row["title"]})
}

async fn run(
    pool: &PgPool,
    definition: &FlowDefinition,
    source: &[Value],
    destination: &[Value],
    parallel_nodes: bool,
) -> (Uuid, Outcome) {
    let settings = FlowSettings {
        parallel_nodes,
        ..Default::default()
    };
    let input = json!({"source": source, "destination": destination});
    let claim = start_with_settings(pool, definition.clone(), input, Some(&settings)).await;
    let id = claim.id;
    let outcome = execute_parallel(pool, claim).await;
    let used_parallel: Option<bool> =
        sqlx::query_scalar("SELECT parallel_nodes FROM runs WHERE id = $1")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(used_parallel.unwrap_or_default(), parallel_nodes);
    (id, outcome)
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn bookmark_sync_routes_snapshots_and_builds_actions_in_both_schedulers(pool: PgPool) {
    let definition: FlowDefinition = serde_json::from_str(FLOW).unwrap();
    definition
        .validate(&Registry::with_builtins(&BuiltinOptions::default()))
        .unwrap();
    let source = [
        bookmark(10, "z", "Updated Z"),
        bookmark(20, "shared", "Unchanged"),
        bookmark(30, "new", "New"),
        bookmark(40, "a", "Updated A"),
    ];
    let destination = [
        bookmark(91, "a", "Old A"),
        bookmark(92, "stale", "Destination only"),
        bookmark(93, "z", "Old Z"),
        bookmark(94, "shared", "Unchanged"),
    ];
    let left: Vec<_> = source.iter().map(comparable).collect();
    let right: Vec<_> = destination.iter().map(comparable).collect();

    for parallel in [false, true] {
        for (case, source, destination, expected_ports) in [
            (
                "mixed",
                source.as_slice(),
                destination.as_slice(),
                [
                    vec![left[2].clone()],
                    vec![left[1].clone()],
                    vec![
                        json!({"left": left[0], "right": right[2]}),
                        json!({"left": left[3], "right": right[0]}),
                    ],
                    vec![right[1].clone()],
                ],
            ),
            (
                "source only",
                source.as_slice(),
                &[],
                [left.clone(), vec![], vec![], vec![]],
            ),
            (
                "destination only",
                &[],
                destination.as_slice(),
                [vec![], vec![], vec![], right.clone()],
            ),
            ("both empty", &[], &[], Default::default()),
        ] {
            let (id, outcome) = run(&pool, &definition, source, destination, parallel).await;
            assert_eq!(outcome, Outcome::Succeeded, "{case}");
            let state = states(&pool, id).await;
            let compare_status = if source.is_empty() && destination.is_empty() {
                RunStatus::Skipped
            } else {
                RunStatus::Succeeded
            };
            assert_eq!(state["compare"].status, compare_status, "{case}");

            for (port, expected) in ["leftOnly", "equal", "changed", "rightOnly"]
                .into_iter()
                .zip(expected_ports)
            {
                let items = queue::port_items(&pool, DEFAULT_TENANT_ID, id, "compare", port)
                    .await
                    .unwrap();
                assert_eq!(items, expected, "{case}: {port} (parallel={parallel})");
            }

            if case == "mixed" {
                for (node, expected) in [
                    (
                        "plan-creates",
                        vec![json!({"action": {
                            "operation": "create", "bookmark": left[2], "sourceId": 30
                        }})],
                    ),
                    (
                        "audit-matches",
                        vec![json!({"match": {
                            "url": left[1]["url"], "sourceId": 20, "destinationId": 94
                        }})],
                    ),
                    (
                        "audit-changes",
                        vec![
                            json!({"url": left[0]["url"]}),
                            json!({"url": left[3]["url"]}),
                        ],
                    ),
                    (
                        "plan-updates",
                        vec![
                            json!({"action": {
                                "operation": "update", "bookmark": left[3], "sourceId": 40, "destinationId": 91
                            }}),
                            json!({"action": {
                                "operation": "update", "bookmark": left[0], "sourceId": 10, "destinationId": 93
                            }}),
                        ],
                    ),
                    (
                        "plan-reviews",
                        vec![json!({"action": {
                            "operation": "review", "bookmark": right[1], "destinationId": 92
                        }})],
                    ),
                ] {
                    let items = queue::port_items(&pool, DEFAULT_TENANT_ID, id, node, MAIN)
                        .await
                        .unwrap();
                    assert_eq!(items, expected, "{node} (parallel={parallel})");
                }
            }
        }

        let duplicate_source = [source[0].clone(), bookmark(11, "z", "Second source title")];
        let duplicate_destination = [
            destination[0].clone(),
            bookmark(95, "a", "Second destination title"),
        ];
        for (source, destination, port) in [
            (
                duplicate_source.as_slice(),
                destination.as_slice(),
                "input1",
            ),
            (
                source.as_slice(),
                duplicate_destination.as_slice(),
                "input2",
            ),
        ] {
            let (id, outcome) = run(&pool, &definition, source, destination, parallel).await;
            let error = format!("{port} item 2: duplicate key");
            let run_error = format!("node `compare` failed: {error}");
            if parallel {
                assert_eq!(outcome, Outcome::Finalized);
                let persisted: Option<String> = sqlx::query_scalar(
                    "SELECT error FROM runs WHERE tenant_id = $1 AND id = $2 AND status = 'failed'",
                )
                .bind(DEFAULT_TENANT_ID)
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
                assert_eq!(persisted.as_deref(), Some(run_error.as_str()));
            } else {
                assert_eq!(outcome, Outcome::Failed(run_error));
            }
            let state = states(&pool, id).await;
            assert_eq!(state["compare"].status, RunStatus::Failed);
            assert_eq!(state["compare"].error.as_deref(), Some(error.as_str()));
            assert!(state["compare"].item_counts.0.is_empty());
        }
    }
}
