use rustmation_db::{
    DEFAULT_TENANT_ID, PgPool, RunStatus, Uuid, flows, queue, retention::FlowSettings,
};
use rustmation_engine::FlowDefinition;
use rustmation_triggers::ResponseMode;
use serde_json::json;

async fn flow(pool: &PgPool, tenant: Uuid, name: &str, limit: Option<u32>) -> Uuid {
    let settings = FlowSettings {
        max_concurrent_runs: limit,
        ..Default::default()
    };
    flows::save(
        pool,
        tenant,
        flows::Save {
            id: None,
            name,
            definition: &FlowDefinition::default(),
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

async fn enqueue(pool: &PgPool, tenant: Uuid, flow: Uuid, start: queue::Start<'_>) -> Uuid {
    queue::enqueue(pool, tenant, flow, start, &json!({}), None)
        .await
        .unwrap()
        .unwrap()
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn dispatch_rotates_tenants_and_prioritizes_interactive_runs(pool: PgPool) {
    let a = DEFAULT_TENANT_ID;
    let b = Uuid::new_v4();
    sqlx::query("INSERT INTO tenants (id, slug, name) VALUES ($1, 'other', 'Other')")
        .bind(b)
        .execute(&pool)
        .await
        .unwrap();
    let flow_a = flow(&pool, a, "A", None).await;
    let flow_b = flow(&pool, b, "B", None).await;
    let cron = enqueue(
        &pool,
        a,
        flow_a,
        queue::Start::new("cron", queue::RunMode::Trigger),
    )
    .await;
    let webhook = enqueue(
        &pool,
        a,
        flow_a,
        queue::Start {
            response: Some((ResponseMode::WhenFinished, 30)),
            ..queue::Start::new("webhook", queue::RunMode::Trigger)
        },
    )
    .await;
    let manual = enqueue(
        &pool,
        a,
        flow_a,
        queue::Start::new("manual", queue::RunMode::Manual),
    )
    .await;
    let other = enqueue(
        &pool,
        b,
        flow_b,
        queue::Start::new("cron", queue::RunMode::Trigger),
    )
    .await;
    for expected in [manual, other, webhook, cron] {
        let run = queue::claim_next(&pool, "worker").await.unwrap().unwrap();
        assert_eq!(run.id, expected);
    }
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn dispatch_enforces_flow_and_tenant_limits_for_concurrent_workers(pool: PgPool) {
    let tenant = DEFAULT_TENANT_ID;
    queue::set_tenant_concurrency(&pool, tenant, Some(2))
        .await
        .unwrap();
    let limited = flow(&pool, tenant, "Limited", Some(1)).await;
    let sibling = flow(&pool, tenant, "Sibling", None).await;
    let manual = || queue::Start::new("manual", queue::RunMode::Manual);
    let first = enqueue(&pool, tenant, limited, manual()).await;
    let blocked = enqueue(&pool, tenant, limited, manual()).await;
    let second = enqueue(&pool, tenant, sibling, manual()).await;
    let third = enqueue(&pool, tenant, sibling, manual()).await;
    let (a, b) = tokio::join!(queue::claim_next(&pool, "a"), queue::claim_next(&pool, "b"));
    let mut claims: Vec<_> = [a.unwrap(), b.unwrap()].into_iter().flatten().collect();
    while claims.len() < 2 {
        claims.push(
            queue::claim_next(&pool, "replacement")
                .await
                .unwrap()
                .unwrap(),
        );
    }
    let ids: std::collections::HashSet<_> = claims.iter().map(|run| run.id).collect();
    assert_eq!(ids, [first, second].into_iter().collect());
    assert!(queue::claim_next(&pool, "a").await.unwrap().is_none());
    let first_claim = claims.iter().find(|run| run.id == first).unwrap().claim();
    queue::finish(&pool, first_claim, RunStatus::Succeeded, None)
        .await
        .unwrap();
    assert_eq!(
        queue::claim_next(&pool, "a").await.unwrap().unwrap().id,
        blocked
    );
    assert!(
        queue::claim_next(&pool, "a").await.unwrap().is_none(),
        "{third} must remain queued"
    );
}
