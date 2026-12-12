use chrono::{DateTime, Utc};
use sqlx::{PgExecutor, types::Json};
use wormation_engine::FlowDefinition;

use crate::{Result, RunStatus, Uuid, retention::FlowSettings};

#[derive(sqlx::FromRow)]
pub struct Published {
    pub id: Uuid,
    pub name: String,
    pub active: bool,
    pub version: i64,
    pub definition: Json<FlowDefinition>,
    pub settings: Json<FlowSettings>,
    pub last_run_id: Option<Uuid>,
    pub last_run_status: Option<RunStatus>,
    pub last_run_at: Option<DateTime<Utc>>,
    pub last_run_version: Option<i64>,
    pub last_start_at: Option<DateTime<Utc>>,
    pub recent_activity: bool,
}

pub async fn page(
    executor: impl PgExecutor<'_>,
    tenant: Uuid,
    after: Option<Uuid>,
    flow: Option<Uuid>,
    limit: i64,
) -> Result<Vec<Published>> {
    Ok(sqlx::query_as(
        "WITH page AS MATERIALIZED (
             SELECT id, enabled, published_version FROM flows
              WHERE tenant_id = $1 AND published_version IS NOT NULL AND ($2::uuid IS NULL OR id > $2)
                AND ($3::uuid IS NULL OR id = $3)
              ORDER BY id LIMIT $4
         )
         SELECT p.id, p.enabled AS active, v.name, v.version, v.definition, v.settings,
                r.id AS last_run_id, r.status AS last_run_status, r.created_at AS last_run_at,
                r.flow_version AS last_run_version, a.last_production_start AS last_start_at,
                coalesce(greatest(r.created_at, a.last_production_start) >= now() - interval '24 hours', false)
                    AS recent_activity
           FROM page p JOIN flow_versions v
             ON v.tenant_id = $1 AND v.flow_id = p.id AND v.version = p.published_version
           LEFT JOIN flow_activity a ON a.tenant_id = $1 AND a.flow_id = p.id
           LEFT JOIN LATERAL (
               SELECT id, status, created_at, flow_version FROM runs
                WHERE tenant_id = $1 AND flow_id = p.id AND mode = 'trigger'
                ORDER BY created_at DESC, id DESC LIMIT 1
           ) r ON true
          ORDER BY p.id",
    )
    .bind(tenant)
    .bind(after)
    .bind(flow)
    .bind(limit)
    .fetch_all(executor)
    .await?)
}

#[derive(sqlx::FromRow)]
pub struct Target {
    pub id: Uuid,
    pub name: String,
    pub active: bool,
    pub archived: bool,
    pub published: bool,
    pub subflow_trigger: bool,
    pub error_trigger: bool,
}

pub async fn targets(
    executor: impl PgExecutor<'_>,
    tenant: Uuid,
    ids: &[Uuid],
) -> Result<Vec<Target>> {
    Ok(sqlx::query_as(
        "SELECT f.id, coalesce(v.name, f.name) AS name, f.enabled AS active, f.archive_id IS NOT NULL AS archived,
                v.version IS NOT NULL AS published,
                coalesce(v.definition @? '$.nodes[*] ? (@.type == \"trigger.subflow\")', false) AS subflow_trigger,
                coalesce(v.definition @? '$.nodes[*] ? (@.type == \"trigger.error\")', false) AS error_trigger
           FROM flows f LEFT JOIN flow_versions v
             ON v.tenant_id = f.tenant_id AND v.flow_id = f.id AND v.version = f.published_version
           WHERE f.tenant_id = $1 AND f.id = ANY($2) AND f.package_name IS NULL",
    )
    .bind(tenant)
    .bind(ids)
    .fetch_all(executor)
    .await?)
}
