//! Merge: combines the items of two inputs.

use std::collections::HashMap;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;

use super::descriptor;
use crate::util::{config, get_path, merge_objects, schema};
use crate::{Node, NodeContext, NodeDescriptor, NodeError, NodeResult};

pub struct Merge;

pub const INPUT1: &str = "input1";
pub const INPUT2: &str = "input2";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    #[serde(default)]
    mode: Mode,
    #[serde(default)]
    field1: String,
    #[serde(default)]
    field2: String,
    #[serde(default)]
    join: Join,
}

#[derive(Debug, Default, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Mode {
    /// All items of input 1, then all of input 2.
    #[default]
    Append,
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
                "Waits for both inputs and combines their items.",
                "merge",
                schema::form(vec![
                    schema::select(
                        "mode",
                        "Mode",
                        &[
                            ("append", "Append"),
                            ("combineByPosition", "Combine by position"),
                            ("combineByField", "Combine by matching field"),
                        ],
                        "append",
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

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: Config = config(ctx.config)?;
        let a = ctx.inputs.remove(INPUT1).unwrap_or_default();
        let b = ctx.inputs.remove(INPUT2).unwrap_or_default();
        let out = match cfg.mode {
            Mode::Append => a.into_iter().chain(b).collect(),
            Mode::CombineByPosition => a.iter().zip(&b).map(|(x, y)| merge_objects(x, y)).collect(),
            Mode::CombineByField => {
                if cfg.field1.trim().is_empty() || cfg.field2.trim().is_empty() {
                    return Err(NodeError::Config("both match fields are required".into()));
                }
                let key = |item: &Value, field: &str| {
                    get_path(item, field.trim()).map(rustmation_expr::to_text)
                };
                let mut index: HashMap<String, Vec<&Value>> = HashMap::new();
                for item in &b {
                    if let Some(k) = key(item, &cfg.field2) {
                        index.entry(k).or_default().push(item);
                    }
                }
                let mut out = Vec::new();
                for item in &a {
                    match key(item, &cfg.field1).and_then(|k| index.get(&k)) {
                        Some(matches) => {
                            out.extend(matches.iter().map(|m| merge_objects(item, m)));
                        }
                        None if cfg.join == Join::Left => out.push(item.clone()),
                        None => {}
                    }
                }
                out
            }
        };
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
        let append = json!({ "mode": "append" });
        assert_eq!(
            port(
                Merge.execute(ctx_ports(&append, inputs())).await.unwrap(),
                "main"
            )
            .len(),
            3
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
}
