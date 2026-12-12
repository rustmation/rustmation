use wormation_app::packages::{self, Draft};
use wormation_db::{DEFAULT_TENANT_ID as TENANT, PgPool, Uuid};

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn library_pages_packages_drafts_and_exact_release_history(pool: PgPool) {
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "WITH samples (name, major, title, deprecated, is_test, removed) AS (
           SELECT 'acme/history', i,
                  CASE i WHEN 2 THEN 'Retired Title' ELSE 'Order History' END,
                  i >= 59, i = 61, i = 62 FROM generate_series(1, 62) i
           UNION ALL
           SELECT 'acme/package-' || lpad(i::text, 3, '0'), 1, 'Package ' || i,
                  false, false, false FROM generate_series(1, 55) i
         ), versions AS (
           SELECT *, major::text || '.0.0' AS version FROM samples
         )
         INSERT INTO flow_package_releases
           (tenant_id, name, version, digest, major, minor, patch, summary,
            artifact, environment, variables, deprecated, is_test, removed)
         SELECT $1, name, version, name || version, major, 0, 0,
                jsonb_build_object(
                  'release', jsonb_build_object('package', name, 'version', version, 'digest', name || version),
                  'title', title, 'description', 'Summary', 'entries', '{}'::jsonb,
                  'member_count', 2, 'dependencies', '[]'::jsonb
                ),
                '{}', 'default', '{}', deprecated, is_test, removed FROM versions",
    )
    .bind(TENANT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO flow_packages (tenant_id, name, draft)
         SELECT $1, 'aaa/draft-' || lpad(i::text, 3, '0'),
                jsonb_build_object('title', 'Extra draft ' || i)
         FROM generate_series(1, 55) i",
    )
    .bind(TENANT)
    .execute(&pool)
    .await
    .unwrap();
    packages::save_draft(
        &pool,
        TENANT,
        "acme/history",
        0,
        Draft {
            title: "Work in progress".into(),
            description: "Draft summary".into(),
            ..Draft::default()
        },
    )
    .await
    .unwrap();

    let first = packages::library_packages(&pool, TENANT, "", "", 0, true)
        .await
        .unwrap();
    assert_eq!(first.len(), 51);
    assert_eq!(first[0].package_name, "acme/history");
    assert_eq!(first[0].version, "58.0.0");
    assert_eq!(first[0].member_count, 2);
    assert_eq!(first[0].entry_count, 0);
    assert_eq!(first[0].has_draft, Some(true));
    assert!(!first[0].all_releases_deprecated);
    let second = packages::library_packages(&pool, TENANT, "", "", 50, true)
        .await
        .unwrap();
    assert_eq!(second.len(), 6);
    assert_eq!(first[50].package_name, second[0].package_name);
    assert_eq!(second[0].has_draft, Some(false));
    assert_eq!(second[5].package_name, "acme/package-055");

    let historical_title = packages::library_packages(&pool, TENANT, "RETIRED TITLE", "", 0, false)
        .await
        .unwrap();
    assert_eq!(historical_title.len(), 1);
    assert_eq!(historical_title[0].title, "Order History");
    assert_eq!(historical_title[0].has_draft, None);
    let exact = packages::library_packages(&pool, TENANT, "", "acme/package-055", 0, false)
        .await
        .unwrap();
    assert_eq!(exact.len(), 1);
    assert_eq!(exact[0].package_name, "acme/package-055");
    assert!(
        packages::library_packages(&pool, TENANT, "", "acme/package", 0, false)
            .await
            .unwrap()
            .is_empty()
    );

    let releases = packages::catalog_filtered(&pool, TENANT, "", "acme/history", 0)
        .await
        .unwrap();
    assert_eq!(releases.len(), 51);
    assert_eq!(releases[0].release.version, "60.0.0");
    assert!(releases[0].deprecated);
    let older = packages::catalog_filtered(&pool, TENANT, "", "acme/history", 50)
        .await
        .unwrap();
    assert_eq!(older.len(), 10);
    assert_eq!(older[0].release.version, "10.0.0");
    assert_eq!(older[8].release.version, "2.0.0");

    let first_drafts = packages::library_drafts(&pool, TENANT, "", 0)
        .await
        .unwrap();
    assert_eq!(first_drafts.len(), 51);
    assert!(!first_drafts[0].has_installed_release);
    assert!(
        first_drafts
            .iter()
            .all(|draft| draft.package_name != "acme/history")
    );
    let found = packages::library_drafts(&pool, TENANT, "IN PROGRESS", 0)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].package_name, "acme/history");
    assert_eq!(found[0].description, "Draft summary");
    assert!(found[0].has_installed_release);

    sqlx::query("UPDATE flow_package_releases SET deprecated = true WHERE tenant_id = $1 AND name = 'acme/history'")
        .bind(TENANT)
        .execute(&pool)
        .await
        .unwrap();
    let deprecated = packages::library_packages(&pool, TENANT, "", "acme/history", 0, false)
        .await
        .unwrap();
    assert_eq!(deprecated[0].version, "60.0.0");
    assert!(deprecated[0].all_releases_deprecated);
    assert!(
        packages::library_packages(&pool, other, "", "", 0, true)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        packages::library_drafts(&pool, other, "", 0)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        packages::catalog_filtered(&pool, other, "", "acme/history", 0)
            .await
            .unwrap()
            .is_empty()
    );
}
