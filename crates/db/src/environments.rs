use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Postgres, Transaction, types::Json};

use crate::{PgPool, Result, Uuid};

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Variable {
    pub environment: String,
    pub name: String,
    pub value: Json<Value>,
}

impl Variable {
    pub fn new(environment: String, name: String, value: Value) -> Self {
        Self {
            environment,
            name,
            value: Json(value),
        }
    }
}

pub async fn list_names(pool: &PgPool, tenant: Uuid) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT name FROM environments WHERE tenant_id = $1
         UNION
         SELECT name FROM referenced_environments WHERE tenant_id = $1 AND name <> ''",
    )
    .bind(tenant)
    .fetch_all(pool)
    .await?)
}

pub async fn register(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    name: &str,
) -> Result<bool> {
    let result = sqlx::query(
        "INSERT INTO environments (tenant_id, name) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(tenant)
    .bind(name)
    .execute(&mut **tx)
    .await?;
    Ok(result.rows_affected() != 0)
}

pub async fn list(pool: &PgPool, tenant: Uuid, environment: Option<&str>) -> Result<Vec<Variable>> {
    let rows = if let Some(environment) = environment {
        sqlx::query_as(
            "SELECT environment, name, value FROM environment_variables
             WHERE tenant_id = $1 AND environment = $2 ORDER BY name",
        )
        .bind(tenant)
        .bind(environment)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query_as(
            "SELECT environment, name, value FROM environment_variables
             WHERE tenant_id = $1 ORDER BY environment, name",
        )
        .bind(tenant)
        .fetch_all(pool)
        .await?
    };
    Ok(rows)
}

pub async fn contains(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    variable: &Variable,
) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM environment_variables
         WHERE tenant_id = $1 AND environment = $2 AND name = $3)",
    )
    .bind(tenant)
    .bind(&variable.environment)
    .bind(&variable.name)
    .fetch_one(&mut **tx)
    .await?)
}

pub async fn values(pool: &PgPool, tenant: Uuid, environment: &str) -> Result<Json<Value>> {
    Ok(sqlx::query_scalar(
        "SELECT rustmation_variables($1, jsonb_build_object('environment', $2::text))",
    )
    .bind(tenant)
    .bind(environment)
    .fetch_one(pool)
    .await?)
}

pub async fn change(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    variable: &Variable,
    remove: bool,
) -> Result<bool> {
    let updated = if remove {
        sqlx::query("DELETE FROM environment_variables WHERE tenant_id = $1 AND environment = $2 AND name = $3")
            .bind(tenant).bind(&variable.environment).bind(&variable.name).execute(&mut **tx).await?
    } else {
        sqlx::query(
            "INSERT INTO environment_variables (tenant_id, environment, name, value)
             SELECT $1, $2, $3, $4 WHERE
               (SELECT count(*) FROM environment_variables WHERE tenant_id = $1 AND environment = $2) < 128
                OR EXISTS (SELECT 1 FROM environment_variables WHERE tenant_id = $1 AND environment = $2 AND name = $3)
             ON CONFLICT (tenant_id, environment, name) DO UPDATE SET value = EXCLUDED.value",
        )
        .bind(tenant).bind(&variable.environment).bind(&variable.name).bind(&variable.value)
        .execute(&mut **tx).await?
    };
    if !remove && updated.rows_affected() != 0 && variable.environment != "default" {
        register(tx, tenant, &variable.environment).await?;
    }
    Ok(updated.rows_affected() != 0)
}

/// Serialize updates so the per-environment size cap holds under concurrent imports.
pub async fn lock(tx: &mut Transaction<'_, Postgres>, tenant: Uuid) -> Result<()> {
    sqlx::query("SELECT id FROM tenants WHERE id = $1 FOR NO KEY UPDATE")
        .bind(tenant)
        .fetch_one(&mut **tx)
        .await?;
    Ok(())
}
