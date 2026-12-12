//! Merge: combines input branches or forwards a selected branch.

use std::collections::HashMap;
use std::io::{self, Write};

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::descriptor;
use crate::util::{config, get_path, schema};
use crate::{
    InputItem, Items, MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, OutputSources,
};

pub struct Merge;

pub const INPUT1: &str = "input1";
pub const INPUT2: &str = "input2";
const MAX_INPUTS: usize = 16;
const MAX_COMBINE_INPUTS: usize = 4;
const MAX_COMBINE_ROWS: usize = 100_000;
const MAX_COMBINE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    mode: Mode,
    field1: String,
    field2: String,
    field3: String,
    field4: String,
    join: Join,
    input_count: Option<Value>,
    combine_input_count: Option<Value>,
    branch: Option<Value>,
}

impl Config {
    fn input_count(&self) -> Result<usize, NodeError> {
        if matches!(self.mode, Mode::CombineByPosition | Mode::CombineByField) {
            return selection(
                self.combine_input_count.as_ref(),
                2,
                2,
                MAX_COMBINE_INPUTS,
                "combine input count",
            );
        }
        selection(self.input_count.as_ref(), 2, 2, MAX_INPUTS, "input count")
    }

    fn branch(&self, count: usize) -> Result<usize, NodeError> {
        selection(self.branch.as_ref(), 1, 1, count, "branch")
    }

    fn match_fields(&self, count: usize) -> Result<impl Iterator<Item = &str>, NodeError> {
        let fields = [&self.field1, &self.field2, &self.field3, &self.field4];
        let fields = fields.into_iter().take(count).map(|field| field.trim());
        if let Some(port) = fields.clone().position(str::is_empty) {
            return Err(NodeError::Config(format!(
                "match field for input {} is required",
                port + 1
            )));
        }
        Ok(fields)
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

fn number_select(name: &str, label: &str, first: usize, last: usize) -> Value {
    let options: Vec<_> = (first..=last)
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
    /// Combines item n of each input (stops at the shortest input).
    CombineByPosition,
    /// Combines items whose fields match.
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
                        number_select("inputCount", "Number of inputs", 2, MAX_INPUTS),
                        "mode",
                        &["append", "chooseBranch"],
                    ),
                    schema::show_if(
                        number_select(
                            "combineInputCount",
                            "Number of inputs",
                            2,
                            MAX_COMBINE_INPUTS,
                        ),
                        "mode",
                        &["combineByPosition", "combineByField"],
                    ),
                    schema::show_if(
                        number_select("branch", "Input to forward", 1, MAX_INPUTS),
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
                    schema::with(
                        schema::field("field3", "Field in input 3", "string"),
                        "showIf",
                        json!({"mode": ["combineByField"], "combineInputCount": ["3", "4"]}),
                    ),
                    schema::with(
                        schema::field("field4", "Field in input 4", "string"),
                        "showIf",
                        json!({"mode": ["combineByField"], "combineInputCount": ["4"]}),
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
        if matches!(config.mode, Mode::CombineByField) && count > 2 {
            let _ = config
                .match_fields(count)
                .map_err(|error| error.to_string())?;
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
            Mode::CombineByPosition | Mode::CombineByField => {
                combine(&cfg, (1..=count).map(take).collect(), &mut sources)?
            }
        };
        ctx.record_sources(sources);
        Ok(NodeResult::main(out))
    }
}

fn combine(
    cfg: &Config,
    inputs: Vec<Items>,
    sources: &mut OutputSources,
) -> Result<Items, NodeError> {
    let mut output = Combiner {
        inputs: &inputs,
        sources,
        rows: Vec::new(),
        budget: (inputs.len() > 2).then_some(ByteBudget(MAX_COMBINE_BYTES - 1)),
    };
    if matches!(cfg.mode, Mode::CombineByPosition) {
        let shortest = inputs.iter().map(Vec::len).min().unwrap_or_default();
        let mut parents = [(0, 0); MAX_COMBINE_INPUTS];
        for row in 0..shortest {
            for (port, parent) in parents[..inputs.len()].iter_mut().enumerate() {
                *parent = (port, row);
            }
            output.emit(&parents[..inputs.len()])?;
        }
    } else {
        let key = |item: &Value, field: &str| get_path(item, field).map(wormation_expr::to_text);
        let mut fields = cfg.match_fields(inputs.len())?;
        let first = fields.next().expect("at least two match fields");
        let indexes: Vec<_> = inputs[1..]
            .iter()
            .zip(fields)
            .map(|(items, field)| {
                let mut index = HashMap::<_, Vec<usize>>::new();
                for (row, item) in items.iter().enumerate() {
                    if let Some(key) = key(item, field) {
                        index.entry(key).or_default().push(row);
                    }
                }
                index
            })
            .collect();
        let mut parents = Vec::with_capacity(inputs.len());
        let mut matches = Vec::with_capacity(indexes.len());
        for (row, item) in inputs[0].iter().enumerate() {
            let value = key(item, first);
            matches.clear();
            matches.extend(indexes.iter().map(|index| {
                value
                    .as_ref()
                    .and_then(|value| index.get(value))
                    .map_or(&[][..], Vec::as_slice)
            }));
            if cfg.join == Join::Inner && matches.iter().any(|rows| rows.is_empty()) {
                continue;
            }
            parents.clear();
            parents.push((0, row));
            output.emit_matches(&matches, 1, &mut parents)?;
        }
    }
    Ok(output.rows)
}

struct Combiner<'a> {
    inputs: &'a [Items],
    sources: &'a mut OutputSources,
    rows: Items,
    budget: Option<ByteBudget>,
}

impl Combiner<'_> {
    fn emit_matches(
        &mut self,
        matches: &[&[usize]],
        port: usize,
        parents: &mut Vec<InputItem>,
    ) -> Result<(), NodeError> {
        match matches.split_first() {
            None => self.emit(parents),
            Some(([], rest)) => self.emit_matches(rest, port + 1, parents),
            Some((rows, rest)) => {
                for &row in *rows {
                    parents.push((port, row));
                    self.emit_matches(rest, port + 1, parents)?;
                    parents.pop();
                }
                Ok(())
            }
        }
    }

    fn emit(&mut self, parents: &[InputItem]) -> Result<(), NodeError> {
        if self.budget.is_some() && self.rows.len() == MAX_COMBINE_ROWS {
            return Err(NodeError::Execution(
                "Merge output exceeds 100,000 rows".into(),
            ));
        }
        let item = if let [(port, row)] = parents {
            self.inputs[*port][*row].clone()
        } else {
            Value::Object(
                parents
                    .iter()
                    .filter_map(|&(port, row)| self.inputs[port][row].as_object())
                    .flat_map(Map::iter)
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
            )
        };
        if let Some(budget) = &mut self.budget {
            // Count the separator (or opening bracket) before each row.
            budget
                .write_all(b" ")
                .and_then(|()| serde_json::to_writer(budget, &item).map_err(io::Error::other))
                .map_err(|_| NodeError::Execution("Merge output exceeds 16 MiB".into()))?;
        }
        self.sources.record_many(MAIN, parents);
        self.rows.push(item);
        Ok(())
    }
}

struct ByteBudget(usize);

impl Write for ByteBudget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other("Merge output limit"))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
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

    fn colliding_join_keys() -> PortItems {
        PortItems::from([
            (INPUT1.into(), vec![json!({"order":"42", "customer":"Ada"})]),
            (
                INPUT2.into(),
                vec![json!({"ref":"42", "order":"warehouse-order", "warehouse":"north"})],
            ),
            (
                "input3".into(),
                vec![json!({"lookup":"42", "ref":"shipping-ref", "shipping":"express"})],
            ),
        ])
    }

    #[tokio::test]
    async fn chaining_field_joins_loses_original_keys_when_fields_collide() {
        let pair = |first, second| json!({"mode":"combineByField","field1":first,"field2":second});
        let mut inputs = colliding_join_keys();
        let third = inputs.remove("input3").unwrap();
        let intermediate = port(
            Merge
                .execute(ctx_ports(&pair("order", "ref"), inputs))
                .await
                .unwrap(),
            MAIN,
        );
        assert_eq!(intermediate[0]["order"], "warehouse-order");
        let chained = port(
            Merge
                .execute(ctx_ports(
                    &pair("order", "lookup"),
                    PortItems::from([(INPUT1.into(), intermediate), (INPUT2.into(), third)]),
                ))
                .await
                .unwrap(),
            MAIN,
        );
        assert!(
            chained.is_empty(),
            "the second join can no longer see the original order key"
        );
        let native = json!({
            "mode": "combineByField", "combineInputCount": 3,
            "field1": "order", "field2": "ref", "field3": "lookup"
        });
        let combined = port(
            Merge
                .execute(ctx_ports(&native, colliding_join_keys()))
                .await
                .unwrap(),
            MAIN,
        );
        assert_eq!(
            combined,
            [json!({
                "order":"warehouse-order", "customer":"Ada", "ref":"shipping-ref",
                "warehouse":"north", "lookup":"42", "shipping":"express"
            })]
        );
    }

    #[tokio::test]
    async fn four_inputs_preserve_duplicate_order_and_left_rows() {
        let inputs = PortItems::from([
            (
                INPUT1.into(),
                vec![json!({"key":7}), json!({"missing":true})],
            ),
            (
                INPUT2.into(),
                vec![json!({"ref":"7","second":1}), json!({"ref":7,"second":2})],
            ),
            (
                "input3".into(),
                vec![
                    json!({"nested":{"key":7},"third":1}),
                    json!({"nested":{"key":7},"third":2}),
                ],
            ),
        ]);
        let mut cfg = json!({"mode":"combineByField","combineInputCount":"4","field1":"key","field2":"ref","field3":"nested.key","field4":"key"});
        let inner = port(
            Merge
                .execute(ctx_ports(&cfg, inputs.clone()))
                .await
                .unwrap(),
            MAIN,
        );
        assert!(inner.is_empty());
        cfg["join"] = json!("left");
        let left = port(
            Merge
                .execute(ctx_ports(&cfg, inputs.clone()))
                .await
                .unwrap(),
            MAIN,
        );
        assert_eq!(
            &left[..4]
                .iter()
                .map(|row| (row["second"].as_i64(), row["third"].as_i64()))
                .collect::<Vec<_>>(),
            &[
                (Some(1), Some(1)),
                (Some(1), Some(2)),
                (Some(2), Some(1)),
                (Some(2), Some(2))
            ]
        );
        assert_eq!(left[4], json!({"missing":true}));

        let position = json!({"mode":"combineByPosition","combineInputCount":"4"});
        let empty = port(
            Merge
                .execute(ctx_ports(&position, inputs.clone()))
                .await
                .unwrap(),
            MAIN,
        );
        assert!(empty.is_empty());
        let mut inputs = inputs;
        inputs.insert("input4".into(), vec![json!({"second":"last"})]);
        let combined = port(
            Merge.execute(ctx_ports(&position, inputs)).await.unwrap(),
            MAIN,
        );
        assert_eq!(
            combined,
            [json!({"key":7,"ref":"7","second":"last","nested":{"key":7},"third":1})]
        );
    }

    #[tokio::test]
    async fn multi_input_output_is_bounded_before_returning_results() {
        let duplicates = vec![json!({"key":1}); 47];
        let cfg = json!({"mode":"combineByField","combineInputCount":3,"field1":"key","field2":"key","field3":"key"});
        let inputs = (1..=3)
            .map(|port| (input_port(port), duplicates.clone()))
            .collect();
        let error = Merge.execute(ctx_ports(&cfg, inputs)).await.err().unwrap();
        assert!(error.to_string().contains("100,000 rows"));
        let cfg = json!({"mode":"combineByPosition","combineInputCount":3});
        let inputs = PortItems::from([
            (
                INPUT1.into(),
                vec![json!({"large":"x".repeat(MAX_COMBINE_BYTES)})],
            ),
            (INPUT2.into(), vec![json!({})]),
            ("input3".into(), vec![json!({})]),
        ]);
        let error = Merge.execute(ctx_ports(&cfg, inputs)).await.err().unwrap();
        assert!(error.to_string().contains("16 MiB"));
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
