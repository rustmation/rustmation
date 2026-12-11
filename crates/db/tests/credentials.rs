use rustmation_ai::ModelPurpose;
use rustmation_credentials::{Address, OpenKey, Reference, SecretFields};
use rustmation_db::{
    DEFAULT_TENANT_ID, PgPool, Uuid, assistant, credential_jobs, credentials, flows, users,
};
use rustmation_engine::FlowDefinition;
use std::collections::BTreeMap;

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn credential_links_and_mutations_are_tenant_scoped(pool: PgPool) {
    let first = DEFAULT_TENANT_ID;
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let user = users::create(&pool, first, "test@example.invalid", "Test", "unused")
        .await
        .unwrap();
    let address = Address {
        tenant: first,
        credential: Uuid::new_v4(),
    };
    let key = OpenKey::generate();
    let public = key.public();
    let initial =
        SecretFields::from_strings(BTreeMap::from([("token".into(), "fixture-secret".into())]));
    let fields = public.seal_fields(address, &initial).unwrap();
    let metadata = BTreeMap::from([("origin".into(), "https://example.invalid".into())]);
    let credential = credentials::create(
        &pool,
        credentials::Create {
            address,
            owner: user.id,
            name: "Example",
            kind: "httpBearer",
            key_id: &public.id(),
            sealed_fields: &fields,
            public_meta: &metadata,
            inbound_verifier: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(credential.public_meta.0, metadata);
    let wrong = Address {
        tenant: other,
        ..address
    };
    assert!(credentials::get(&pool, wrong).await.unwrap().is_none());
    assert!(credentials::sealed(&pool, wrong).await.unwrap().is_none());
    assert!(credentials::list(&pool, other).await.unwrap().is_empty());
    assert!(
        credentials::update(
            &pool,
            wrong,
            "wrong",
            &public.id(),
            &fields,
            &metadata,
            None
        )
        .await
        .unwrap()
        .is_none()
    );
    assert!(matches!(
        credentials::delete(&pool, wrong, true).await.unwrap(),
        credentials::Delete::NotFound
    ));

    let refs = [Reference {
        id: address.credential,
        allowed_types: &["httpBearer"],
    }];
    let definition = FlowDefinition::default();
    let save = || flows::Save {
        id: None,
        name: "Credential test",
        definition: &definition,
        enabled: true,
        settings: None,
        credentials: &refs,
        registrations: &[],
    };
    assert!(matches!(
        flows::save(&pool, other, save()).await,
        Err(rustmation_db::DbError::InvalidCredentialReference)
    ));
    let _flow = flows::save(&pool, first, save()).await.unwrap().unwrap();
    assert!(matches!(
        credentials::delete(&pool, address, false).await.unwrap(),
        credentials::Delete::Referenced
    ));
    let replacement = OpenKey::generate();
    assert_eq!(
        credentials::rotate(&pool, &key, &replacement)
            .await
            .unwrap(),
        1
    );
    let rekeyed = credentials::sealed(&pool, address).await.unwrap().unwrap();
    assert_eq!(rekeyed.key_id, replacement.public().id());
    assert!(key.open_fields(address, &rekeyed.sealed_fields.0).is_err());
    assert_eq!(
        replacement
            .open_fields(address, &rekeyed.sealed_fields.0)
            .unwrap()
            .get("token"),
        Some("fixture-secret")
    );
    assert!(matches!(
        credentials::delete(&pool, address, true).await.unwrap(),
        credentials::Delete::Deleted
    ));
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn ai_model_jobs_preserve_purpose_and_tenant_scope(pool: PgPool) {
    let tenant = DEFAULT_TENANT_ID;
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let user = users::create(&pool, tenant, "models@example.invalid", "Test", "unused")
        .await
        .unwrap();
    let key = OpenKey::generate().public();
    let secrets = SecretFields::from_strings(BTreeMap::from([("apiKey".into(), "fixture".into())]));
    for kind in ["opperApi", "openRouterApi"] {
        let address = Address {
            tenant,
            credential: Uuid::new_v4(),
        };
        credentials::create(
            &pool,
            credentials::Create {
                address,
                owner: user.id,
                name: kind,
                kind,
                key_id: &key.id(),
                sealed_fields: &key.seal_fields(address, &secrets).unwrap(),
                public_meta: &BTreeMap::new(),
                inbound_verifier: None,
            },
        )
        .await
        .unwrap();
        let wrong = Address {
            tenant: other,
            ..address
        };
        assert!(
            credential_jobs::models(&pool, wrong, Uuid::new_v4(), None)
                .await
                .is_err()
        );
        for purpose in [
            None,
            Some(ModelPurpose::Chat),
            Some(ModelPurpose::Embedding),
        ] {
            let id = Uuid::new_v4();
            credential_jobs::models(&pool, address, id, purpose)
                .await
                .unwrap();
            let job = credential_jobs::claim(&pool).await.unwrap().unwrap();
            assert_eq!(job.id, id);
            assert_eq!(job.tenant_id, address.tenant);
            assert_eq!(job.credential_id, address.credential);
            assert_eq!(job.model_purpose(), purpose);
            credential_jobs::finish_models(&pool, &job, &["vendor/model".into()])
                .await
                .unwrap();
            assert!(
                credential_jobs::status(&pool, other, id)
                    .await
                    .unwrap()
                    .is_none()
            );
            let status = credential_jobs::status(&pool, tenant, id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(status.status, "succeeded");
            assert_eq!(status.models, ["vendor/model"]);
        }
        let settings = assistant::Settings {
            credential_id: Some(address.credential),
            model: "vendor/chat".into(),
            include_run_data: false,
        };
        assistant::save_settings(&pool, tenant, &settings)
            .await
            .unwrap();
        assert!(
            assistant::save_settings(&pool, other, &settings)
                .await
                .is_err()
        );
        let selected = assistant::settings(&pool, tenant).await.unwrap();
        assert_eq!(selected.credential_id, settings.credential_id);
        assert_eq!(selected.model, settings.model);
    }
}
