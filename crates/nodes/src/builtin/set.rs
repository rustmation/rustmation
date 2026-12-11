//! Edit Fields: adds or overwrites fields on every item.

use async_trait::async_trait;
use rustmation_expr::{Scope, render};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::descriptor;
use crate::util::{config, schema, set_path};
use crate::{MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems};

pub struct Set;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    #[serde(default)]
    assignments: Vec<Assignment>,
    /// Output only the assigned fields instead of extending the item.
    #[serde(default)]
    keep_only_set: bool,
}

#[derive(Debug, Deserialize)]
struct Assignment {
    /// Dot path, e.g. `user.name`.
    name: String,
    #[serde(default)]
    value: String,
    #[serde(default, rename = "type")]
    kind: ValueType,
}

#[derive(Debug, Default, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum ValueType {
    /// Keep whatever the template produced.
    #[default]
    Auto,
    String,
    Number,
    Boolean,
    Json,
}

fn convert(value: Value, kind: ValueType) -> Result<Value, String> {
    let text = || rustmation_expr::to_text(&value);
    Ok(match kind {
        ValueType::Auto => value,
        ValueType::String => Value::String(text()),
        ValueType::Number => match &value {
            Value::Number(_) => value,
            _ => {
                let n: f64 = text()
                    .trim()
                    .parse()
                    .map_err(|_| format!("`{}` is not a number", text()))?;
                json!(n)
            }
        },
        ValueType::Boolean => match &value {
            Value::Bool(_) => value,
            _ => match text().trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" => json!(true),
                "false" | "0" | "no" | "" => json!(false),
                other => return Err(format!("`{other}` is not a boolean")),
            },
        },
        ValueType::Json => match &value {
            Value::String(s) => {
                serde_json::from_str(s).map_err(|e| format!("invalid JSON: {e}"))?
            }
            _ => value,
        },
    })
}

fn set_item(cfg: &Config, scope: &Scope<'_>) -> Result<Value, String> {
    let mut target = if cfg.keep_only_set {
        Map::new()
    } else {
        scope.json.as_object().cloned().unwrap_or_default()
    };
    for assignment in &cfg.assignments {
        let value = render(&assignment.value, scope).map_err(|error| error.to_string())?;
        let value = convert(value, assignment.kind)
            .map_err(|error| format!("field `{}`: {error}", assignment.name))?;
        set_path(&mut target, assignment.name.trim(), value);
    }
    Ok(Value::Object(target))
}

#[async_trait]
impl Node for Set {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.set",
            "Edit Fields",
            "Data",
            "Add or change fields on each item. Values can use expressions.",
            "pencil-line",
            schema::form(vec![
                schema::field("assignments", "Fields to edit", "assignments"),
                schema::with(
                    schema::field("keepOnlySet", "Keep only edited fields", "boolean"),
                    "default",
                    json!(false),
                ),
            ]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: Config = config(ctx.config)?;
        if let Some(a) = cfg.assignments.iter().find(|a| a.name.trim().is_empty()) {
            return Err(NodeError::Config(format!(
                "assignment with value `{}` has no name",
                a.value
            )));
        }
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut out = Vec::with_capacity(items.len());
        let mut errors = Vec::new();
        let mut sources = ctx.output_sources();
        for (i, item) in items.iter().enumerate() {
            match set_item(&cfg, &scope.item(item, &items, i)) {
                Ok(value) => {
                    out.push(value);
                    sources.record(MAIN, (0, i), None);
                }
                Err(error) => ctx.item_error(&mut errors, i, item, error)?,
            }
        }
        ctx.record_sources(sources);
        Ok(NodeResult::with_errors(
            PortItems::from([(MAIN.into(), out)]),
            errors,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::test_support::{ctx, port};

    #[tokio::test]
    async fn sets_fields() {
        let config = json!({
            "assignments": [
                { "name": "greeting", "value": "Hi {{ $json.name }}" },
                { "name": "meta.age", "value": "{{ $json.age }}", "type": "number" },
                { "name": "flag", "value": "yes", "type": "boolean" }
            ]
        });
        let out = Set
            .execute(ctx(&config, vec![json!({ "name": "Ada", "age": "36" })]))
            .await
            .unwrap();
        assert_eq!(
            port(out, "main"),
            vec![
                json!({ "name": "Ada", "age": "36", "greeting": "Hi Ada", "meta": { "age": 36.0 }, "flag": true })
            ]
        );
    }

    #[tokio::test]
    async fn keep_only_set_and_errors() {
        let config = json!({ "keepOnlySet": true, "assignments": [{ "name": "n", "value": "{{ $json.x }}", "type": "number" }] });
        let out = Set
            .execute(ctx(&config, vec![json!({ "x": 2, "y": 3 })]))
            .await
            .unwrap();
        assert_eq!(port(out, "main"), vec![json!({ "n": 2 })]);

        let err = Set
            .execute(ctx(&config, vec![json!({ "x": "abc" })]))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("item 0"), "{err}");
    }
}
