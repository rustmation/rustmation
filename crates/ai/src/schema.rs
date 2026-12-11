use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

/// Supported local JSON Schema subset. There is no reference resolution or
/// untrusted code execution during validation.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Schema {
    #[serde(rename = "type")]
    kind: Option<Kind>,
    properties: BTreeMap<String, Schema>,
    required: Vec<String>,
    items: Option<Box<Schema>>,
    additional_properties: Option<bool>,
    #[serde(rename = "enum")]
    values: Option<Vec<Value>>,
    #[serde(rename = "description")]
    _description: Option<String>,
    #[serde(rename = "title")]
    _title: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Object,
    Array,
    String,
    Number,
    Integer,
    Boolean,
    Null,
}

impl Schema {
    pub fn check(&self, value: &Value) -> Result<(), String> {
        self.check_at(value, "$")
    }

    fn check_at(&self, value: &Value, path: &str) -> Result<(), String> {
        if let Some(kind) = &self.kind {
            let valid = match kind {
                Kind::Object => value.is_object(),
                Kind::Array => value.is_array(),
                Kind::String => value.is_string(),
                Kind::Number => value.is_number(),
                Kind::Integer => value.as_f64().is_some_and(|number| number.fract() == 0.0),
                Kind::Boolean => value.is_boolean(),
                Kind::Null => value.is_null(),
            };
            if !valid {
                return Err(format!("{path}: expected {kind:?}"));
            }
        }
        if self
            .values
            .as_ref()
            .is_some_and(|options| !options.contains(value))
        {
            return Err(format!("{path}: value is outside the enum"));
        }
        if let Some(object) = value.as_object() {
            for name in &self.required {
                if !object.contains_key(name) {
                    return Err(format!("{path}: missing required property `{name}`"));
                }
            }
            for (name, value) in object {
                if let Some(schema) = self.properties.get(name) {
                    schema.check_at(value, &format!("{path}.{name}"))?;
                } else if self.additional_properties == Some(false) {
                    return Err(format!("{path}: unexpected property `{name}`"));
                }
            }
        }
        if let (Some(items), Some(schema)) = (value.as_array(), &self.items) {
            for (index, item) in items.iter().enumerate() {
                schema.check_at(item, &format!("{path}[{index}]"))?;
            }
        }
        Ok(())
    }
}
