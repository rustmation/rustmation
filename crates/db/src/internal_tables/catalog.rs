use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{AssertSqlSafe, PgExecutor, Postgres, Transaction};

use crate::{PgPool, Uuid, team};

use super::{Error, Kind, Result, set_timeouts};

const TABLE_LIMIT: i64 = 50;
const COLUMN_LIMIT: usize = 64;

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Table {
    pub id: Uuid,
    pub name: String,
    pub revision: i32,
    #[serde(skip)]
    pub(super) next_column: i32,
    #[serde(skip)]
    pub(super) row_count: i32,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Column {
    pub id: Uuid,
    pub name: String,
    pub key: String,
    pub kind: Kind,
    pub length: Option<i32>,
    pub target_table: Option<Uuid>,
    pub label_column: Option<Uuid>,
}

#[derive(Debug, Serialize)]
pub struct Schema {
    #[serde(flatten)]
    pub table: Table,
    pub columns: Vec<Column>,
    #[serde(skip)]
    pub(super) relation: String,
}

impl Schema {
    pub fn column(&self, id: Uuid) -> Result<&Column> {
        self.columns
            .iter()
            .find(|column| column.id == id)
            .ok_or_else(|| Error::Invalid(format!("column {id} is unavailable on this table")))
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ColumnSpec {
    pub name: String,
    #[serde(default)]
    pub kind: Kind,
    pub length: Option<i32>,
    pub target_table: Option<Uuid>,
    pub label_column: Option<Uuid>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum SchemaEdit {
    CreateTable { name: String },
    RenameTable { name: String },
    DeleteTable,
    AddColumn { column: ColumnSpec },
    RenameColumn { column_id: Uuid, name: String },
    DeleteColumn { column_id: Uuid },
}

#[derive(Clone, Copy)]
pub(super) enum Lock {
    Read,
    Write,
    Schema,
}

pub(super) fn name(input: &str) -> Result<&str> {
    let name = input.trim();
    if name.is_empty() || name.chars().count() > 100 || name.contains('\0') {
        return Err(Error::Invalid("provide a name of 1–100 characters".into()));
    }
    Ok(name)
}

fn quoted(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

fn relation(namespace: &str, table: Uuid) -> String {
    format!("{}.\"it_{}\"", quoted(namespace), table.simple())
}

pub(super) fn column_sql(id: Uuid) -> String {
    format!("\"c_{}\"", id.simple())
}

pub async fn tables(pool: &PgPool, tenant: Uuid, search: &str) -> Result<Vec<Table>> {
    if search.chars().count() > 100 || search.contains('\0') {
        return Err(Error::Invalid(
            "table search is limited to 100 characters".into(),
        ));
    }
    Ok(sqlx::query_as(
        "SELECT id, name, revision, next_column, row_count FROM internal_tables
         WHERE tenant_id = $1 AND strpos(lower(name), lower($2)) > 0 ORDER BY lower(name), id",
    )
    .bind(tenant)
    .bind(search.trim())
    .fetch_all(pool)
    .await?)
}

pub async fn schema(pool: &PgPool, tenant: Uuid, table: Uuid) -> Result<Schema> {
    let mut tx = pool.begin().await?;
    set_timeouts(&mut tx).await?;
    let schema = load(&mut tx, tenant, table, Lock::Read).await?;
    tx.commit().await?;
    Ok(schema)
}

pub async fn row_schema(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    table: Uuid,
    write: bool,
) -> Result<Schema> {
    load(
        tx,
        tenant,
        table,
        if write { Lock::Write } else { Lock::Read },
    )
    .await
}

pub(super) async fn load(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    table: Uuid,
    lock: Lock,
) -> Result<Schema> {
    macro_rules! query {
        ($lock:literal) => {
            concat!(
                "SELECT t.id, t.name, t.revision, t.next_column, t.row_count, n.nspname::text
                 FROM internal_tables t JOIN pg_class c ON c.oid = t.tableoid
                 JOIN pg_namespace n ON n.oid = c.relnamespace
                 WHERE t.tenant_id = $1 AND t.id = $2 ",
                $lock
            )
        };
    }
    #[derive(sqlx::FromRow)]
    struct Located {
        #[sqlx(flatten)]
        table: Table,
        nspname: String,
    }
    let row: Located = sqlx::query_as(match lock {
        Lock::Read => query!("FOR KEY SHARE OF t"),
        Lock::Write => query!("FOR NO KEY UPDATE OF t"),
        Lock::Schema => query!("FOR UPDATE OF t"),
    })
    .bind(tenant)
    .bind(table)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(Error::Missing("table"))?;
    let columns = sqlx::query_as(
        "SELECT id, name, key, kind, length, target_table, label_column FROM internal_table_columns
         WHERE tenant_id = $1 AND table_id = $2 ORDER BY position",
    )
    .bind(tenant)
    .bind(table)
    .fetch_all(&mut **tx)
    .await?;
    Ok(Schema {
        table: row.table,
        columns,
        relation: relation(&row.nspname, table),
    })
}

pub async fn update_schema(
    pool: &PgPool,
    tenant: Uuid,
    actor: Option<Uuid>,
    table: Option<Uuid>,
    revision: Option<i32>,
    edit: SchemaEdit,
) -> Result<Option<Schema>> {
    let mut tx = pool.begin().await?;
    set_timeouts(&mut tx).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('wormation.internal_tables:' || $1::uuid::text, 0))")
        .bind(tenant).execute(&mut *tx).await?;
    if let SchemaEdit::CreateTable { name: input } = edit {
        if table.is_some() || revision.is_some() {
            return Err(Error::Invalid(
                "omit the table ID and revision when creating a table".into(),
            ));
        }
        let created = create(&mut tx, tenant, actor, name(&input)?).await?;
        tx.commit().await?;
        return Ok(Some(created));
    }
    let (Some(table), Some(revision)) = (table, revision) else {
        return Err(Error::Invalid(
            "provide the table ID and expected revision".into(),
        ));
    };
    let current = load(&mut tx, tenant, table, Lock::Schema).await?;
    if current.table.revision != revision {
        return Err(Error::Conflict(
            "the table schema changed; reload before editing".into(),
        ));
    }
    let (action, column, deleted) = match edit {
        SchemaEdit::RenameTable { name: input } => {
            sqlx::query("UPDATE internal_tables SET name = $3 WHERE tenant_id = $1 AND id = $2")
                .bind(tenant)
                .bind(table)
                .bind(name(&input)?)
                .execute(&mut *tx)
                .await?;
            ("table.rename", None, false)
        }
        SchemaEdit::DeleteTable => {
            if let Some((source, column)) = inbound_links(&mut *tx, tenant, table).await?.first() {
                return Err(Error::Conflict(format!(
                    "remove the link column “{column}” from “{source}” first"
                )));
            }
            sqlx::query(AssertSqlSafe(format!("DROP TABLE {}", current.relation)))
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM internal_tables WHERE tenant_id = $1 AND id = $2")
                .bind(tenant)
                .bind(table)
                .execute(&mut *tx)
                .await?;
            ("table.delete", None, true)
        }
        SchemaEdit::AddColumn { column } => {
            let id = add_column(&mut tx, tenant, &current, column).await?;
            ("table.column.create", Some(id), false)
        }
        SchemaEdit::RenameColumn {
            column_id,
            name: input,
        } => {
            current.column(column_id)?;
            sqlx::query("UPDATE internal_table_columns SET name = $4 WHERE tenant_id = $1 AND table_id = $2 AND id = $3")
                .bind(tenant).bind(table).bind(column_id).bind(name(&input)?).execute(&mut *tx).await?;
            ("table.column.rename", Some(column_id), false)
        }
        SchemaEdit::DeleteColumn { column_id } => {
            current.column(column_id)?;
            let column = column_sql(column_id);
            sqlx::query(AssertSqlSafe(format!(
                "ALTER TABLE {} DROP COLUMN {column}",
                current.relation
            )))
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM internal_table_columns WHERE tenant_id = $1 AND table_id = $2 AND id = $3")
                .bind(tenant).bind(table).bind(column_id).execute(&mut *tx).await?;
            ("table.column.delete", Some(column_id), false)
        }
        SchemaEdit::CreateTable { .. } => {
            unreachable!("creation is handled before loading the schema")
        }
    };
    team::audit(
        &mut *tx,
        tenant,
        actor,
        action,
        Some(table),
        &json!({"column_id": column}),
    )
    .await?;
    let saved = if deleted {
        None
    } else {
        sqlx::query(
            "UPDATE internal_tables SET revision = revision + 1 WHERE tenant_id = $1 AND id = $2",
        )
        .bind(tenant)
        .bind(table)
        .execute(&mut *tx)
        .await?;
        Some(load(&mut tx, tenant, table, Lock::Read).await?)
    };
    tx.commit().await?;
    Ok(saved)
}

async fn create(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    actor: Option<Uuid>,
    name: &str,
) -> Result<Schema> {
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM internal_tables WHERE tenant_id = $1")
            .bind(tenant)
            .fetch_one(&mut **tx)
            .await?;
    if count >= TABLE_LIMIT {
        return Err(Error::Limit("a tenant can have at most 50 internal tables"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO internal_tables (tenant_id, name) VALUES ($1, $2) RETURNING id",
    )
    .bind(tenant)
    .bind(name)
    .fetch_one(&mut **tx)
    .await?;
    let schema = load(tx, tenant, id, Lock::Read).await?;
    sqlx::query(AssertSqlSafe(format!(
        "CREATE TABLE {} (
             tenant_id uuid NOT NULL CHECK (tenant_id = '{tenant}'),
              id uuid NOT NULL DEFAULT gen_random_uuid(),
              revision integer NOT NULL DEFAULT 1,
              row_position bigint GENERATED ALWAYS AS IDENTITY,
              PRIMARY KEY (tenant_id, id)
         )",
        schema.relation
    )))
    .execute(&mut **tx)
    .await?;
    sqlx::query(AssertSqlSafe(format!(
        "CREATE INDEX ON {} (tenant_id, row_position, id)",
        schema.relation
    )))
    .execute(&mut **tx)
    .await?;
    team::audit(
        &mut **tx,
        tenant,
        actor,
        "table.create",
        Some(id),
        &serde_json::Value::Null,
    )
    .await?;
    Ok(schema)
}

async fn add_column(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    schema: &Schema,
    spec: ColumnSpec,
) -> Result<Uuid> {
    if schema.columns.len() >= COLUMN_LIMIT {
        return Err(Error::Limit("a table can have at most 64 active columns"));
    }
    let name = name(&spec.name)?;
    let length = match (spec.kind, spec.length) {
        (Kind::Varchar, Some(length @ 1..=4096)) => Some(length),
        (Kind::Varchar, None) => Some(255),
        (_, None) => None,
        _ => {
            return Err(Error::Invalid(
                "Short text length must be 1–4096 characters".into(),
            ));
        }
    };
    let target = match (spec.kind, spec.target_table, spec.label_column) {
        (Kind::Link, Some(target), label) if target != schema.table.id => {
            let target = load(tx, tenant, target, Lock::Read).await?;
            if let Some(label) = label
                && !target.column(label)?.kind.is_text()
            {
                return Err(Error::Invalid(
                    "select a Short text or Long text label column".into(),
                ));
            }
            Some(target)
        }
        (Kind::Link, ..) => {
            return Err(Error::Invalid(
                "select another table as the link target".into(),
            ));
        }
        (_, None, None) => None,
        _ => {
            return Err(Error::Invalid(
                "only a Link column can have a target or label".into(),
            ));
        }
    };
    let id = Uuid::new_v4();
    let position = schema.table.next_column;
    let stem: String = name
        .chars()
        .take(40)
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let stem = stem.trim_matches('_');
    let stem = if stem.is_empty() { "column" } else { stem };
    let key = format!("{stem}_{position}");
    let column = column_sql(id);
    let sql_type = spec.kind.sql_type(length);
    sqlx::query(
        "INSERT INTO internal_table_columns (tenant_id, table_id, id, name, key, position, kind, length, target_table, label_column)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    ).bind(tenant).bind(schema.table.id).bind(id).bind(name).bind(key).bind(position)
        .bind(spec.kind).bind(length).bind(spec.target_table).bind(spec.label_column).execute(&mut **tx).await?;
    sqlx::query(AssertSqlSafe(format!(
        "ALTER TABLE {} ADD COLUMN {column} {sql_type}",
        schema.relation
    )))
    .execute(&mut **tx)
    .await?;
    if let Some(target) = target {
        let constraint = format!("it_link_{}", id.simple());
        sqlx::query(AssertSqlSafe(format!(
            "ALTER TABLE {} ADD CONSTRAINT {constraint} FOREIGN KEY (tenant_id, {column})
             REFERENCES {} (tenant_id, id) ON DELETE RESTRICT",
            schema.relation, target.relation
        )))
        .execute(&mut **tx)
        .await?;
        sqlx::query(AssertSqlSafe(format!(
            "CREATE INDEX {constraint} ON {} (tenant_id, {column}, row_position, id) WHERE {column} IS NOT NULL",
            schema.relation
        )))
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query(
        "UPDATE internal_tables SET next_column = next_column + 1 WHERE tenant_id = $1 AND id = $2",
    )
    .bind(tenant)
    .bind(schema.table.id)
    .execute(&mut **tx)
    .await?;
    Ok(id)
}

pub(super) async fn inbound_links<'a>(
    executor: impl PgExecutor<'a>,
    tenant: Uuid,
    table: Uuid,
) -> Result<Vec<(String, String)>> {
    Ok(sqlx::query_as(
        "SELECT t.name, c.name FROM internal_table_columns c JOIN internal_tables t
           ON (t.tenant_id, t.id) = (c.tenant_id, c.table_id)
         WHERE c.tenant_id = $1 AND c.target_table = $2 ORDER BY c.table_id, c.position LIMIT 1",
    )
    .bind(tenant)
    .bind(table)
    .fetch_all(executor)
    .await?)
}
