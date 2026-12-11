//! Merge: combines input branches or forwards a selected branch.

use std::collections::HashMap;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};

use super::descriptor;
use crate::util::{config, get_path, merge_objects, schema};
use crate::{MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult};

pub struct Merge;

pub const INPUT1: &str = "input1";
pub const INPUT2: &str = "input2";
const MAX_INPUTS: usize = 16;

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    mode: Mode,
    field1: String,
    field2: String,
    join: Join,
    input_count: Option<Value>,
    branch: Option<Value>,
}

impl Config {
    fn input_count(&self) -> Result<usize, NodeError> {
        if matches!(self.mode, Mode::CombineByPosition | Mode::CombineByField) {
            return Ok(2);
        }
        selection(self.input_count.as_ref(), 2, 2, MAX_INPUTS, "input count")
    }

    fn branch(&self, count: usize) -> Result<usize, NodeError> {
        selection(self.branch.as_ref(), 1, 1, count, "branch")
    }
}

fn selection(
    value: Option<&Value>,
    default: usize,
    min: usize,
    max: usize,
    label: &str,
) -> Result<usize, NodeError> {
    let Some(value) = value else {
        return Ok(default);
    };
    let number = match value {
        // The editor's select controls emit decimal strings.
        Value::String(value) if value.bytes().all(|byte| byte.is_ascii_digit()) => {
            value.parse::<usize>().ok()
        }
        Value::Number(value) => value
            .as_f64()
            .filter(|value| value.fract() == 0.0 && *value >= min as f64 && *value <= max as f64)
            .map(|value| value as usize),
        _ => None,
    };
    number
        .filter(|number| (min..=max).contains(number))
        .ok_or_else(|| NodeError::Config(format!("{label} must be an integer from {min} to {max}")))
}

fn input_port(number: usize) -> String {
    format!("input{number}")
}

fn number_select(name: &str, label: &str, first: usize) -> Value {
    let options: Vec<_> = (first..=MAX_INPUTS)
        .map(|number| json!({"value": number.to_string(), "label": number.to_string()}))
        .collect();
    json!({"name": name, "label": label, "type": "select", "options": options, "default": first.to_string()})
}

#[derive(Debug, Default, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Mode {
    /// All items in input-port order.
    #[default]
    Append,
    /// Return only the items of a single input.
    ChooseBranch,
    /// Pairs item n of both inputs (stops at the shorter input).
    CombineByPosition,
    /// Pairs items whose fields match.
    CombineByField,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Join {
    /// Only items with a match.
    #[default]
    Inner,
    /// Every item of input 1, merged with matches if any.
    Left,
}

#[async_trait]
impl Node for Merge {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            inputs: vec![INPUT1.into(), INPUT2.into()],
            ..descriptor(
                "core.merge",
                "Merge",
                "Flow",
                "Waits for its branches, then combines their items or forwards a selected branch.",
                "merge",
                schema::form(vec![
                    schema::select(
                        "mode",
                        "Mode",
                        &[
                            ("append", "Append"),
                            ("chooseBranch", "Choose branch"),
                            ("combineByPosition", "Combine by position"),
                            ("combineByField", "Combine by matching field"),
                        ],
                        "append",
                    ),
                    schema::show_if(
                        number_select("inputCount", "Number of inputs", 2),
                        "mode",
                        &["append", "chooseBranch"],
                    ),
                    schema::show_if(
                        number_select("branch", "Input to forward", 1),
                        "mode",
                        &["chooseBranch"],
                    ),
                    schema::show_if(
                        schema::field("field1", "Field in input 1", "string"),
                        "mode",
                        &["combineByField"],
                    ),
                    schema::show_if(
                        schema::field("field2", "Field in input 2", "string"),
                        "mode",
                        &["combineByField"],
                    ),
                    schema::show_if(
                        schema::select(
                            "join",
                            "Keep",
                            &[
                                ("inner", "Matching items only"),
                                ("left", "All items of input 1"),
                            ],
                            "inner",
                        ),
                        "mode",
                        &["combineByField"],
                    ),
                ]),
            )
        }
    }

    fn input_ports(&self, value: &Value) -> Vec<String> {
        let count = config::<Config>(value)
            .and_then(|config| config.input_count())
            .unwrap_or(2);
        (1..=count).map(input_port).collect()
    }

    fn check_config(&self, value: &Value) -> Result<(), String> {
        let config: Config = config(value).map_err(|error| error.to_string())?;
        let count = config.input_count().map_err(|error| error.to_string())?;
        if matches!(config.mode, Mode::ChooseBranch) {
            config.branch(count).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: Config = config(ctx.config)?;
        let count = cfg.input_count()?;
        let mut sources = ctx.output_sources();
        let mut take = |number| ctx.inputs.remove(&input_port(number)).unwrap_or_default();
        let out = match cfg.mode {
            Mode::Append | Mode::ChooseBranch => {
                let inputs = if matches!(cfg.mode, Mode::ChooseBranch) {
                    let branch = cfg.branch(count)?;
                    branch..=branch
                } else {
                    1..=count
                };
                inputs
                    .flat_map(|number| {
                        let items = take(number);
                        if sources.track() {
                            for index in 0..items.len() {
                                sources.record(MAIN, (number - 1, index), None);
                            }
                        }
                        items
                    })
                    .collect()
            }
            Mode::CombineByPosition => take(1)
                .iter()
                .zip(&take(2))
                .enumerate()
                .map(|(i, (x, y))| {
                    sources.record(MAIN, (0, i), Some((1, i)));
                    merge_objects(x, y)
                })
                .collect(),
            Mode::CombineByField => {
                if cfg.field1.trim().is_empty() || cfg.field2.trim().is_empty() {
                    return Err(NodeError::Config("both match fields are required".into()));
                }
                let key = |item: &Value, field: &str| {
                    get_path(item, field.trim()).map(rustmation_expr::to_text)
                };
                let a = take(1);
                let b = take(2);
                let mut index: HashMap<String, Vec<(usize, &Value)>> = HashMap::new();
                for (j, item) in b.iter().enumerate() {
                    if let Some(k) = key(item, &cfg.field2) {
                        index.entry(k).or_default().push((j, item));
                    }
                }
                let mut out = Vec::new();
                for (i, item) in a.iter().enumerate() {
                    match key(item, &cfg.field1).and_then(|k| index.get(&k)) {
                        Some(matches) => {
                            out.extend(matches.iter().map(|(j, matched)| {
                                sources.record(MAIN, (0, i), Some((1, *j)));
                                merge_objects(item, matched)
                            }));
                        }
                        None if cfg.join == Join::Left => {
                            sources.record(MAIN, (0, i), None);
                            out.push(item.clone());
                        }
                        None => {}
                    }
                }
                out
            }
        };
        ctx.record_sources(sources);
        Ok(NodeResult::main(out))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::PortItems;
    use crate::builtin::test_support::{ctx_ports, port};

    fn inputs() -> PortItems {
        PortItems::from([
            (
                INPUT1.into(),
                vec![json!({ "id": 1, "a": "x" }), json!({ "id": 2, "a": "y" })],
            ),
            (INPUT2.into(), vec![json!({ "ref": 2, "b": true })]),
        ])
    }

    #[tokio::test]
    async fn appends_and_combines() {
        assert_eq!(
            port(
                Merge
                    .execute(ctx_ports(&Value::Null, inputs()))
                    .await
                    .unwrap(),
                "main"
            ),
            vec![
                json!({"id": 1, "a": "x"}),
                json!({"id": 2, "a": "y"}),
                json!({"ref": 2, "b": true})
            ]
        );

        let pos = json!({ "mode": "combineByPosition" });
        assert_eq!(
            port(
                Merge.execute(ctx_ports(&pos, inputs())).await.unwrap(),
                "main"
            ),
            vec![json!({ "id": 1, "a": "x", "ref": 2, "b": true })]
        );
    }

    #[tokio::test]
    async fn combines_by_field() {
        let inner = json!({ "mode": "combineByField", "field1": "id", "field2": "ref" });
        assert_eq!(
            port(
                Merge.execute(ctx_ports(&inner, inputs())).await.unwrap(),
                "main"
            ),
            vec![json!({ "id": 2, "a": "y", "ref": 2, "b": true })]
        );
        let left =
            json!({ "mode": "combineByField", "field1": "id", "field2": "ref", "join": "left" });
        assert_eq!(
            port(
                Merge.execute(ctx_ports(&left, inputs())).await.unwrap(),
                "main"
            )
            .len(),
            2
        );
    }

    #[tokio::test]
    async fn missing_input_counts_as_empty() {
        let append = json!({});
        let only_one = PortItems::from([(INPUT2.into(), vec![json!({ "z": 1 })])]);
        assert_eq!(
            port(
                Merge.execute(ctx_ports(&append, only_one)).await.unwrap(),
                "main"
            )
            .len(),
            1
        );
    }

    #[tokio::test]
    async fn configurable_inputs_are_numbered_and_choose_branch_never_falls_back() {
        let append = json!({"mode": "append", "inputCount": 10});
        assert_eq!(
            Merge.input_ports(&append),
            (1..=10).map(input_port).collect::<Vec<_>>()
        );
        let input = PortItems::from([
            ("input10".into(), vec![json!({"n": 10})]),
            ("input2".into(), vec![json!({"n": 2})]),
        ]);
        let cases = [
            (append, vec![json!({"n": 2}), json!({"n": 10})]),
            (
                json!({"mode": "chooseBranch", "inputCount": "10", "branch": "10"}),
                vec![json!({"n": 10})],
            ),
            (
                json!({"mode": "chooseBranch", "inputCount": "10", "branch": "3"}),
                vec![],
            ),
        ];
        for (config, expected) in cases {
            assert_eq!(
                port(
                    Merge
                        .execute(ctx_ports(&config, input.clone()))
                        .await
                        .unwrap(),
                    "main"
                ),
                expected
            );
        }
        assert!(
            Merge
                .check_config(&json!({"mode": "chooseBranch", "inputCount": 3, "branch": 4}))
                .is_err()
        );
        assert!(Merge.check_config(&json!({"inputCount": 17})).is_err());
        let position = json!({"mode": "combineByPosition", "inputCount": 10});
        assert_eq!(Merge.input_ports(&position), [INPUT1, INPUT2]);
    }
}
