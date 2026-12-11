use crate::{PgPool, Result, Uuid};

const MAX_PACKAGES: i64 = 16;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Version {
    pub package: String,
    pub version: String,
    pub digest: Vec<u8>,
    pub kinds: Vec<String>,
    pub requested_hosts: Vec<String>,
    pub approved_hosts: Vec<String>,
    pub requests_credential: bool,
    pub allow_credential: bool,
    pub enabled: bool,
}

macro_rules! columns {
    () => {
        "package, version, digest, kinds, requested_hosts, approved_hosts,
         requests_credential, allow_credential, enabled"
    };
}

pub async fn list(pool: &PgPool, tenant: Uuid) -> Result<Vec<Version>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM plugin_versions WHERE tenant_id = $1 ORDER BY package, version"
    ))
    .bind(tenant)
    .fetch_all(pool)
    .await?)
}

pub async fn component(
    pool: &PgPool,
    tenant: Uuid,
    package: &str,
    version: &str,
    digest: &[u8],
) -> Result<Option<Vec<u8>>> {
    Ok(sqlx::query_scalar(
        "SELECT component FROM plugin_versions
         WHERE tenant_id = $1 AND package = $2 AND version = $3 AND digest = $4 AND enabled",
    )
    .bind(tenant)
    .bind(package)
    .bind(version)
    .bind(digest)
    .fetch_optional(pool)
    .await?)
}

pub struct Upload<'a> {
    pub package: &'a str,
    pub version: &'a str,
    pub digest: &'a [u8],
    pub kinds: &'a [String],
    pub hosts: &'a [String],
    pub credential: bool,
    pub component: &'a [u8],
}

pub enum UploadResult {
    Installed(Version),
    Limit,
    Conflict,
}

pub async fn upload(pool: &PgPool, tenant: Uuid, manifest: Upload<'_>) -> Result<UploadResult> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT id FROM tenants WHERE id = $1 FOR NO KEY UPDATE")
        .bind(tenant)
        .fetch_one(&mut *tx)
        .await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM plugin_versions WHERE tenant_id = $1 AND package = $2 AND version = $3)",
    ).bind(tenant).bind(manifest.package).bind(manifest.version).fetch_one(&mut *tx).await?;
    if exists {
        return Ok(UploadResult::Conflict);
    }
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM plugin_versions WHERE tenant_id = $1")
            .bind(tenant)
            .fetch_one(&mut *tx)
            .await?;
    if count >= MAX_PACKAGES {
        return Ok(UploadResult::Limit);
    }
    let installed = sqlx::query_as(concat!(
        "INSERT INTO plugin_versions (tenant_id, package, version, digest, kinds,
                 requested_hosts, requests_credential, component)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING ",
        columns!()
    ))
    .bind(tenant)
    .bind(manifest.package)
    .bind(manifest.version)
    .bind(manifest.digest)
    .bind(manifest.kinds)
    .bind(manifest.hosts)
    .bind(manifest.credential)
    .bind(manifest.component)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(UploadResult::Installed(installed))
}

pub struct Activation<'a> {
    pub package: &'a str,
    pub version: &'a str,
    pub enabled: bool,
    pub hosts: &'a [String],
    pub credential: bool,
}

pub async fn activate(
    pool: &PgPool,
    tenant: Uuid,
    update: Activation<'_>,
) -> Result<Option<Version>> {
    Ok(sqlx::query_as(concat!(
        "UPDATE plugin_versions SET enabled = $4, approved_hosts = $5, allow_credential = $6
         WHERE tenant_id = $1 AND package = $2 AND version = $3
           AND $5 <@ requested_hosts AND (NOT $6 OR requests_credential) RETURNING ",
        columns!()
    ))
    .bind(tenant)
    .bind(update.package)
    .bind(update.version)
    .bind(update.enabled)
    .bind(update.hosts)
    .bind(update.credential)
    .fetch_optional(pool)
    .await?)
}

/// Remove inactive installations only. Snapshots include the component digest
/// in each qualified kind, so a reinstall cannot replace a pinned implementation.
pub async fn delete(pool: &PgPool, tenant: Uuid, package: &str, version: &str) -> Result<bool> {
    let result = sqlx::query(
        "DELETE FROM plugin_versions WHERE tenant_id = $1 AND package = $2 AND version = $3 AND NOT enabled",
    ).bind(tenant).bind(package).bind(version).execute(pool).await?;
    Ok(result.rows_affected() != 0)
}
