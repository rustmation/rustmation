use async_trait::async_trait;
use rustmation_engine::APPROVAL_KIND;
use rustmation_expr::render_string;
use serde::Deserialize;
use serde_json::{Value, json};

use super::descriptor;
use crate::util::{config, schema};
use crate::{Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems};

pub struct Approval;

const DEFAULT_TIMEOUT: i32 = 3600;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    approver_email: String,
    prompt: String,
    #[serde(default = "default_timeout")]
    timeout_seconds: i32,
}

fn default_timeout() -> i32 {
    DEFAULT_TIMEOUT
}

fn parse(value: &Value) -> Result<Config, NodeError> {
    let mut cfg = config::<Config>(value)?;
    cfg.approver_email = cfg.approver_email.trim().to_owned();
    if cfg.approver_email.len() > 254
        || !cfg.approver_email.contains('@')
        || cfg.approver_email.chars().any(char::is_whitespace)
    {
        return Err(NodeError::Config(
            "provide the approver's tenant member email".into(),
        ));
    }
    if cfg.prompt.trim().is_empty() || cfg.prompt.len() > 2048 {
        return Err(NodeError::Config(
            "provide an approval prompt of at most 2 KiB".into(),
        ));
    }
    if !(1..=30 * 24 * 3600).contains(&cfg.timeout_seconds) {
        return Err(NodeError::Config(
            "approval timeout must be between 1 second and 30 days".into(),
        ));
    }
    Ok(cfg)
}

#[async_trait]
impl Node for Approval {
    fn descriptor(&self) -> NodeDescriptor {
        let mut descriptor = descriptor(
            APPROVAL_KIND,
            "Approval",
            "Flow",
            "Waits for a named tenant member to approve or reject the batch.",
            "clipboard-check",
            schema::form(vec![
                schema::with(
                    schema::field("approverEmail", "Approver email", "string"),
                    "required",
                    json!(true),
                ),
                json!({"name":"prompt","label":"Review prompt","type":"text","expression":true,"required":true}),
                schema::with(
                    schema::field("timeoutSeconds", "Timeout (seconds)", "number"),
                    "default",
                    json!(DEFAULT_TIMEOUT),
                ),
            ]),
        );
        descriptor.outputs = ["approved", "rejected", "timeout"]
            .map(str::to_owned)
            .to_vec();
        descriptor
    }

    fn check_config(&self, value: &Value) -> Result<(), String> {
        parse(value).map(|_| ()).map_err(|error| error.to_string())
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg = parse(ctx.config)?;
        let items = ctx.take_main();
        let Some(first) = items.first() else {
            return Ok(NodeResult::Output(PortItems::new()));
        };
        let prompt = render_string(&cfg.prompt, &ctx.scope().item(first, &items, 0))?;
        if prompt.trim().is_empty() || prompt.len() > 2048 {
            return Err(NodeError::Execution(
                "expanded approval prompt must be 1–2,048 bytes".into(),
            ));
        }
        Ok(NodeResult::Approval {
            approver_email: cfg.approver_email,
            prompt,
            timeout_seconds: cfg.timeout_seconds,
            items,
        })
    }
}
