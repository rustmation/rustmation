use chrono::{TimeDelta, Utc};
use serde_json::json;
use wormation_db::{
    DEFAULT_TENANT_ID, PgPool, RunStatus, Uuid, flows,
    mcp_workflows::{self as endpoints, Endpoint, Identity, IssueToken, Publish, Tool},
    queue::{self, RunMode, Start},
    versions,
};

async fn publish(
    pool: &PgPool,
    tenant: Uuid,
    tool: &Tool,
    existing: Option<(Uuid, i64)>,
) -> Option<Endpoint> {
    let mut tx = pool.begin().await.unwrap();
    let endpoint = endpoints::publish(
        &mut tx,
        Publish {
            tenant,
            actor: None,
            existing,
            name: "Lookup service",
            tools: std::slice::from_ref(tool),
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    endpoint
}

async fn save_flow(pool: &PgPool, tenant: Uuid, id: Option<Uuid>) -> Uuid {
    flows::save(
        pool,
        tenant,
        flows::Save {
            id,
            name: "Lookup",
            definition: &Default::default(),
            enabled: true,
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

async fn issue(pool: &PgPool, endpoint: Uuid, actor: Uuid, hash: &[u8; 32]) -> Identity {
    let tenant = DEFAULT_TENANT_ID;
    let token = endpoints::issue_token(
        pool,
        IssueToken {
            tenant,
            endpoint,
            actor,
            name: "Fixture",
            hash,
            expires_at: Utc::now() + TimeDelta::days(1),
        },
    )
    .await
    .unwrap()
    .unwrap();
    endpoints::authenticate(pool, tenant, endpoint, hash)
        .await
        .unwrap()
        .filter(|identity| identity.token == token.id)
        .unwrap()
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn mcp_publication_and_results_are_revision_tenant_and_token_scoped(pool: PgPool) {
    let tenant = DEFAULT_TENANT_ID;
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('mcp-other', 'Other workspace') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let actor: Uuid = sqlx::query_scalar(
        "INSERT INTO users (tenant_id, email, password_hash)
         VALUES ($1, 'endpoint@example.test', 'fixture') RETURNING id",
    )
    .bind(tenant)
    .fetch_one(&pool)
    .await
    .unwrap();
    let flow = save_flow(&pool, tenant, None).await;
    let mut tool = Tool {
        name: "lookup".into(),
        description: "Find an item".into(),
        input_schema: json!({"type": "object"}),
        flow,
        flow_version: 1,
        trigger_node: "start".into(),
        result_node: "selected".into(),
        result_port: "main".into(),
    };
    let endpoint = publish(&pool, tenant, &tool, None).await.unwrap();
    let unrelated = publish(&pool, tenant, &tool, None).await.unwrap();
    assert!(
        endpoints::list(&pool, other, None, 25)
            .await
            .unwrap()
            .is_empty()
    );
    let first = issue(&pool, endpoint.id, actor, &[1; 32]).await;
    let second = issue(&pool, endpoint.id, actor, &[2; 32]).await;
    assert!(
        endpoints::authenticate(&pool, tenant, unrelated.id, &[1; 32])
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        endpoints::authenticate(&pool, other, endpoint.id, &[1; 32])
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        endpoints::available_tools(&pool, first)
            .await
            .unwrap()
            .as_slice(),
        std::slice::from_ref(&tool)
    );

    save_flow(&pool, tenant, Some(flow)).await;
    assert_eq!(
        endpoints::available_tools(&pool, first)
            .await
            .unwrap()
            .as_slice(),
        std::slice::from_ref(&tool)
    );
    let mut tx = pool.begin().await.unwrap();
    assert!(
        endpoints::published_definition(&mut tx, other, flow, 1)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        endpoints::published_definition(&mut tx, tenant, flow, 1)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        endpoints::lock_tool(&mut tx, first, "lookup")
            .await
            .unwrap()
            .as_ref(),
        Some(&tool)
    );
    assert!(endpoints::within_rate(&mut *tx, first).await.unwrap());
    let run = queue::enqueue(
        &mut *tx,
        tenant,
        flow,
        Start {
            node: Some("start"),
            ..Start::new("mcp_workflow", RunMode::Trigger)
        },
        &json!({}),
        None,
    )
    .await
    .unwrap()
    .unwrap();
    endpoints::record_call(&mut tx, first, run, &tool)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let status = endpoints::call_status(&pool, first, run)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status.status, RunStatus::Queued);
    assert_eq!(status.flow_version, Some(1));
    assert!(
        endpoints::call_status(&pool, second, run)
            .await
            .unwrap()
            .is_none()
    );

    let job = queue::claim_next(&pool, "mcp-fixture")
        .await
        .unwrap()
        .unwrap();
    for (node, items_json) in [
        ("selected", r#"[{"result":42}]"#),
        ("private", r#"[{"internal":true}]"#),
    ] {
        queue::node_started(&pool, job.claim(), node).await.unwrap();
        queue::node_succeeded(
            &pool,
            job.claim(),
            node,
            queue::NodeCompletion {
                outputs: &[queue::PortOutput {
                    port: "main",
                    items_json,
                    item_count: 1,
                    lineage_json: None,
                }],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    queue::finish(&pool, job.claim(), RunStatus::Succeeded, None)
        .await
        .unwrap();
    let status = endpoints::call_status(&pool, first, run)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status.status, RunStatus::Succeeded);
    assert_eq!(status.result.unwrap().0, json!({"items":[{"result":42}]}));

    versions::publish(
        &pool,
        tenant,
        versions::Publish {
            table_authority: Default::default(),
            flow,
            draft_version: 2,
            published_version: Some(1),
            actor: None,
            registrations: &[],
            credentials: &[],
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        endpoints::available_tools(&pool, first)
            .await
            .unwrap()
            .is_empty()
    );
    tool.flow_version = 2;
    assert!(
        publish(&pool, tenant, &tool, Some((endpoint.id, 0)))
            .await
            .is_none()
    );
    let revised = publish(&pool, tenant, &tool, Some((endpoint.id, endpoint.revision)))
        .await
        .unwrap();
    assert_eq!(revised.revision, 2);
    assert_eq!(
        endpoints::available_tools(&pool, first)
            .await
            .unwrap()
            .as_slice(),
        std::slice::from_ref(&tool)
    );

    let mut tx = pool.begin().await.unwrap();
    let large_run = queue::enqueue(
        &mut *tx,
        tenant,
        flow,
        Start::new("mcp_workflow", RunMode::Trigger),
        &json!({}),
        None,
    )
    .await
    .unwrap()
    .unwrap();
    endpoints::record_call(&mut tx, first, large_run, &tool)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let job = queue::claim_next(&pool, "mcp-fixture")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.id, large_run);
    queue::node_started(&pool, job.claim(), "selected")
        .await
        .unwrap();
    queue::node_succeeded(
        &pool,
        job.claim(),
        "selected",
        queue::NodeCompletion {
            outputs: &[queue::PortOutput {
                port: "main",
                items_json: &json!([{"result": "x".repeat(33_000)}]).to_string(),
                item_count: 1,
                lineage_json: None,
            }],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    queue::finish(&pool, job.claim(), RunStatus::Succeeded, None)
        .await
        .unwrap();
    let large = endpoints::call_status(&pool, first, large_run)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(large.result.unwrap().0, json!({"limit_exceeded":true}));

    sqlx::query("UPDATE mcp_workflow_calls SET created_at = now() - interval '16 minutes' WHERE tenant_id = $1 AND run_id = $2")
        .bind(tenant).bind(run).execute(&pool).await.unwrap();
    assert!(
        endpoints::call_status(&pool, first, run)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(endpoints::prune_results(&pool, 1000).await.unwrap(), 1);
    assert!(endpoints::revoke_token(&pool, second, actor).await.unwrap());
    assert!(
        endpoints::authenticate(&pool, tenant, endpoint.id, &[2; 32])
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        !endpoints::unpublish(&pool, tenant, Some(actor), endpoint.id, 2)
            .await
            .unwrap()
            .unwrap()
            .published
    );
    assert!(
        endpoints::authenticate(&pool, tenant, endpoint.id, &[1; 32])
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        endpoints::tokens(&pool, tenant, endpoint.id, None, 25)
            .await
            .unwrap()
            .len(),
        2
    );
}
