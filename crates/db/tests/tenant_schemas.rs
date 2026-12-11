use rustmation_db::{
    DEFAULT_TENANT_ID, MIGRATOR, PgPool, RunStatus, Uuid, flow_directory, flows, queue, team,
    triggers, users,
};
use rustmation_engine::FlowDefinition;
use serde_json::json;

async fn save_flow(pool: &PgPool, tenant: Uuid) -> Uuid {
    flows::save(
        pool,
        tenant,
        flows::Save {
            id: None,
            name: "Schema migration test",
            definition: &FlowDefinition::default(),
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

#[sqlx::test(migrations = false)]
#[ignore = "needs Postgres (just test-db)"]
async fn moves_existing_tenants_and_provisions_new_ones(pool: PgPool) {
    MIGRATOR.run_to(20261210102300, &pool).await.unwrap();
    assert!(
        users::create_first(&pool, DEFAULT_TENANT_ID, "admin@example.test", "unused")
            .await
            .unwrap()
    );
    let owner = users::find_by_email(&pool, "admin@example.test")
        .await
        .unwrap()
        .unwrap();
    let existing = team::create_tenant(&pool, owner.id, "existing", "Existing")
        .await
        .unwrap()
        .unwrap();
    // Seed using the old schema; the current flow writer needs later migrations.
    let flow: Uuid = sqlx::query_scalar(
        "WITH saved AS (
             INSERT INTO flows (tenant_id, name, definition, enabled, settings, published_version)
             VALUES ($1, 'Schema migration test', '{\"nodes\":[]}', true, '{\"folder\":\" Sales/Europe \"}', 1)
             RETURNING tenant_id, id, name, definition, settings
         )
         INSERT INTO flow_versions (tenant_id, flow_id, version, name, definition, settings)
         SELECT tenant_id, id, 1, name, definition, settings FROM saved RETURNING flow_id",
    )
    .bind(existing)
    .fetch_one(&pool)
    .await
    .unwrap();
    let run: Uuid = sqlx::query_scalar(
        "INSERT INTO runs (tenant_id, flow_id, trigger, mode, input, definition)
         SELECT tenant_id, id, 'manual', 'manual', '{}', definition
         FROM flows WHERE tenant_id = $1 AND id = $2 RETURNING id",
    )
    .bind(existing)
    .bind(flow)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO node_runs (run_id, node_id, status) VALUES ($1, 'sample', 'succeeded')",
    )
    .bind(run)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO node_run_outputs (run_id, node_id, port, items, item_count, size_bytes)
         VALUES ($1, 'sample', 'main', '[{\"value\":1}]', 1, 13)",
    )
    .bind(run)
    .execute(&pool)
    .await
    .unwrap();
    let memory_id: i64 = sqlx::query_scalar(
        "INSERT INTO ai_memory (tenant_id, flow_id, node_id, session_key, run_id, item_index, messages)
         VALUES ($1, $2, 'agent', 'session', $3, 0, '[]') RETURNING id",
    )
    .bind(existing)
    .bind(flow)
    .bind(run)
    .fetch_one(&pool)
    .await
    .unwrap();

    MIGRATOR.run_to(20261210102400, &pool).await.unwrap();

    let schema = format!("tenant_{}", existing.simple());
    let partition = || {
        sqlx::query_as::<_, (String, i64)>(
            "SELECT tableoid::regclass::text, tableoid::bigint
             FROM node_run_outputs WHERE tenant_id = $1 AND run_id = $2",
        )
        .bind(existing)
        .bind(run)
        .fetch_one(&pool)
    };
    let (old_relation, oid) = partition().await.unwrap();
    assert_eq!(old_relation, format!("{schema}.node_run_outputs"));

    MIGRATOR.run(&pool).await.unwrap();
    let folder = flow_directory::folder_for_flow(&pool, existing, flow)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(folder.path, ["Sales/Europe"]);
    assert!(
        !flow_directory::list(&pool, existing, false, false, true, false)
            .await
            .unwrap()[0]
            .history_complete
    );
    assert!(
        flow_directory::folders(&pool, DEFAULT_TENANT_ID)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        partition().await.unwrap(),
        ("tenant_existing.node_run_outputs".into(), oid)
    );
    assert_eq!(
        queue::port_items(&pool, existing, run, "sample", "main")
            .await
            .unwrap(),
        [json!({"value": 1})],
    );
    assert!(
        queue::port_items(&pool, DEFAULT_TENANT_ID, run, "sample", "main")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        triggers::legacy(&pool, flow).await.unwrap(),
        Some((existing, None))
    );
    let claimed = queue::claim_next(&pool, "migration-test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claimed.id, run);
    assert!(claimed.has_progress);
    let new_memory_id: i64 = sqlx::query_scalar(
        "INSERT INTO ai_memory (tenant_id, flow_id, node_id, session_key, run_id, item_index, messages)
         VALUES ($1, $2, 'agent', 'session', $3, 1, '[]') RETURNING id",
    )
    .bind(existing)
    .bind(flow)
    .bind(run)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(new_memory_id > memory_id);

    let new_tenant = team::create_tenant(&pool, owner.id, "customer-portal", "Customer portal")
        .await
        .unwrap()
        .unwrap();
    let new_flow = save_flow(&pool, new_tenant).await;
    let flow_relation: String = sqlx::query_scalar(
        "SELECT tableoid::regclass::text FROM flows WHERE tenant_id = $1 AND id = $2",
    )
    .bind(new_tenant)
    .bind(new_flow)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(flow_relation, "tenant_customer_portal.flows");
    assert_eq!(
        triggers::legacy(&pool, new_flow).await.unwrap(),
        Some((new_tenant, None))
    );
    let error = sqlx::query(
        "INSERT INTO node_runs (tenant_id, run_id, node_id, status)
         VALUES ($1, $2, 'wrong-tenant', 'succeeded')",
    )
    .bind(new_tenant)
    .bind(run)
    .execute(&pool)
    .await
    .unwrap_err();
    assert!(
        error
            .as_database_error()
            .unwrap()
            .is_foreign_key_violation()
    );
    queue::finish(&pool, claimed.claim(), RunStatus::Succeeded, None)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn avoids_existing_schema_names_and_identifier_truncation(pool: PgPool) {
    sqlx::query("CREATE SCHEMA tenant_reserved")
        .execute(&pool)
        .await
        .unwrap();
    let prefix = "shop".repeat(15);
    let mut schemas = std::collections::BTreeSet::new();
    for slug in [
        "reserved".to_owned(),
        format!("{prefix}-eu"),
        format!("{prefix}-us"),
    ] {
        let tenant: Uuid =
            sqlx::query_scalar("INSERT INTO tenants (slug, name) VALUES ($1, $1) RETURNING id")
                .bind(&slug)
                .fetch_one(&pool)
                .await
                .unwrap();
        let flow = save_flow(&pool, tenant).await;
        let schema: String = sqlx::query_scalar(
            "SELECT n.nspname::text
             FROM flows f
             JOIN pg_class c ON c.oid = f.tableoid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE f.tenant_id = $1 AND f.id = $2",
        )
        .bind(tenant)
        .bind(flow)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(schema.starts_with("tenant_"));
        assert!(schema.len() <= 63);
        assert_ne!(schema, "tenant_reserved");
        assert!(schemas.insert(schema));
    }
}
