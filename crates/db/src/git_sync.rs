use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction, types::Json};

use crate::{PgPool, Result, Uuid};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Synced {
    pub digest: String,
    pub version: i64,
}

pub type Baseline = BTreeMap<Uuid, Synced>;

#[derive(sqlx::FromRow)]
pub struct Config {
    pub tenant_id: Uuid,
    pub repository_url: String,
    pub branch: String,
    pub credential_id: Uuid,
    pub environment: String,
    pub push_on_publish: bool,
    pub baseline: Json<Baseline>,
}

pub async fn config(pool: &PgPool, tenant: Uuid) -> Result<Option<Config>> {
    Ok(sqlx::query_as(
        "SELECT tenant_id, repository_url, branch, credential_id, environment, push_on_publish, baseline
         FROM git_sync_config WHERE tenant_id = $1",
    ).bind(tenant).fetch_optional(pool).await?)
}

pub async fn configure(pool: &PgPool, config: Config) -> Result<bool> {
    let updated = sqlx::query(
        "INSERT INTO git_sync_config (tenant_id, repository_url, branch, credential_id, environment, push_on_publish)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (tenant_id) DO UPDATE SET repository_url = $2, branch = $3, credential_id = $4,
           environment = $5, push_on_publish = $6,
           baseline = CASE WHEN (git_sync_config.repository_url, git_sync_config.branch) = ($2, $3)
                           THEN git_sync_config.baseline ELSE '{}'::jsonb END
         WHERE NOT EXISTS (SELECT 1 FROM git_sync_jobs WHERE tenant_id = $1 AND status IN ('queued','running'))",
    )
    .bind(config.tenant_id).bind(config.repository_url).bind(config.branch)
    .bind(config.credential_id).bind(config.environment).bind(config.push_on_publish)
    .execute(pool).await?;
    Ok(updated.rows_affected() != 0)
}

pub async fn enqueue<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    tenant: Uuid,
    actor: Option<Uuid>,
    direction: &str,
    automatic: bool,
) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar(
        "INSERT INTO git_sync_jobs (tenant_id, actor_id, direction)
         SELECT tenant_id, $2, $3 FROM git_sync_config WHERE tenant_id = $1 AND (NOT $4 OR push_on_publish)
         ON CONFLICT (tenant_id, direction) WHERE status = 'queued'
         DO UPDATE SET direction = EXCLUDED.direction RETURNING id",
    ).bind(tenant).bind(actor).bind(direction).bind(automatic).fetch_optional(executor).await?)
}

#[derive(sqlx::FromRow)]
pub struct Job {
    pub id: Uuid,
    pub direction: String,
    pub status: String,
    pub result: Option<String>,
}

pub async fn status(pool: &PgPool, tenant: Uuid, job: Option<Uuid>) -> Result<Option<Job>> {
    Ok(sqlx::query_as(
        "SELECT id, direction, status, result FROM git_sync_jobs
         WHERE tenant_id = $1 AND ($2::uuid IS NULL OR id = $2) ORDER BY created_at DESC, id LIMIT 1",
    ).bind(tenant).bind(job).fetch_optional(pool).await?)
}

#[derive(sqlx::FromRow)]
pub struct Claim {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub actor_id: Option<Uuid>,
    pub direction: String,
    pub lease: Uuid,
}

pub async fn claim(pool: &PgPool) -> Result<Option<Claim>> {
    // A tenant's configuration row serializes claims across worker replicas.
    let mut tx = pool.begin().await?;
    let tenant: Option<Uuid> = sqlx::query_scalar(
        "SELECT c.tenant_id FROM git_sync_config c
         WHERE EXISTS (SELECT 1 FROM git_sync_jobs j WHERE j.tenant_id = c.tenant_id
                        AND (j.status = 'queued' OR (j.status = 'running' AND j.lease_until < now())))
           AND NOT EXISTS (SELECT 1 FROM git_sync_jobs j WHERE j.tenant_id = c.tenant_id
                           AND j.status = 'running' AND j.lease_until >= now())
         ORDER BY c.tenant_id FOR UPDATE OF c SKIP LOCKED LIMIT 1",
    ).fetch_optional(&mut *tx).await?;
    let Some(tenant) = tenant else {
        return Ok(None);
    };
    let job = sqlx::query_as(
        "UPDATE git_sync_jobs SET status = 'running', lease = gen_random_uuid(), lease_until = now() + interval '5 minutes'
         WHERE id = (SELECT id FROM git_sync_jobs WHERE tenant_id = $1
           AND (status = 'queued' OR (status = 'running' AND lease_until < now()))
           ORDER BY (status = 'running') DESC, created_at, id LIMIT 1 FOR UPDATE SKIP LOCKED)
         RETURNING id, tenant_id, actor_id, direction, lease",
    ).bind(tenant).fetch_optional(&mut *tx).await?;
    tx.commit().await?;
    Ok(job)
}

pub async fn finish(
    tx: &mut Transaction<'_, Postgres>,
    claim: &Claim,
    message: &str,
    baseline: Option<Baseline>,
) -> Result<bool> {
    sqlx::query("SELECT tenant_id FROM git_sync_config WHERE tenant_id = $1 FOR NO KEY UPDATE")
        .bind(claim.tenant_id)
        .fetch_optional(&mut **tx)
        .await?;
    let updated = sqlx::query(
        "UPDATE git_sync_jobs SET status = $4, result = $5, finished_at = now()
         WHERE tenant_id = $1 AND id = $2 AND lease = $3 AND lease_until >= now() AND status = 'running'",
    ).bind(claim.tenant_id).bind(claim.id).bind(claim.lease)
        .bind(if baseline.is_some() { "succeeded" } else { "failed" }).bind(message)
        .execute(&mut **tx).await?;
    if updated.rows_affected() == 0 {
        return Ok(false);
    }
    if let Some(baseline) = baseline {
        sqlx::query("UPDATE git_sync_config SET baseline = $2 WHERE tenant_id = $1")
            .bind(claim.tenant_id)
            .bind(Json(baseline))
            .execute(&mut **tx)
            .await?;
    }
    Ok(true)
}

pub async fn prune(pool: &PgPool) -> Result<()> {
    sqlx::query("DELETE FROM git_sync_jobs WHERE finished_at < now() - interval '30 days'")
        .execute(pool)
        .await?;
    Ok(())
}
