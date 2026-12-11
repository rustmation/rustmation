use rustmation_db::{DEFAULT_TENANT_ID, PgPool, Uuid, plugins};

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn plugin_versions_and_grants_are_tenant_scoped(pool: PgPool) {
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('plugin-other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let tenant = DEFAULT_TENANT_ID;
    let digest = [7; 32];
    let kinds = ["tenantpkg.test.example.hello@1.0.0:fixture".to_owned()];
    let hosts = ["example.invalid".to_owned()];
    let upload = || plugins::Upload {
        package: "test",
        version: "1.0.0",
        digest: &digest,
        kinds: &kinds,
        hosts: &hosts,
        credential: false,
        component: b"fixture",
    };
    assert!(matches!(
        plugins::upload(&pool, tenant, upload()).await.unwrap(),
        plugins::UploadResult::Installed(version) if !version.enabled
    ));
    assert!(matches!(
        plugins::upload(&pool, tenant, upload()).await.unwrap(),
        plugins::UploadResult::Conflict
    ));
    assert!(plugins::list(&pool, other).await.unwrap().is_empty());
    for (actor, allow_credential, allowed_hosts) in [
        (other, false, hosts.to_vec()),
        (tenant, true, hosts.to_vec()),
        (tenant, false, vec!["other.invalid".into()]),
    ] {
        assert!(
            plugins::activate(
                &pool,
                actor,
                plugins::Activation {
                    package: "test",
                    version: "1.0.0",
                    enabled: true,
                    hosts: &allowed_hosts,
                    credential: allow_credential,
                }
            )
            .await
            .unwrap()
            .is_none()
        );
    }
    plugins::activate(
        &pool,
        tenant,
        plugins::Activation {
            package: "test",
            version: "1.0.0",
            enabled: true,
            hosts: &hosts,
            credential: false,
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        plugins::component(&pool, other, "test", "1.0.0", &digest)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        plugins::component(&pool, tenant, "test", "1.0.0", &digest)
            .await
            .unwrap()
            .unwrap(),
        b"fixture",
    );
    assert!(
        !plugins::delete(&pool, tenant, "test", "1.0.0")
            .await
            .unwrap()
    );
}
