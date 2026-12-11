use rustmation_db::event_triggers::{self, Event};
use rustmation_db::{
    DEFAULT_TENANT_ID, DbError, PgPool, Uuid, flows, runs, triggers, users, versions,
};
use rustmation_engine::FlowDefinition;
use rustmation_triggers::registrations;
use serde_json::json;

const TENANT: Uuid = DEFAULT_TENANT_ID;

fn definition(path: &str) -> FlowDefinition {
    serde_json::from_value(json!({
        "nodes": [
            {"id": "web", "type": "trigger.webhook", "config": {"path": path}},
            {"id": "cron", "type": "trigger.cron", "config": {"expression": "*/15 * * * *"}}
        ],
        "edges": []
    }))
    .unwrap()
}

async fn save(
    pool: &PgPool,
    tenant: Uuid,
    id: Option<Uuid>,
    enabled: bool,
    definition: &FlowDefinition,
) -> rustmation_db::Result<flows::FlowRow> {
    let registrations = registrations(definition).unwrap();
    flows::save(
        pool,
        tenant,
        flows::Save {
            id,
            name: "Trigger fixture",
            definition,
            enabled,
            settings: None,
            credentials: &[],
            registrations: &registrations,
        },
    )
    .await
    .map(Option::unwrap)
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn event_polls_fence_reclaims_and_commit_receipts_with_runs(pool: PgPool) {
    let graph: FlowDefinition = serde_json::from_value(json!({
        "nodes": [{"id":"rss","type":"trigger.rss","config":{"url":"https://example.org/feed"}}]
    }))
    .unwrap();
    let flow = save(&pool, TENANT, None, true, &graph).await.unwrap();
    let (a, b) = tokio::join!(event_triggers::claim(&pool), event_triggers::claim(&pool));
    let first = a
        .unwrap()
        .xor(b.unwrap())
        .expect("one replica claims the poll");
    let due_now = || {
        sqlx::query("UPDATE trigger_registrations SET next_fire_at = now() WHERE tenant_id = $1 AND flow_id = $2")
        .bind(TENANT).bind(flow.id)
    };
    due_now().execute(&pool).await.unwrap();
    let second = event_triggers::claim(&pool).await.unwrap().unwrap();
    let event = || {
        vec![Event {
            key: [42; 32],
            input: json!({"title":"An entry"}),
        }]
    };
    assert_eq!(
        event_triggers::finish(&pool, &first, event(), None)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        event_triggers::finish(&pool, &second, event(), Some(json!({"offset":4})))
            .await
            .unwrap(),
        Some(1)
    );
    save(&pool, TENANT, Some(flow.id), true, &graph)
        .await
        .unwrap();
    due_now().execute(&pool).await.unwrap();
    let next = event_triggers::claim(&pool).await.unwrap().unwrap();
    assert_eq!(next.state.0["offset"], 4);
    assert_eq!(
        event_triggers::finish(&pool, &next, event(), None)
            .await
            .unwrap(),
        Some(0)
    );
    let runs: i64 =
        sqlx::query_scalar("SELECT count(*) FROM runs WHERE tenant_id = $1 AND flow_id = $2")
            .bind(TENANT)
            .bind(flow.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(runs, 1);
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn registrations_follow_activation_and_are_unique_within_a_tenant(pool: PgPool) {
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let graph = definition("orders/new");
    let first = save(&pool, TENANT, None, true, &graph).await.unwrap();
    let inactive = save(&pool, TENANT, None, false, &graph).await.unwrap();
    let other_flow = save(&pool, other, None, true, &graph).await.unwrap();
    let registrations = registrations(&graph).unwrap();
    let inactive = versions::publish(
        &pool,
        TENANT,
        versions::Publish {
            flow: inactive.id,
            draft_version: 1,
            published_version: None,
            actor: None,
            registrations: &registrations,
            credentials: &[],
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert!(matches!(
        versions::set_active(&pool, &inactive, None, true, &registrations).await,
        Err(DbError::WebhookPathTaken)
    ));
    assert!(
        !flows::get(&pool, TENANT, inactive.id)
            .await
            .unwrap()
            .unwrap()
            .enabled
    );
    let route = triggers::lookup_webhook(&pool, "default", "orders/new")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(route.flow_id, first.id);
    assert_eq!(
        triggers::lookup_webhook(&pool, "other", "orders/new")
            .await
            .unwrap()
            .unwrap()
            .flow_id,
        other_flow.id
    );
    let changed = definition("orders/changed");
    let draft = save(&pool, TENANT, Some(first.id), true, &changed)
        .await
        .unwrap();
    let previous_run = triggers::enqueue_webhook(&pool, &route, &json!({}))
        .await
        .unwrap()
        .unwrap();
    let previous = runs::get(&pool, TENANT, previous_run)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(previous.summary.flow_version, Some(1));
    assert_eq!(previous.definition.0, graph);
    assert!(
        triggers::lookup_webhook(&pool, "default", "orders/changed")
            .await
            .unwrap()
            .is_none()
    );
    let changed_registrations = rustmation_triggers::registrations(&changed).unwrap();
    let published = versions::publish(
        &pool,
        TENANT,
        versions::Publish {
            flow: draft.id,
            draft_version: draft.draft_version,
            published_version: Some(1),
            actor: None,
            registrations: &changed_registrations,
            credentials: &[],
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        triggers::enqueue_webhook(&pool, &route, &json!({}))
            .await
            .unwrap()
            .is_none()
    );
    let new_route = triggers::lookup_webhook(&pool, "default", "orders/changed")
        .await
        .unwrap()
        .unwrap();
    let run = triggers::enqueue_webhook(&pool, &new_route, &json!({}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        runs::status(&pool, TENANT, run)
            .await
            .unwrap()
            .unwrap()
            .flow_version,
        Some(2)
    );
    let old = versions::get(&pool, TENANT, first.id, 1)
        .await
        .unwrap()
        .unwrap();
    let restored = save(&pool, TENANT, Some(first.id), true, &old.definition.0)
        .await
        .unwrap();
    assert_eq!(
        (restored.draft_version, restored.published_version),
        (3, Some(2))
    );
    assert_eq!(
        versions::history(&pool, TENANT, first.id, None, 10)
            .await
            .unwrap()
            .len(),
        3
    );
    versions::set_active(&pool, &published, None, false, &[])
        .await
        .unwrap()
        .unwrap();
    assert!(
        triggers::list(&pool, TENANT, first.id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn webhook_quota_is_shared_across_request_handlers(pool: PgPool) {
    let mut graph = definition("limited");
    graph.nodes[0].config["requestsPerMinute"] = json!(1);
    let flow = save(&pool, TENANT, None, true, &graph).await.unwrap();
    let route = triggers::lookup_webhook(&pool, "default", "limited")
        .await
        .unwrap()
        .unwrap();
    let input = json!({});
    // Seed the current window to avoid a wall-clock dependency on the minute boundary.
    sqlx::query(
        "INSERT INTO webhook_request_windows (tenant_id, flow_id, node_id, started_at, accepted)
         VALUES ($1, $2, 'web', statement_timestamp() + interval '1 minute', 0)",
    )
    .bind(TENANT)
    .bind(flow.id)
    .execute(&pool)
    .await
    .unwrap();
    let (a, b) = tokio::join!(
        triggers::enqueue_webhook(&pool, &route, &input),
        triggers::enqueue_webhook(&pool, &route, &input),
    );
    assert!(matches!(
        (a, b),
        (Ok(Some(_)), Err(DbError::WebhookRateLimited))
            | (Err(DbError::WebhookRateLimited), Ok(Some(_)))
    ));
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn concurrent_schedulers_enqueue_a_missed_cron_once(pool: PgPool) {
    let graph = definition("orders");
    let flow = save(&pool, TENANT, None, true, &graph).await.unwrap();
    sqlx::query(
        "UPDATE trigger_registrations SET next_fire_at = now() - interval '1 hour' WHERE kind = 'cron'",
    ).execute(&pool).await.unwrap();
    let before = triggers::list(&pool, TENANT, flow.id).await.unwrap()[0].next_fire_at;
    save(&pool, TENANT, Some(flow.id), true, &graph)
        .await
        .unwrap();
    assert_eq!(
        triggers::list(&pool, TENANT, flow.id).await.unwrap()[0].next_fire_at,
        before
    );
    let (a, b) = tokio::join!(triggers::fire_due(&pool), triggers::fire_due(&pool));
    assert_eq!(a.unwrap() + b.unwrap(), 1);
    let (trigger, node): (String, String) =
        sqlx::query_as("SELECT trigger, trigger_node FROM runs WHERE flow_id = $1")
            .bind(flow.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((trigger.as_str(), node.as_str()), ("cron", "cron"));
    assert_eq!(triggers::fire_due(&pool).await.unwrap(), 0);
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn only_one_request_consumes_an_editor_listener(pool: PgPool) {
    let owner = users::create(&pool, TENANT, "editor@example.invalid", "Editor", "unused")
        .await
        .unwrap();
    let graph = definition("orders");
    let flow = save(&pool, TENANT, None, false, &graph).await.unwrap();
    let config = rustmation_triggers::Webhook::parse(&graph.node("web").unwrap().config).unwrap();
    let id = triggers::listen(
        &pool,
        triggers::Listen {
            tenant: TENANT,
            user: owner.id,
            flow: flow.id,
            node: "web",
            config: &config,
            token_hash: b"fixture",
            definition: &graph,
            settings: None,
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        triggers::listener_status(&pool, TENANT, owner.id, id)
            .await
            .unwrap(),
        Some(None)
    );
    let input = json!({"body": {"order": 7}});
    let (one, two) = tokio::join!(
        triggers::enqueue_listener(&pool, TENANT, id, &input),
        triggers::enqueue_listener(&pool, TENANT, id, &input)
    );
    let (one, two) = (one.unwrap(), two.unwrap());
    assert_ne!(one.is_some(), two.is_some());
    let run = one.or(two).unwrap();
    assert_eq!(
        triggers::listener_status(&pool, TENANT, owner.id, id)
            .await
            .unwrap(),
        Some(Some(run))
    );
    assert_eq!(
        triggers::listener_status(&pool, TENANT, Uuid::new_v4(), id)
            .await
            .unwrap(),
        None
    );
    assert!(
        triggers::lookup_listener(&pool, "default", "orders", b"fixture")
            .await
            .unwrap()
            .is_none()
    );
}
