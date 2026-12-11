use rustmation_expr::{Scope, is_template, render_value};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Database, DbTransaction, Output, Statement};

const MAX_LIMIT: u64 = 1_000;
const MAX_OFFSET: u64 = 1_000_000;
const MAX_FILTER_PARAMS: usize = 1_024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Filter {
    column: String,
    operator: Operator,
    #[serde(default)]
    value: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Operator {
    Eq,
    Ne,
    Lt,
    Lte,
    Gt,
    Gte,
    In,
    IsNull,
    IsNotNull,
}

impl Operator {
    fn sql(&self) -> &'static str {
        match self {
            Self::Eq => "=",
            Self::Ne => "<>",
            Self::Lt => "<",
            Self::Lte => "<=",
            Self::Gt => ">",
            Self::Gte => ">=",
            Self::In => "IN",
            Self::IsNull => "IS NULL",
            Self::IsNotNull => "IS NOT NULL",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Asc,
    Desc,
}

#[derive(Deserialize)]
struct Sort {
    column: String,
    direction: Direction,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Match {
    All,
    Any,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    namespace: String,
    relation: String,
    #[serde(default)]
    columns: Vec<String>,
    #[serde(default)]
    filters: Vec<Filter>,
    filter_match: Option<Match>,
    #[serde(default)]
    sort: Vec<Sort>,
    limit: Option<u64>,
    #[serde(default)]
    pagination: bool,
    #[serde(default)]
    offset: Value,
    #[serde(default)]
    unique_sort: bool,
}

pub(super) struct Selection {
    db: Database,
    config: Config,
    table: String,
}

impl Selection {
    pub(super) fn new(db: Database, config: &Value) -> Result<Self, String> {
        let config: Config = serde_json::from_value(config.clone())
            .map_err(|error| format!("invalid Select Rows configuration: {error}"))?;
        let schema = db.quote(&config.namespace)?;
        let relation = db.quote(&config.relation)?;
        if config.columns.len() > 256 || config.filters.len() > 64 || config.sort.len() > 32 {
            return Err("select up to 256 columns, 64 filters and 32 sort columns".into());
        }
        for column in config
            .columns
            .iter()
            .map(String::as_str)
            .chain(config.filters.iter().map(|filter| filter.column.as_str()))
            .chain(config.sort.iter().map(|sort| sort.column.as_str()))
        {
            db.quote(column)?;
        }
        if !(1..=MAX_LIMIT).contains(&config.limit.unwrap_or(100)) {
            return Err(format!("row limit must be between 1 and {MAX_LIMIT}"));
        }
        if config.pagination && !config.offset.as_str().is_some_and(is_template) {
            page_offset(&config.offset)?;
        }
        Ok(Self {
            db,
            config,
            table: format!("{schema}.{relation}"),
        })
    }

    fn bind(&self, params: &mut Vec<Value>, column: &str, value: Value) -> Result<String, String> {
        if params.len() >= MAX_FILTER_PARAMS {
            return Err("too many filter values".into());
        }
        if value.is_null() || value.is_array() || value.is_object() {
            return Err("use a scalar filter value, or use Is null / Is not null".into());
        }
        let marker = self.db.marker(params.len() + 1);
        if matches!(self.db, Database::Postgres) {
            // Let PostgreSQL coerce the JSON scalar to the actual column type (including domains).
            params.push(json!({ column: value }));
            let column = self.db.quote(column)?;
            Ok(format!(
                "(jsonb_populate_record(NULL::{}, {marker}::jsonb)).{column}",
                self.table
            ))
        } else {
            params.push(value);
            Ok(marker)
        }
    }

    fn statement(&self, scope: &Scope<'_>, keys: &[String]) -> Result<(Statement, u64), String> {
        let config = &self.config;
        let projection = if config.columns.is_empty() {
            "*".into()
        } else {
            config
                .columns
                .iter()
                .map(|column| self.db.quote(column))
                .collect::<Result<Vec<_>, _>>()?
                .join(", ")
        };
        let mut sql = format!("SELECT {projection} FROM {}", self.table);
        let mut params = Vec::new();
        let conditions = config
            .filters
            .iter()
            .map(|filter| {
                let column = self.db.quote(&filter.column)?;
                let operator = filter.operator.sql();
                match filter.operator {
                    Operator::IsNull | Operator::IsNotNull => Ok(format!("{column} {operator}")),
                    Operator::In => {
                        let values =
                            render_value(&filter.value, scope).map_err(|e| e.to_string())?;
                        let values = values
                            .as_array()
                            .filter(|values| !values.is_empty())
                            .ok_or("In needs a nonempty array")?;
                        let markers = values
                            .iter()
                            .map(|value| self.bind(&mut params, &filter.column, value.clone()))
                            .collect::<Result<Vec<_>, _>>()?;
                        Ok(format!("{column} {operator} ({})", markers.join(", ")))
                    }
                    _ => {
                        let value =
                            render_value(&filter.value, scope).map_err(|e| e.to_string())?;
                        let marker = self.bind(&mut params, &filter.column, value)?;
                        Ok(format!("{column} {operator} {marker}"))
                    }
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        if !conditions.is_empty() {
            let join = match config.filter_match {
                Some(Match::Any) => " OR ",
                _ => " AND ",
            };
            sql.push_str(" WHERE ");
            sql.push_str(&conditions.join(join));
        }

        if config.pagination && keys.is_empty() && (!config.unique_sort || config.sort.is_empty()) {
            return Err("pagination needs a primary key or an explicitly unique sort order".into());
        }
        let mut sort = config
            .sort
            .iter()
            .map(|sort| {
                let column = self.db.quote(&sort.column)?;
                let direction = match sort.direction {
                    Direction::Asc => "ASC",
                    Direction::Desc => "DESC",
                };
                Ok(format!("{column} {direction}"))
            })
            .collect::<Result<Vec<_>, String>>()?;
        for key in keys {
            if !config.sort.iter().any(|sort| sort.column == *key) {
                sort.push(format!("{} ASC", self.db.quote(key)?));
            }
        }
        if !sort.is_empty() {
            sql.push_str(" ORDER BY ");
            sql.push_str(&sort.join(", "));
        }

        let limit = config.limit.unwrap_or(100);
        let offset = if config.pagination {
            let value = render_value(&config.offset, scope).map_err(|e| e.to_string())?;
            page_offset(&value)?
        } else {
            0
        };
        sql.push_str(&format!(
            " LIMIT {} OFFSET {}",
            self.db.marker(params.len() + 1),
            self.db.marker(params.len() + 2)
        ));
        params.extend([json!(limit + u64::from(config.pagination)), json!(offset)]);
        Ok((
            Statement {
                sql,
                params,
                rows: true,
                legacy_pg_rows: false,
                modern: true,
                page_limit: config.pagination.then_some(limit as usize),
            },
            offset,
        ))
    }

    pub(super) async fn run(
        &self,
        tx: &mut DbTransaction<'_>,
        scope: &Scope<'_>,
        output: &mut Output,
    ) -> Result<Option<Value>, String> {
        let keys = if self.config.pagination {
            super::catalog::primary_key(tx, &self.config.namespace, &self.config.relation).await?
        } else {
            Vec::new()
        };
        let (statement, offset) = self.statement(scope, &keys)?;
        let more = tx.run(&statement, output).await?;
        let count = output.rows.len();
        let next = offset + count as u64;
        if more && next > MAX_OFFSET {
            return Err("next page exceeds the offset limit; narrow the filters".into());
        }
        Ok(self.config.pagination.then(
            || json!({"rowsReturned": count, "hasMore": more, "nextOffset": more.then_some(next)}),
        ))
    }
}

fn page_offset(value: &Value) -> Result<u64, String> {
    if value.is_null() || value.as_str() == Some("") {
        return Ok(0);
    }
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|offset| *offset <= MAX_OFFSET)
        .ok_or_else(|| format!("page offset must be an integer between 0 and {MAX_OFFSET}"))
}
