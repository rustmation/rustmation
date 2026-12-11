use rustmation_credentials::Address;
use rustmation_db::{
    PgPool, Uuid,
    credential_jobs::{self, DatabaseCatalogStatus, valid_database_identifier},
};

pub use rustmation_db::credential_jobs::DatabaseCatalogRequest as Request;

use crate::{Error, Result};

pub async fn begin(
    pool: &PgPool,
    tenant: Uuid,
    credential: Uuid,
    request: &Request,
) -> Result<Uuid> {
    if request.relation.is_some() && request.namespace.is_none() {
        return Err(Error::Invalid("select a schema or database first".into()));
    }
    if request
        .namespace
        .iter()
        .chain(request.relation.iter())
        .any(|value| !valid_database_identifier(value))
    {
        return Err(Error::Invalid("invalid database identifier".into()));
    }
    if !(1..=50).contains(&request.limit)
        || request.offset > 1_000_000
        || request.search.len() > 256
        || request.search.contains('\0')
    {
        return Err(Error::Invalid("invalid database catalog page".into()));
    }
    let id = Uuid::new_v4();
    let address = Address { tenant, credential };
    if !credential_jobs::database_catalog(pool, address, id, request).await? {
        return Err(Error::NotFound("database credential"));
    }
    Ok(id)
}

pub async fn get(pool: &PgPool, tenant: Uuid, id: Uuid) -> Result<DatabaseCatalogStatus> {
    credential_jobs::database_catalog_status(pool, tenant, id)
        .await?
        .ok_or(Error::NotFound("database catalog job"))
}
