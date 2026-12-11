use chrono::{DateTime, Utc};
use rustmation_credentials::{Address, OpenKey, SealedFields};
use sqlx::types::Json;

use crate::{PgPool, Result, Uuid};

pub use rustmation_credentials::PublicMeta;

#[derive(sqlx::FromRow)]
pub struct Metadata {
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    pub public_meta: Json<PublicMeta>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
pub struct Encrypted {
    #[sqlx(flatten)]
    pub metadata: Metadata,
    pub key_id: String,
    pub sealed_fields: Json<SealedFields>,
}

macro_rules! meta_columns {
    () => {
        "id, name, type AS kind, public_meta, created_at, updated_at"
    };
}

pub async fn list(pool: &PgPool, tenant: Uuid) -> Result<Vec<Metadata>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        meta_columns!(),
        " FROM credentials WHERE tenant_id = $1 ORDER BY lower(name), id"
    ))
    .bind(tenant)
    .fetch_all(pool)
    .await?)
}

#[derive(sqlx::FromRow, serde::Serialize)]
pub struct Brief {
    pub id: Uuid,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
}

pub async fn list_page(pool: &PgPool, tenant: Uuid, offset: i64, limit: i64) -> Result<Vec<Brief>> {
    Ok(sqlx::query_as(
        "SELECT id, name, type AS kind FROM credentials WHERE tenant_id = $1
         ORDER BY lower(name), id LIMIT $3 OFFSET $2",
    )
    .bind(tenant)
    .bind(offset)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn get(pool: &PgPool, address: Address) -> Result<Option<Metadata>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        meta_columns!(),
        " FROM credentials WHERE tenant_id = $1 AND id = $2"
    ))
    .bind(address.tenant)
    .bind(address.credential)
    .fetch_optional(pool)
    .await?)
}

pub async fn sealed(pool: &PgPool, address: Address) -> Result<Option<Encrypted>> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        meta_columns!(),
        ", key_id, sealed_fields FROM credentials WHERE tenant_id = $1 AND id = $2"
    ))
    .bind(address.tenant)
    .bind(address.credential)
    .fetch_optional(pool)
    .await?)
}

pub struct Create<'a> {
    pub address: Address,
    pub owner: Uuid,
    pub name: &'a str,
    pub kind: &'a str,
    pub key_id: &'a str,
    pub sealed_fields: &'a SealedFields,
    pub public_meta: &'a PublicMeta,
    pub inbound_verifier: Option<&'a str>,
}

pub async fn create(pool: &PgPool, credential: Create<'_>) -> Result<Metadata> {
    Ok(sqlx::query_as(concat!(
        "INSERT INTO credentials (tenant_id, id, created_by, name, type, key_id, sealed_fields, public_meta, inbound_verifier)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING ", meta_columns!()
    ))
    .bind(credential.address.tenant).bind(credential.address.credential).bind(credential.owner)
    .bind(credential.name).bind(credential.kind).bind(credential.key_id)
    .bind(Json(credential.sealed_fields)).bind(Json(credential.public_meta))
    .bind(credential.inbound_verifier)
    .fetch_one(pool).await?)
}

/// Atomically merges public and write-only fields. A key ID mismatch requires
/// offline rotation before the server may add boxes encrypted for a new key.
pub async fn update(
    pool: &PgPool,
    address: Address,
    name: &str,
    key_id: &str,
    fields: &SealedFields,
    public: &PublicMeta,
    inbound_verifier: Option<&str>,
) -> Result<Option<Metadata>> {
    Ok(sqlx::query_as(concat!(
        "UPDATE credentials SET name = coalesce(nullif($3, ''), name),
             sealed_fields = (CASE WHEN $5::jsonb ? 'clientSecret'
                                   THEN sealed_fields - 'accessToken' - 'expiresAt'
                                   ELSE sealed_fields END) || $5,
              public_meta = public_meta || $6, inbound_verifier = coalesce($7, inbound_verifier),
              updated_at = clock_timestamp()
         WHERE tenant_id = $1 AND id = $2 AND (key_id = $4 OR $5 = '{}'::jsonb)
         RETURNING ",
        meta_columns!()
    ))
    .bind(address.tenant)
    .bind(address.credential)
    .bind(name)
    .bind(key_id)
    .bind(Json(fields))
    .bind(Json(public))
    .bind(inbound_verifier)
    .fetch_optional(pool)
    .await?)
}

pub async fn inbound(
    pool: &PgPool,
    address: Address,
) -> Result<Option<(String, Json<PublicMeta>, String)>> {
    Ok(sqlx::query_as(
        "SELECT type, public_meta, inbound_verifier FROM credentials
         WHERE tenant_id = $1 AND id = $2 AND inbound_verifier IS NOT NULL",
    )
    .bind(address.tenant)
    .bind(address.credential)
    .fetch_optional(pool)
    .await?)
}

pub async fn store_tokens(
    pool: &PgPool,
    address: Address,
    version: DateTime<Utc>,
    key_id: &str,
    fields: &SealedFields,
) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE credentials SET sealed_fields = sealed_fields || $5, updated_at = clock_timestamp()
         WHERE tenant_id = $1 AND id = $2 AND updated_at = $3 AND key_id = $4",
    )
    .bind(address.tenant)
    .bind(address.credential)
    .bind(version)
    .bind(key_id)
    .bind(Json(fields))
    .execute(pool)
    .await?;
    Ok(done.rows_affected() != 0)
}

pub enum Delete {
    Deleted,
    Referenced,
    NotFound,
}

pub async fn delete(pool: &PgPool, address: Address, force: bool) -> Result<Delete> {
    let mut tx = pool.begin().await?;
    // Blocks new references until deletion or rollback.
    let exists: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM credentials WHERE tenant_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(address.tenant)
    .bind(address.credential)
    .fetch_optional(&mut *tx)
    .await?;
    if exists.is_none() {
        return Ok(Delete::NotFound);
    }
    if force {
        sqlx::query("DELETE FROM flow_credentials WHERE tenant_id = $1 AND credential_id = $2")
            .bind(address.tenant)
            .bind(address.credential)
            .execute(&mut *tx)
            .await?;
    }
    let outcome = sqlx::query(
        "DELETE FROM credentials WHERE tenant_id = $1 AND id = $2
           AND NOT EXISTS (SELECT 1 FROM flow_credentials WHERE tenant_id = $1 AND credential_id = $2)",
    ).bind(address.tenant).bind(address.credential).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(if outcome.rows_affected() == 1 {
        Delete::Deleted
    } else {
        Delete::Referenced
    })
}

/// Re-encrypt a key's rows in one atomic, offline maintenance transaction.
pub async fn rotate(pool: &PgPool, old: &OpenKey, new: &OpenKey) -> Result<u64> {
    let old_id = old.public().id();
    let new_key = new.public();
    let new_id = new_key.id();
    if old_id == new_id {
        return Ok(0);
    }

    let mut tx = pool.begin().await?;
    let mut count = 0;
    let mut after = None;
    loop {
        let rows: Vec<(Uuid, Uuid, Json<SealedFields>)> = sqlx::query_as(
            "SELECT tenant_id, id, sealed_fields FROM credentials
              WHERE key_id = $1 AND ($2::uuid IS NULL OR (id, tenant_id) > ($2, $3))
              ORDER BY id, tenant_id LIMIT 100 FOR UPDATE",
        )
        .bind(&old_id)
        .bind(after.map(|(id, _)| id))
        .bind(after.map(|(_, tenant)| tenant))
        .fetch_all(&mut *tx)
        .await?;
        if rows.is_empty() {
            break;
        }
        for (tenant, credential, sealed) in rows {
            let address = Address { tenant, credential };
            let open = old.open_fields(address, &sealed.0)?;
            let updated = new_key.seal_fields(address, &open)?;
            sqlx::query(
                "UPDATE credentials SET sealed_fields = $3, key_id = $4, updated_at = clock_timestamp()
                 WHERE tenant_id = $1 AND id = $2",
            )
            .bind(tenant).bind(credential).bind(Json(updated)).bind(&new_id)
            .execute(&mut *tx).await?;
            count += 1;
            after = Some((credential, tenant));
        }
    }
    tx.commit().await?;
    Ok(count)
}
