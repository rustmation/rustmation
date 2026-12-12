use std::collections::BTreeMap;

use wormation_app::{
    Error,
    credential_inventory::{self, SecretStorage},
};
use wormation_credentials::{Address, OpenKey, Reference, SecretFields};
use wormation_db::{
    DEFAULT_TENANT_ID as TENANT, PgPool, Uuid, credentials, flows, packages, users, versions,
    workflow_archive,
};
use wormation_engine::FlowDefinition;

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn sealed_oauth_tokens_make_an_external_credential_mixed(pool: PgPool) {
    let owner = users::create(&pool, TENANT, "oauth@example.invalid", "Test", "unused")
        .await
        .unwrap();
    let address = Address {
        tenant: TENANT,
        credential: Uuid::new_v4(),
    };
    let key = OpenKey::generate().public();
    let created = credentials::create_with_sources(
        &pool,
        credentials::Create {
            address,
            owner: owner.id,
            name: "OAuth",
            kind: "oauth2AuthorizationCode",
            key_id: &key.id(),
            sealed_fields: &Default::default(),
            public_meta: &Default::default(),
            inbound_verifier: None,
        },
        &BTreeMap::from([("clientSecret".into(), "fixture-alias".into())]),
    )
    .await
    .unwrap();
    assert!(matches!(
        SecretStorage::from_sources(
            created.has_sealed_fields,
            !created.external_fields.0.is_empty()
        ),
        SecretStorage::External
    ));

    let tokens = SecretFields::from_strings(BTreeMap::from([(
        "accessToken".into(),
        "fixture-token".into(),
    )]));
    let sealed = key.seal_fields(address, &tokens).unwrap();
    assert!(
        credentials::store_tokens(&pool, address, created.updated_at, &key.id(), &sealed)
            .await
            .unwrap()
    );
    let brief = credentials::list_page(&pool, TENANT, 0, 10).await.unwrap();
    assert!(matches!(
        SecretStorage::from_sources(brief[0].has_sealed_fields, brief[0].has_external_fields),
        SecretStorage::Mixed
    ));
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn credential_inventory_counts_and_pages_the_saved_references(pool: PgPool) {
    let owner = users::create(&pool, TENANT, "inventory@example.invalid", "Test", "unused")
        .await
        .unwrap();
    let credential = Uuid::new_v4();
    let foreign_tenant: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    credentials::create(
        &pool,
        credentials::Create {
            address: Address {
                tenant: TENANT,
                credential,
            },
            owner: owner.id,
            name: "HTTP",
            kind: "httpBearer",
            key_id: "fixture",
            sealed_fields: &Default::default(),
            public_meta: &Default::default(),
            inbound_verifier: None,
        },
    )
    .await
    .unwrap();
    for (tenant, id) in [(foreign_tenant, credential), (TENANT, Uuid::new_v4())] {
        assert!(matches!(
            credential_inventory::list_flows(&pool, tenant, id, 0, None).await,
            Err(Error::NotFound("credential"))
        ));
    }
    let page = credential_inventory::list_flows(&pool, TENANT, credential, 0, None)
        .await
        .unwrap();
    assert_eq!(page.flow_count, 0);
    assert!(page.flows.is_empty());
    assert_eq!(page.next_offset, None);

    let reference = || Reference {
        id: credential,
        allowed_types: &["httpBearer"],
    };
    let references = [reference(), reference()];
    let definition = FlowDefinition::default();
    let save = |enabled| flows::Save {
        id: None,
        name: "Shared flow name",
        definition: &definition,
        enabled,
        settings: None,
        credentials: &references,
        registrations: &[],
    };
    let standalone = flows::save(&pool, TENANT, save(true))
        .await
        .unwrap()
        .unwrap();
    let page = credential_inventory::list_flows(&pool, TENANT, credential, 0, None)
        .await
        .unwrap();
    assert_eq!(page.flow_count, 1);
    assert!(page.flows[0].draft && page.flows[0].published && page.flows[0].active);
    workflow_archive::set_archived(&pool, TENANT, standalone.id, Some(owner.id), true)
        .await
        .unwrap();
    let page = credential_inventory::list_flows(&pool, TENANT, credential, 0, None)
        .await
        .unwrap();
    assert!(page.flows[0].archived && !page.flows[0].active);
    workflow_archive::set_archived(&pool, TENANT, standalone.id, Some(owner.id), false)
        .await
        .unwrap();

    let mut tx = pool.begin().await.unwrap();
    let mut member_ids = Vec::new();
    for (version, test) in [
        (None, false),
        (Some("v1"), false),
        (Some("test/fixture"), true),
    ] {
        let release = match version {
            Some(version) => Some(
                sqlx::query_scalar(
                    "INSERT INTO flow_package_releases
                         (tenant_id, name, version, digest, major, minor, patch, summary, artifact,
                          environment, variables, deprecated, is_test)
                     VALUES ($1, 'fixture/orders', $2, 'fixture', 1, 0, 0, '{}', '{}',
                             'default', '{}', NOT $3, $3) RETURNING id",
                )
                .bind(TENANT)
                .bind(version)
                .bind(test)
                .fetch_one(&mut *tx)
                .await
                .unwrap(),
            ),
            None => None,
        };
        let member = flows::save_in(
            &mut tx,
            TENANT,
            save(false),
            &versions::Edit::default(),
            None,
        )
        .await
        .unwrap()
        .unwrap();
        packages::own(
            &mut tx,
            TENANT,
            member.id,
            "fixture/orders",
            release,
            Uuid::new_v4(),
        )
        .await
        .unwrap();
        member_ids.push(member.id);
    }
    for _ in 0..50 {
        flows::save_in(
            &mut tx,
            TENANT,
            save(false),
            &versions::Edit::default(),
            None,
        )
        .await
        .unwrap()
        .unwrap();
    }
    tx.commit().await.unwrap();
    let counts = credential_inventory::flow_counts(&pool, TENANT, true, [credential].into_iter())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(counts[&credential], 54);

    let mut first = credential_inventory::list_flows(&pool, TENANT, credential, 0, None)
        .await
        .unwrap();
    assert_eq!(first.flow_count, 54);
    assert_eq!(first.flows.len(), 50);
    assert_eq!(first.next_offset, Some(50));
    let second = credential_inventory::list_flows(&pool, TENANT, credential, 50, None)
        .await
        .unwrap();
    assert_eq!(second.flows.len(), 4);
    assert_eq!(second.next_offset, None);
    first.flows.extend(second.flows);
    assert!(first.flows.windows(2).all(|pair| pair[0].id < pair[1].id));
    let restored = first
        .flows
        .iter()
        .find(|flow| flow.id == standalone.id)
        .unwrap();
    assert!(!restored.archived && !restored.active);
    for (id, version, test) in [
        (member_ids[0], None, false),
        (member_ids[1], Some("v1"), false),
        (member_ids[2], None, true),
    ] {
        let member = first.flows.iter().find(|flow| flow.id == id).unwrap();
        assert_eq!(member.package_name.as_deref(), Some("fixture/orders"));
        assert_eq!(member.package_version.as_deref(), version);
        assert_eq!(member.package_test, test);
        assert!(member.draft && !member.published);
    }
}
