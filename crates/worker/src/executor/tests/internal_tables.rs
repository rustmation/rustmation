use serde_json::{Value, json};
use sqlx::PgPool;
use wormation_app::{flows, runs};
use wormation_db::{
    DEFAULT_TENANT_ID as TENANT, RunStatus, Uuid,
    internal_tables::{
        self as tables, Access, Authority, CellPatch, ColumnSpec, Kind, RowEdit, Schema, SchemaEdit,
    },
    queue,
    retention::{DataPolicy, FlowSettings},
    triggers, versions,
};
use wormation_engine::{Edge, FlowDefinition, internal_table::KIND};
use wormation_nodes::{BuiltinOptions, MAIN, Registry};

use super::{LIMITS, Outcome, execute_parallel, node};

const WRITER: Authority = Authority {
    access: Access::Write,
    actor: None,
};

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn pages_grouped_table_filters_with_resolved_operands(pool: PgPool) {
    let table = column(
        &pool,
        &table(&pool, "Filter pages").await,
        "Status",
        Kind::Text,
        None,
    )
    .await;
    let table = column(&pool, &table, "Priority", Kind::Int, None).await;
    let status = table.columns[0].id;
    let priority = table.columns[1].id;
    let mut ids = Vec::new();
    for (text, number) in [
        ("Open #1", 3),
        ("Open low", 1),
        ("Needs review", 5),
        ("Closed", 8),
    ] {
        let row = wormation_app::internal_tables::edit(
            &pool,
            TENANT,
            None,
            table.table.id,
            RowEdit::Create {
                cells: CellPatch {
                    values: [(status, json!(text)), (priority, json!(number))].into(),
                    ..Default::default()
                },
            },
        )
        .await
        .unwrap();
        ids.push(row.data.id);
    }
    let definition = FlowDefinition {
        nodes: vec![
            node("start", "trigger.start", Value::Null),
            node(
                "list",
                KIND,
                json!({
                    "tableId": table.table.id,
                    "limit": 1,
                    "cursor": "{{ $json.cursor }}",
                    "filters": {"combinator":"and","children":[
                        {"column":priority,"operator":"greater","value":2},
                        {"combinator":"or","children":[
                            {"column":status,"operator":"starts_with","value":"{{ $json.prefix }}"},
                            {"column":status,"operator":"ends_with","value":"review"}
                        ]}
                    ]},
                }),
            ),
        ],
        edges: vec![Edge::new("start", "list")],
    };
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    let flow = flows::save_version(
        &pool,
        &registry,
        TENANT,
        flows::Save {
            id: None,
            name: "Read filtered pages",
            enabled: false,
            definition: &definition,
            settings: Some(&FlowSettings {
                data_policy: Some(DataPolicy::Full),
                ..Default::default()
            }),
            expected_updated_at: None,
        },
        versions::Edit {
            table_authority: WRITER,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let run = async |input: Value, draft: &FlowDefinition| {
        let id = runs::start_authorized(
            &pool,
            &registry,
            TENANT,
            runs::Start {
                flow: flow.id,
                draft: Some(draft),
                trace_detail: false,
                trigger_node: None,
                target_node: None,
                stop_before_target: false,
                reuse_run: None,
                historical: None,
                breakpoint_nodes: &[],
                settings: Some(&FlowSettings {
                    data_policy: Some(DataPolicy::Full),
                    ..Default::default()
                }),
                input: &input,
            },
            WRITER,
        )
        .await
        .unwrap();
        let claim = queue::claim_next(&pool, "grouped-filter")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.id, id);
        (id, execute_parallel(&pool, claim).await)
    };
    let first = run(json!({"prefix":"open"}), &definition).await;
    assert_eq!(first.1, Outcome::Succeeded);
    let output = queue::port_items(&pool, TENANT, first.0, "list", MAIN)
        .await
        .unwrap();
    assert_eq!(output[0]["id"], json!(ids[0]));
    let metadata = queue::port_items(&pool, TENANT, first.0, "list", "page")
        .await
        .unwrap();
    let cursor = metadata[0]["nextCursor"].as_str().unwrap();
    assert_eq!(
        metadata,
        [json!({"rowsReturned":1,"hasMore":true,"nextCursor":cursor})]
    );
    let second = run(json!({"prefix":"open", "cursor":cursor}), &definition).await;
    assert_eq!(second.1, Outcome::Succeeded);
    let output = queue::port_items(&pool, TENANT, second.0, "list", MAIN)
        .await
        .unwrap();
    assert_eq!(output[0]["id"], json!(ids[2]));
    assert_eq!(
        queue::port_items(&pool, TENANT, second.0, "list", "page")
            .await
            .unwrap(),
        [json!({"rowsReturned":1,"hasMore":false,"nextCursor":null})]
    );
    let mut changed = definition.clone();
    changed.nodes[1].config["filters"]["children"][1]["combinator"] = json!("and");
    for (input, draft) in [
        (json!({"prefix":"closed","cursor":cursor}), &definition),
        (json!({"prefix":"open","cursor":cursor}), &changed),
    ] {
        let (_, outcome) = run(input, draft).await;
        assert!(
            matches!(&outcome, Outcome::Failed(error) if error.contains("restart paging")),
            "{outcome:?}"
        );
    }
    for (input, message) in [
        (json!({}), "returned no value"),
        (json!({"prefix":"x".repeat(64 * 1024)}), "64 KiB"),
    ] {
        let (_, outcome) = run(input, &definition).await;
        assert!(
            matches!(&outcome, Outcome::Failed(error) if error.contains("filters.2.1") && error.contains(message)),
            "{outcome:?}"
        );
    }
    let mut repeated = definition;
    repeated.nodes[1].config["filters"]["children"][1]["children"][0]["value"] =
        json!(["{{ $json.prefix }}", "{{ $json.prefix }}"]);
    let (_, outcome) = run(json!({"prefix": "x".repeat(40 * 1024)}), &repeated).await;
    assert!(
        matches!(&outcome, Outcome::Failed(error) if error.contains("filters.2.1") && error.contains("64 KiB")),
        "{outcome:?}"
    );
}

async fn table(pool: &PgPool, name: &str) -> Schema {
    tables::update_schema(
        pool,
        TENANT,
        None,
        None,
        None,
        SchemaEdit::CreateTable { name: name.into() },
    )
    .await
    .unwrap()
    .unwrap()
}

async fn column(
    pool: &PgPool,
    table: &Schema,
    name: &str,
    kind: Kind,
    target: Option<Uuid>,
) -> Schema {
    tables::update_schema(
        pool,
        TENANT,
        None,
        Some(table.table.id),
        Some(table.table.revision),
        SchemaEdit::AddColumn {
            column: ColumnSpec {
                name: name.into(),
                kind,
                length: None,
                target_table: target,
                label_column: None,
            },
        },
    )
    .await
    .unwrap()
    .unwrap()
}

async fn count(pool: &PgPool, table: Uuid) -> i32 {
    sqlx::query_scalar("SELECT row_count FROM internal_tables WHERE tenant_id = $1 AND id = $2")
        .bind(TENANT)
        .bind(table)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn publishes_linked_table_workflow_and_checkpoints_writes_once(pool: PgPool) {
    let customers = column(
        &pool,
        &table(&pool, "Customers").await,
        "Name",
        Kind::Text,
        None,
    )
    .await;
    let name = &customers.columns[0];
    let saved = wormation_app::internal_tables::edit(
        &pool,
        TENANT,
        None,
        customers.table.id,
        RowEdit::Create {
            cells: CellPatch {
                values: [(name.id, json!("Münch"))].into(),
                ..Default::default()
            },
        },
    )
    .await
    .unwrap();
    let customer = saved.data.id;
    let requests = column(
        &pool,
        &table(&pool, "Requests").await,
        "Customer",
        Kind::Link,
        Some(customers.table.id),
    )
    .await;
    let requests = column(&pool, &requests, "Subject", Kind::Text, None).await;
    let link = &requests.columns[0];
    let subject = &requests.columns[1];
    let definition = FlowDefinition {
        nodes: vec![
            node("hook", "trigger.webhook", json!({"path":"request-entry"})),
            node(
                "lookup",
                KIND,
                json!({
                    "tableId": customers.table.id, "operation": "list", "limit": 1,
                    "filters": [{"column": name.id, "operator": "equal", "value": "{{ $json.customer }}"}],
                }),
            ),
            node(
                "record",
                KIND,
                json!({
                    "tableId": requests.table.id, "operation": "create",
                    "values": {
                        (link.id.to_string()): "{{ $json.id }}",
                        (subject.id.to_string()): format!("Request for {{{{ $json.{} }}}}", name.key),
                    },
                }),
            ),
        ],
        edges: vec![Edge::new("hook", "lookup"), Edge::new("lookup", "record")],
    };
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    let flow = flows::save_version(
        &pool,
        &registry,
        TENANT,
        flows::Save {
            id: None,
            name: "Register request",
            enabled: false,
            definition: &definition,
            settings: Some(&FlowSettings {
                data_policy: Some(DataPolicy::Full),
                parallel_nodes: true,
                ..Default::default()
            }),
            expected_updated_at: None,
        },
        versions::Edit {
            table_authority: WRITER,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let read_only = Authority {
        access: Access::Read,
        ..WRITER
    };
    assert!(matches!(
        flows::publish(&pool, &registry, &flow, read_only).await,
        Err(wormation_app::Error::Permission(_))
    ));
    let published = flows::publish(&pool, &registry, &flow, WRITER)
        .await
        .unwrap();
    assert!(matches!(
        flows::set_active(&pool, &registry, &published, read_only, true).await,
        Err(wormation_app::Error::Permission(_))
    ));
    assert!(
        flows::set_active(&pool, &registry, &published, WRITER, true)
            .await
            .unwrap()
            .enabled
    );
    let manual = runs::Start {
        flow: flow.id,
        draft: None,
        trace_detail: false,
        trigger_node: None,
        target_node: None,
        stop_before_target: false,
        reuse_run: None,
        historical: None,
        breakpoint_nodes: &[],
        settings: None,
        input: &Value::Null,
    };
    assert!(matches!(
        runs::start_authorized(&pool, &registry, TENANT, manual, read_only).await,
        Err(wormation_app::Error::Permission(_))
    ));

    let slug = triggers::tenant_slug(&pool, TENANT).await.unwrap().unwrap();
    let route = triggers::lookup_webhook(&pool, &slug, "request-entry")
        .await
        .unwrap()
        .unwrap();
    let run = triggers::enqueue_webhook(&pool, &route, &json!({"customer": "MÜNCH"}))
        .await
        .unwrap()
        .unwrap();
    let claim = queue::claim_next(&pool, "first").await.unwrap().unwrap();
    assert_eq!(claim.id, run);
    assert_eq!(execute_parallel(&pool, claim).await, Outcome::Succeeded);
    assert_eq!(
        queue::port_items(&pool, TENANT, run, "lookup", MAIN)
            .await
            .unwrap(),
        [json!({"id": customer, "revision": 1, (name.key.clone()): "Münch"})]
    );
    assert_eq!(
        queue::port_items(&pool, TENANT, run, "lookup", "page")
            .await
            .unwrap(),
        [json!({"rowsReturned":1,"hasMore":false,"nextCursor":null})]
    );
    let output = queue::port_items(&pool, TENANT, run, "record", MAIN)
        .await
        .unwrap();
    assert_eq!(
        output,
        [json!({
            "id": output[0]["id"], "revision": 1,
            (link.key.clone()): customer, (subject.key.clone()): "Request for Münch",
        })]
    );
    assert_eq!(count(&pool, requests.table.id).await, 1);
    sqlx::query("UPDATE runs SET heartbeat_at = now() - interval '1 minute' WHERE tenant_id = $1 AND id = $2")
        .bind(TENANT).bind(run).execute(&pool).await.unwrap();
    assert_eq!(queue::requeue_stale(&pool, 30, 5).await.unwrap(), 1);
    let reclaimed = queue::claim_next(&pool, "replacement")
        .await
        .unwrap()
        .unwrap();
    let token = reclaimed.claim();
    assert_eq!(reclaimed.id, run);
    assert_eq!(execute_parallel(&pool, reclaimed).await, Outcome::Succeeded);
    queue::finish(&pool, token, RunStatus::Succeeded, None)
        .await
        .unwrap();
    assert_eq!(count(&pool, requests.table.id).await, 1);

    let mut oversized = definition;
    oversized.nodes[0] = node("hook", "trigger.start", Value::Null);
    oversized.nodes[1].config["filters"] = json!([]);
    oversized.nodes[2].config["values"][subject.id.to_string()] = json!("x".repeat(4096));
    let run = queue::enqueue(
        &pool,
        TENANT,
        flow.id,
        queue::Start {
            table_authority: WRITER,
            ..queue::Start::new("fixture", queue::RunMode::Manual)
        },
        &json!({}),
        Some(&oversized),
    )
    .await
    .unwrap()
    .unwrap();
    let claimed = queue::claim_next(&pool, "rollback").await.unwrap().unwrap();
    assert_eq!(claimed.id, run);
    let token = claimed.claim();
    let limits = crate::executor::Limits {
        max_node_output_bytes: 1024,
        ..LIMITS
    };
    let result = crate::executor::run(
        &pool,
        &registry,
        limits,
        claimed,
        &wormation_credentials::NoCredentials,
    )
    .await
    .unwrap();
    assert!(matches!(result, Outcome::Failed(_)), "{result:?}");
    assert_eq!(
        count(&pool, requests.table.id).await,
        1,
        "failed output rolls back the write"
    );
    queue::finish(
        &pool,
        token,
        RunStatus::Failed,
        Some("fixture output limit"),
    )
    .await
    .unwrap();

    let row_id = &output[0]["id"];
    let edit = FlowDefinition {
        nodes: vec![
            node("start", "trigger.start", Value::Null),
            node(
                "get",
                KIND,
                json!({"tableId": requests.table.id, "operation": "get", "rowId": "{{ $json.id }}"}),
            ),
            node(
                "update",
                KIND,
                json!({
                    "tableId": requests.table.id, "operation": "update", "rowId": "{{ $json.id }}",
                    "revision": "{{ $json.revision }}", "values": {(subject.id.to_string()): "Updated"},
                }),
            ),
            node(
                "delete",
                KIND,
                json!({
                    "tableId": requests.table.id, "operation": "delete", "rowId": "{{ $json.id }}",
                    "revision": "{{ $json.revision }}",
                }),
            ),
        ],
        edges: vec![
            Edge::new("start", "get"),
            Edge::new("get", "update"),
            Edge::new("update", "delete"),
        ],
    };
    let run = runs::start_authorized(
        &pool,
        &registry,
        TENANT,
        runs::Start {
            flow: flow.id,
            draft: Some(&edit),
            trace_detail: false,
            trigger_node: None,
            target_node: None,
            stop_before_target: false,
            reuse_run: None,
            historical: None,
            breakpoint_nodes: &[],
            settings: None,
            input: &json!({"id": row_id}),
        },
        WRITER,
    )
    .await
    .unwrap();
    let claimed = queue::claim_next(&pool, "crud").await.unwrap().unwrap();
    assert_eq!(run, claimed.id);
    assert_eq!(execute_parallel(&pool, claimed).await, Outcome::Succeeded);
    assert_eq!(
        queue::port_items(&pool, TENANT, run, "get", MAIN)
            .await
            .unwrap(),
        output
    );
    let updated = queue::port_items(&pool, TENANT, run, "update", MAIN)
        .await
        .unwrap();
    assert_eq!(
        updated,
        [json!({
            "id": row_id, "revision": 2,
            (link.key.clone()): customer, (subject.key.clone()): "Updated",
        })]
    );
    let deleted = queue::port_items(&pool, TENANT, run, "delete", MAIN)
        .await
        .unwrap();
    assert_eq!(deleted, [json!({"id": row_id})]);
    assert_eq!(count(&pool, requests.table.id).await, 0);
}
