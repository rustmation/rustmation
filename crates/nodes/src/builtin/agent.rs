use std::{collections::BTreeSet, sync::Arc, time::Duration};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest::{Method, Url};
use rmcp::{
    ServiceExt,
    model::CallToolRequestParams,
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use rustmation_ai::{
    CHAT_CREDENTIALS, Chat, ChatModel, Client, FlowToolResult, Message, Runtime, Schema, Step,
    Tool, ToolCall, Usage,
};
use rustmation_credentials::Reference;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    descriptor,
    http_auth::{self, HTTP_CREDENTIALS},
};
use crate::{
    CredentialField, HttpOptions, Node, NodeContext, NodeDescriptor, NodeError, NodeResult,
    Registry,
    util::{config, schema},
};

const KEY: &[CredentialField] = &[CredentialField {
    field: "credential",
    types: CHAT_CREDENTIALS,
    required: true,
}];
const MCP_CREDENTIALS: &[&str] = &["mcpServer"];
const MAX_TOOL_BYTES: usize = 16 * 1024;
const MAX_TRANSCRIPT_BYTES: usize = 512 * 1024;
const MAX_MESSAGE_BYTES: usize = 32 * 1024;

pub fn register(registry: &mut Registry, network: &HttpOptions) {
    registry.register(Arc::new(Agent {
        http: network.authenticated_client(),
        network: network.clone(),
    }));
}

struct Agent {
    http: reqwest::Client,
    network: HttpOptions,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    credential: String,
    model: String,
    system: String,
    prompt: Option<String>,
    session_key: String,
    max_steps: Option<usize>,
    max_tokens: Option<u64>,
    max_seconds: Option<i64>,
    tools: Value,
}

#[derive(Deserialize)]
struct ToolSpec {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default = "object_schema")]
    schema: Value,
    #[serde(flatten)]
    action: Action,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Action {
    Flow {
        flow_id: String,
    },
    Http {
        url: String,
        method: Option<String>,
        credential: Option<String>,
    },
    Mcp {
        credential: String,
        remote_tool: String,
    },
}

fn object_schema() -> Value {
    json!({"type": "object"})
}

fn tools(value: &Value) -> Result<Vec<ToolSpec>, NodeError> {
    let specs: Vec<ToolSpec> = match value {
        Value::Null => return Ok(Vec::new()),
        Value::String(text) if text.trim().is_empty() => return Ok(Vec::new()),
        Value::String(text) => serde_json::from_str(text),
        value => serde_json::from_value(value.clone()),
    }
    .map_err(|_| {
        NodeError::Config("tools must be a JSON array of flow, http, or mcp tool objects".into())
    })?;
    let mut names = BTreeSet::new();
    if specs.len() > 16
        || specs.iter().any(|tool| {
            tool.name.is_empty()
                || tool.name.len() > 64
                || !tool
                    .name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                || !names.insert(&tool.name)
        })
    {
        return Err(NodeError::Config(
            "define at most 16 tools with unique URL-safe names (up to 64 bytes)".into(),
        ));
    }
    Ok(specs)
}

#[async_trait]
impl Node for Agent {
    fn descriptor(&self) -> NodeDescriptor {
        let mut node = descriptor(
            "ai.agent",
            "AI Agent",
            "AI",
            "Use a model with explicitly configured tools and optional conversation memory.",
            "bot",
            schema::form(vec![
                schema::field("credential", "AI provider", "credential"),
                schema::field("model", "Model (optional override)", "aiModel"),
                schema::with(
                    schema::field("system", "Instructions", "text"),
                    "expression",
                    json!(true),
                ),
                schema::with(
                    schema::with(
                        schema::field("prompt", "Input text", "text"),
                        "expression",
                        json!(true),
                    ),
                    "default",
                    json!("{{ $json }}"),
                ),
                schema::with(
                    schema::field("sessionKey", "Session key (optional)", "string"),
                    "expression",
                    json!(true),
                ),
                schema::field("tools", "Allowed tools (JSON)", "code"),
                schema::field("maxSteps", "Maximum model steps", "number"),
                schema::field("maxTokens", "Maximum tokens per item", "number"),
                schema::field("maxSeconds", "Maximum seconds per item", "number"),
            ]),
        );
        node.credentials = KEY;
        node
    }

    fn additional_credentials(&self, config: &Value) -> Result<Vec<Reference>, String> {
        tools(&config["tools"])
            .map_err(|error| error.to_string())?
            .into_iter()
            .filter_map(|tool| match tool.action {
                Action::Http {
                    credential: Some(id),
                    ..
                } => Some((id, HTTP_CREDENTIALS)),
                Action::Mcp { credential, .. } => Some((credential, MCP_CREDENTIALS)),
                _ => None,
            })
            .map(|(id, allowed_types)| {
                Ok(Reference {
                    id: id.parse().map_err(|_| "invalid tool credential ID")?,
                    allowed_types,
                })
            })
            .collect()
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: Config = config(ctx.config)?;
        let runtime = ctx
            .ai
            .ok_or_else(|| NodeError::Execution("AI agent state is unavailable".into()))?;
        let id = cfg
            .credential
            .parse()
            .map_err(|_| NodeError::Config("select an AI provider credential".into()))?;
        let credential = ctx
            .credentials
            .resolve(id)
            .await
            .map_err(|error| NodeError::Execution(error.to_string()))?;
        let client = Client::from_credential(self.http.clone(), &credential).map_err(execution)?;
        if !self.network.allows(client.base_url()) {
            return Err(execution(rustmation_ai::Error::Blocked));
        }
        let model = if !cfg.model.trim().is_empty() {
            cfg.model.trim()
        } else if let Some(model) = client.default_model() {
            model
        } else if credential.kind == "anthropicApi" {
            "claude-opus-5-5"
        } else {
            return Err(NodeError::Config(
                "enter a model or set the credential's default model".into(),
            ));
        };
        if model.len() > 200 {
            return Err(NodeError::Config("model name exceeds 200 bytes".into()));
        }
        let allowed = tools(&cfg.tools)?;
        let mut definitions = Vec::new();
        for tool in &allowed {
            let definition = if let Action::Flow { flow_id } = &tool.action {
                runtime
                    .flow_tool(flow_id, &tool.name)
                    .await
                    .map_err(execution)?
            } else {
                Tool {
                    name: tool.name.clone(),
                    description: tool.description.clone(),
                    schema: tool.schema.clone(),
                }
            };
            if definition.schema["type"] != "object" {
                return Err(NodeError::Config(format!(
                    "tool `{}` must accept an object schema",
                    tool.name
                )));
            }
            definitions.push(definition);
        }
        let schemas: Vec<Schema> = definitions
            .iter()
            .map(|tool| {
                serde_json::from_value(tool.schema.clone()).map_err(|error| {
                    NodeError::Config(format!(
                        "tool `{}` has an unsupported schema: {error}",
                        tool.name
                    ))
                })
            })
            .collect::<Result<_, _>>()?;
        let items = ctx.take_main();
        if items.len() > 100 {
            return Err(NodeError::Execution(
                "AI Agent can process up to 100 input items".into(),
            ));
        }
        let session = ItemSession {
            owner: self,
            runtime,
            client: &client,
            model,
            tools: &allowed,
            definitions: &definitions,
            schemas: &schemas,
            max_steps: cfg.max_steps.unwrap_or(10).clamp(1, 25),
            max_tokens: cfg.max_tokens.unwrap_or(16_384).clamp(128, 128_000),
            seconds: cfg.max_seconds.unwrap_or(120).clamp(1, 900),
        };
        let mut output = Vec::new();
        let mut errors = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let scope = ctx.scope().item(item, &items, index);
            let prompt = rustmation_expr::render_string(
                cfg.prompt.as_deref().unwrap_or("{{ $json }}"),
                &scope,
            )?;
            let system = rustmation_expr::render_string(&cfg.system, &scope)?;
            let key = rustmation_expr::render_string(&cfg.session_key, &scope)?;
            if key.len() > 200 {
                return Err(NodeError::Config("session key exceeds 200 bytes".into()));
            }
            match session.run(&ctx, index, &system, prompt, &key).await {
                Ok(ItemResult::Waiting) => return Ok(NodeResult::Parked),
                Ok(ItemResult::Done(value)) => output.push(value),
                Err(error) => ctx.item_error(&mut errors, index, item, error)?,
            }
        }
        Ok(NodeResult::with_errors(
            crate::PortItems::from([(crate::MAIN.into(), output)]),
            errors,
        ))
    }
}

struct ItemSession<'a> {
    owner: &'a Agent,
    runtime: &'a dyn Runtime,
    client: &'a Client,
    model: &'a str,
    tools: &'a [ToolSpec],
    definitions: &'a [Tool],
    schemas: &'a [Schema],
    max_steps: usize,
    max_tokens: u64,
    seconds: i64,
}

enum ItemResult {
    Waiting,
    Done(Value),
}

impl ItemSession<'_> {
    async fn run(
        &self,
        ctx: &NodeContext<'_>,
        item: usize,
        system: &str,
        prompt: String,
        key: &str,
    ) -> Result<ItemResult, NodeError> {
        let mut history = self.runtime.steps(item).await.map_err(execution)?;
        if history.is_empty() {
            self.append(item, &mut history, Message::User { text: prompt }, None)
                .await?;
        }
        let deadline = history[0].created_at + chrono::Duration::seconds(self.seconds);
        let mut messages = if key.is_empty() {
            Vec::new()
        } else {
            self.runtime.memory(key).await.map_err(execution)?
        };
        // Keep only a small context window; the current trace is always retained.
        while serde_json::to_vec(&messages).map_or(0, |content| content.len()) > 128 * 1024 {
            messages.drain(..2.min(messages.len()));
        }
        let mut usage = Usage::default();
        let mut model_steps = 0;
        for step in &history {
            if let Some(used) = &step.usage {
                usage.add(used.clone());
                model_steps += 1;
            }
            messages.push(step.message.clone());
        }
        loop {
            if let Some((index, step)) = history
                .iter()
                .enumerate()
                .rev()
                .find(|(_, step)| matches!(step.message, Message::Assistant { .. }))
            {
                let Message::Assistant { text, calls } = &step.message else {
                    unreachable!()
                };
                if calls.is_empty() {
                    if !key.is_empty() {
                        self.runtime
                            .remember(
                                key,
                                item,
                                &[history[0].message.clone(), step.message.clone()],
                            )
                            .await
                            .map_err(execution)?;
                    }
                    return Ok(ItemResult::Done(json!({"text": text, "usage": usage})));
                }
                let consumed = history.len() - index - 1;
                let remaining = calls.iter().skip(consumed).cloned().collect::<Vec<_>>();
                for call in &remaining {
                    let ordinal = history.len();
                    let result = tokio::time::timeout(
                        remaining_time(deadline)?,
                        self.run_tool(ctx, item, ordinal, call, deadline),
                    )
                    .await
                    .map_err(|_| execution("agent reached its wall-time limit"))?;
                    let result = match result {
                        Ok(FlowToolResult::Waiting) => return Ok(ItemResult::Waiting),
                        Ok(FlowToolResult::Output(items)) => json!(items),
                        Err(error) => json!({"error": error.to_string()}),
                    };
                    let result = result.to_string();
                    let content = if result.len() > MAX_TOOL_BYTES {
                        json!({"truncated": true, "serialized_bytes":result.len()}).to_string()
                    } else {
                        result
                    };
                    let message = Message::Tool {
                        id: call.id.clone(),
                        content,
                    };
                    self.append(item, &mut history, message.clone(), None)
                        .await?;
                    messages.push(message);
                }
            }
            let tokens = usage.input_tokens.saturating_add(usage.output_tokens);
            if model_steps >= self.max_steps || tokens >= self.max_tokens {
                return Err(execution("agent reached its model step or token limit"));
            }
            if !self.runtime.within_budget().await.map_err(execution)? {
                return Err(execution("tenant reached its monthly AI token budget"));
            }
            let reply = tokio::time::timeout(
                remaining_time(deadline)?,
                self.client.complete(Chat {
                    model: self.model,
                    system,
                    messages: &messages,
                    tools: self.definitions,
                    schema: None,
                    max_tokens: (self.max_tokens - tokens).min(2048) as u32,
                    temperature: None,
                }),
            )
            .await
            .map_err(|_| execution("agent reached its wall-time limit"))?
            .map_err(execution)?;
            if reply.calls.len() > 4
                || reply
                    .calls
                    .iter()
                    .map(|call| &call.id)
                    .collect::<BTreeSet<_>>()
                    .len()
                    != reply.calls.len()
            {
                return Err(execution(
                    "provider returned too many or duplicate tool calls",
                ));
            }
            usage.add(reply.usage.clone());
            let message = Message::Assistant {
                text: reply.text,
                calls: reply.calls,
            };
            self.append(item, &mut history, message.clone(), Some(reply.usage))
                .await?;
            messages.push(message);
            model_steps += 1;
        }
    }

    async fn append(
        &self,
        item: usize,
        history: &mut Vec<Step>,
        message: Message,
        usage: Option<Usage>,
    ) -> Result<(), NodeError> {
        let step = Step {
            message,
            created_at: Utc::now(),
            usage,
        };
        let len = serde_json::to_vec(&step).map_or(usize::MAX, |data| data.len());
        let prior = serde_json::to_vec(history).map_or(usize::MAX, |data| data.len());
        if len > MAX_MESSAGE_BYTES || prior.saturating_add(len) > MAX_TRANSCRIPT_BYTES {
            return Err(execution("agent trace exceeded its content budget"));
        }
        self.runtime
            .append_step(item, history.len(), &step)
            .await
            .map_err(execution)?;
        history.push(step);
        Ok(())
    }

    async fn run_tool(
        &self,
        ctx: &NodeContext<'_>,
        item: usize,
        ordinal: usize,
        call: &ToolCall,
        deadline: DateTime<Utc>,
    ) -> Result<FlowToolResult, NodeError> {
        let index = self
            .tools
            .iter()
            .position(|tool| tool.name == call.name)
            .ok_or_else(|| execution("the model requested a tool that is not configured"))?;
        self.schemas[index]
            .check(&call.arguments)
            .map_err(execution)?;
        match &self.tools[index].action {
            Action::Flow { flow_id } => self
                .runtime
                .call_flow(flow_id, item, ordinal, call.arguments.clone(), deadline)
                .await
                .map_err(execution),
            Action::Http {
                url,
                method,
                credential,
            } => {
                let key = format!("{}:{}:{item}:{ordinal}", ctx.run.run_id, ctx.node_id);
                let value = self
                    .owner
                    .http_tool(
                        ctx,
                        url,
                        method.as_deref(),
                        credential.as_deref(),
                        &call.arguments,
                        &key,
                    )
                    .await?;
                Ok(FlowToolResult::Output(vec![value]))
            }
            Action::Mcp {
                credential,
                remote_tool,
            } => {
                let value = self
                    .owner
                    .mcp_tool(ctx, credential, remote_tool, &call.arguments)
                    .await?;
                Ok(FlowToolResult::Output(vec![value]))
            }
        }
    }
}

fn remaining_time(deadline: DateTime<Utc>) -> Result<Duration, NodeError> {
    (deadline - Utc::now())
        .to_std()
        .map_err(|_| execution("agent reached its wall-time limit"))
}

fn execution(error: impl std::fmt::Display) -> NodeError {
    NodeError::Execution(error.to_string())
}

impl Agent {
    fn endpoint(&self, value: &str) -> Result<Url, NodeError> {
        let url = Url::parse(value).map_err(|_| execution("invalid tool URL"))?;
        if !self.network.allows(&url)
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(execution("tool URL is blocked by network policy"));
        }
        Ok(url)
    }

    async fn http_tool(
        &self,
        ctx: &NodeContext<'_>,
        url: &str,
        method: Option<&str>,
        credential: Option<&str>,
        arguments: &Value,
        idempotency_key: &str,
    ) -> Result<Value, NodeError> {
        let method = match method.unwrap_or("POST") {
            "GET" => Method::GET,
            "POST" => Method::POST,
            _ => return Err(execution("HTTP tools support GET or POST")),
        };
        let url = self.endpoint(url)?;
        let mut request = self
            .http
            .request(method.clone(), url)
            .timeout(Duration::from_secs(30));
        if method == Method::POST {
            request = request
                .json(arguments)
                .header("Idempotency-Key", idempotency_key);
        } else if let Some(object) = arguments.as_object() {
            let values: Vec<_> = object
                .iter()
                .map(|(key, value)| {
                    (
                        key,
                        value
                            .as_str()
                            .map_or_else(|| value.to_string(), str::to_owned),
                    )
                })
                .collect();
            request = request.query(&values);
        }
        let mut request = request
            .build()
            .map_err(|_| execution("invalid HTTP tool request"))?;
        let mut secret = None;
        let mut extra = None;
        if let Some(id) = credential {
            let id = id
                .parse()
                .map_err(|_| execution("invalid HTTP tool credential"))?;
            let credential = ctx.credentials.resolve(id).await.map_err(execution)?;
            extra = Some(http_auth::apply(&mut request, &credential).map_err(execution)?);
            secret = Some(credential);
        }
        let mut response = self
            .http
            .execute(request)
            .await
            .map_err(|_| execution("HTTP tool request failed"))?;
        let status = response.status().as_u16();
        let mut body = Vec::new();
        while let Some(bytes) = response
            .chunk()
            .await
            .map_err(|_| execution("HTTP tool response failed"))?
        {
            if body.len() + bytes.len() > MAX_TOOL_BYTES {
                return Ok(json!({"status":status,"truncated":true}));
            }
            body.extend_from_slice(&bytes);
        }
        let body = String::from_utf8_lossy(&body);
        let body = if let Some(secret) = secret.as_ref() {
            let extra = extra
                .as_ref()
                .map(|value| value.as_str())
                .unwrap_or_default();
            secret.secrets.redactor(&[extra]).redact(&body)
        } else {
            body.into_owned()
        };
        Ok(json!({"status":status,"body":body}))
    }

    async fn mcp_tool(
        &self,
        ctx: &NodeContext<'_>,
        credential: &str,
        remote_tool: &str,
        args: &Value,
    ) -> Result<Value, NodeError> {
        let id = credential
            .parse()
            .map_err(|_| execution("invalid MCP tool credential"))?;
        let credential = ctx.credentials.resolve(id).await.map_err(execution)?;
        if credential.kind != "mcpServer" {
            return Err(execution("select an MCP Server credential"));
        }
        let url = self.endpoint(
            credential
                .public
                .get("baseUrl")
                .ok_or_else(|| execution("missing MCP URL"))?,
        )?;
        let mut config = StreamableHttpClientTransportConfig::with_uri(url.to_string())
            .max_json_response_size(MAX_TOOL_BYTES)
            .max_error_response_size(MAX_TOOL_BYTES)
            .max_sse_event_size(MAX_TOOL_BYTES)
            .control_request_timeout(Duration::from_secs(10));
        if let Some(token) = credential.secrets.get("token") {
            config = config.auth_header(token.to_owned());
        }
        let transport = StreamableHttpClientTransport::with_client(self.http.clone(), config);
        let client = ()
            .serve(transport)
            .await
            .map_err(|_| execution("could not connect to MCP tool server"))?;
        let arguments = args
            .as_object()
            .cloned()
            .ok_or_else(|| execution("MCP arguments must be an object"))?;
        let response = client
            .call_tool(CallToolRequestParams::new(remote_tool.to_owned()).with_arguments(arguments))
            .await
            .map_err(|_| execution("MCP tool call failed"))?;
        let response = serde_json::to_value(response)
            .map_err(|_| execution("could not read MCP tool result"))?;
        Ok(http_auth::redact_json(
            &credential.secrets.redactor(&[]),
            response,
        ))
    }
}
