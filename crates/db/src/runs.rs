//! Read side of runs for the API: run details, history, cancellation and
//! paged access to node outputs.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use rustmation_engine::FlowDefinition;
use rustmation_triggers::WebhookResponse;
use serde_json::Value;
use sqlx::types::Json;
use uuid::Uuid;

use crate::retention::{DataPolicy, FlowSettings};
use crate::{PgPool, Result, RunStatus};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RunSummary {
    pub id: Uuid,
    pub flow_id: Uuid,
    pub status: RunStatus,
    pub trigger: String,
    pub trigger_node: Option<String>,
    pub retry_of: Option<Uuid>,
    pub parent_run_id: Option<Uuid>,
    pub parent_flow_id: Option<Uuid>,
    pub parent_node_id: Option<String>,
    pub mode: String,
    pub data_policy: DataPolicy,
    pub error: Option<String>,
    pub attempts: i32,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub run_after: DateTime<Utc>,
    /// The run executed a definition that differs from the saved flow.
    pub draft: bool,
    pub awaiting_node: Option<String>,
    pub flow_version: Option<i64>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RunRow {
    #[sqlx(flatten)]
    pub summary: RunSummary,
    pub definition: Json<FlowDefinition>,
    pub settings: Json<FlowSettings>,
    pub variables: Json<Value>,
}

macro_rules! summary_columns {
    () => {
        "r.id, r.flow_id, r.status, r.trigger, r.trigger_node, r.retry_of, r.mode, r.data_policy, r.error, r.attempts,
         r.created_at, r.started_at, r.finished_at, r.run_after, r.awaiting_node,
         r.parent_run_id, r.parent_node_id, r.flow_version,
         (SELECT p.flow_id FROM runs p WHERE p.tenant_id = r.tenant_id AND p.id = r.parent_run_id) AS parent_flow_id,
         (r.flow_version IS NULL AND r.mode = 'manual' AND r.definition IS DISTINCT FROM f.definition) AS draft"
    };
}

pub async fn get(pool: &PgPool, tenant_id: Uuid, id: Uuid) -> Result<Option<RunRow>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        summary_columns!(),
        ", r.definition, r.settings, r.variables
          FROM runs r JOIN flows f ON f.tenant_id = r.tenant_id AND f.id = r.flow_id
         WHERE r.tenant_id = $1 AND r.id = $2"
    ))
    .bind(tenant_id)
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

/// Status only, for cheap polling.
pub async fn status(pool: &PgPool, tenant_id: Uuid, id: Uuid) -> Result<Option<RunSummary>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        summary_columns!(),
        "
          FROM runs r JOIN flows f ON f.tenant_id = r.tenant_id AND f.id = r.flow_id
         WHERE r.tenant_id = $1 AND r.id = $2"
    ))
    .bind(tenant_id)
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub async fn webhook_response(
    pool: &PgPool,
    tenant: Uuid,
    id: Uuid,
) -> Result<Option<(RunStatus, Option<Json<WebhookResponse>>)>> {
    Ok(
        sqlx::query_as("SELECT status, response FROM runs WHERE tenant_id = $1 AND id = $2")
            .bind(tenant)
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

/// Newest first. Returns the page and the total count.
pub async fn list(
    pool: &PgPool,
    tenant_id: Uuid,
    flow_id: Uuid,
    limit: i64,
    offset: i64,
) -> Result<(Vec<RunSummary>, i64)> {
    let rows = sqlx::query_as(concat!(
        "SELECT ",
        summary_columns!(),
        "
          FROM runs r JOIN flows f ON f.tenant_id = r.tenant_id AND f.id = r.flow_id
         WHERE r.tenant_id = $1 AND r.flow_id = $2
         ORDER BY r.created_at DESC LIMIT $3 OFFSET $4"
    ))
    .bind(tenant_id)
    .bind(flow_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;
    let total =
        sqlx::query_scalar("SELECT count(*) FROM runs WHERE tenant_id = $1 AND flow_id = $2")
            .bind(tenant_id)
            .bind(flow_id)
            .fetch_one(pool)
            .await?;
    Ok((rows, total))
}

pub async fn children(
    pool: &PgPool,
    tenant: Uuid,
    parent: Uuid,
    node: &str,
    limit: i64,
    offset: i64,
) -> Result<(Vec<RunSummary>, i64)> {
    let rows = sqlx::query_as(concat!(
        "SELECT ",
        summary_columns!(),
        " FROM runs r JOIN flows f ON f.tenant_id = r.tenant_id AND f.id = r.flow_id
           WHERE r.tenant_id = $1 AND r.parent_run_id = $2 AND r.parent_node_id = $3
           ORDER BY r.created_at, r.parent_ordinal, r.id LIMIT $4 OFFSET $5",
    ))
    .bind(tenant)
    .bind(parent)
    .bind(node)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;
    let total = sqlx::query_scalar(
        "SELECT count(*) FROM runs WHERE tenant_id = $1 AND parent_run_id = $2 AND parent_node_id = $3",
    ).bind(tenant).bind(parent).bind(node).fetch_one(pool).await?;
    Ok((rows, total))
}

/// Cancels a run: queued and waiting runs stop immediately, running ones
/// stop before their next node. Returns the new status, or `None` if the run
/// does not exist or already finished.
pub async fn request_cancel(pool: &PgPool, tenant_id: Uuid, id: Uuid) -> Result<Option<RunStatus>> {
    let mut tx = pool.begin().await?;
    // Take the parent's lock before snapshotting descendants. Starting a batch
    // uses the same lock, so it cannot enqueue children that escape cancellation.
    sqlx::query("SELECT id FROM runs WHERE tenant_id = $1 AND id = $2 FOR UPDATE")
        .bind(tenant_id)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let updated: Option<(RunStatus, Option<f64>)> = sqlx::query_as(
        "WITH RECURSIVE tree AS (
             SELECT id, status FROM runs WHERE tenant_id = $1 AND id = $2
               AND status IN ('queued', 'waiting', 'running')
             UNION ALL
             SELECT child.id, child.status FROM runs child JOIN tree p ON child.parent_run_id = p.id
              WHERE child.tenant_id = $1 AND child.awaited_by_parent
                AND child.status IN ('queued', 'waiting', 'running')
         ), updated AS (
         UPDATE runs SET
             cancel_requested = true,
             status = CASE WHEN status IN ('queued', 'waiting') THEN 'cancelled'::run_status ELSE status END,
             finished_at = CASE WHEN status IN ('queued', 'waiting') THEN now() ELSE finished_at END
         WHERE tenant_id = $1 AND id IN (SELECT id FROM tree) AND status IN ('queued', 'waiting', 'running')
          RETURNING id, status, extract(epoch FROM finished_at - created_at)::float8 AS elapsed
         )
         SELECT status, elapsed FROM updated WHERE id = $2",
    )
    .bind(tenant_id)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    if let Some((RunStatus::Cancelled, Some(seconds))) = updated {
        rustmation_observability::metrics::run_finished("cancelled", seconds);
    }
    Ok(updated.map(|(status, _)| status))
}

/// An active run is never deleted, including by an overlapping bulk request.
pub async fn delete(pool: &PgPool, tenant: Uuid, id: Uuid) -> Result<bool> {
    let deleted = sqlx::query(
        "DELETE FROM runs WHERE tenant_id = $1 AND id = $2
           AND status IN ('succeeded', 'failed', 'cancelled')",
    )
    .bind(tenant)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(deleted.rows_affected() != 0)
}

pub async fn delete_before(
    pool: &PgPool,
    tenant: Uuid,
    flow: Uuid,
    before: DateTime<Utc>,
) -> Result<u64> {
    let deleted = sqlx::query(
        "DELETE FROM runs WHERE tenant_id = $1 AND flow_id = $2 AND created_at < $3
           AND status IN ('succeeded', 'failed', 'cancelled')",
    )
    .bind(tenant)
    .bind(flow)
    .bind(before)
    .execute(pool)
    .await?;
    Ok(deleted.rows_affected())
}

pub struct OutputPage {
    pub offset: i64,
    pub limit: i64,
    pub max_item_bytes: Option<i32>,
}

/// A page of a node's output port. `None` if the port has no items.
pub async fn output_page(
    pool: &PgPool,
    tenant: Uuid,
    run_id: Uuid,
    node_id: &str,
    port: &str,
    page: OutputPage,
) -> Result<Option<(i64, Value)>> {
    let row: Option<(i32, Json<Value>)> = sqlx::query_as(
        "SELECT item_count,
                 (SELECT coalesce(jsonb_agg(
                     CASE WHEN $6::integer IS NOT NULL AND octet_length(e::text) > $6
                          THEN jsonb_build_object('truncated', true, 'serialized_bytes', octet_length(e::text))
                          ELSE e END ORDER BY i), '[]'::jsonb)
                 FROM jsonb_array_elements(items) WITH ORDINALITY AS t(e, i)
                 WHERE i > $4 AND i <= $4 + $5)
          FROM node_run_outputs WHERE tenant_id = $7 AND run_id = $1 AND node_id = $2 AND port = $3",
    )
    .bind(run_id)
    .bind(node_id)
    .bind(port)
    .bind(page.offset)
    .bind(page.limit)
    .bind(page.max_item_bytes)
    .bind(tenant)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(count, page)| (count as i64, page.0)))
}

/// Read a complete output port only if the stored bytes fit the pin budget.
pub async fn pin_output(
    pool: &PgPool,
    tenant: Uuid,
    run: Uuid,
    node: &str,
    port: &str,
) -> Result<Option<(i32, Option<Json<Value>>)>> {
    let limit = rustmation_engine::MAX_PIN_BYTES as i32;
    Ok(sqlx::query_as(
        "SELECT o.size_bytes, CASE WHEN o.size_bytes <= $5 THEN o.items END
            FROM node_run_outputs o
           WHERE o.tenant_id = $1 AND o.run_id = $2 AND o.node_id = $3 AND o.port = $4",
    )
    .bind(tenant)
    .bind(run)
    .bind(node)
    .bind(port)
    .bind(limit)
    .fetch_optional(pool)
    .await?)
}

/// Retrieve only explicitly named, completed nodes, with a fixed memory
/// budget. Prefer the main port, otherwise use the first populated port.
pub async fn expression_outputs(
    pool: &PgPool,
    tenant: Uuid,
    run: Uuid,
    ids: BTreeSet<String>,
) -> Result<BTreeMap<String, Vec<Value>>> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let rows: Vec<(String, Json<Vec<Value>>)> = sqlx::query_as(
        "WITH candidates AS (
             SELECT n.node_id, coalesce(o.port, '') AS port, coalesce(o.size_bytes, 0) AS bytes,
                    coalesce(o.item_count, 0) AS item_count
             FROM node_runs n LEFT JOIN LATERAL (
                 SELECT port, size_bytes, item_count FROM node_run_outputs
                  WHERE tenant_id = $3 AND run_id = $1 AND node_id = n.node_id
                 ORDER BY (port = 'main') DESC, port LIMIT 1
             ) o ON true
              WHERE n.tenant_id = $3 AND n.run_id = $1 AND n.node_id = ANY($2)
               AND (n.status = 'succeeded' OR (n.status = 'skipped' AND o.port IS NOT NULL))
             ORDER BY n.node_id LIMIT 16
         ), bounded AS (
             SELECT node_id, port, sum(bytes) OVER (ORDER BY node_id) AS used
             FROM candidates WHERE bytes <= 1048576 AND item_count <= 10000
         )
         SELECT b.node_id, coalesce(o.items, '[]'::jsonb)
         FROM bounded b LEFT JOIN node_run_outputs o
            ON o.tenant_id = $3 AND o.run_id = $1 AND o.node_id = b.node_id AND o.port = b.port
         WHERE b.used <= 1048576",
    )
    .bind(run)
    .bind(ids.into_iter().take(16).collect::<Vec<_>>())
    .bind(tenant)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(node, Json(items))| (node, items))
        .collect())
}

pub async fn preview_run_input(
    pool: &PgPool,
    tenant: Uuid,
    run: Uuid,
) -> Result<Option<Json<Value>>> {
    Ok(sqlx::query_scalar(
        "SELECT input FROM runs WHERE tenant_id = $1 AND id = $2 AND octet_length(input::text) <= 1048576",
    ).bind(tenant).bind(run).fetch_optional(pool).await?)
}

pub async fn preview_item(
    pool: &PgPool,
    tenant: Uuid,
    run: Uuid,
    node: &str,
    port: &str,
) -> Result<Option<Json<Value>>> {
    Ok(sqlx::query_scalar(
        "SELECT items->0 FROM node_run_outputs WHERE tenant_id = $4 AND run_id = $1 AND node_id = $2 AND port = $3
         AND octet_length((items->0)::text) <= 1048576",
    )
    .bind(run)
    .bind(node)
    .bind(port)
    .bind(tenant)
    .fetch_optional(pool)
    .await?)
}
