//! Login sessions keyed by the SHA-256 of an opaque bearer token.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::{PgPool, Result};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SessionUser {
    pub user_id: Uuid,
    pub tenant_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub expires_at: DateTime<Utc>,
    pub role: String,
    pub super_admin: bool,
    pub csrf_hash: Option<Vec<u8>>,
}

pub async fn create(
    pool: &PgPool,
    token_hash: &[u8],
    user_id: Uuid,
    tenant_id: Uuid,
    browser: Option<&[u8]>,
    password_login: bool,
    expires_at: DateTime<Utc>,
) -> Result<()> {
    sqlx::query("INSERT INTO sessions (token_hash, user_id, tenant_id, csrf_hash, expires_at, password_login) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(token_hash)
        .bind(user_id)
        .bind(tenant_id)
        .bind(browser)
        .bind(expires_at)
        .bind(password_login)
        .execute(pool)
        .await?;
    Ok(())
}

/// Resolves a live session and slides its expiry to `extend_to` (only
/// written when it moves by more than a minute, to limit writes).
pub async fn touch(
    pool: &PgPool,
    token_hash: &[u8],
    extend_to: DateTime<Utc>,
) -> Result<Option<SessionUser>> {
    Ok(sqlx::query_as(
        "WITH s AS (
             UPDATE sessions SET last_seen_at = now(), expires_at = $2
             WHERE token_hash = $1 AND expires_at > now()
               AND expires_at < $2 - interval '1 minute'
              RETURNING user_id, tenant_id, csrf_hash, expires_at, password_login
         ), live AS (
              SELECT user_id, tenant_id, csrf_hash, expires_at, password_login FROM s
             UNION ALL
              SELECT user_id, tenant_id, csrf_hash, expires_at, password_login FROM sessions
             WHERE token_hash = $1 AND expires_at > now() AND NOT EXISTS (SELECT 1 FROM s)
         )
          SELECT u.id AS user_id, live.tenant_id, u.email, u.display_name, live.expires_at,
                 m.role, u.super_admin, live.csrf_hash
          FROM live JOIN users u ON u.id = live.user_id
          JOIN memberships m ON m.tenant_id = live.tenant_id AND m.user_id = live.user_id
          JOIN tenants t ON t.id = live.tenant_id WHERE NOT live.password_login OR t.local_login",
    )
    .bind(token_hash)
    .bind(extend_to)
    .fetch_optional(pool)
    .await?)
}

pub async fn switch(pool: &PgPool, hash: &[u8], user: Uuid, tenant: Uuid) -> Result<bool> {
    let updated = sqlx::query(
        "UPDATE sessions s SET tenant_id = $3 WHERE token_hash = $1 AND user_id = $2 AND expires_at > now()
         AND EXISTS (SELECT 1 FROM memberships m JOIN tenants t ON t.id = m.tenant_id
           WHERE m.user_id = $2 AND m.tenant_id = $3 AND (t.local_login OR NOT s.password_login))",
    ).bind(hash).bind(user).bind(tenant).execute(pool).await?;
    Ok(updated.rows_affected() != 0)
}

pub async fn delete(pool: &PgPool, token_hash: &[u8]) -> Result<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
        .bind(token_hash)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_expired(pool: &PgPool) -> Result<u64> {
    Ok(
        sqlx::query("DELETE FROM sessions WHERE expires_at <= now()")
            .execute(pool)
            .await?
            .rows_affected(),
    )
}
