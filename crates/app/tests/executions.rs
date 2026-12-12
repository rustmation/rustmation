use chrono::{TimeDelta, Timelike, Utc};
use serde_json::json;
use wormation_app::{
    Error,
    runs::{ListExecutions, list_executions},
};
use wormation_db::{DEFAULT_TENANT_ID as TENANT, PgPool, Uuid, flows, retention, runs};

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn detailed_capture_requires_an_enabled_draft_run(pool: PgPool) {
    use wormation_app::runs::{Start, start};
    use wormation_nodes::{BuiltinOptions, Registry};

    let draft = serde_json::from_value(json!({
        "nodes": [{"id":"start","type":"trigger.start","name":"Start"}]
    }))
    .unwrap();
    let flow = flows::save(
        &pool,
        TENANT,
        flows::Save {
            id: None,
            name: "Capture mode fixture",
            definition: &draft,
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
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    for (definition, trace_detail, expected) in [
        (Some(&draft), false, false),
        (Some(&draft), true, true),
        (None, true, false),
    ] {
        let run = start(
            &pool,
            &registry,
            TENANT,
            Start {
                flow,
                draft: definition,
                trace_detail,
                trigger_node: None,
                target_node: None,
                stop_before_target: false,
                reuse_run: None,
                historical: None,
                breakpoint_nodes: &[],
                settings: None,
                input: &json!({}),
            },
        )
        .await
        .unwrap();
        let recorded = runs::get(&pool, TENANT, run).await.unwrap().unwrap();
        assert_eq!(recorded.trace_detail, expected);
    }
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn starting_a_draft_validates_runtime_bindings(pool: PgPool) {
    use wormation_app::runs::{Start, start};
    use wormation_nodes::{BuiltinOptions, Registry};

    let flow = save_flow(&pool, TENANT, "Parameter expression fixture").await;
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    for (kind, field, expression, accepted) in [
        ("core.limit", "count", "{{ $json.count }}", true),
        ("core.limit", "count", "{{ 1+ }}", false),
        ("core.http", "credential", "{{ $json.credential }}", false),
        ("core.merge", "inputCount", "{{ 2 }}", false),
    ] {
        let draft = serde_json::from_value(json!({
            "nodes": [
                {"id":"start","type":"trigger.start","name":"Start"},
                {"id":"step","type":kind,"name":"Step","config":{"$expressions":{field:expression}}}
            ],
            "edges":[{"from":"start","to":"step","to_port":if kind == "core.merge" {"input1"} else {"main"}}]
        }))
        .unwrap();
        let result = start(
            &pool,
            &registry,
            TENANT,
            Start {
                flow,
                draft: Some(&draft),
                trace_detail: false,
                trigger_node: None,
                target_node: None,
                stop_before_target: false,
                reuse_run: None,
                historical: None,
                breakpoint_nodes: &[],
                settings: None,
                input: &json!({"count": 2}),
            },
        )
        .await;
        if accepted {
            let snapshot = runs::get(&pool, TENANT, result.unwrap())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(snapshot.definition.0, draft);
        } else {
            assert!(
                matches!(&result, Err(Error::Invalid(message)) if message.contains(field)),
                "{result:?}"
            );
        }
    }
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn run_trace_enforces_ownership_retention_and_budget(pool: PgPool) {
    use wormation_app::run_trace::list;
    use wormation_db::{RunStatus, queue, trace};

    let flow = save_flow(&pool, TENANT, "Trace fixture").await;
    let definition = serde_json::from_value(json!({
        "nodes": [
            {"id":"start","type":"trigger.start","name":"Triggered"},
            {"id":"slow","type":"core.http","name":"Snapshot label"},
        ],
        "edges": [{"from":"start","to":"slow"}]
    }))
    .unwrap();
    let start = queue::Start {
        trace_detail: true,
        ..queue::Start::new("manual", queue::RunMode::Manual)
    };
    let id = queue::enqueue(
        &pool,
        TENANT,
        flow,
        start,
        &json!({"private":"input"}),
        Some(&definition),
    )
    .await
    .unwrap()
    .unwrap();
    let claim = queue::claim_next(&pool, "fixture")
        .await
        .unwrap()
        .unwrap()
        .claim();
    queue::node_started(&pool, claim, "slow").await.unwrap();
    let at = Utc::now();
    sqlx::query(
        "SELECT rustmation_append_trace($1, $2, $3, 'slow', 1,
             jsonb_build_array(jsonb_build_object('phase', 'execute', 'start_at', $4::timestamptz,
                 'end_at', $4::timestamptz)), false)
          FROM generate_series(1, 1999)",
    )
    .bind(TENANT)
    .bind(id)
    .bind(claim.attempt)
    .bind(at)
    .execute(&pool)
    .await
    .unwrap();
    let budget_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM run_trace_budget WHERE tenant_id = $1 AND run_id = $2",
    )
    .bind(TENANT)
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(budget_rows, 0);
    // A run written before the migration can already have an allocation row.
    sqlx::query(
        "INSERT INTO run_trace_budget (tenant_id, run_id, allocated) VALUES ($1, $2, 1999)",
    )
    .bind(TENANT)
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    let phases = [trace::Phase {
        phase: "execute".into(),
        start_at: at,
        end_at: Some(at),
        eligible_at: None,
    }];
    tokio::try_join!(
        trace::append(&pool, TENANT, claim, "slow", 1, &phases),
        trace::append(&pool, TENANT, claim, "slow", 1, &phases),
    )
    .unwrap();
    queue::finish(&pool, claim, RunStatus::Succeeded, None)
        .await
        .unwrap();
    let (records, capped) = trace::read(&pool, TENANT, id).await.unwrap();
    assert_eq!(records.len(), 2000);
    assert_eq!(records.last().unwrap().sequence, 2000);
    assert!(capped);
    let first = list(&pool, TENANT, id, "", 1, None).await.unwrap();
    let cursor = first.next_cursor.unwrap();
    let second = list(&pool, TENANT, id, &cursor, 1, None).await.unwrap();
    assert!(second.detailed && second.truncated);
    let measured = &second.nodes[0];
    assert_eq!(measured.name, "Snapshot label");
    assert_eq!(measured.segments.len(), 16);
    assert!(measured.segments_truncated);
    assert!(second.previous_cursor.is_some());
    assert_eq!(second.slowest[0].node_id, "slow");
    assert!(!serde_json::to_string(&second).unwrap().contains("private"));
    assert!(matches!(
        list(&pool, Uuid::new_v4(), id, "", 1, None).await,
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        list(&pool, TENANT, id, &cursor, 2, None).await,
        Err(Error::Invalid(_))
    ));
    sqlx::query("DELETE FROM runs WHERE tenant_id = $1 AND id = $2")
        .bind(TENANT)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    let (records, capped) = trace::read(&pool, TENANT, id).await.unwrap();
    assert!(records.is_empty() && !capped);
}

async fn save_flow(pool: &PgPool, tenant: Uuid, name: &str) -> Uuid {
    let definition = serde_json::from_value(json!({
        "nodes": [{"id": "received", "type": "trigger.webhook", "name": "Renamed in editor"}]
    }))
    .unwrap();
    flows::save(
        pool,
        tenant,
        flows::Save {
            id: None,
            name,
            definition: &definition,
            enabled: false,
            settings: None,
            credentials: &[],
            registrations: &[],
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn execution_overview_filters_pages_and_summarizes_retained_runs(pool: PgPool) {
    let other_tenant = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let orders = save_flow(&pool, TENANT, "Order intake").await;
    let stock = save_flow(&pool, TENANT, "Stock sync").await;
    let private = save_flow(&pool, other_tenant, "Private flow").await;
    let to = Utc::now().with_nanosecond(0).unwrap();
    let from = to - TimeDelta::minutes(10);
    sqlx::query(
        "INSERT INTO runs (id, tenant_id, flow_id, trigger, trigger_node, definition, status,
                           created_at, started_at, finished_at, retry_of)
         SELECT lpad(n::text, 32, '0')::uuid, CASE WHEN n = 10 THEN $4 ELSE $1 END,
                CASE WHEN n = 7 THEN $3 WHEN n = 10 THEN $5 ELSE $2 END,
                CASE WHEN n = 7 THEN 'cron' ELSE 'webhook' END, trigger_node, $7,
                status::run_status, $6::timestamptz + make_interval(secs => sec),
                CASE WHEN duration IS NOT NULL THEN $6::timestamptz + make_interval(secs => sec) END,
                CASE WHEN status IN ('succeeded','failed','cancelled')
                     THEN $6::timestamptz + make_interval(secs => sec + coalesce(duration, 0)) END,
                CASE WHEN n = 2 THEN lpad('1', 32, '0')::uuid END
           FROM (VALUES
                (1, 0, 'succeeded', 'received', 2),
                (2, 200, 'failed', 'cancelled', 6),
                (3, 200, 'cancelled', NULL, NULL),
                (4, 100, 'queued', NULL, NULL),
                (5, 100, 'running', NULL, NULL),
                (6, 100, 'waiting', NULL, NULL),
                (7, 120, 'succeeded', 'absent', 4),
                (8, 600, 'succeeded', NULL, 100),
                (9, -1, 'succeeded', NULL, 100),
                (10, 200, 'succeeded', NULL, 100)
           ) AS fixtures(n, sec, status, trigger_node, duration)",
    )
    .bind(TENANT)
    .bind(orders)
    .bind(stock)
    .bind(other_tenant)
    .bind(private)
    .bind(from)
    .bind(json!({
        "nodes": [
            {"id": "received", "name": "Order received", "type": "trigger.webhook"},
            {"id": "cancelled", "name": "Order cancelled", "type": "trigger.webhook"}
        ],
        "edges": []
    }))
    .execute(&pool)
    .await
    .unwrap();

    let from = from.to_rfc3339();
    let to = to.to_rfc3339();
    let request = || ListExecutions {
        from: Some(&from),
        to: Some(&to),
        ..Default::default()
    };
    let page = list_executions(&pool, TENANT, request()).await.unwrap();
    let stats = page.summary.unwrap();
    assert_eq!(stats.total, 7);
    assert_eq!(
        [
            stats.succeeded,
            stats.failed,
            stats.cancelled,
            stats.queued,
            stats.running,
            stats.waiting
        ],
        [2, 1, 1, 1, 1, 1]
    );
    assert_eq!(stats.success_rate, Some(2.0 / 3.0));
    assert_eq!(stats.average_elapsed_seconds, Some(4.0));
    let rows = page.executions;
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[0].trigger_node_id, None);
    assert_eq!(rows[0].elapsed_seconds, None);
    assert!(rows[1].retry);
    assert_eq!(
        rows[1].trigger_node_name.as_deref(),
        Some("Order cancelled")
    );
    assert_eq!(
        rows[1].trigger_node_type.as_deref(),
        Some("trigger.webhook")
    );
    assert_eq!(rows[2].trigger_node_id.as_deref(), Some("absent"));
    assert_eq!(rows[2].trigger_node_name, None);
    assert_eq!(rows[6].trigger_node_name.as_deref(), Some("Order received"));

    let first = list_executions(
        &pool,
        TENANT,
        ListExecutions {
            limit: 1,
            ..request()
        },
    )
    .await
    .unwrap();
    let cursor = first.next_cursor.as_deref().unwrap();
    let second = list_executions(
        &pool,
        TENANT,
        ListExecutions {
            cursor: Some(cursor),
            ..request()
        },
    )
    .await
    .unwrap();
    assert_eq!(first.executions[0].id, rows[0].id);
    assert_eq!(
        second
            .executions
            .iter()
            .map(|row| row.id)
            .collect::<Vec<_>>(),
        rows[1..].iter().map(|row| row.id).collect::<Vec<_>>()
    );
    assert!(second.summary.is_none());
    assert_eq!(second.from, first.from);
    assert_eq!(second.to, first.to);
    assert!(matches!(
        list_executions(
            &pool,
            other_tenant,
            ListExecutions {
                cursor: Some(cursor),
                ..request()
            }
        )
        .await,
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        list_executions(
            &pool,
            TENANT,
            ListExecutions {
                cursor: Some(cursor),
                status: Some("waiting"),
                ..request()
            }
        )
        .await,
        Err(Error::Invalid(_))
    ));

    let orders = orders.to_string();
    let private = private.to_string();
    let cases = [
        (
            orders.as_str(),
            "webhook",
            "failed",
            1,
            Some(0.0),
            Some(6.0),
        ),
        (orders.as_str(), "webhook", "queued", 1, None, None),
        (orders.as_str(), "cron", "failed", 0, None, None),
        (private.as_str(), "webhook", "succeeded", 0, None, None),
    ];
    for (flow_id, source, status, total, rate, elapsed) in cases {
        let page = list_executions(
            &pool,
            TENANT,
            ListExecutions {
                flow_id: Some(flow_id),
                source: Some(source),
                status: Some(status),
                ..request()
            },
        )
        .await
        .unwrap();
        let stats = page.summary.unwrap();
        assert_eq!(stats.total, total);
        assert_eq!(page.executions.len() as i64, total);
        assert_eq!(stats.success_rate, rate);
        assert_eq!(stats.average_elapsed_seconds, elapsed);
    }

    assert!(runs::delete(&pool, TENANT, rows[1].id).await.unwrap());
    sqlx::query(
        "UPDATE runs SET finished_at = now() - interval '30 days' WHERE tenant_id = $1 AND id = $2",
    )
    .bind(TENANT)
    .bind(rows[2].id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(retention::prune(&pool).await.unwrap(), Some(1));
    let fresh = list_executions(&pool, TENANT, request()).await.unwrap();
    assert_eq!(fresh.summary.unwrap().total, 5);
    assert_eq!(fresh.executions.len(), 5);
}
