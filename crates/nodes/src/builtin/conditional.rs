//! If, Filter and Switch: route or drop items by structured conditions.

use std::collections::BTreeMap;

use async_trait::async_trait;
use rustmation_expr::ConditionGroup;
use serde::Deserialize;
use serde_json::{Value, json};

use super::descriptor;
use crate::util::{config, schema};
use crate::{ItemError, Items, MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult};

#[derive(Debug, Default, Deserialize)]
struct ConditionConfig {
    #[serde(default)]
    conditions: ConditionGroup,
}

/// Evaluates `group` for each item and returns the per-item results.
fn evaluate_all(
    ctx: &NodeContext<'_>,
    items: &Items,
    group: &ConditionGroup,
) -> Result<(Vec<Option<bool>>, Vec<ItemError>), NodeError> {
    let scope = ctx.scope();
    let mut matches = Vec::with_capacity(items.len());
    let mut errors = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match group.evaluate(&scope.item(item, items, i)) {
            Ok(value) => matches.push(Some(value)),
            Err(error) => {
                ctx.item_error(&mut errors, i, item, error)?;
                matches.push(None);
            }
        }
    }
    Ok((matches, errors))
}

fn conditions_field() -> Value {
    schema::field("conditions", "Conditions", "conditions")
}

/// Routes each item to `true` or `false`.
pub struct If;

#[async_trait]
impl Node for If {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            outputs: vec!["true".into(), "false".into()],
            ..descriptor(
                "core.if",
                "If",
                "Flow",
                "Routes each item to the true or false output depending on conditions.",
                "split",
                schema::form(vec![conditions_field()]),
            )
        }
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: ConditionConfig = config(ctx.config)?;
        let items = ctx.take_main();
        let (matches, errors) = evaluate_all(&ctx, &items, &cfg.conditions)?;
        let (mut yes, mut no) = (Vec::new(), Vec::new());
        let mut sources = ctx.output_sources();
        for (i, (item, matched)) in items.into_iter().zip(matches).enumerate() {
            match matched {
                Some(true) => {
                    yes.push(item);
                    sources.record("true", (0, i), None);
                }
                Some(false) => {
                    no.push(item);
                    sources.record("false", (0, i), None);
                }
                None => {}
            }
        }
        ctx.record_sources(sources);
        Ok(NodeResult::with_errors(
            BTreeMap::from([("true".to_owned(), yes), ("false".to_owned(), no)]),
            errors,
        ))
    }
}

/// Keeps only the items that match.
pub struct Filter;

#[async_trait]
impl Node for Filter {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.filter",
            "Filter",
            "Flow",
            "Keeps only the items that match the conditions.",
            "filter",
            schema::form(vec![conditions_field()]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: ConditionConfig = config(ctx.config)?;
        let items = ctx.take_main();
        let (matches, errors) = evaluate_all(&ctx, &items, &cfg.conditions)?;
        let mut sources = ctx.output_sources();
        let out = items
            .into_iter()
            .zip(matches)
            .enumerate()
            .filter_map(|(i, (item, matched))| {
                (matched == Some(true)).then(|| {
                    sources.record(MAIN, (0, i), None);
                    item
                })
            })
            .collect();
        ctx.record_sources(sources);
        Ok(NodeResult::with_errors(
            BTreeMap::from([(MAIN.into(), out)]),
            errors,
        ))
    }
}

/// Routes items to one of several outputs. Output `i` belongs to rule `i`;
/// `fallback` receives items no rule matched.
pub struct Switch;

pub const FALLBACK: &str = "fallback";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwitchConfig {
    #[serde(default)]
    rules: Vec<Rule>,
    #[serde(default)]
    mode: SwitchMode,
    #[serde(default)]
    fallback: bool,
}

#[derive(Debug, Default, Deserialize)]
struct Rule {
    #[serde(default)]
    conditions: ConditionGroup,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SwitchMode {
    /// Send an item to the first matching rule only.
    #[default]
    First,
    /// Send an item to every matching rule.
    All,
}

#[async_trait]
impl Node for Switch {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            outputs: vec![],
            dynamic_outputs: true,
            ..descriptor(
                "core.switch",
                "Switch",
                "Flow",
                "Routes items to one output per rule; unmatched items go to the fallback output.",
                "signpost",
                schema::form(vec![
                    schema::field("rules", "Routing rules", "rules"),
                    schema::select(
                        "mode",
                        "Mode",
                        &[
                            ("first", "First matching rule"),
                            ("all", "All matching rules"),
                        ],
                        "first",
                    ),
                    schema::with(
                        schema::field("fallback", "Fallback output", "boolean"),
                        "default",
                        json!(false),
                    ),
                ]),
            )
        }
    }

    fn output_ports(&self, config_value: &Value) -> Vec<String> {
        let cfg: SwitchConfig = config(config_value).unwrap_or_default();
        let mut ports: Vec<String> = (0..cfg.rules.len()).map(|i| i.to_string()).collect();
        if cfg.fallback {
            ports.push(FALLBACK.into());
        }
        ports
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: SwitchConfig = config(ctx.config)?;
        if cfg.rules.is_empty() {
            return Err(NodeError::Config("add at least one rule".into()));
        }
        let items = ctx.take_main();
        let mut out: BTreeMap<String, Items> = self
            .output_ports(ctx.config)
            .into_iter()
            .map(|p| (p, Vec::new()))
            .collect();
        let scope = ctx.scope();
        let mut sources = ctx.output_sources();
        let mut errors = Vec::new();
        let mut matching = Vec::new();
        'items: for (i, item) in items.iter().enumerate() {
            matching.clear();
            let s = scope.item(item, &items, i);
            for (r, rule) in cfg.rules.iter().enumerate() {
                match rule.conditions.evaluate(&s) {
                    Ok(true) => {
                        matching.push(r);
                        if cfg.mode == SwitchMode::First {
                            break;
                        }
                    }
                    Ok(false) => {}
                    Err(error) => {
                        ctx.item_error(&mut errors, i, item, error)?;
                        continue 'items;
                    }
                }
            }
            for rule in &matching {
                let port = rule.to_string();
                out.get_mut(&port).expect("port exists").push(item.clone());
                sources.record(&port, (0, i), None);
            }
            if matching.is_empty() && cfg.fallback {
                out.get_mut(FALLBACK)
                    .expect("port exists")
                    .push(item.clone());
                sources.record(FALLBACK, (0, i), None);
            }
        }
        debug_assert!(!out.contains_key(MAIN));
        ctx.record_sources(sources);
        Ok(NodeResult::with_errors(out, errors))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::test_support::{ctx, port};

    fn adults() -> Value {
        json!({ "conditions": { "conditions": [
            { "left": "{{ $json.age }}", "operator": "gte", "right": "18" }
        ] } })
    }

    fn people() -> Items {
        vec![
            json!({ "age": 12 }),
            json!({ "age": 30 }),
            json!({ "age": 18 }),
        ]
    }

    #[tokio::test]
    async fn if_routes_items() {
        let config = adults();
        let out = If.execute(ctx(&config, people())).await.unwrap();
        let NodeResult::Output(ports) = out else {
            panic!()
        };
        assert_eq!(ports["true"].len(), 2);
        assert_eq!(ports["false"], vec![json!({ "age": 12 })]);
    }

    #[tokio::test]
    async fn filter_keeps_matches() {
        let config = adults();
        let out = Filter.execute(ctx(&config, people())).await.unwrap();
        assert_eq!(port(out, "main").len(), 2);
    }

    #[tokio::test]
    async fn switch_routes_with_fallback() {
        let config = json!({
            "fallback": true,
            "rules": [
                { "conditions": { "conditions": [{ "left": "{{ $json.age }}", "operator": "lt", "right": "13" }] } },
                { "conditions": { "conditions": [{ "left": "{{ $json.age }}", "operator": "lt", "right": "20" }] } }
            ]
        });
        assert_eq!(Switch.output_ports(&config), vec!["0", "1", "fallback"]);
        let NodeResult::Output(ports) = Switch.execute(ctx(&config, people())).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(ports["0"], vec![json!({ "age": 12 })]);
        assert_eq!(ports["1"], vec![json!({ "age": 18 })]);
        assert_eq!(ports["fallback"], vec![json!({ "age": 30 })]);

        let mut all = config.clone();
        all["mode"] = json!("all");
        let NodeResult::Output(ports) = Switch.execute(ctx(&all, people())).await.unwrap() else {
            panic!()
        };
        assert_eq!(ports["1"].len(), 2);
    }
}
