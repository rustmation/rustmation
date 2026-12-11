//! Local user accounts. Password hashing lives in `rustmation-auth`.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::{PgPool, Result};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserRow {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
}

macro_rules! columns {
    () => {
        "id, tenant_id, email, display_name, password_hash, created_at"
    };
}

pub async fn create(
    pool: &PgPool,
    tenant_id: Uuid,
    email: &str,
    display_name: &str,
    password_hash: &str,
) -> Result<UserRow> {
    let mut tx = pool.begin().await?;
    sqlx::query("LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let user = sqlx::query_as(concat!(
        "WITH account AS (
           INSERT INTO users (tenant_id, email, display_name, password_hash, super_admin)
           VALUES ($1, $2, $3, $4, NOT EXISTS (SELECT 1 FROM users)) RETURNING ",
        columns!(),
        "), member AS (
           INSERT INTO memberships (tenant_id, user_id, role)
           SELECT tenant_id, id, 'owner' FROM account
         )
         SELECT * FROM account"
    ))
    .bind(tenant_id)
    .bind(email)
    .bind(display_name)
    .bind(password_hash)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(user)
}

/// Case-insensitive lookup; emails are unique across tenants.
pub async fn find_by_email(pool: &PgPool, email: &str) -> Result<Option<UserRow>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM users WHERE lower(email) = lower($1)"
    ))
    .bind(email)
    .fetch_optional(pool)
    .await?)
}

pub async fn count(pool: &PgPool) -> Result<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(pool)
        .await?)
}

/// Serializes first-user provisioning with other account inserts.
pub async fn create_first(
    pool: &PgPool,
    tenant: Uuid,
    email: &str,
    password_hash: &str,
) -> Result<bool> {
    let mut tx = pool.begin().await?;
    sqlx::query("LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let inserted = sqlx::query(
        "WITH account AS (
          INSERT INTO users (tenant_id, email, display_name, password_hash, super_admin)
          SELECT $1, $2, 'Administrator', $3, true WHERE NOT EXISTS (SELECT 1 FROM users)
          RETURNING tenant_id, id
         )
         INSERT INTO memberships (tenant_id, user_id, role)
         SELECT tenant_id, id, 'owner' FROM account",
    )
    .bind(tenant)
    .bind(email)
    .bind(password_hash)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(inserted.rows_affected() != 0)
}

pub async fn set_password(pool: &PgPool, id: Uuid, password_hash: &str) -> Result<bool> {
    let done = sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
        .bind(id)
        .bind(password_hash)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Tenant id for a tenant slug.
pub async fn tenant_by_slug(pool: &PgPool, slug: &str) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar("SELECT id FROM tenants WHERE slug = $1")
        .bind(slug)
        .fetch_optional(pool)
        .await?)
}
