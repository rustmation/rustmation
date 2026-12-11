use crate::{PgPool, Result, Uuid, team};

pub struct Request<'a> {
    pub state_hash: &'a [u8],
    pub browser_hash: &'a [u8],
    pub nonce: &'a str,
    pub verifier: &'a str,
    pub return_to: &'a str,
}

pub async fn start(pool: &PgPool, pending: Request<'_>) -> Result<()> {
    sqlx::query("DELETE FROM oidc_requests WHERE expires_at <= now()")
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO oidc_requests (state_hash, browser_hash, nonce, verifier, return_to, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + interval '10 minutes')",
    ).bind(pending.state_hash).bind(pending.browser_hash).bind(pending.nonce)
        .bind(pending.verifier).bind(pending.return_to).execute(pool).await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
pub struct Pending {
    pub nonce: String,
    pub verifier: String,
    pub return_to: String,
}

pub async fn consume(pool: &PgPool, state: &[u8], browser: &[u8]) -> Result<Option<Pending>> {
    Ok(sqlx::query_as(
        "DELETE FROM oidc_requests WHERE state_hash = $1 AND browser_hash = $2 AND expires_at > now()
         RETURNING nonce, verifier, return_to",
    ).bind(state).bind(browser).fetch_optional(pool).await?)
}

pub struct Identity<'a> {
    pub issuer: &'a str,
    pub subject: &'a str,
    pub email: &'a str,
    pub display_name: &'a str,
    pub role: &'a str,
}

pub async fn provision(
    pool: &PgPool,
    tenant: Uuid,
    identity: Identity<'_>,
) -> Result<Option<Uuid>> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT id FROM tenants WHERE id = $1 FOR NO KEY UPDATE")
        .bind(tenant)
        .fetch_one(&mut *tx)
        .await?;
    let linked: Option<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM oidc_identities WHERE issuer = $1 AND subject = $2",
    )
    .bind(identity.issuer)
    .bind(identity.subject)
    .fetch_optional(&mut *tx)
    .await?;
    let user = if let Some(user) = linked {
        user
    } else {
        let inserted: Option<Uuid> = sqlx::query_scalar(
            "INSERT INTO users (tenant_id, email, display_name, password_hash)
             VALUES ($1, $2, $3, '') ON CONFLICT DO NOTHING RETURNING id",
        )
        .bind(tenant)
        .bind(identity.email)
        .bind(identity.display_name)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(user) = inserted else {
            // Same email is insufficient proof that two identities are the same.
            return Ok(None);
        };
        sqlx::query("INSERT INTO oidc_identities (issuer, subject, user_id) VALUES ($1, $2, $3)")
            .bind(identity.issuer)
            .bind(identity.subject)
            .bind(user)
            .execute(&mut *tx)
            .await?;
        user
    };
    sqlx::query(
        "INSERT INTO memberships (tenant_id, user_id, role) VALUES ($1, $2, $3)
         ON CONFLICT (tenant_id, user_id) DO UPDATE SET role = EXCLUDED.role
         WHERE memberships.role <> 'owner'",
    )
    .bind(tenant)
    .bind(user)
    .bind(identity.role)
    .execute(&mut *tx)
    .await?;
    team::audit(
        &mut *tx,
        tenant,
        Some(user),
        "auth.oidc_login",
        Some(user),
        &serde_json::Value::Null,
    )
    .await?;
    tx.commit().await?;
    Ok(Some(user))
}
