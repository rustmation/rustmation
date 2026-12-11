use rustmation_db::{
    PgPool, Uuid,
    environments::{self, Variable},
};
use serde_json::Value;

use crate::{Error, Result};

pub const DEFAULT: &str = "default";

pub fn validate_name(name: &str) -> Result<()> {
    let mut bytes = name.bytes();
    if name.len() > 64
        || !bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        || !bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return Err(Error::Invalid("use a name of up to 64 letters, digits, underscores or hyphens, starting with a letter or underscore".into()));
    }
    Ok(())
}

pub fn validate_variable(variable: &Variable) -> Result<()> {
    validate_name(&variable.environment)?;
    validate_name(&variable.name)?;
    if variable.value.0.to_string().len() > 4096 {
        return Err(Error::Invalid(
            "a variable is limited to 4 KiB of JSON".into(),
        ));
    }
    Ok(())
}

pub async fn change(
    pool: &PgPool,
    tenant: Uuid,
    actor: Option<Uuid>,
    variable: Variable,
    remove: bool,
) -> Result<()> {
    validate_variable(&variable)?;
    let mut tx = pool.begin().await.map_err(rustmation_db::DbError::from)?;
    environments::lock(&mut tx, tenant).await?;
    let changed = environments::change(&mut tx, tenant, &variable, remove).await?;
    if !changed && !remove {
        return Err(Error::Conflict(
            "this environment already has 128 variables",
        ));
    }
    if changed {
        rustmation_db::team::audit(&mut *tx, tenant, actor, "environment.variable_change", None,
            &serde_json::json!({"environment":variable.environment,"name":variable.name,"removed":remove})).await?;
    }
    tx.commit().await.map_err(rustmation_db::DbError::from)?;
    Ok(())
}

pub async fn values(pool: &PgPool, tenant: Uuid, environment: Option<&str>) -> Result<Value> {
    let name = environment.unwrap_or(DEFAULT);
    validate_name(name)?;
    Ok(environments::values(pool, tenant, name).await?.0)
}
