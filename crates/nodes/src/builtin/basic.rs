//! Start trigger and pass-through utility nodes.

use async_trait::async_trait;

use super::descriptor;
use crate::util::{schema, to_items};
use crate::{MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult};

/// The flow's entry point: emits the run input as items. Manual runs from
/// the editor, `StartRun` and webhooks all start here.
pub struct Start;

#[async_trait]
impl Node for Start {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            inputs: vec![],
            trigger: true,
            ..descriptor(
                "trigger.start",
                "Start",
                "Triggers",
                "Starts the flow. Emits the run input (manual input, API call or webhook body) as items.",
                "circle-play",
                schema::form(vec![]),
            )
        }
    }

    async fn execute(&self, ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        Ok(NodeResult::main(to_items(ctx.run.input.clone())))
    }
}

/// Passes items through unchanged.
pub struct NoOp;

#[async_trait]
impl Node for NoOp {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.noop",
            "No Operation",
            "Utility",
            "Passes items through unchanged.",
            "move-right",
            schema::form(vec![]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let items = ctx.take_main();
        let mut sources = ctx.output_sources();
        if sources.track() {
            for index in 0..items.len() {
                sources.record(MAIN, (0, index), None);
            }
        }
        ctx.record_sources(sources);
        Ok(NodeResult::main(items))
    }
}

/// Canvas annotation, with no executable ports.
pub struct Note;

#[async_trait]
impl Node for Note {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            inputs: vec![],
            outputs: vec![],
            ..descriptor(
                "core.note",
                "Sticky Note",
                "Utility",
                "Leave a note on the flow canvas.",
                "sticky-note",
                schema::form(vec![schema::field("text", "Note", "text")]),
            )
        }
    }

    async fn execute(&self, _: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        Ok(NodeResult::Output(crate::PortItems::new()))
    }
}

/// Logs the item count on the worker and passes items through.
pub struct Log;

#[async_trait]
impl Node for Log {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.log",
            "Log",
            "Utility",
            "Writes the items to the worker log and passes them through.",
            "scroll-text",
            schema::form(vec![]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let items = ctx.take_main();
        tracing::info!(
            node = ctx.node_id,
            run = ctx.run.run_id,
            count = items.len(),
            "core.log"
        );
        for item in &items {
            tracing::debug!(node = ctx.node_id, %item, "core.log item");
        }
        Ok(NodeResult::main(items))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::builtin::test_support::{ctx, port};
    use crate::{PortItems, RunInfo};

    #[tokio::test]
    async fn start_emits_run_input() {
        let input = json!([{ "a": 1 }, { "a": 2 }]);
        let config = Value::Null;
        let ctx = NodeContext {
            node_id: "s",
            config: &config,
            inputs: PortItems::new(),
            run: RunInfo {
                tenant_id: None,
                run_id: "r",
                manual: true,
                input: &input,
                variables: &Value::Null,
            },
            resumed: false,
            credentials: &rustmation_credentials::NoCredentials,
            collect_item_errors: false,
            cancellation: Default::default(),
            node_outputs: None,
            lineage: None,
            ai: None,
        };
        assert_eq!(port(Start.execute(ctx).await.unwrap(), "main").len(), 2);
    }

    #[tokio::test]
    async fn noop_passes_through() {
        let config = Value::Null;
        let out = NoOp
            .execute(ctx(&config, vec![json!({ "x": 1 })]))
            .await
            .unwrap();
        assert_eq!(port(out, "main"), vec![json!({ "x": 1 })]);
    }
}
