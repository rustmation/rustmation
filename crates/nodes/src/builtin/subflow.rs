use async_trait::async_trait;
use rustmation_triggers::subflow::{self, MAX_CALLS};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::descriptor;
use crate::{
    Node, NodeContext, NodeDescriptor, NodeError, NodeResult,
    util::{KeyValue, config, schema, to_items},
};

pub struct Start;

#[async_trait]
impl Node for Start {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            trigger: true,
            inputs: vec![],
            ..descriptor(
                subflow::KIND,
                "Sub-flow",
                "Triggers",
                "Receives inputs from an Execute Flow node.",
                "log-in",
                schema::form(vec![
                    schema::field("description", "Description", "text"),
                    schema::field("inputSchema", "Input JSON schema", "code"),
                ]),
            )
        }
    }

    async fn execute(&self, ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let trigger = subflow::Trigger::parse(ctx.config)
            .map_err(|err| NodeError::Config(err.to_string()))?;
        let items = to_items(ctx.run.input.clone());
        for (index, item) in items.iter().enumerate() {
            trigger
                .validate_item(item)
                .map_err(|err| NodeError::item(index, err))?;
        }
        Ok(NodeResult::main(items))
    }
}

pub struct Execute;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    flow_id: String,
    mode: Mode,
    wait: Option<bool>,
    mapping: Vec<KeyValue>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Mode {
    #[default]
    Once,
    PerItem,
}

#[async_trait]
impl Node for Execute {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            subflow::EXECUTE_KIND,
            "Execute Flow",
            "Utility",
            "Queues a saved sub-flow, optionally waiting for its last output.",
            "workflow",
            schema::form(vec![
                schema::field("flowId", "Sub-flow", "subflow"),
                schema::select(
                    "mode",
                    "Calls",
                    &[
                        ("once", "Once with all items"),
                        ("perItem", "Once per item"),
                    ],
                    "once",
                ),
                schema::with(
                    schema::field("wait", "Wait for completion", "boolean"),
                    "default",
                    json!(true),
                ),
                schema::with(
                    schema::field("mapping", "Input mapping", "subflowMapping"),
                    "expression",
                    json!(true),
                ),
            ]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: Config = config(ctx.config)?;
        let flow = cfg
            .flow_id
            .parse()
            .map_err(|_| NodeError::Config("select a saved sub-flow".into()))?;
        let mut items = ctx.take_main();
        if matches!(cfg.mode, Mode::PerItem) && items.len() > MAX_CALLS {
            return Err(NodeError::Execution(format!(
                "a node can launch at most {MAX_CALLS} sub-flow runs"
            )));
        }
        if !cfg.mapping.is_empty() {
            let mut scope = ctx.scope();
            scope.input = &items;
            items = items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    scope.item_index = index;
                    scope.json = item;
                    cfg.mapping
                        .iter()
                        .filter(|field| !field.name.is_empty())
                        .map(|field| {
                            Ok((
                                field.name.clone(),
                                rustmation_expr::render(&field.value, &scope)?,
                            ))
                        })
                        .collect::<Result<Map<_, _>, NodeError>>()
                        .map(Value::Object)
                })
                .collect::<Result<_, _>>()?;
        }
        let inputs = match cfg.mode {
            Mode::Once => vec![Value::Array(items)],
            Mode::PerItem => items,
        };
        Ok(NodeResult::CallFlow {
            flow,
            wait: cfg.wait.unwrap_or(true),
            inputs,
        })
    }
}
