use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{Postgres, Transaction, types::Json};
use wormation_engine::FlowDefinition;

use crate::{PgPool, Result, Uuid, retention::FlowSettings};

/// Publish and purge share this lock so that a publication cannot add a
/// reference between the final dependency check and deletion.
pub async fn lock_published_dependencies(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
) -> Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('wormation.workflow_archive:' || $1::uuid::text, 0))")
        .bind(tenant)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub async fn set_archived(
    pool: &PgPool,
    tenant: Uuid,
    flow: Uuid,
    actor: Option<Uuid>,
    archived: bool,
) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let existing: Option<bool> = sqlx::query_scalar(
        "SELECT archive_id IS NOT NULL FROM flows
         WHERE tenant_id = $1 AND id = $2 AND package_name IS NULL FOR NO KEY UPDATE",
    )
    .bind(tenant)
    .bind(flow)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(existing) = existing else {
        return Ok(false);
    };
    if existing != archived {
        sqlx::query(
            "UPDATE flows SET enabled = false,
                    archive_id = CASE WHEN $3 THEN gen_random_uuid() END,
                    archived_at = CASE WHEN $3 THEN clock_timestamp() END,
                    updated_at = greatest(clock_timestamp(), updated_at + interval '1 microsecond')
             WHERE tenant_id = $1 AND id = $2",
        )
        .bind(tenant)
        .bind(flow)
        .bind(archived)
        .execute(&mut *tx)
        .await?;
        if archived {
            crate::triggers::replace(&mut tx, tenant, flow, &[]).await?;
        }
        crate::team::audit(
            &mut *tx,
            tenant,
            actor,
            if archived {
                "flow.archive"
            } else {
                "flow.restore"
            },
            Some(flow),
            &serde_json::Value::Null,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(true)
}

#[derive(sqlx::FromRow, Serialize)]
pub struct Archived {
    pub id: Uuid,
    pub name: String,
    pub archive_id: Uuid,
    pub archived_at: DateTime<Utc>,
    pub unfinished_runs: bool,
}

pub async fn page(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    after: Option<Uuid>,
    limit: i64,
) -> Result<Vec<Archived>> {
    Ok(sqlx::query_as(
        "SELECT f.id, left(f.name, 200) AS name, f.archive_id, f.archived_at,
                EXISTS (SELECT 1 FROM runs r WHERE r.tenant_id = $1 AND r.flow_id = f.id
                         AND r.status IN ('queued', 'running', 'waiting')) AS unfinished_runs
         FROM flows f
         WHERE f.tenant_id = $1 AND f.archive_id IS NOT NULL AND ($2::uuid IS NULL OR f.id > $2)
         ORDER BY f.id LIMIT $3",
    )
    .bind(tenant)
    .bind(after)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await?)
}

#[derive(sqlx::FromRow)]
pub struct PublishedGraph {
    pub id: Uuid,
    pub name: String,
    pub definition: Json<FlowDefinition>,
    pub settings: Json<FlowSettings>,
}

pub async fn published_graphs(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    after: Option<Uuid>,
) -> Result<Vec<PublishedGraph>> {
    Ok(sqlx::query_as(
        "SELECT f.id, v.name, v.definition, v.settings FROM flows f JOIN flow_versions v
           ON v.tenant_id = f.tenant_id AND v.flow_id = f.id AND v.version = f.published_version
         WHERE f.tenant_id = $1 AND ($2::uuid IS NULL OR f.id > $2)
         ORDER BY f.id LIMIT 12",
    )
    .bind(tenant)
    .bind(after)
    .fetch_all(&mut **tx)
    .await?)
}

pub async fn endpoint_dependencies(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    ids: &[Uuid],
) -> Result<Vec<(Uuid, i64, Vec<String>)>> {
    Ok(sqlx::query_as(
        "SELECT target.id, count(*), (array_agg(left(e.name, 200) ORDER BY e.id))[1:5]
         FROM unnest($2::uuid[]) target(id) JOIN mcp_workflow_endpoints e
           ON e.tenant_id = $1 AND e.published CROSS JOIN LATERAL jsonb_array_elements(e.tools) tool
         WHERE tool->>'flow' = target.id::text GROUP BY target.id",
    )
    .bind(tenant)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await?)
}

pub async fn lock_archived(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    ids: &[Uuid],
) -> Result<Vec<(Uuid, Uuid)>> {
    Ok(sqlx::query_as(
        "SELECT id, archive_id FROM flows WHERE tenant_id = $1 AND id = ANY($2)
         AND archive_id IS NOT NULL ORDER BY id FOR UPDATE",
    )
    .bind(tenant)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await?)
}

pub async fn has_unfinished_runs(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    flow: Uuid,
) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM runs WHERE tenant_id = $1 AND flow_id = $2
                         AND status IN ('queued', 'running', 'waiting'))",
    )
    .bind(tenant)
    .bind(flow)
    .fetch_one(&mut **tx)
    .await?)
}

pub async fn purge_locked(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    flow: Uuid,
    archive_id: Uuid,
    actor: Option<Uuid>,
) -> Result<()> {
    sqlx::query("DELETE FROM flows WHERE tenant_id = $1 AND id = $2 AND archive_id = $3")
        .bind(tenant)
        .bind(flow)
        .bind(archive_id)
        .execute(&mut **tx)
        .await?;
    crate::team::audit(
        &mut **tx,
        tenant,
        actor,
        "flow.purge",
        Some(flow),
        &serde_json::Value::Null,
    )
    .await?;
    Ok(())
}
