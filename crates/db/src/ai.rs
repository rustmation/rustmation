use chrono::{DateTime, Utc};
use rustmation_ai::{Message, Step, Usage, VectorInput, VectorMatch};
use serde_json::Value;
use sqlx::{PgExecutor, types::Json};

use crate::{PgPool, Result, Uuid, queue::Claim};

pub async fn within_budget(pool: &PgPool, tenant: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((
             SELECT s.ai_token_budget > coalesce(u.input_tokens + u.output_tokens, 0)
               FROM tenant_settings s LEFT JOIN ai_usage_monthly u
                 ON u.tenant_id = s.tenant_id AND u.month = date_trunc('month', now() AT TIME ZONE 'UTC')::date
              WHERE s.tenant_id = $1
         ), true)",
    ).bind(tenant).fetch_one(pool).await?)
}

pub async fn record_usage<'e>(
    pool: impl PgExecutor<'e>,
    tenant: Uuid,
    claim: Claim,
    node: &str,
    usage: &Usage,
) -> Result<bool> {
    if usage.model.is_empty() {
        return Ok(false);
    }
    let updated = sqlx::query(
        "WITH recorded AS (
             UPDATE node_runs n SET usage = jsonb_build_object(
                 'model', $5::text,
                 'input_tokens', coalesce((n.usage->>'input_tokens')::numeric, 0) + $6::bigint,
                 'output_tokens', coalesce((n.usage->>'output_tokens')::numeric, 0) + $7::bigint,
                 'cost_micros', CASE WHEN $8::bigint IS NULL AND n.usage->>'cost_micros' IS NULL THEN NULL
                                    ELSE coalesce((n.usage->>'cost_micros')::numeric, 0) + coalesce($8, 0) END
             )
             FROM runs r
             WHERE r.tenant_id = $1 AND r.id = $2 AND r.status = 'running' AND r.attempts = $3
                AND n.tenant_id = $1 AND n.run_id = r.id AND n.node_id = $4
             RETURNING r.tenant_id
         )
         INSERT INTO ai_usage_monthly (tenant_id, month, input_tokens, output_tokens, cost_micros)
         SELECT tenant_id, date_trunc('month', now() AT TIME ZONE 'UTC')::date, $6, $7, coalesce($8, 0) FROM recorded
         ON CONFLICT (tenant_id, month) DO UPDATE SET
           input_tokens = ai_usage_monthly.input_tokens + excluded.input_tokens,
           output_tokens = ai_usage_monthly.output_tokens + excluded.output_tokens,
           cost_micros = ai_usage_monthly.cost_micros + excluded.cost_micros",
    )
    .bind(tenant).bind(claim.id).bind(claim.attempt).bind(node).bind(&usage.model)
    .bind(as_db_int(usage.input_tokens)).bind(as_db_int(usage.output_tokens))
    .bind(usage.cost_micros.map(as_db_int)).execute(pool).await?;
    Ok(updated.rows_affected() != 0)
}

pub(crate) fn as_db_int(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[derive(Clone, Copy)]
pub struct Agent<'a> {
    pub tenant: Uuid,
    pub flow: Uuid,
    pub claim: Claim,
    pub node: &'a str,
    pub attempt: i32,
}

impl Agent<'_> {
    pub async fn steps(&self, pool: &PgPool, item: i32) -> Result<Vec<Step>> {
        let rows: Vec<Json<Step>> = sqlx::query_scalar(
            "SELECT step FROM agent_steps WHERE tenant_id = $1 AND run_id = $2 AND node_id = $3
               AND attempt = $4 AND item_index = $5 ORDER BY ordinal LIMIT 200",
        )
        .bind(self.tenant)
        .bind(self.claim.id)
        .bind(self.node)
        .bind(self.attempt)
        .bind(item)
        .fetch_all(pool)
        .await?;
        Ok(rows.into_iter().map(|Json(step)| step).collect())
    }

    pub async fn append(
        &self,
        pool: &PgPool,
        item: i32,
        ordinal: i32,
        step: &Step,
    ) -> Result<bool> {
        let mut tx = pool.begin().await?;
        sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM runs WHERE tenant_id = $1 AND id = $2
               AND status = 'running' AND attempts = $3 FOR UPDATE",
        )
        .bind(self.tenant)
        .bind(self.claim.id)
        .bind(self.claim.attempt)
        .fetch_one(&mut *tx)
        .await?;
        let result = sqlx::query(
            "INSERT INTO agent_steps (tenant_id, run_id, node_id, attempt, item_index, ordinal, step)
             VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING",
        ).bind(self.tenant).bind(self.claim.id).bind(self.node).bind(self.attempt)
        .bind(item).bind(ordinal).bind(Json(step)).execute(&mut *tx).await?;
        sqlx::query("UPDATE runs SET has_agent_steps = true WHERE tenant_id = $1 AND id = $2 AND NOT has_agent_steps")
            .bind(self.tenant).bind(self.claim.id).execute(&mut *tx).await?;
        let recorded =
            if let Some(usage) = step.usage.as_ref().filter(|_| result.rows_affected() != 0) {
                record_usage(&mut *tx, self.tenant, self.claim, self.node, usage).await?
            } else {
                false
            };
        tx.commit().await?;
        Ok(recorded)
    }

    pub async fn memory(&self, pool: &PgPool, session: &str) -> Result<Vec<Message>> {
        let mut rows: Vec<Json<Vec<Message>>> = sqlx::query_scalar(
            "SELECT messages FROM ai_memory
              WHERE tenant_id = $1 AND flow_id = $2 AND node_id = $3 AND session_key = $4
              ORDER BY id DESC LIMIT 10",
        )
        .bind(self.tenant)
        .bind(self.flow)
        .bind(self.node)
        .bind(session)
        .fetch_all(pool)
        .await?;
        rows.reverse();
        Ok(rows
            .into_iter()
            .flat_map(|Json(messages)| messages)
            .collect())
    }

    pub async fn remember(
        &self,
        pool: &PgPool,
        session: &str,
        item: i32,
        messages: &[Message],
    ) -> Result<()> {
        let mut tx = pool.begin().await?;
        sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM runs WHERE tenant_id = $1 AND id = $2
               AND status = 'running' AND attempts = $3 FOR SHARE",
        )
        .bind(self.tenant)
        .bind(self.claim.id)
        .bind(self.claim.attempt)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO ai_memory (tenant_id, flow_id, node_id, session_key, run_id, item_index, messages)
             VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant).bind(self.flow).bind(self.node).bind(session).bind(self.claim.id)
        .bind(item).bind(Json(messages)).execute(&mut *tx).await?;
        sqlx::query(
            "DELETE FROM ai_memory WHERE tenant_id = $1 AND flow_id = $2 AND node_id = $3 AND session_key = $4
              AND id < (SELECT id FROM ai_memory WHERE tenant_id = $1 AND flow_id = $2 AND node_id = $3 AND session_key = $4
                        ORDER BY id DESC OFFSET 9 LIMIT 1)",
        ).bind(self.tenant).bind(self.flow).bind(self.node).bind(session).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
pub struct TraceStep {
    pub attempt: i32,
    pub item_index: i32,
    pub ordinal: i32,
    pub step: Json<Step>,
    pub recorded_at: DateTime<Utc>,
}

pub async fn trace(
    pool: &PgPool,
    tenant: Uuid,
    run: Uuid,
    node: &str,
    limit: i64,
    offset: i64,
) -> Result<(Vec<TraceStep>, i64)> {
    let rows = sqlx::query_as(
        "SELECT attempt, item_index, ordinal, step, recorded_at FROM agent_steps
           WHERE tenant_id = $1 AND run_id = $2 AND node_id = $3
           ORDER BY attempt, item_index, ordinal LIMIT $4 OFFSET $5",
    )
    .bind(tenant)
    .bind(run)
    .bind(node)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;
    let total = sqlx::query_scalar(
        "SELECT count(*) FROM agent_steps WHERE tenant_id = $1 AND run_id = $2 AND node_id = $3",
    )
    .bind(tenant)
    .bind(run)
    .bind(node)
    .fetch_one(pool)
    .await?;
    Ok((rows, total))
}

pub async fn upsert_vectors(
    pool: &PgPool,
    scope: Agent<'_>,
    collection: &str,
    inputs: &[VectorInput],
) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM runs WHERE tenant_id = $1 AND id = $2
           AND status = 'running' AND attempts = $3 FOR SHARE",
    )
    .bind(scope.tenant)
    .bind(scope.claim.id)
    .bind(scope.claim.attempt)
    .fetch_one(&mut *tx)
    .await?;
    for vector in inputs {
        sqlx::query(
            "INSERT INTO ai_vectors (tenant_id, collection, id, embedding, metadata)
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT (tenant_id, collection, id)
             DO UPDATE SET embedding = excluded.embedding, metadata = excluded.metadata",
        )
        .bind(scope.tenant)
        .bind(collection)
        .bind(&vector.id)
        .bind(&vector.embedding)
        .bind(Json(&vector.metadata))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn find_vectors(
    pool: &PgPool,
    tenant: Uuid,
    collection: &str,
    embedding: &[f32],
    filter: &Value,
    limit: u32,
) -> Result<Vec<VectorMatch>> {
    let rows: Vec<(String, Json<Value>, f64)> = sqlx::query_as(
        "SELECT id, metadata, embedding::vector <=> $3::real[]::vector AS distance
           FROM ai_vectors WHERE tenant_id = $1 AND collection = $2
             AND cardinality(embedding) = cardinality($3) AND metadata @> $4
           ORDER BY distance, id LIMIT $5",
    )
    .bind(tenant)
    .bind(collection)
    .bind(embedding)
    .bind(Json(filter))
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, Json(metadata), distance)| VectorMatch {
            id,
            metadata,
            distance,
        })
        .collect())
}
