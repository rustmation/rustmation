use rustmation_db::{PgPool, Uuid, workers};

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn worker_directory_tracks_processes_until_their_heartbeats_expire(pool: PgPool) {
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    workers::heartbeat(&pool, first, "runner", "0.4.0", Some("build-1"), "")
        .await
        .unwrap();
    workers::heartbeat(&pool, second, "runner", "0.5.0", None, "matching-key")
        .await
        .unwrap();
    let rows = workers::list(&pool).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|worker| worker.online));
    let worker = rows
        .iter()
        .find(|worker| worker.instance_id == first)
        .unwrap();
    assert_eq!(worker.version, "0.4.0");
    assert_eq!(worker.build_commit.as_deref(), Some("build-1"));
    assert_eq!(worker.credential_key_id.as_deref(), Some(""));
    let assert_counts = |online_workers, missing, mismatched, unreported| {
        let pool = &pool;
        async move {
            let counts = workers::online_credential_keys(pool, Some("matching-key"))
                .await
                .unwrap();
            assert_eq!(
                counts,
                workers::OnlineCredentialKeys {
                    online_workers,
                    missing,
                    mismatched,
                    unreported,
                }
            );
        }
    };
    assert_counts(2, 1, 0, 0).await;

    sqlx::query(
        "UPDATE worker_registrations SET last_seen_at = now() - interval '1 minute'
         WHERE instance_id = $1",
    )
    .bind(first)
    .execute(&pool)
    .await
    .unwrap();
    let rows = workers::list(&pool).await.unwrap();
    assert_eq!(rows[0].instance_id, second);
    assert!(rows[0].online);
    assert!(!rows[1].online);
    assert_counts(1, 0, 0, 0).await;

    workers::heartbeat(
        &pool,
        first,
        "runner",
        "0.4.0",
        Some("build-1"),
        "different-key",
    )
    .await
    .unwrap();
    assert!(workers::list(&pool).await.unwrap().iter().all(|w| w.online));
    assert_counts(2, 0, 1, 0).await;
    assert_eq!(
        workers::online_credential_keys(&pool, None)
            .await
            .unwrap()
            .mismatched,
        0
    );
    sqlx::query("UPDATE worker_registrations SET credential_key_id = NULL WHERE instance_id = $1")
        .bind(second)
        .execute(&pool)
        .await
        .unwrap();
    assert_counts(2, 0, 1, 1).await;
    workers::stop(&pool, second).await.unwrap();
    let rows = workers::list(&pool).await.unwrap();
    assert_eq!(rows[1].instance_id, second);
    assert!(!rows[1].online);
    assert_counts(1, 0, 1, 0).await;

    sqlx::query(
        "UPDATE worker_registrations SET last_seen_at = now() - interval '25 hours'
         WHERE instance_id = $1",
    )
    .bind(second)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(workers::list(&pool).await.unwrap().len(), 1);
    workers::prune(&pool).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM worker_registrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}
