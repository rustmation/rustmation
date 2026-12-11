use rustmation_db::{DEFAULT_TENANT_ID as TENANT, PgPool, Uuid, flow_list_views as views, users};

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn last_selection_and_named_views_belong_to_one_membership(pool: PgPool) {
    let first = users::create(&pool, TENANT, "first@example.test", "First", "unused")
        .await
        .unwrap();
    let second = users::create(&pool, TENANT, "second@example.test", "Second", "unused")
        .await
        .unwrap();
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO memberships (tenant_id, user_id, role) VALUES ($1, $2, 'viewer')")
        .bind(other)
        .bind(first.id)
        .execute(&pool)
        .await
        .unwrap();

    views::remember(&pool, TENANT, first.id, b"initial")
        .await
        .unwrap();
    let saved = views::create(&pool, TENANT, first.id, "Orders", b"saved")
        .await
        .unwrap()
        .unwrap();
    views::remember(&pool, TENANT, first.id, b"new")
        .await
        .unwrap();
    views::remember(&pool, other, first.id, b"other")
        .await
        .unwrap();
    assert!(
        views::list(&pool, TENANT, second.id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        !views::delete(&pool, TENANT, second.id, saved)
            .await
            .unwrap()
    );
    assert!(!views::delete(&pool, other, first.id, saved).await.unwrap());

    let selected = views::list(&pool, TENANT, first.id).await.unwrap();
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[0].name, None);
    assert_eq!(selected[0].state, b"new");
    assert_eq!(selected[1].name.as_deref(), Some("Orders"));
    assert_eq!(selected[1].state, b"saved");
    assert_eq!(
        views::list(&pool, other, first.id).await.unwrap()[0].state,
        b"other"
    );
    assert!(
        views::update(&pool, TENANT, second.id, saved, b"unwanted", b"saved")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        views::update(&pool, other, first.id, saved, b"unwanted", b"saved")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        views::update(&pool, TENANT, first.id, selected[0].id, b"unwanted", b"new")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        views::update(&pool, TENANT, first.id, saved, b"overwritten", b"saved")
            .await
            .unwrap()
            .as_deref(),
        Some("Orders")
    );
    assert!(
        views::update(&pool, TENANT, first.id, saved, b"stale edit", b"saved")
            .await
            .unwrap()
            .is_none()
    );
    let current = views::list(&pool, TENANT, first.id).await.unwrap();
    assert_eq!(current[1].id, saved);
    assert_eq!(current[1].state, b"overwritten");
    assert!(
        views::create(&pool, TENANT, first.id, "Orders", b"duplicate")
            .await
            .unwrap_err()
            .is_unique_violation()
    );
    assert!(
        !views::delete(&pool, TENANT, first.id, selected[0].id)
            .await
            .unwrap()
    );
    assert!(views::delete(&pool, TENANT, first.id, saved).await.unwrap());
    assert_eq!(views::list(&pool, TENANT, first.id).await.unwrap().len(), 1);
}
