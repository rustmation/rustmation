//! Execution data policies and bounded cleanup of completed runs.

use serde::{Deserialize, Serialize};

use crate::{PgPool, Result, RunStatus, Uuid, maintenance};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "execution_data_policy", rename_all = "snake_case")]
pub enum DataPolicy {
    Full,
    OnError,
    None,
}

impl DataPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::OnError => "on_error",
            Self::None => "none",
        }
    }

    pub fn outputs_discarded(self, status: RunStatus) -> bool {
        status.is_final()
            && (self == Self::None || (self == Self::OnError && status == RunStatus::Succeeded))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowSettings {
    /// Omit to use the tenant default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_policy: Option<DataPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_flow_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrent_runs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parallel_nodes: bool,
}

#[derive(Debug, Clone, Copy, sqlx::FromRow)]
pub struct TenantSettings {
    pub data_policy: DataPolicy,
    pub retention_days: i32,
    pub max_runs_per_flow: i32,
}

pub async fn tenant_settings(pool: &PgPool, tenant: Uuid) -> Result<Option<TenantSettings>> {
    Ok(sqlx::query_as(
        "SELECT coalesce(s.data_policy, 'on_error') AS data_policy,
                coalesce(s.retention_days, 14) AS retention_days,
                coalesce(s.max_runs_per_flow, 10000) AS max_runs_per_flow
         FROM tenants t LEFT JOIN tenant_settings s ON s.tenant_id = t.id
         WHERE t.id = $1",
    )
    .bind(tenant)
    .fetch_optional(pool)
    .await?)
}

pub async fn set_tenant_settings(
    pool: &PgPool,
    tenant: Uuid,
    data_policy: Option<DataPolicy>,
    retention_days: Option<i32>,
    max_runs_per_flow: Option<i32>,
) -> Result<TenantSettings> {
    Ok(sqlx::query_as(
        "INSERT INTO tenant_settings (tenant_id, data_policy, retention_days, max_runs_per_flow)
         VALUES ($1, coalesce($2, 'on_error'), coalesce($3, 14), coalesce($4, 10000))
         ON CONFLICT (tenant_id) DO UPDATE SET data_policy = coalesce($2, tenant_settings.data_policy),
              retention_days = coalesce($3, tenant_settings.retention_days),
              max_runs_per_flow = coalesce($4, tenant_settings.max_runs_per_flow)
         RETURNING data_policy, retention_days, max_runs_per_flow",
    )
    .bind(tenant)
    .bind(data_policy)
    .bind(retention_days)
    .bind(max_runs_per_flow)
    .fetch_one(pool)
    .await?)
}

pub const BATCH_SIZE: i64 = 1000;

/// One leader deletes a bounded batch ordered by terminal timestamp.
/// Recent completed runs count towards the cap; active runs never do.
pub async fn prune(pool: &PgPool) -> Result<Option<u64>> {
    let mut tx = pool.begin().await?;
    if !maintenance::try_lock(&mut tx, maintenance::Task::ExecutionRetention).await? {
        return Ok(None);
    }

    sqlx::query(
        "DELETE FROM webhook_listeners WHERE id IN (
        SELECT id FROM webhook_listeners WHERE expires_at < now()
        ORDER BY expires_at LIMIT $1 FOR UPDATE SKIP LOCKED
    )",
    )
    .bind(BATCH_SIZE)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE runs SET response = NULL WHERE id IN (
        SELECT id FROM runs WHERE response IS NOT NULL AND response_until < now()
        ORDER BY response_until LIMIT $1 FOR UPDATE SKIP LOCKED
    )",
    )
    .bind(BATCH_SIZE)
    .execute(&mut *tx)
    .await?;

    let deleted = sqlx::query(
        "WITH expired AS (
             SELECT old.tenant_id, old.id, old.finished_at, old.flow_id
             FROM tenants t LEFT JOIN tenant_settings s ON s.tenant_id = t.id
             CROSS JOIN LATERAL (
                 SELECT r.tenant_id, r.id, r.finished_at, r.flow_id FROM runs r
                 WHERE r.tenant_id = t.id
                   AND r.finished_at < now() - make_interval(days => coalesce(s.retention_days, 14))
                   AND r.status IN ('succeeded', 'failed', 'cancelled')
                 ORDER BY r.finished_at, r.id LIMIT $1
             ) old
             ORDER BY old.finished_at, old.id LIMIT $1
         ), overflow AS (
             SELECT old.tenant_id, old.id, old.finished_at, old.flow_id
             FROM flows f LEFT JOIN tenant_settings s ON s.tenant_id = f.tenant_id
             CROSS JOIN LATERAL (
                 SELECT r.created_at, r.id FROM runs r
                 WHERE r.tenant_id = f.tenant_id AND r.flow_id = f.id
                   AND r.status IN ('succeeded', 'failed', 'cancelled')
                 ORDER BY r.created_at DESC, r.id DESC
                 OFFSET coalesce(s.max_runs_per_flow, 10000) LIMIT 1
             ) boundary
             CROSS JOIN LATERAL (
                 SELECT r.tenant_id, r.id, r.finished_at, r.flow_id FROM runs r
                 WHERE r.tenant_id = f.tenant_id AND r.flow_id = f.id
                   AND r.status IN ('succeeded', 'failed', 'cancelled')
                   AND (r.created_at, r.id) <= (boundary.created_at, boundary.id)
                 ORDER BY r.finished_at, r.id LIMIT $1
             ) old
             ORDER BY old.finished_at, old.id LIMIT $1
         ), batch AS (
             SELECT * FROM expired UNION SELECT * FROM overflow
             ORDER BY finished_at, id LIMIT $1
         ), owners AS MATERIALIZED (
             -- Lock owners before their runs so deletion of a flow can cascade
             -- without deadlocking with the run-delete activity rollup.
             SELECT f.tenant_id, f.id FROM flows f
             JOIN (
                 SELECT DISTINCT tenant_id, flow_id FROM batch
             ) targets ON targets.tenant_id = f.tenant_id AND targets.flow_id = f.id
             ORDER BY f.tenant_id, f.id FOR KEY SHARE OF f SKIP LOCKED
         )
          DELETE FROM runs r USING batch b JOIN owners f ON f.tenant_id = b.tenant_id AND f.id = b.flow_id
          WHERE r.tenant_id = b.tenant_id AND r.id = b.id
            AND r.status IN ('succeeded', 'failed', 'cancelled')",
    )
    .bind(BATCH_SIZE)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(deleted.rows_affected()))
}
