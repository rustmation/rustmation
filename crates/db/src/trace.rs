use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::types::Json;

use crate::{PgPool, Result, Uuid, queue::Claim};

#[derive(Debug, Deserialize, Serialize)]
pub struct Phase {
    pub phase: String,
    pub start_at: DateTime<Utc>,
    pub end_at: Option<DateTime<Utc>>,
    pub eligible_at: Option<DateTime<Utc>>,
}

pub struct Checkpoint<'a> {
    pub attempt: i32,
    pub phases: &'a [Phase],
    pub output_start: DateTime<Utc>,
    pub sent_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
pub struct Segment {
    pub sequence: i32,
    pub claim: i32,
    pub node_id: String,
    pub attempt: i32,
    pub phases: Json<Vec<Phase>>,
}

pub async fn append(
    pool: &PgPool,
    tenant: Uuid,
    claim: Claim,
    node: &str,
    attempt: i32,
    phases: &[Phase],
) -> Result<()> {
    sqlx::query(
        "WITH owner AS (
           SELECT tenant_id, id, attempts FROM runs
           WHERE tenant_id = $1 AND id = $2 AND attempts = $3
             AND trace_detail AND status IN ('running', 'waiting')
           FOR NO KEY UPDATE
         )
         SELECT rustmation_append_trace(tenant_id, id, attempts, $4, $5, $6, false)
         FROM owner",
    )
    .bind(tenant)
    .bind(claim.id)
    .bind(claim.attempt)
    .bind(node)
    .bind(attempt)
    .bind(Json(phases))
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn read(pool: &PgPool, tenant: Uuid, run: Uuid) -> Result<(Vec<Segment>, bool)> {
    let segments = sqlx::query_as(
        "SELECT sequence, claim, node_id, attempt, phases FROM run_trace_segments
         WHERE tenant_id = $1 AND run_id = $2 ORDER BY sequence",
    )
    .bind(tenant)
    .bind(run)
    .fetch_all(pool)
    .await?;
    let budget = sqlx::query_scalar(
        "SELECT allocated > 2000 FROM run_trace_budget WHERE tenant_id = $1 AND run_id = $2",
    )
    .bind(tenant)
    .bind(run)
    .fetch_optional(pool)
    .await?;
    Ok((segments, budget.unwrap_or(false)))
}
