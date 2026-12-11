use super::{LIMITS, Outcome, execute_parallel, node, run_once};
use rustmation_db::{
    DEFAULT_TENANT_ID, RunStatus, Uuid, flows,
    queue::{self, RunMode, Start},
    retention::{DataPolicy, FlowSettings},
    runs, workflow_state,
};
use rustmation_engine::{Edge, FlowDefinition, Node};
use rustmation_nodes::{BuiltinOptions, MAIN, Registry};
use serde_json::{Value, json};
use sqlx::PgPool;

fn dedup(id: &str, generation: i32) -> Node {
    node(
        id,
        "core.deduplicate",
        json!({
            "scope": "acrossRuns",
            "key": "{{ $json.alert }}",
            "ttlSeconds": 3600,
            "stateGeneration": generation,
        }),
    )
}

fn alert_flow(generation: i32) -> FlowDefinition {
    FlowDefinition {
        nodes: vec![
            node("start", "trigger.start", Value::Null),
            dedup("suppress", generation),
        ],
        edges: vec![Edge::new("start", "suppress")],
    }
}

async fn save(pool: &PgPool, tenant: Uuid, definition: &FlowDefinition) -> Uuid {
    let settings = FlowSettings {
        data_policy: Some(DataPolicy::None),
        parallel_nodes: true,
        ..Default::default()
    };
    definition
        .validate(&Registry::with_builtins(&BuiltinOptions::default()))
        .unwrap();
    flows::save(
        pool,
        tenant,
        flows::Save {
            id: None,
            name: "Alert suppression",
            definition,
            enabled: true,
            settings: Some(&settings),
            credentials: &[],
            registrations: &[],
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id
}

async fn enqueue(pool: &PgPool, tenant: Uuid, flow: Uuid, mode: RunMode, input: &Value) -> Uuid {
    queue::enqueue(pool, tenant, flow, Start::new("alert", mode), input, None)
        .await
        .unwrap()
        .unwrap()
}

async fn run_on(
    pool: &PgPool,
    worker: &str,
    tenant: Uuid,
    flow: Uuid,
    mode: RunMode,
    input: &Value,
) -> Vec<Value> {
    let id = enqueue(pool, tenant, flow, mode, input).await;
    let run = queue::claim_next(pool, worker).await.unwrap().unwrap();
    assert_eq!(run.id, id);
    finish(pool, run).await
}

async fn finish(pool: &PgPool, run: queue::ClaimedRun) -> Vec<Value> {
    let id = run.id;
    let tenant = run.tenant_id;
    let token = run.claim();
    assert_eq!(execute_parallel(pool, run).await, Outcome::Succeeded);
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT parallel_nodes FROM runs WHERE tenant_id = $1 AND id = $2"
        )
        .bind(tenant)
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
    );
    let rows = queue::port_items(pool, tenant, id, "suppress", MAIN)
        .await
        .unwrap();
    queue::finish(pool, token, RunStatus::Succeeded, None)
        .await
        .unwrap();
    rows
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn parallel_alert_runs_claim_once_and_keep_state_after_history_is_deleted(pool: PgPool) {
    let tenant = DEFAULT_TENANT_ID;
    let flow = save(&pool, tenant, &alert_flow(1)).await;
    let input = json!([
        {"alert": "disk", "seq": 1}, {"alert": "disk", "seq": 2},
        {"alert": 7}, {"alert": "7"},
    ]);
    let first = enqueue(&pool, tenant, flow, RunMode::Trigger, &input).await;
    let second = enqueue(&pool, tenant, flow, RunMode::Trigger, &input).await;
    let a = queue::claim_next(&pool, "worker-a").await.unwrap().unwrap();
    let b = queue::claim_next(&pool, "worker-b").await.unwrap().unwrap();
    assert_ne!(a.id, b.id);
    let (a, b) = tokio::join!(finish(&pool, a), finish(&pool, b));
    let expected = vec![input[0].clone(), input[2].clone(), input[3].clone()];
    assert!((a == expected && b.is_empty()) || (b == expected && a.is_empty()));
    let before: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
        "SELECT max(expires_at) FROM workflow_dedup_keys WHERE tenant_id = $1 AND flow_id = $2",
    )
    .bind(tenant)
    .bind(flow)
    .fetch_one(&pool)
    .await
    .unwrap();
    for id in [first, second] {
        assert!(
            queue::port_items(&pool, tenant, id, "suppress", MAIN)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(runs::delete(&pool, tenant, id).await.unwrap());
    }
    assert!(
        run_on(&pool, "worker-c", tenant, flow, RunMode::Trigger, &input)
            .await
            .is_empty()
    );
    let after: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
        "SELECT max(expires_at) FROM workflow_dedup_keys WHERE tenant_id = $1 AND flow_id = $2",
    )
    .bind(tenant)
    .bind(flow)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(before, after, "a duplicate must not extend expiry");
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn dedup_state_isolated_by_tenant_flow_node_mode_and_generation_and_expires(pool: PgPool) {
    let tenant = DEFAULT_TENANT_ID;
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('independent-alerts', 'Independent alerts') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let flow = save(&pool, tenant, &alert_flow(1)).await;
    let other_flow = save(&pool, other, &alert_flow(1)).await;
    let same_tenant_flow = save(&pool, tenant, &alert_flow(1)).await;
    let item = json!({"alert": "same"});
    let input = json!([item]);
    for (owner, selected, mode) in [
        (tenant, flow, RunMode::Manual),
        (tenant, flow, RunMode::Trigger),
        (other, other_flow, RunMode::Trigger),
        (tenant, same_tenant_flow, RunMode::Trigger),
    ] {
        assert_eq!(
            run_on(&pool, "worker", owner, selected, mode, &input)
                .await
                .as_slice(),
            std::slice::from_ref(&item)
        );
        assert!(
            run_on(&pool, "worker", owner, selected, mode, &input)
                .await
                .is_empty()
        );
    }
    let renamed = FlowDefinition {
        nodes: vec![
            node("start", "trigger.start", Value::Null),
            dedup("renamed", 1),
        ],
        edges: vec![Edge::new("start", "renamed")],
    };
    let id = queue::enqueue(
        &pool,
        tenant,
        flow,
        Start::new("alert", RunMode::Trigger),
        &input,
        Some(&renamed),
    )
    .await
    .unwrap()
    .unwrap();
    let run = queue::claim_next(&pool, "worker").await.unwrap().unwrap();
    assert_eq!(run.id, id);
    let token = run.claim();
    assert_eq!(execute_parallel(&pool, run).await, Outcome::Succeeded);
    assert_eq!(
        queue::port_items(&pool, tenant, id, "renamed", MAIN)
            .await
            .unwrap()
            .as_slice(),
        std::slice::from_ref(&item)
    );
    queue::finish(&pool, token, RunStatus::Succeeded, None)
        .await
        .unwrap();

    let generation_two = alert_flow(2);
    let id = queue::enqueue(
        &pool,
        tenant,
        flow,
        Start::new("alert", RunMode::Trigger),
        &input,
        Some(&generation_two),
    )
    .await
    .unwrap()
    .unwrap();
    let run = queue::claim_next(&pool, "worker").await.unwrap().unwrap();
    assert_eq!(run.id, id);
    assert_eq!(
        finish(&pool, run).await.as_slice(),
        std::slice::from_ref(&item)
    );
    assert!(
        run_on(&pool, "worker", tenant, flow, RunMode::Trigger, &input)
            .await
            .is_empty()
    );

    sqlx::query(
        "UPDATE workflow_dedup_keys SET expires_at = now() - interval '1 second'
         WHERE tenant_id = $1 AND flow_id = $2 AND node_id = 'suppress' AND NOT manual AND generation = 1",
    )
    .bind(tenant)
    .bind(flow)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        run_on(&pool, "worker", tenant, flow, RunMode::Trigger, &input).await,
        [item]
    );
    assert!(
        run_on(&pool, "worker", other, other_flow, RunMode::Trigger, &input)
            .await
            .is_empty()
    );
    sqlx::query("UPDATE workflow_dedup_keys SET expires_at = now() WHERE tenant_id = $1")
        .bind(other)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(workflow_state::prune_expired(&pool, 1000).await.unwrap(), 1);
    assert_eq!(
        run_on(&pool, "worker", other, other_flow, RunMode::Trigger, &input).await,
        [json!({"alert": "same"})]
    );

    let id = enqueue(&pool, tenant, flow, RunMode::Trigger, &input).await;
    let original = queue::claim_next(&pool, "worker").await.unwrap().unwrap();
    assert_eq!(original.id, id);
    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        workflow_state::claim_keys(
            &mut tx,
            workflow_state::DedupScope {
                tenant: other,
                flow: other_flow,
                claim: original.claim(),
                node: "suppress",
                generation: 1,
            },
            3600,
            &["\"forged\"".into()],
        )
        .await
        .unwrap(),
        workflow_state::DedupClaim::LostClaim
    ));
    tx.commit().await.unwrap();
    assert_eq!(
        run_on(
            &pool,
            "worker",
            other,
            other_flow,
            RunMode::Trigger,
            &json!([{"alert": "forged"}]),
        )
        .await,
        [json!({"alert": "forged"})]
    );
    queue::finish(&pool, original.claim(), RunStatus::Cancelled, None)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn dedup_quotas_fail_a_claim_without_evicting_active_keys(pool: PgPool) {
    let tenant = DEFAULT_TENANT_ID;
    let flow = save(&pool, tenant, &alert_flow(1)).await;
    sqlx::query(
        "INSERT INTO workflow_dedup_keys (tenant_id, flow_id, node_id, manual, generation, digest, expires_at)
         SELECT $1, $2, 'suppress', false, 1, sha256(convert_to(i::text, 'UTF8')), now() + interval '1 hour'
         FROM generate_series(1::bigint, $3) i",
    )
    .bind(tenant)
    .bind(flow)
    .bind(workflow_state::NODE_KEY_LIMIT)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        run_on(
            &pool,
            "worker",
            tenant,
            flow,
            RunMode::Trigger,
            &json!([{"alert": 1}])
        )
        .await
        .is_empty()
    );
    enqueue(
        &pool,
        tenant,
        flow,
        RunMode::Trigger,
        &json!([{"alert": "new"}]),
    )
    .await;
    let first = queue::claim_next(&pool, "worker").await.unwrap().unwrap();
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    assert!(matches!(
        run_once(&pool, &registry, LIMITS, first).await,
        Outcome::Failed(error) if error.contains("10000 keys for this node")
    ));

    sqlx::query(
        "INSERT INTO workflow_dedup_keys (tenant_id, flow_id, node_id, manual, generation, digest, expires_at)
         SELECT $1, $2, 'other-' || (i / 10000), false, 1,
                sha256(convert_to(i::text, 'UTF8')), now() + interval '1 hour'
         FROM generate_series(1::bigint, $3) i",
    )
    .bind(tenant)
    .bind(flow)
    .bind(workflow_state::TENANT_KEY_LIMIT - workflow_state::NODE_KEY_LIMIT)
    .execute(&pool)
    .await
    .unwrap();
    queue::enqueue(
        &pool,
        tenant,
        flow,
        Start::new("alert", RunMode::Trigger),
        &json!([{"alert": "new"}]),
        Some(&alert_flow(2)),
    )
    .await
    .unwrap()
    .unwrap();
    let second = queue::claim_next(&pool, "worker").await.unwrap().unwrap();
    assert!(matches!(
        run_once(&pool, &registry, LIMITS, second).await,
        Outcome::Failed(error) if error.contains("tenant limit of 100000 keys")
    ));
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM workflow_dedup_keys WHERE tenant_id = $1")
            .bind(tenant)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, workflow_state::TENANT_KEY_LIMIT);
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn failed_output_checkpoint_rolls_back_accepted_keys(pool: PgPool) {
    let tenant = DEFAULT_TENANT_ID;
    let mut definition = alert_flow(1);
    definition.edges.clear();
    for id in ["first", "second"] {
        definition.nodes.push(node(
            id,
            "core.set",
            json!({"assignments": [
                {"name": "alert", "type": "string", "value": id},
                {"name": "payload", "type": "string", "value": "x".repeat(80)}
            ]}),
        ));
        definition.edges.push(Edge::new("start", id));
        definition.edges.push(Edge::new(id, "suppress"));
    }
    let flow = save(&pool, tenant, &definition).await;
    let id = enqueue(&pool, tenant, flow, RunMode::Trigger, &json!({})).await;
    let run = queue::claim_next(&pool, "worker").await.unwrap().unwrap();
    assert_eq!(run.id, id);
    let token = run.claim();
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    let tiny = super::Limits {
        max_node_output_bytes: 150,
        ..LIMITS
    };
    let Outcome::Failed(error) = run_once(&pool, &registry, tiny, run).await else {
        panic!("expected failed output checkpoint");
    };
    assert!(
        error.contains("`suppress`") && error.contains("larger than the limit"),
        "{error}"
    );
    let keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM workflow_dedup_keys WHERE tenant_id = $1 AND flow_id = $2",
    )
    .bind(tenant)
    .bind(flow)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(keys, 0);
    queue::finish(&pool, token, RunStatus::Failed, Some(&error))
        .await
        .unwrap();
    let recovered = run_on(&pool, "worker", tenant, flow, RunMode::Trigger, &json!({})).await;
    assert_eq!(
        recovered
            .iter()
            .map(|row| row["alert"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
}
