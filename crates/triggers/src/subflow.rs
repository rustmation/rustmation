use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const KIND: &str = "trigger.subflow";
pub const EXECUTE_KIND: &str = "core.executeFlow";
pub const MAX_DEPTH: i16 = 10;
pub const MAX_CALLS: usize = 1_000;

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Trigger {
    pub description: String,
    #[serde(deserialize_with = "schema")]
    pub input_schema: InputSchema,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct InputSchema {
    #[serde(rename = "type")]
    kind: Object,
    pub properties: BTreeMap<String, Property>,
    pub required: Vec<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Object {
    #[default]
    Object,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Property {
    #[serde(rename = "type")]
    kind: Type,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Type {
    String,
    Number,
    Integer,
    Boolean,
    Object,
    Array,
}

fn schema<'de, D: serde::Deserializer<'de>>(input: D) -> Result<InputSchema, D::Error> {
    let value = Value::deserialize(input)?;
    match value {
        Value::String(text) if text.trim().is_empty() => Ok(InputSchema::default()),
        Value::String(text) => serde_json::from_str(&text).map_err(serde::de::Error::custom),
        value => serde_json::from_value(value).map_err(serde::de::Error::custom),
    }
}

impl Trigger {
    pub fn parse(config: &Value) -> Result<Self, crate::Error> {
        let trigger: Self = if config.is_null() {
            Self::default()
        } else {
            serde_json::from_value(config.clone())?
        };
        let schema = &trigger.input_schema;
        if schema.properties.len() > 100
            || schema.properties.keys().any(|name| name.trim().is_empty())
        {
            return Err(crate::Error::Subflow(
                "define up to 100 named input properties".into(),
            ));
        }
        for field in &schema.required {
            if !schema.properties.contains_key(field) {
                return Err(crate::Error::Subflow(format!(
                    "required field `{field}` is not defined"
                )));
            }
        }
        Ok(trigger)
    }

    pub fn validate_item(&self, item: &Value) -> Result<(), crate::Error> {
        for (name, property) in &self.input_schema.properties {
            let Some(value) = item.get(name) else {
                if self.input_schema.required.contains(name) {
                    return Err(crate::Error::Subflow(format!(
                        "missing required field `{name}`"
                    )));
                }
                continue;
            };
            let valid = match property.kind {
                Type::String => value.is_string(),
                Type::Number => value.is_number(),
                Type::Integer => value.as_f64().is_some_and(|number| number.fract() == 0.0),
                Type::Boolean => value.is_boolean(),
                Type::Object => value.is_object(),
                Type::Array => value.is_array(),
            };
            if !valid {
                return Err(crate::Error::Subflow(format!(
                    "field `{name}` must have type {:?}",
                    property.kind
                )));
            }
        }
        Ok(())
    }
}
