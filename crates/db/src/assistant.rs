use rustmation_ai::Usage;
use serde_json::Value;
use sqlx::types::Json;

use crate::{PgPool, Result, Uuid, ai::as_db_int};

#[derive(Default, sqlx::FromRow)]
pub struct Settings {
    pub credential_id: Option<Uuid>,
    pub model: String,
    pub include_run_data: bool,
}

pub async fn settings(pool: &PgPool, tenant: Uuid) -> Result<Settings> {
    Ok(sqlx::query_as(
        "SELECT credential_id, model, include_run_data FROM assistant_settings WHERE tenant_id = $1",
    ).bind(tenant).fetch_optional(pool).await?.unwrap_or_default())
}

pub async fn save_settings(pool: &PgPool, tenant: Uuid, settings: &Settings) -> Result<()> {
    sqlx::query(
        "INSERT INTO assistant_settings (tenant_id, credential_id, model, include_run_data)
         VALUES ($1, $2, $3, $4) ON CONFLICT (tenant_id) DO UPDATE
         SET credential_id = excluded.credential_id, model = excluded.model, include_run_data = excluded.include_run_data",
    ).bind(tenant).bind(settings.credential_id).bind(&settings.model).bind(settings.include_run_data)
    .execute(pool).await?;
    Ok(())
}

pub struct Submit<'a> {
    pub tenant: Uuid,
    pub user: Uuid,
    pub flow: Uuid,
    pub credential: Uuid,
    pub model: &'a str,
    pub draft_hash: &'a [u8],
    pub allow_patch: bool,
    pub prompt: &'a str,
}

pub async fn submit(pool: &PgPool, input: Submit<'_>) -> Result<Option<Uuid>> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text, 810033))")
        .bind(input.tenant)
        .execute(&mut *tx)
        .await?;
    let id = sqlx::query_scalar(
        "INSERT INTO assistant_jobs (tenant_id, user_id, flow_id, credential_id, model, draft_hash, prompt, allow_patch)
         SELECT $1, $2, $3, $4, $5, $6, $7, $8
         WHERE (SELECT count(*) FROM assistant_jobs WHERE tenant_id = $1 AND status IN ('queued', 'running')) < 4
         RETURNING id",
    ).bind(input.tenant).bind(input.user).bind(input.flow).bind(input.credential)
    .bind(input.model).bind(input.draft_hash).bind(input.prompt).bind(input.allow_patch)
    .fetch_optional(&mut *tx).await?;
    tx.commit().await?;
    Ok(id)
}

#[derive(sqlx::FromRow)]
pub struct Job {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub credential_id: Uuid,
    pub model: String,
    pub prompt: String,
    pub attempts: i32,
    pub allow_patch: bool,
}

pub async fn claim(pool: &PgPool) -> Result<Option<Job>> {
    Ok(sqlx::query_as(
        "UPDATE assistant_jobs SET status = 'running', attempts = attempts + 1, started_at = now()
         WHERE id = (
             SELECT id FROM assistant_jobs WHERE created_at > now() - interval '5 minutes'
               AND (status = 'queued' OR (status = 'running' AND started_at < now() - interval '75 seconds' AND attempts < 2))
              ORDER BY created_at, id FOR UPDATE SKIP LOCKED LIMIT 1
         )
         RETURNING id, tenant_id, credential_id, model, prompt, attempts, allow_patch",
    ).fetch_optional(pool).await?)
}

pub async fn complete(pool: &PgPool, job: &Job, value: &Value, usage: &Usage) -> Result<bool> {
    Ok(sqlx::query(
        "WITH finished AS (
             UPDATE assistant_jobs SET status = 'succeeded', prompt = '', result = $4, finished_at = now()
              WHERE tenant_id = $1 AND id = $2 AND attempts = $3 AND status = 'running'
              RETURNING tenant_id
         )
         INSERT INTO ai_usage_monthly (tenant_id, month, input_tokens, output_tokens, cost_micros)
         SELECT tenant_id, date_trunc('month', now() AT TIME ZONE 'UTC')::date, $5, $6, $7 FROM finished
         ON CONFLICT (tenant_id, month) DO UPDATE SET
           input_tokens = ai_usage_monthly.input_tokens + excluded.input_tokens,
           output_tokens = ai_usage_monthly.output_tokens + excluded.output_tokens,
           cost_micros = ai_usage_monthly.cost_micros + excluded.cost_micros",
    ).bind(job.tenant_id).bind(job.id).bind(job.attempts).bind(Json(value))
    .bind(as_db_int(usage.input_tokens)).bind(as_db_int(usage.output_tokens))
    .bind(as_db_int(usage.cost_micros.unwrap_or_default()))
    .execute(pool).await?.rows_affected() != 0)
}

pub async fn fail(pool: &PgPool, job: &Job, error: &str) -> Result<()> {
    sqlx::query(
        "UPDATE assistant_jobs SET status = 'failed', prompt = '', error = $4, finished_at = now()
          WHERE tenant_id = $1 AND id = $2 AND attempts = $3 AND status = 'running'",
    )
    .bind(job.tenant_id)
    .bind(job.id)
    .bind(job.attempts)
    .bind(error)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
pub struct Status {
    pub status: String,
    pub flow_id: Uuid,
    pub draft_hash: Vec<u8>,
    pub result: Option<Json<Value>>,
    pub error: Option<String>,
}

pub async fn status(pool: &PgPool, tenant: Uuid, user: Uuid, id: Uuid) -> Result<Option<Status>> {
    Ok(sqlx::query_as(
        "SELECT status, flow_id, draft_hash, result, error FROM assistant_jobs
         WHERE tenant_id = $1 AND user_id = $2 AND id = $3",
    )
    .bind(tenant)
    .bind(user)
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub async fn prune(pool: &PgPool) -> Result<()> {
    sqlx::query(
        "UPDATE assistant_jobs SET status = 'failed', prompt = '', error = 'assistant request expired', finished_at = now()
         WHERE status IN ('queued', 'running')
           AND (created_at <= now() - interval '5 minutes'
                OR (attempts >= 2 AND started_at < now() - interval '75 seconds'))",
    ).execute(pool).await?;
    sqlx::query(
        "DELETE FROM assistant_jobs WHERE id IN (
            SELECT id FROM assistant_jobs WHERE finished_at < now() - interval '1 day'
             ORDER BY finished_at LIMIT 1000 FOR UPDATE SKIP LOCKED
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}
