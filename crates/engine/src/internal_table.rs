use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub const KIND: &str = "core.internal_table";
pub const BATCH_LIMIT: usize = 100;
pub const PAGE: &str = "page";

#[derive(Debug, Clone, Default, PartialEq, Deserialize, JsonSchema)]
pub struct Cells {
    #[serde(default)]
    pub values: BTreeMap<Uuid, Value>,
    #[serde(default)]
    pub clear: BTreeSet<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum Edit {
    Create {
        cells: Cells,
    },
    Update {
        id: Uuid,
        revision: Option<i32>,
        cells: Cells,
    },
    Delete {
        id: Uuid,
        revision: Option<i32>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, JsonSchema)]
pub struct Query {
    pub limit: Option<usize>,
    pub cursor: Option<String>,
    #[serde(default)]
    pub filters: Vec<Filter>,
    pub search: Option<String>,
    pub label_column: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct Filter {
    pub column: Uuid,
    pub operator: Operator,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub upper: Value,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    Empty,
    NotEmpty,
    IsTrue,
    IsFalse,
    Equal,
    Contains,
    Less,
    Greater,
    Range,
}

impl Operator {
    pub fn takes_value(self) -> bool {
        !matches!(
            self,
            Self::Empty | Self::NotEmpty | Self::IsTrue | Self::IsFalse
        )
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    #[default]
    List,
    Get,
    Create,
    Update,
    Delete,
}

impl Operation {
    pub fn writes(self) -> bool {
        matches!(self, Self::Create | Self::Update | Self::Delete)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub table_id: Uuid,
    #[serde(default)]
    pub operation: Operation,
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(flatten)]
    pub cells: Cells,
    pub row_id: Option<Value>,
    pub revision: Option<Value>,
    pub limit: Option<Value>,
    pub cursor: Option<Value>,
}

impl Config {
    pub fn parse(config: &Value) -> Result<Self, String> {
        let config: Self = serde_json::from_value(config.clone()).map_err(|error| {
            format!("select a literal table, operation and column IDs: {error}")
        })?;
        if matches!(
            config.operation,
            Operation::Get | Operation::Update | Operation::Delete
        ) && config.row_id.is_none()
        {
            return Err("provide a row ID or row ID expression".into());
        }
        if config.filters.len() > 64 || config.cells.values.len() + config.cells.clear.len() > 64 {
            return Err("an internal table node allows at most 64 mappings".into());
        }
        Ok(config)
    }

    pub fn columns(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.filters
            .iter()
            .map(|filter| filter.column)
            .chain(self.cells.values.keys().copied())
            .chain(self.cells.clear.iter().copied())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    List(Query),
    Get(Vec<Uuid>),
    Edit(Vec<Edit>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub table: Uuid,
    pub action: Action,
}
