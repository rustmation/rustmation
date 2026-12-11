use rustmation_db::{
    DEFAULT_TENANT_ID as TENANT, PgPool, RunStatus, Uuid, flows, maintenance, queue,
    retention::{self, DataPolicy, FlowSettings},
    runs,
};
use rustmation_engine::FlowDefinition;
use serde_json::json;

async fn flow(pool: &PgPool, tenant: Uuid, policy: Option<DataPolicy>) -> Uuid {
    flows::save(
        pool,
        tenant,
        flows::Save {
            id: None,
            name: "Retention test",
            definition: &FlowDefinition::default(),
            enabled: true,
            settings: Some(&FlowSettings {
                data_policy: policy,
                ..Default::default()
            }),
            credentials: &[],
            registrations: &[],
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id
}

async fn seed(pool: &PgPool, tenant: Uuid, flow: Uuid, mode: queue::RunMode) -> Uuid {
    queue::enqueue(
        pool,
        tenant,
        flow,
        queue::Start::new("test", mode),
        &json!({}),
        None,
    )
    .await
    .unwrap()
    .unwrap()
}

async fn save_output(pool: &PgPool, run: Uuid) -> queue::Claim {
    let claimed = queue::claim_next(pool, "retention-test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.id, run);
    queue::node_succeeded(
        pool,
        claimed.claim(),
        "sample",
        queue::NodeCompletion {
            outputs: &[queue::PortOutput {
                port: "main",
                items_json: "[{\"sample\":1}]",
                item_count: 1,
                lineage_json: None,
            }],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    claimed.claim()
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn snapshots_policy_keeps_active_payloads_and_prunes_terminal_payloads(pool: PgPool) {
    for (policy, expected) in [
        (None, DataPolicy::OnError),
        (Some(DataPolicy::Full), DataPolicy::Full),
        (Some(DataPolicy::OnError), DataPolicy::OnError),
        (Some(DataPolicy::None), DataPolicy::None),
    ] {
        let flow = flow(&pool, TENANT, policy).await;
        for mode in [queue::RunMode::Trigger, queue::RunMode::Manual] {
            for status in [
                RunStatus::Succeeded,
                RunStatus::Failed,
                RunStatus::Cancelled,
            ] {
                let id = seed(&pool, TENANT, flow, mode).await;
                let snapshot = if mode == queue::RunMode::Manual {
                    DataPolicy::Full
                } else {
                    expected
                };
                assert_eq!(
                    runs::status(&pool, TENANT, id)
                        .await
                        .unwrap()
                        .unwrap()
                        .data_policy,
                    snapshot
                );

                let claim = save_output(&pool, id).await;
                assert_eq!(
                    queue::port_items(&pool, TENANT, id, "sample", "main")
                        .await
                        .unwrap()
                        .len(),
                    1
                );
                queue::finish(&pool, claim, status, None).await.unwrap();
                let kept = snapshot == DataPolicy::Full
                    || (snapshot == DataPolicy::OnError && status != RunStatus::Succeeded);
                assert_eq!(
                    !queue::port_items(&pool, TENANT, id, "sample", "main")
                        .await
                        .unwrap()
                        .is_empty(),
                    kept
                );
                let node = &queue::node_states(&pool, TENANT, id).await.unwrap()[0];
                assert_eq!(node.count("main"), 1);
            }
        }
    }

    let inherited = flow(&pool, TENANT, None).await;
    retention::set_tenant_settings(&pool, TENANT, Some(DataPolicy::None), None, None)
        .await
        .unwrap();
    let id = seed(&pool, TENANT, inherited, queue::RunMode::Trigger).await;
    retention::set_tenant_settings(&pool, TENANT, Some(DataPolicy::Full), None, None)
        .await
        .unwrap();
    let claim = save_output(&pool, id).await;
    queue::node_delayed(
        &pool,
        claim,
        "waiting",
        chrono::Utc::now() + chrono::Duration::days(1),
        None,
        true,
    )
    .await
    .unwrap();
    runs::request_cancel(&pool, TENANT, id).await.unwrap();
    assert!(
        queue::port_items(&pool, TENANT, id, "sample", "main")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        runs::status(&pool, TENANT, id)
            .await
            .unwrap()
            .unwrap()
            .data_policy,
        DataPolicy::None
    );
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn prunes_oldest_in_batches_and_leaves_active_runs(pool: PgPool) {
    let flow = flow(&pool, TENANT, None).await;
    // Five overflow records plus 1000 expired records. The newest two
    // completed records and all active records must remain.
    sqlx::query(
        "INSERT INTO runs (tenant_id, flow_id, trigger, definition, status, created_at, finished_at)
         SELECT $1, $2, 'test', '{\"nodes\":[]}', 'succeeded',
                now() - make_interval(days => CASE WHEN n <= 1000 THEN 20 ELSE 1 END, secs => -n),
                now() - make_interval(days => CASE WHEN n <= 1000 THEN 20 ELSE 1 END, secs => -n)
         FROM generate_series(1, 1007) n",
    ).bind(TENANT).bind(flow).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO runs (tenant_id, flow_id, trigger, definition, status, created_at)
         SELECT $1, $2, 'test', '{\"nodes\":[]}', status::run_status, now() - interval '100 days'
         FROM unnest(ARRAY['queued', 'running', 'waiting']) status",
    )
    .bind(TENANT)
    .bind(flow)
    .execute(&pool)
    .await
    .unwrap();
    retention::set_tenant_settings(&pool, TENANT, None, None, Some(2))
        .await
        .unwrap();
    let mut leader = pool.begin().await.unwrap();
    assert!(
        maintenance::try_lock(&mut leader, maintenance::Task::ExecutionRetention)
            .await
            .unwrap()
    );
    assert_eq!(retention::prune(&pool).await.unwrap(), None);
    leader.rollback().await.unwrap();

    assert_eq!(retention::prune(&pool).await.unwrap(), Some(1000));
    let (active, completed, expired): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE finished_at IS NULL),
                count(*) FILTER (WHERE finished_at IS NOT NULL),
                count(*) FILTER (WHERE finished_at < now() - interval '14 days')
         FROM runs WHERE tenant_id = $1 AND flow_id = $2",
    )
    .bind(TENANT)
    .bind(flow)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((active, completed, expired), (3, 7, 0));
    assert_eq!(retention::prune(&pool).await.unwrap(), Some(5));
    assert_eq!(retention::prune(&pool).await.unwrap(), Some(0));
    assert_eq!(
        runs::delete_before(&pool, Uuid::new_v4(), flow, chrono::Utc::now())
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        runs::delete_before(&pool, TENANT, flow, chrono::Utc::now())
            .await
            .unwrap(),
        2
    );
    let active = runs::list(&pool, TENANT, flow, 10, 0).await.unwrap().0;
    assert_eq!(active.len(), 3);
    for run in active {
        assert!(!runs::delete(&pool, TENANT, run.id).await.unwrap());
    }
}
