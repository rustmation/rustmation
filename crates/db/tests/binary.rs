use bytes::Bytes;
use futures_util::{TryStreamExt, stream};
use rustmation_db::{DEFAULT_TENANT_ID, PgPool, Uuid, binary, flows, queue};
use serde_json::json;

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn binary_objects_are_atomic_tenant_scoped_and_deleted_with_runs(pool: PgPool) {
    let tenant = DEFAULT_TENANT_ID;
    let flow = flows::save(
        &pool,
        tenant,
        flows::Save {
            id: None,
            name: "binary fixture",
            definition: &Default::default(),
            enabled: false,
            settings: None,
            credentials: &[],
            registrations: &[],
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id;
    let run = queue::enqueue(
        &pool,
        tenant,
        flow,
        queue::Start::new("manual", queue::RunMode::Manual),
        &json!({}),
        None,
    )
    .await
    .unwrap()
    .unwrap();
    queue::claim_next(&pool, "fixture").await.unwrap().unwrap();
    let broken = stream::iter([
        Ok(Bytes::from_static(b"first")),
        Err("stream interrupted".into()),
    ]);
    assert!(matches!(
        binary::write(&pool, tenant, run, broken).await,
        Err(binary::WriteError::Source(_))
    ));
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM binary_objects WHERE tenant_id = $1 AND run_id = $2",
    )
    .bind(tenant)
    .bind(run)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 0);

    let data = Bytes::from(vec![42; 330_000]);
    let reference = binary::write(&pool, tenant, run, stream::iter([Ok(data.clone())]))
        .await
        .unwrap();
    assert_eq!(reference.size, 330_000);
    let chunks: Vec<Bytes> = binary::chunks(&pool, tenant, reference.id)
        .try_collect()
        .await
        .unwrap();
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks.concat(), data);
    assert_eq!(
        binary::size(&pool, Uuid::new_v4(), reference.id)
            .await
            .unwrap(),
        None
    );
    sqlx::query("DELETE FROM runs WHERE tenant_id = $1 AND id = $2")
        .bind(tenant)
        .bind(run)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        binary::size(&pool, tenant, reference.id).await.unwrap(),
        None
    );
}
