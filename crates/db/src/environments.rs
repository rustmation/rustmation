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

pub async fn list(pool: &PgPool, tenant: Uuid) -> Result<Vec<Variable>> {
    Ok(sqlx::query_as(
        "SELECT environment, name, value FROM environment_variables WHERE tenant_id = $1 ORDER BY environment, name",
    ).bind(tenant).fetch_all(pool).await?)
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
