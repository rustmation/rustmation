use serde_json::Value;
use wormation_db::{
    PgPool, Uuid,
    environments::{self, Variable},
};

use crate::{Error, Result};

pub const DEFAULT: &str = "default";

pub async fn list(pool: &PgPool, tenant: Uuid) -> Result<Vec<String>> {
    let mut names = environments::list_names(pool, tenant).await?;
    names.retain(|name| name != DEFAULT);
    names.sort_unstable();
    names.insert(0, DEFAULT.into());
    Ok(names)
}

pub async fn create(pool: &PgPool, tenant: Uuid, actor: Option<Uuid>, name: &str) -> Result<()> {
    validate_name(name)?;
    let mut tx = pool.begin().await.map_err(wormation_db::DbError::from)?;
    if name == DEFAULT || !environments::register(&mut tx, tenant, name).await? {
        return Err(Error::AlreadyExists("this environment already exists"));
    }
    wormation_db::team::audit(
        &mut *tx,
        tenant,
        actor,
        "environment.create",
        None,
        &serde_json::json!({ "environment": name }),
    )
    .await?;
    tx.commit().await.map_err(wormation_db::DbError::from)?;
    Ok(())
}

pub async fn list_variables(
    pool: &PgPool,
    tenant: Uuid,
    environment: Option<&str>,
) -> Result<Vec<Variable>> {
    if let Some(environment) = environment {
        validate_name(environment)?;
    }
    Ok(environments::list(pool, tenant, environment).await?)
}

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

pub enum VariableChange {
    Upsert,
    Create,
    Remove,
}

impl VariableChange {
    pub fn from_flags(remove: bool, create_only: bool) -> Result<Self> {
        match (remove, create_only) {
            (true, true) => Err(Error::Invalid("cannot create and remove a variable".into())),
            (true, false) => Ok(Self::Remove),
            (false, true) => Ok(Self::Create),
            (false, false) => Ok(Self::Upsert),
        }
    }

    pub fn parse_value(&self, value_json: &str) -> Result<Value> {
        if matches!(self, Self::Remove) {
            return Ok(Value::Null);
        }
        if value_json.len() > 4096 {
            return Err(Error::Invalid(
                "a variable is limited to 4 KiB of JSON".into(),
            ));
        }
        serde_json::from_str(value_json)
            .map_err(|_| Error::Invalid("variable must be valid JSON".into()))
    }
}

pub async fn change(
    pool: &PgPool,
    tenant: Uuid,
    actor: Option<Uuid>,
    variable: Variable,
    mode: VariableChange,
) -> Result<()> {
    validate_variable(&variable)?;
    let mut tx = pool.begin().await.map_err(wormation_db::DbError::from)?;
    environments::lock(&mut tx, tenant).await?;
    if matches!(mode, VariableChange::Create)
        && environments::contains(&mut tx, tenant, &variable).await?
    {
        return Err(Error::AlreadyExists("this variable already exists"));
    }
    let remove = matches!(mode, VariableChange::Remove);
    let changed = environments::change(&mut tx, tenant, &variable, remove).await?;
    if !changed && !remove {
        return Err(Error::Conflict(
            "this environment already has 128 variables",
        ));
    }
    if changed {
        wormation_db::team::audit(&mut *tx, tenant, actor, "environment.variable_change", None,
            &serde_json::json!({"environment":variable.environment,"name":variable.name,"removed":remove})).await?;
    }
    tx.commit().await.map_err(wormation_db::DbError::from)?;
    Ok(())
}

pub async fn values(pool: &PgPool, tenant: Uuid, environment: Option<&str>) -> Result<Value> {
    let name = environment.unwrap_or(DEFAULT);
    validate_name(name)?;
    Ok(environments::values(pool, tenant, name).await?.0)
}
