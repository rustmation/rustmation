use chrono::{DateTime, Utc};

use crate::{PgPool, Result, Uuid};

#[derive(sqlx::FromRow)]
pub struct Registration {
    pub instance_id: Uuid,
    pub worker_id: String,
    pub version: String,
    pub build_commit: Option<String>,
    pub last_seen_at: DateTime<Utc>,
    pub online: bool,
}

/// Upsert so a worker can register again after a temporary database outage.
pub async fn heartbeat(
    pool: &PgPool,
    instance_id: Uuid,
    worker_id: &str,
    version: &str,
    build_commit: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO worker_registrations (instance_id, worker_id, version, build_commit, last_seen_at)
         VALUES ($1, $2, $3, $4, now())
         ON CONFLICT (instance_id) DO UPDATE SET last_seen_at = EXCLUDED.last_seen_at",
    )
    .bind(instance_id)
    .bind(worker_id)
    .bind(version)
    .bind(build_commit)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn stop(pool: &PgPool, instance_id: Uuid) -> Result<()> {
    sqlx::query("UPDATE worker_registrations SET stopped = true WHERE instance_id = $1")
        .bind(instance_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// The directory is installation-wide. PostgreSQL determines liveness with the same clock
/// used to record heartbeats.
pub async fn list(pool: &PgPool) -> Result<Vec<Registration>> {
    Ok(sqlx::query_as(
        "SELECT instance_id, worker_id, version, build_commit, last_seen_at,
                NOT stopped AND last_seen_at >= now() - interval '30 seconds' AS online
         FROM worker_registrations
         WHERE last_seen_at >= now() - interval '24 hours'
         ORDER BY online DESC, worker_id, instance_id",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn prune(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "DELETE FROM worker_registrations WHERE last_seen_at < now() - interval '24 hours'",
    )
    .execute(pool)
    .await?;
    Ok(())
}
