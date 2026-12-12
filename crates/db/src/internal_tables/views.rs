use std::collections::BTreeSet;

use serde_json::json;
use sqlx::types::Json;

use crate::{PgPool, Uuid, team};

use super::{
    Error, Filter, Result,
    catalog::{Lock, load, name},
    rows::check_filter,
    set_timeouts,
};

const VIEW_LIMIT: i64 = 50;
const FILTER_BYTES: usize = 16 * 1024;

#[derive(Debug, sqlx::FromRow)]
pub struct View {
    pub id: Uuid,
    pub name: String,
    pub filters: Json<Vec<Filter>>,
}

pub enum ViewEdit {
    Create { name: String, filters: Vec<Filter> },
    Delete { id: Uuid },
}

pub async fn list_views(pool: &PgPool, tenant: Uuid, table: Uuid) -> Result<Vec<View>> {
    let mut tx = pool.begin().await?;
    set_timeouts(&mut tx).await?;
    load(&mut tx, tenant, table, Lock::Read).await?;
    let views = sqlx::query_as(
        "SELECT id, name, filters FROM internal_table_views
         WHERE tenant_id = $1 AND table_id = $2 ORDER BY lower(name), id",
    )
    .bind(tenant)
    .bind(table)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(views)
}

pub async fn edit_view(
    pool: &PgPool,
    tenant: Uuid,
    actor: Option<Uuid>,
    table: Uuid,
    edit: ViewEdit,
) -> Result<Option<View>> {
    let mut tx = pool.begin().await?;
    set_timeouts(&mut tx).await?;
    // Serialize the per-table limit and keep referenced columns stable during validation.
    let schema = load(&mut tx, tenant, table, Lock::Write).await?;
    let (action, id, view) = match edit {
        ViewEdit::Create {
            name: input,
            filters,
        } => {
            let name = name(&input)?;
            if filters.is_empty() || filters.len() > schema.columns.len() {
                return Err(Error::Invalid(
                    "provide at least one filter and at most one per column".into(),
                ));
            }
            if serde_json::to_vec(&filters)
                .expect("filters serialize")
                .len()
                > FILTER_BYTES
            {
                return Err(Error::Limit(
                    "a saved view allows at most 16 KiB of filter data",
                ));
            }
            let mut columns = BTreeSet::new();
            for filter in &filters {
                if !columns.insert(filter.column) {
                    return Err(Error::Invalid(
                        "provide at most one filter per column".into(),
                    ));
                }
                check_filter(filter, &schema)?;
            }
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM internal_table_views WHERE tenant_id = $1 AND table_id = $2",
            )
            .bind(tenant)
            .bind(table)
            .fetch_one(&mut *tx)
            .await?;
            if count >= VIEW_LIMIT {
                return Err(Error::Limit("a table can have at most 50 saved views"));
            }
            let view: View = sqlx::query_as(
                "INSERT INTO internal_table_views (tenant_id, table_id, name, filters)
                 VALUES ($1, $2, $3, $4) RETURNING id, name, filters",
            )
            .bind(tenant)
            .bind(table)
            .bind(name)
            .bind(Json(filters))
            .fetch_one(&mut *tx)
            .await?;
            ("table.view.create", view.id, Some(view))
        }
        ViewEdit::Delete { id } => {
            sqlx::query_scalar::<_, Uuid>(
                "DELETE FROM internal_table_views WHERE tenant_id = $1 AND table_id = $2 AND id = $3
                 RETURNING id",
            )
            .bind(tenant)
            .bind(table)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::Missing("saved view"))?;
            ("table.view.delete", id, None)
        }
    };
    team::audit(
        &mut *tx,
        tenant,
        actor,
        action,
        Some(table),
        &json!({"view_id": id}),
    )
    .await?;
    tx.commit().await?;
    Ok(view)
}
