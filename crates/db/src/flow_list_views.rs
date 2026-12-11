use crate::{PgPool, Result, Uuid};

#[derive(sqlx::FromRow)]
pub struct View {
    pub id: Uuid,
    pub name: Option<String>,
    pub state: Vec<u8>,
}

pub async fn list(pool: &PgPool, tenant: Uuid, user: Uuid) -> Result<Vec<View>> {
    Ok(sqlx::query_as(
        "SELECT id, name, state FROM flow_list_views
         WHERE tenant_id = $1 AND user_id = $2 ORDER BY lower(name) NULLS FIRST, name",
    )
    .bind(tenant)
    .bind(user)
    .fetch_all(pool)
    .await?)
}

pub async fn remember(pool: &PgPool, tenant: Uuid, user: Uuid, state: &[u8]) -> Result<()> {
    sqlx::query(
        "INSERT INTO flow_list_views (tenant_id, user_id, state) VALUES ($1, $2, $3)
         ON CONFLICT (tenant_id, user_id, name) DO UPDATE SET state = excluded.state
         WHERE flow_list_views.state IS DISTINCT FROM excluded.state",
    )
    .bind(tenant)
    .bind(user)
    .bind(state)
    .execute(pool)
    .await?;
    Ok(())
}

pub const SAVED_VIEW_LIMIT: i64 = 50;

pub async fn create(
    pool: &PgPool,
    tenant: Uuid,
    user: Uuid,
    name: &str,
    state: &[u8],
) -> Result<Option<Uuid>> {
    let mut tx = pool.begin().await?;
    // Concurrent creates for the same membership share the capacity check.
    sqlx::query(
        "SELECT 1 FROM memberships WHERE tenant_id = $1 AND user_id = $2 FOR NO KEY UPDATE",
    )
    .bind(tenant)
    .bind(user)
    .execute(&mut *tx)
    .await?;
    let id = sqlx::query_scalar(
        "INSERT INTO flow_list_views (tenant_id, user_id, name, state)
         SELECT $1, $2, $3, $4 WHERE (
             SELECT count(*) FROM flow_list_views WHERE tenant_id = $1 AND user_id = $2 AND name IS NOT NULL
         ) < $5 RETURNING id",
    )
    .bind(tenant)
    .bind(user)
    .bind(name)
    .bind(state)
    .bind(SAVED_VIEW_LIMIT)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn update(
    pool: &PgPool,
    tenant: Uuid,
    user: Uuid,
    id: Uuid,
    state: &[u8],
    expected: &[u8],
) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "UPDATE flow_list_views SET state = $4
         WHERE tenant_id = $1 AND user_id = $2 AND id = $3 AND name IS NOT NULL AND state = $5
         RETURNING name",
    )
    .bind(tenant)
    .bind(user)
    .bind(id)
    .bind(state)
    .bind(expected)
    .fetch_optional(pool)
    .await?)
}

pub async fn delete(pool: &PgPool, tenant: Uuid, user: Uuid, id: Uuid) -> Result<bool> {
    let deleted = sqlx::query(
        "DELETE FROM flow_list_views WHERE tenant_id = $1 AND user_id = $2 AND id = $3 AND name IS NOT NULL",
    )
    .bind(tenant)
    .bind(user)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(deleted.rows_affected() != 0)
}
