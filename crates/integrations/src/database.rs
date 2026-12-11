use std::sync::Arc;

use async_trait::async_trait;
use futures_util::TryStreamExt;
use rustmation_credentials::Resolved;
use rustmation_expr::{Scope, render_string};
use rustmation_nodes::{
    CredentialField, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, Registry,
};
use serde_json::{Map, Value, json};
use sqlx::{
    AssertSqlSafe, Column, Connection, MySql, MySqlConnection, PgConnection, Postgres, Row,
    Transaction, TypeInfo, ValueRef,
    mysql::{MySqlConnectOptions, MySqlRow, MySqlSslMode},
    postgres::{PgConnectOptions, PgSslMode},
    types::Json,
};

const MAX_ROWS: usize = 10_000;
const MAX_BYTES: usize = 8 * 1024 * 1024;
const POSTGRES_AUTH: &[CredentialField] = &[CredentialField {
    field: "credential",
    types: &["postgres"],
    required: true,
}];
const MYSQL_AUTH: &[CredentialField] = &[CredentialField {
    field: "credential",
    types: &["mysql"],
    required: true,
}];

#[derive(Clone, Copy)]
enum Database {
    Postgres,
    Mysql,
}

impl Database {
    fn kind(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::Mysql => "mysql",
        }
    }

    fn ident(self, value: &str) -> Result<String, String> {
        if value.is_empty()
            || value.len() > 63
            || !value.bytes().enumerate().all(|(index, ch)| {
                ch.is_ascii_alphabetic() || ch == b'_' || (index > 0 && ch.is_ascii_digit())
            })
        {
            return Err("select a valid table or column identifier".into());
        }
        Ok(match self {
            Self::Postgres => format!("\"{value}\""),
            Self::Mysql => format!("`{value}`"),
        })
    }

    async fn connect(self, credential: &Resolved) -> Result<DbConnection, String> {
        let host = super::field(credential, "host")?;
        let user = super::field(credential, "username")?;
        let database = super::field(credential, "database")?;
        let password = credential
            .secrets
            .get("password")
            .ok_or("database password is missing")?;
        let tls = super::tls(credential)?;
        let connection = match self {
            Self::Postgres => {
                let options = PgConnectOptions::new()
                    .host(host)
                    .port(super::port(credential, 5432)?)
                    .username(user)
                    .password(password)
                    .database(database)
                    .ssl_mode(if tls {
                        PgSslMode::VerifyFull
                    } else {
                        PgSslMode::Disable
                    });
                PgConnection::connect_with(&options)
                    .await
                    .map(DbConnection::Postgres)
            }
            Self::Mysql => {
                let options = MySqlConnectOptions::new()
                    .host(host)
                    .port(super::port(credential, 3306)?)
                    .username(user)
                    .password(password)
                    .database(database)
                    .ssl_mode(if tls {
                        MySqlSslMode::VerifyIdentity
                    } else {
                        MySqlSslMode::Disabled
                    });
                MySqlConnection::connect_with(&options)
                    .await
                    .map(DbConnection::Mysql)
            }
        };
        connection.map_err(|error| credential.secrets.redact(&error.to_string()))
    }
}

pub fn register(registry: &mut Registry) {
    registry.register(Arc::new(Database::Postgres));
    registry.register(Arc::new(Database::Mysql));
}

pub async fn test(credential: &Resolved) -> Result<(), String> {
    let database = if credential.kind == "postgres" {
        Database::Postgres
    } else {
        Database::Mysql
    };
    tokio::time::timeout(super::TIMEOUT, database.connect(credential))
        .await
        .map_err(|_| "database connect timed out")??;
    Ok(())
}

enum DbConnection {
    Postgres(PgConnection),
    Mysql(MySqlConnection),
}

impl DbConnection {
    async fn begin(&mut self) -> Result<DbTransaction<'_>, sqlx::Error> {
        match self {
            Self::Postgres(conn) => {
                let mut tx = conn.begin().await?;
                sqlx::query("SET LOCAL statement_timeout = '30s'")
                    .execute(&mut *tx)
                    .await?;
                Ok(DbTransaction::Postgres(tx))
            }
            Self::Mysql(conn) => conn.begin().await.map(DbTransaction::Mysql),
        }
    }
}

enum DbTransaction<'a> {
    Postgres(Transaction<'a, Postgres>),
    Mysql(Transaction<'a, MySql>),
}

impl DbTransaction<'_> {
    async fn commit(self) -> Result<(), sqlx::Error> {
        match self {
            Self::Postgres(tx) => tx.commit().await,
            Self::Mysql(tx) => tx.commit().await,
        }
    }

    async fn run(&mut self, statement: &Statement, output: &mut Output) -> Result<(), String> {
        match self {
            Self::Postgres(tx) => {
                let sql = if statement.rows {
                    format!(
                        "SELECT row_to_json(result) FROM ({}) AS result",
                        statement.sql
                    )
                } else {
                    statement.sql.clone()
                };
                // SQL is authored in the workflow or assembled from validated
                // identifiers. Item values are bound separately.
                let mut query = sqlx::query(AssertSqlSafe(sql));
                for param in &statement.params {
                    query = match param {
                        Value::Bool(value) => query.bind(value),
                        Value::Number(value) if value.is_i64() => query.bind(value.as_i64()),
                        Value::Number(value) if value.is_f64() => query.bind(value.as_f64()),
                        Value::Number(_) => {
                            return Err("PostgreSQL parameter exceeds signed 64-bit range".into());
                        }
                        Value::String(value) => query.bind(value),
                        Value::Null => query.bind(PgNull),
                        value => query.bind(Json(value)),
                    };
                }
                if statement.rows {
                    let mut rows = query.fetch(&mut **tx);
                    while let Some(row) = rows.try_next().await.map_err(db_error)? {
                        let Json(value): Json<Value> = row.try_get(0).map_err(db_error)?;
                        output.push(value)?;
                    }
                } else {
                    let result = query.execute(&mut **tx).await.map_err(db_error)?;
                    output.push(json!({"rowsAffected":result.rows_affected()}))?;
                }
            }
            Self::Mysql(tx) => {
                let mut query = sqlx::query(AssertSqlSafe(statement.sql.as_str()));
                for param in &statement.params {
                    query = match param {
                        Value::Bool(value) => query.bind(value),
                        Value::Number(value) if value.is_i64() => query.bind(value.as_i64()),
                        Value::Number(value) if value.is_u64() => query.bind(value.as_u64()),
                        Value::Number(value) => query.bind(value.as_f64()),
                        Value::String(value) => query.bind(value),
                        Value::Null => query.bind(Option::<String>::None),
                        value => query.bind(Json(value)),
                    };
                }
                if statement.rows {
                    let mut rows = query.fetch(&mut **tx);
                    while let Some(row) = rows.try_next().await.map_err(db_error)? {
                        output.push(mysql_values(row)?)?;
                    }
                } else {
                    let result = query.execute(&mut **tx).await.map_err(db_error)?;
                    output.push(json!({"rowsAffected":result.rows_affected()}))?;
                }
            }
        }
        Ok(())
    }
}

struct PgNull;

impl sqlx::Type<Postgres> for PgNull {
    fn type_info() -> sqlx::postgres::PgTypeInfo {
        sqlx::postgres::PgTypeInfo::with_oid(sqlx::postgres::types::Oid(0))
    }
}

impl sqlx::Encode<'_, Postgres> for PgNull {
    fn encode_by_ref(
        &self,
        _: &mut sqlx::postgres::PgArgumentBuffer,
    ) -> Result<sqlx::encode::IsNull, sqlx::error::BoxDynError> {
        Ok(sqlx::encode::IsNull::Yes)
    }
}

fn db_error(error: sqlx::Error) -> String {
    error.to_string()
}

fn mysql_values(row: MySqlRow) -> Result<Value, String> {
    let mut result = Map::new();
    for (index, column) in row.columns().iter().enumerate() {
        let ty = column.type_info().name();
        let value = if row.try_get_raw(index).map_err(db_error)?.is_null() {
            Value::Null
        } else {
            match ty {
                "BOOLEAN" => json!(row.try_get::<bool, _>(index).map_err(db_error)?),
                "TINYINT" | "SMALLINT" | "MEDIUMINT" | "INT" | "BIGINT" => {
                    json!(row.try_get::<i64, _>(index).map_err(db_error)?)
                }
                "TINYINT UNSIGNED" | "SMALLINT UNSIGNED" | "MEDIUMINT UNSIGNED"
                | "INT UNSIGNED" | "BIGINT UNSIGNED" | "YEAR" => {
                    json!(row.try_get::<u64, _>(index).map_err(db_error)?)
                }
                "FLOAT" => json!(row.try_get::<f32, _>(index).map_err(db_error)?),
                "DOUBLE" => json!(row.try_get::<f64, _>(index).map_err(db_error)?),
                "DATE" => json!(
                    row.try_get::<chrono::NaiveDate, _>(index)
                        .map_err(db_error)?
                ),
                "DATETIME" | "TIMESTAMP" => json!(
                    row.try_get::<chrono::NaiveDateTime, _>(index)
                        .map_err(db_error)?
                ),
                "JSON" => row.try_get::<Json<Value>, _>(index).map_err(db_error)?.0,
                "CHAR" | "VARCHAR" | "TINYTEXT" | "TEXT" | "MEDIUMTEXT" | "LONGTEXT" | "ENUM"
                | "SET" => json!(row.try_get::<String, _>(index).map_err(db_error)?),
                _ => {
                    return Err(format!(
                        "cast MySQL column `{}` ({ty}) to text in the query",
                        column.name()
                    ));
                }
            }
        };
        result.insert(column.name().into(), value);
    }
    Ok(Value::Object(result))
}

#[derive(Default)]
struct Output {
    rows: Vec<Value>,
    bytes: usize,
}

impl Output {
    fn push(&mut self, value: Value) -> Result<(), String> {
        self.bytes = self.bytes.saturating_add(
            serde_json::to_vec(&value)
                .map_err(|error| error.to_string())?
                .len()
                + 1,
        );
        if self.rows.len() == MAX_ROWS || self.bytes > MAX_BYTES {
            return Err(
                "database result exceeds 10,000 rows or 8 MiB; page results in the query".into(),
            );
        }
        self.rows.push(value);
        Ok(())
    }
}

struct Statement {
    sql: String,
    params: Vec<Value>,
    rows: bool,
}

impl Statement {
    fn new(db: Database, config: &Value, scope: &Scope<'_>) -> Result<Self, String> {
        let operation = config["operation"].as_str().unwrap_or("query");
        let render_json = |key: &str, default: &str| {
            let source = config[key].as_str().unwrap_or(default);
            let text = render_string(source, scope).map_err(|error| error.to_string())?;
            serde_json::from_str::<Value>(&text).map_err(|error| format!("{key}: {error}"))
        };
        if matches!(operation, "query" | "execute") {
            let sql = config["sql"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .trim_end_matches(';');
            if sql.is_empty() {
                return Err("enter a SQL statement".into());
            }
            let params = render_json("parameters", "[]")?
                .as_array()
                .cloned()
                .ok_or("parameters must be an array")?;
            return Ok(Self {
                sql: sql.to_owned(),
                params,
                rows: operation == "query",
            });
        }
        if !matches!(operation, "insert" | "upsert") {
            return Err("select a database operation".into());
        }
        let table = config["table"]
            .as_str()
            .unwrap_or_default()
            .split('.')
            .map(|part| db.ident(part))
            .collect::<Result<Vec<_>, _>>()?
            .join(".");
        let Value::Object(data) = render_json("values", "{}")? else {
            return Err("values must be an object".into());
        };
        if data.is_empty() || data.len() > 128 {
            return Err("provide values for 1 to 128 columns".into());
        }
        let columns = data
            .keys()
            .map(|name| db.ident(name))
            .collect::<Result<Vec<_>, _>>()?;
        let params: Vec<_> = data.values().cloned().collect();
        let markers: Vec<_> = (1..=columns.len())
            .map(|index| match db {
                Database::Postgres => format!("${index}"),
                Database::Mysql => "?".into(),
            })
            .collect();
        let mut sql = format!(
            "INSERT INTO {table} ({}) VALUES ({})",
            columns.join(", "),
            markers.join(", ")
        );
        if operation == "upsert" {
            let keys: Vec<_> = config["keys"]
                .as_str()
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .collect();
            if keys.iter().any(|key| !data.contains_key(*key)) {
                return Err("each conflict key must also be present in values".into());
            }
            let key_columns = keys
                .iter()
                .map(|key| db.ident(key))
                .collect::<Result<Vec<_>, _>>()?;
            let updates: Vec<_> = columns
                .iter()
                .filter(|column| !key_columns.contains(column))
                .map(|column| match db {
                    Database::Postgres => format!("{column} = EXCLUDED.{column}"),
                    Database::Mysql => format!("{column} = VALUES({column})"),
                })
                .collect();
            match db {
                Database::Postgres => {
                    sql.push_str(&format!(" ON CONFLICT ({})", key_columns.join(", ")));
                    if updates.is_empty() {
                        sql.push_str(" DO NOTHING");
                    } else {
                        sql.push_str(&format!(" DO UPDATE SET {}", updates.join(", ")));
                    }
                }
                Database::Mysql => {
                    sql.push_str(" ON DUPLICATE KEY UPDATE ");
                    if updates.is_empty() {
                        sql.push_str(&format!("{} = {}", key_columns[0], key_columns[0]));
                    } else {
                        sql.push_str(&updates.join(", "));
                    }
                }
            }
        }
        Ok(Self {
            sql,
            params,
            rows: false,
        })
    }
}

#[async_trait]
impl Node for Database {
    fn descriptor(&self) -> NodeDescriptor {
        let kind = self.kind();
        let (display, icon) = match self {
            Self::Postgres => ("PostgreSQL", "brand:postgresql"),
            Self::Mysql => ("MySQL", "brand:mysql"),
        };
        NodeDescriptor {
            kind: format!("integration.{kind}").into(),
            display_name: display.into(),
            category: "Integrations".into(),
            description: "Query, execute, insert or upsert with bound parameters.".into(),
            icon: icon.into(),
            inputs: vec!["main".into()],
            outputs: vec!["main".into()],
            dynamic_outputs: false,
            trigger: false,
            config_schema: json!({"fields":[
                {"name":"credential","label":"Database credential","type":"credential","required":true},
                {"name":"operation","label":"Operation","type":"select","default":"query",
                 "options":[{"value":"query","label":"Query rows"},{"value":"execute","label":"Execute statement"},
                            {"value":"insert","label":"Insert row"},{"value":"upsert","label":"Upsert row"}]},
                {"name":"sql","label":"SQL statement","type":"code","required":true,
                 "showIf":{"field":"operation","values":["query","execute"]}},
                {"name":"parameters","label":"Bound parameters (JSON array)","type":"code","expression":true,"default":"[]",
                 "showIf":{"field":"operation","values":["query","execute"]}},
                {"name":"table","label":"Table","type":"string","required":true,
                 "showIf":{"field":"operation","values":["insert","upsert"]}},
                {"name":"values","label":"Column values (JSON object)","type":"code","expression":true,"default":"{}",
                 "showIf":{"field":"operation","values":["insert","upsert"]}},
                {"name":"keys","label":"Conflict key columns (comma-separated)","type":"string","required":true,
                 "showIf":{"field":"operation","values":["upsert"]}}
            ]}),
            credentials: match self {
                Self::Postgres => POSTGRES_AUTH,
                Self::Mysql => MYSQL_AUTH,
            },
        }
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let credential = super::credential(&ctx, self.kind()).await?;
        let items = ctx.take_main();
        let scope = ctx.scope();
        let execute = async {
            let mut conn = self
                .connect(&credential)
                .await
                .map_err(NodeError::Execution)?;
            let mut tx = conn.begin().await.map_err(|error| {
                NodeError::Execution(credential.secrets.redact(&error.to_string()))
            })?;
            let mut output = Output::default();
            for (index, item) in items.iter().enumerate() {
                let statement = Statement::new(*self, ctx.config, &scope.item(item, &items, index))
                    .map_err(|error| NodeError::item(index, error))?;
                tx.run(&statement, &mut output)
                    .await
                    .map_err(|error| NodeError::item(index, credential.secrets.redact(&error)))?;
            }
            tx.commit().await.map_err(|error| {
                NodeError::Execution(credential.secrets.redact(&error.to_string()))
            })?;
            Ok(NodeResult::main(output.rows))
        };
        tokio::time::timeout(super::TIMEOUT, execute)
            .await
            .map_err(|_| NodeError::Execution("database operation timed out".into()))?
    }
}
