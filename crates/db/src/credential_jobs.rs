use chrono::{DateTime, Utc};
use rustmation_ai::ModelPurpose;
use rustmation_credentials::{Address, SealedFields};
use sqlx::types::Json;

use crate::{PgPool, Result, Uuid};

#[derive(sqlx::FromRow)]
pub struct Job {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub credential_id: Uuid,
    pub kind: String,
    pub attempts: i32,
    pub redirect_uri: Option<String>,
    pub sealed_payload: Json<SealedFields>,
    model_list_embeddings: Option<bool>,
}

impl Job {
    pub fn credential(&self) -> Address {
        Address {
            tenant: self.tenant_id,
            credential: self.credential_id,
        }
    }

    pub fn payload(&self) -> Address {
        Address {
            tenant: self.tenant_id,
            credential: self.id,
        }
    }

    pub fn model_purpose(&self) -> Option<ModelPurpose> {
        self.model_list_embeddings.map(|embeddings| {
            if embeddings {
                ModelPurpose::Embedding
            } else {
                ModelPurpose::Chat
            }
        })
    }
}

#[derive(sqlx::FromRow)]
pub struct Status {
    pub status: String,
    pub error: Option<String>,
    pub models: Vec<String>,
}

pub async fn test(pool: &PgPool, address: Address, id: Uuid) -> Result<()> {
    queue(pool, address, id, "test", None).await
}

pub async fn models(
    pool: &PgPool,
    address: Address,
    id: Uuid,
    purpose: Option<ModelPurpose>,
) -> Result<()> {
    queue(pool, address, id, "models", purpose).await
}

async fn queue(
    pool: &PgPool,
    address: Address,
    id: Uuid,
    kind: &str,
    purpose: Option<ModelPurpose>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO credential_jobs (tenant_id, credential_id, id, kind, status, model_list_embeddings)
          VALUES ($1, $2, $3, $4, 'queued', $5)",
    )
    .bind(address.tenant)
    .bind(address.credential)
    .bind(id)
    .bind(kind)
    .bind(purpose.map(|purpose| purpose == ModelPurpose::Embedding))
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn begin_oauth(
    pool: &PgPool,
    address: Address,
    id: Uuid,
    digest: &[u8],
    redirect_uri: &str,
    payload: &SealedFields,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO credential_jobs (tenant_id, credential_id, id, kind, status, state_hash, redirect_uri, sealed_payload)
         VALUES ($1, $2, $3, 'oauth_exchange', 'awaiting_callback', $4, $5, $6)",
    ).bind(address.tenant).bind(address.credential).bind(id).bind(digest).bind(redirect_uri)
    .bind(Json(payload)).execute(pool).await?;
    Ok(())
}

/// Caller possesses the original unguessable OAuth state. Its hash is the
/// only identifier accepted at the anonymous callback endpoint.
pub async fn callback_address(pool: &PgPool, digest: &[u8]) -> Result<Option<Address>> {
    let found: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT tenant_id, id FROM credential_jobs
         WHERE state_hash = $1 AND status = 'awaiting_callback' AND expires_at > now()",
    )
    .bind(digest)
    .fetch_optional(pool)
    .await?;
    Ok(found.map(|(tenant, credential)| Address { tenant, credential }))
}

pub async fn callback(
    pool: &PgPool,
    address: Address,
    digest: &[u8],
    code: Option<SealedFields>,
) -> Result<bool> {
    let status = if code.is_some() { "queued" } else { "failed" };
    let done = sqlx::query(
        "UPDATE credential_jobs SET state_hash = NULL, status = $4,
                sealed_payload = CASE WHEN $5::jsonb IS NULL THEN '{}'::jsonb ELSE sealed_payload || $5 END,
                error = CASE WHEN $4 = 'failed' THEN 'authorization was declined' END,
                finished_at = CASE WHEN $4 = 'failed' THEN now() END
         WHERE tenant_id = $1 AND id = $2 AND state_hash = $3
           AND status = 'awaiting_callback' AND expires_at > now()",
    ).bind(address.tenant).bind(address.credential).bind(digest).bind(status).bind(code.map(Json))
    .execute(pool).await?;
    Ok(done.rows_affected() != 0)
}

pub async fn status(pool: &PgPool, tenant: Uuid, id: Uuid) -> Result<Option<Status>> {
    Ok(sqlx::query_as(
        "SELECT CASE WHEN status = 'awaiting_callback' AND expires_at <= now() THEN 'failed' ELSE status END AS status,
                 CASE WHEN status = 'awaiting_callback' AND expires_at <= now() THEN 'authorization expired' ELSE error END AS error,
                 models
         FROM credential_jobs WHERE tenant_id = $1 AND id = $2",
    ).bind(tenant).bind(id).fetch_optional(pool).await?)
}

pub async fn claim(pool: &PgPool) -> Result<Option<Job>> {
    sqlx::query(
        "UPDATE credential_jobs SET status = 'failed', error = 'credential worker stopped before completing the operation',
             sealed_payload = '{}', finished_at = now()
         WHERE status = 'running' AND started_at < now() - interval '90 seconds' AND attempts >= 3",
    ).execute(pool).await?;
    Ok(sqlx::query_as(
        "UPDATE credential_jobs SET status = 'running', attempts = attempts + 1, started_at = now()
         WHERE id = (
             SELECT id FROM credential_jobs
             WHERE status = 'queued' OR (status = 'running' AND started_at < now() - interval '90 seconds' AND attempts < 3)
             ORDER BY created_at, id FOR UPDATE SKIP LOCKED LIMIT 1
         )
          RETURNING id, tenant_id, credential_id, kind, attempts, redirect_uri, sealed_payload,
                    model_list_embeddings",
    ).fetch_optional(pool).await?)
}

pub async fn finish(pool: &PgPool, job: &Job, error: Option<&str>) -> Result<()> {
    sqlx::query(
        "UPDATE credential_jobs SET status = CASE WHEN $4::text IS NULL THEN 'succeeded' ELSE 'failed' END,
             error = $4, sealed_payload = '{}', finished_at = now()
         WHERE tenant_id = $1 AND id = $2 AND attempts = $3 AND status = 'running'",
    ).bind(job.tenant_id).bind(job.id).bind(job.attempts).bind(error).execute(pool).await?;
    Ok(())
}

pub async fn finish_models(pool: &PgPool, job: &Job, models: &[String]) -> Result<()> {
    sqlx::query(
        "UPDATE credential_jobs SET status = 'succeeded', models = $4, finished_at = now()
         WHERE tenant_id = $1 AND id = $2 AND attempts = $3 AND status = 'running' AND kind = 'models'",
    ).bind(job.tenant_id).bind(job.id).bind(job.attempts).bind(models).execute(pool).await?;
    Ok(())
}

/// Publish tokens and complete the job atomically. A stale claim cannot
/// publish, and a concurrent edit is never overwritten by the exchange.
pub async fn finish_oauth(
    pool: &PgPool,
    job: &Job,
    version: DateTime<Utc>,
    key_id: &str,
    fields: &SealedFields,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let updated = sqlx::query(
        "UPDATE credentials SET sealed_fields = (sealed_fields - 'refreshToken') || $5, updated_at = clock_timestamp()
         WHERE tenant_id = $1 AND id = $2 AND updated_at = $3 AND key_id = $4",
    ).bind(job.tenant_id).bind(job.credential_id).bind(version).bind(key_id)
    .bind(Json(fields)).execute(&mut *tx).await?;
    let completed = sqlx::query(
        "UPDATE credential_jobs SET status = CASE WHEN $4::text IS NULL THEN 'succeeded' ELSE 'failed' END,
                error = $4, sealed_payload = '{}', finished_at = now()
         WHERE tenant_id = $1 AND id = $2 AND attempts = $3 AND status = 'running'",
    ).bind(job.tenant_id).bind(job.id).bind(job.attempts)
    .bind((updated.rows_affected() == 0).then_some("credential changed during authorization; retry the operation"))
    .execute(&mut *tx).await?;
    if completed.rows_affected() != 0 {
        tx.commit().await?;
    }
    Ok(())
}

/// Bound the lifetime of spent job records and sealed, unused PKCE state.
pub async fn prune(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "DELETE FROM credential_jobs j USING (
             SELECT tenant_id, id FROM credential_jobs
             WHERE (status = 'awaiting_callback' AND expires_at < now() - interval '1 hour')
                OR finished_at < now() - interval '1 day'
             ORDER BY expires_at LIMIT 1000 FOR UPDATE SKIP LOCKED
         ) old WHERE j.tenant_id = old.tenant_id AND j.id = old.id",
    )
    .execute(pool)
    .await?;
    Ok(())
}
