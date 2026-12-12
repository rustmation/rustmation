use chrono::{Duration, Utc};
use serde_json::{Value, json};
use wormation_app::{
    Error,
    flow_directory::{self as directory, ActivityFilter, Filters, SubflowRole, VersionView},
};
use wormation_db::{
    DEFAULT_TENANT_ID as TENANT, PgPool, Uuid, flow_directory::TargetStatus, flows, retention, runs,
};

async fn save(
    pool: &PgPool,
    tenant: Uuid,
    id: Option<Uuid>,
    name: &str,
    nodes: Value,
    folder: &str,
) -> flows::FlowRow {
    flows::save(
        pool,
        tenant,
        flows::Save {
            id,
            name,
            definition: &serde_json::from_value(json!({ "nodes": nodes })).unwrap(),
            enabled: id.is_none(),
            settings: Some(&retention::FlowSettings {
                folder: folder.into(),
                ..Default::default()
            }),
            credentials: &[],
            registrations: &[],
        },
    )
    .await
    .unwrap()
    .unwrap()
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn folders_and_tags_preserve_flow_versions_and_scope(pool: PgPool) {
    let node = json!([{ "id": "start", "type": "trigger.start" }]);
    let flow = save(&pool, TENANT, None, "Intake", node.clone(), "Sales/Europe").await;
    let (folders, _) = directory::folders(&pool, TENANT).await.unwrap();
    assert_eq!(folders[0].path, ["Sales/Europe"]);
    assert!(folders[0].has_contents);
    let sales = folders[0].id;
    let nested = directory::save_folder(&pool, TENANT, None, Some(sales), Some(" Orders "))
        .await
        .unwrap();
    assert_eq!(nested.path, ["Sales/Europe", "Orders"]);
    assert!(!nested.has_contents);
    assert!(matches!(
        directory::save_folder(&pool, TENANT, Some(sales), Some(nested.id), None).await,
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        directory::save_folder(&pool, TENANT, None, Some(sales), Some("Orders")).await,
        Err(Error::AlreadyExists(_))
    ));

    directory::move_flow(&pool, TENANT, flow.id, Some(nested.id))
        .await
        .unwrap();
    assert!(matches!(
        directory::delete_folder(&pool, TENANT, nested.id).await,
        Err(Error::Conflict(_))
    ));
    assert_eq!(
        flows::get(&pool, TENANT, flow.id)
            .await
            .unwrap()
            .unwrap()
            .draft_version,
        flow.draft_version
    );
    let edited = save(
        &pool,
        TENANT,
        Some(flow.id),
        "Intake",
        node,
        "Stale legacy label",
    )
    .await;
    let selected = directory::list(
        &pool,
        TENANT,
        Some(&Filters {
            search: "europe".into(),
            folder_id: Some(sales.to_string()),
            include_subfolders: true,
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    assert_eq!(selected[0].folder_id, Some(nested.id));
    assert_eq!(selected[0].published_version, flow.published_version);

    directory::update_tags(
        &pool,
        TENANT,
        flow.id,
        edited.draft_version,
        &[" urgent ".into(), "order".into(), "urgent".into()],
        None,
    )
    .await
    .unwrap();
    assert!(matches!(
        directory::update_tags(&pool, TENANT, flow.id, edited.draft_version, &[], None).await,
        Err(Error::Conflict(_))
    ));
    let tagged = directory::list(
        &pool,
        TENANT,
        Some(&Filters {
            tags: vec!["order".into(), "urgent".into()],
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    assert_eq!(tagged.len(), 1);
    assert_eq!(tagged[0].settings.0.tags, ["order", "urgent"]);
    assert_eq!(tagged[0].draft_version, edited.draft_version + 1);
    directory::update_tags(
        &pool,
        TENANT,
        flow.id,
        tagged[0].draft_version,
        &["urgent".into(), "order".into()],
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        flows::get(&pool, TENANT, flow.id)
            .await
            .unwrap()
            .unwrap()
            .draft_version,
        tagged[0].draft_version
    );
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(directory::folders(&pool, other).await.unwrap().0.is_empty());
    assert!(matches!(
        directory::move_flow(&pool, TENANT, flow.id, Some(Uuid::new_v4())).await,
        Err(Error::NotFound(_))
    ));
    directory::move_flow(&pool, TENANT, flow.id, None)
        .await
        .unwrap();
    directory::delete_folder(&pool, TENANT, nested.id)
        .await
        .unwrap();

    let other_root = directory::save_folder(&pool, TENANT, None, None, Some("Other"))
        .await
        .unwrap();
    let (a, b) = tokio::join!(
        directory::save_folder(&pool, TENANT, Some(sales), Some(other_root.id), None),
        directory::save_folder(&pool, TENANT, Some(other_root.id), Some(sales), None),
    );
    assert_ne!(a.is_ok(), b.is_ok());
    if let Ok(folder) = a {
        assert_eq!(folder.path, ["Other", "Sales/Europe"]);
    }
    if let Ok(folder) = b {
        assert_eq!(folder.path, ["Sales/Europe", "Other"]);
    }
    let empty = directory::save_folder(&pool, TENANT, None, None, Some("Empty"))
        .await
        .unwrap();
    let (moved, deleted) = tokio::join!(
        directory::move_flow(&pool, TENANT, flow.id, Some(empty.id)),
        directory::delete_folder(&pool, TENANT, empty.id),
    );
    assert_ne!(moved.is_ok(), deleted.is_ok());
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn bulk_moves_are_atomic_and_preserve_flow_versions(pool: PgPool) {
    let node = json!([{ "id": "start", "type": "trigger.start" }]);
    let first = save(&pool, TENANT, None, "Intake", node.clone(), "").await;
    let second = save(&pool, TENANT, None, "Send email", node.clone(), "Inbox").await;
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let foreign = save(&pool, other, None, "Foreign", node, "").await;
    let destination = directory::save_folder(&pool, TENANT, None, None, Some("Orders"))
        .await
        .unwrap()
        .id;

    assert!(matches!(
        directory::move_flows(&pool, TENANT, vec![], Some(destination)).await,
        Err(Error::Invalid(_))
    ));
    for unavailable in [foreign.id, Uuid::new_v4()] {
        assert!(matches!(
            directory::move_flows(
                &pool,
                TENANT,
                vec![first.id, unavailable],
                Some(destination)
            )
            .await,
            Err(Error::NotFound("flow"))
        ));
    }
    let unchanged = directory::list(&pool, TENANT, None).await.unwrap();
    assert_eq!(unchanged[0].folder_id, None);
    assert_eq!(unchanged[1].folder_path, ["Inbox"]);
    assert!(matches!(
        directory::move_flows(
            &pool,
            TENANT,
            vec![first.id, second.id],
            Some(Uuid::new_v4())
        )
        .await,
        Err(Error::NotFound("flow folder"))
    ));

    directory::move_flows(
        &pool,
        TENANT,
        vec![first.id, second.id, first.id],
        Some(destination),
    )
    .await
    .unwrap();
    let moved = directory::list(&pool, TENANT, None).await.unwrap();
    assert_eq!(moved.len(), 2);
    for (entry, original) in moved.iter().zip([&first, &second]) {
        assert_eq!(entry.id, original.id);
        assert_eq!(entry.folder_id, Some(destination));
        assert_eq!(entry.enabled, original.enabled);
        assert_eq!(entry.draft_version, original.draft_version);
        assert_eq!(entry.published_version, original.published_version);
        assert_eq!(entry.updated_at, original.updated_at);
    }

    directory::move_flows(&pool, TENANT, vec![first.id, second.id], None)
        .await
        .unwrap();
    assert!(
        directory::list(&pool, TENANT, None)
            .await
            .unwrap()
            .iter()
            .all(|flow| flow.folder_id.is_none())
    );
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn calls_use_selected_versions_and_hide_foreign_targets(pool: PgPool) {
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let trigger = json!([{ "id": "start", "type": "trigger.subflow" }]);
    let child = save(&pool, TENANT, None, "Child", trigger.clone(), "Shared").await;
    let hidden = save(&pool, other, None, "Hidden", trigger, "").await;
    let source = save(&pool, TENANT, None, "Parent", json!([
        { "id": "start", "type": "trigger.start" },
        { "id": "call", "type": "core.executeFlow", "config": { "flowId": child.id } },
        { "id": "again", "type": "core.executeFlow", "config": { "flowId": child.id } },
        { "id": "disabled", "type": "core.executeFlow", "disabled": true, "config": { "flowId": Uuid::new_v4() } },
        { "id": "hidden", "type": "core.executeFlow", "config": { "flowId": hidden.id } }
    ]), "").await;
    save(
        &pool,
        TENANT,
        Some(child.id),
        "Child",
        json!([{ "id": "start", "type": "trigger.start" }]),
        "",
    )
    .await;
    let filtered = directory::list(
        &pool,
        TENANT,
        Some(&Filters {
            subflow_role: SubflowRole::Caller,
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].subflow_count, 2);
    let (draft, next) = directory::subflows(&pool, TENANT, source.id, VersionView::Draft, 0, 1)
        .await
        .unwrap();
    assert_eq!(next, Some(1));
    assert_eq!(draft[0].id, Some(child.id));
    assert_eq!(draft[0].folder_path, ["Shared"]);
    assert_eq!(draft[0].status, TargetStatus::MissingTrigger);
    assert_eq!(draft[0].call_sites, 2);
    let (published, next) =
        directory::subflows(&pool, TENANT, source.id, VersionView::Published, 0, 10)
            .await
            .unwrap();
    assert_eq!(next, None);
    assert_eq!(published[0].status, TargetStatus::Available);
    assert_eq!(published[1].status, TargetStatus::Unavailable);
    assert_eq!(published[1].id, None);
    assert_eq!(published[1].name, None);
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn activity_survives_run_deletion_and_respects_coverage(pool: PgPool) {
    let never = save(&pool, TENANT, None, "Never", json!([]), "").await;
    let old = save(&pool, TENANT, None, "Old", json!([]), "").await;
    let incomplete = save(&pool, TENANT, None, "Incomplete", json!([]), "").await;
    let unknown = directory::list(
        &pool,
        TENANT,
        Some(&Filters {
            activity: ActivityFilter::Never,
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    assert_eq!(unknown.len(), 3);
    sqlx::query("UPDATE flows SET created_at = now() - interval '200 days',
        activity_since = CASE WHEN id = $2 THEN now() ELSE now() - interval '200 days' END WHERE tenant_id = $1")
        .bind(TENANT).bind(incomplete.id).execute(&pool).await.unwrap();

    let now = Utc::now();
    let production_start = now - Duration::days(100);
    let manual_start = now - Duration::hours(1);
    let production: Uuid = sqlx::query_scalar(
        "INSERT INTO runs (tenant_id, flow_id, trigger, mode, definition, status, started_at, finished_at)
         VALUES ($1, $2, 'subflow', 'trigger', '{}', 'failed', $3, $3) RETURNING id",
    ).bind(TENANT).bind(old.id).bind(production_start).fetch_one(&pool).await.unwrap();
    let manual: Uuid = sqlx::query_scalar(
        "INSERT INTO runs (tenant_id, flow_id, trigger, mode, definition, status, started_at, finished_at)
         VALUES ($1, $2, 'manual', 'manual', '{}', 'succeeded', $3, $3) RETURNING id",
    ).bind(TENANT).bind(old.id).bind(manual_start).fetch_one(&pool).await.unwrap();
    assert_eq!(retention::prune(&pool).await.unwrap(), Some(1));
    assert!(!runs::delete(&pool, TENANT, production).await.unwrap());
    assert!(runs::delete(&pool, TENANT, manual).await.unwrap());
    let filters = |production_only| Filters {
        activity: ActivityFilter::Idle,
        idle_days: Some(90),
        production_only,
        ..Default::default()
    };
    let production = directory::list(&pool, TENANT, Some(&filters(true)))
        .await
        .unwrap();
    assert_eq!(
        production.iter().map(|row| row.id).collect::<Vec<_>>(),
        [never.id, old.id]
    );
    assert_eq!(
        production[1].last_started_at.unwrap().timestamp(),
        production_start.timestamp()
    );
    let all = directory::list(&pool, TENANT, Some(&filters(false)))
        .await
        .unwrap();
    assert_eq!(all.iter().map(|row| row.id).collect::<Vec<_>>(), [never.id]);
    sqlx::query(
        "INSERT INTO runs (tenant_id, flow_id, trigger, mode, definition, status, started_at, finished_at)
         VALUES ($1, $2, 'manual', 'manual', '{}', 'succeeded', $3, $3)",
    ).bind(TENANT).bind(old.id).bind(manual_start).execute(&pool).await.unwrap();
    assert!(flows::delete(&pool, TENANT, old.id).await.unwrap());
    let summary: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM flow_activity WHERE tenant_id = $1 AND flow_id = $2",
    )
    .bind(TENANT)
    .bind(old.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(summary, 0);
}
