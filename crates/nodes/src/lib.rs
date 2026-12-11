//! Node abstraction executed by workers. Built-in nodes live here; WASM
//! plugin nodes (see `rustmation-plugin-sdk`) are adapted to the same trait.
//!
//! Nodes exchange lists of items (JSON objects) over named ports; see
//! `rustmation_engine` for the graph model.

mod builtin;
mod util;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rustmation_credentials::CredentialResolver;
use rustmation_engine::{ERROR_PORT, MAIN_PORT, NodeCatalog, OnError};
use serde::Serialize;
use serde_json::Value;

pub use builtin::http_auth::{HTTP_CREDENTIALS, apply as apply_http_credential};
pub use builtin::{HttpOptions, SHELL_KIND};
pub use rustmation_engine::MAIN_PORT as MAIN;

/// A list of items; every item is a JSON object.
pub type Items = Vec<Value>;
/// Items keyed by port name.
pub type PortItems = BTreeMap<String, Items>;

#[derive(Debug, Clone, PartialEq)]
pub struct ItemError {
    pub item: Value,
    pub error: String,
}

/// What a node execution produced.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeResult {
    /// Items per output port. Ports may be missing or empty; downstream nodes
    /// connected only to empty ports are skipped.
    Output(PortItems),
    OutputWithErrors {
        output: PortItems,
        errors: Vec<ItemError>,
    },
    Respond {
        response: rustmation_triggers::WebhookResponse,
        output: PortItems,
    },
    /// Pause the run until `until`, then execute the node again with
    /// `NodeContext::resumed` set.
    Suspend { until: DateTime<Utc> },
    /// Ask the worker to enqueue saved sub-flows through the run queue.
    CallFlow {
        flow: uuid::Uuid,
        wait: bool,
        inputs: Vec<Value>,
    },
    Ai {
        output: PortItems,
        errors: Vec<ItemError>,
        usage: rustmation_ai::Usage,
    },
    /// The host has already committed the waiting transition.
    Parked,
}

impl NodeResult {
    pub fn main(items: Items) -> Self {
        Self::Output(BTreeMap::from([(MAIN_PORT.to_owned(), items)]))
    }

    pub fn with_errors(output: PortItems, errors: Vec<ItemError>) -> Self {
        if errors.is_empty() {
            Self::Output(output)
        } else {
            Self::OutputWithErrors { output, errors }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    #[error("invalid config: {0}")]
    Config(String),
    #[error("{0}")]
    Execution(String),
}

impl NodeError {
    pub fn item(index: usize, err: impl std::fmt::Display) -> Self {
        Self::Execution(format!("item {index}: {err}"))
    }
}

impl From<rustmation_expr::ExprError> for NodeError {
    fn from(err: rustmation_expr::ExprError) -> Self {
        Self::Execution(err.to_string())
    }
}

/// Facts about the run a node executes in.
#[derive(Debug, Clone, Copy)]
pub struct RunInfo<'a> {
    pub run_id: &'a str,
    pub tenant_id: Option<uuid::Uuid>,
    /// Run input (what the trigger received).
    pub input: &'a Value,
    pub variables: &'a Value,
}

pub struct NodeContext<'a> {
    pub node_id: &'a str,
    pub config: &'a Value,
    /// Items per input port, gathered from active incoming edges.
    pub inputs: PortItems,
    pub run: RunInfo<'a>,
    /// True when the node suspended earlier and is now executed again.
    pub resumed: bool,
    pub credentials: &'a dyn CredentialResolver,
    pub collect_item_errors: bool,
    pub cancellation: tokio_util::sync::CancellationToken,
    pub node_outputs: Option<&'a BTreeMap<String, Vec<Value>>>,
    pub ai: Option<&'a dyn rustmation_ai::Runtime>,
}

impl NodeContext<'_> {
    /// Takes the items of the `main` input.
    pub fn take_main(&mut self) -> Items {
        self.inputs.remove(MAIN_PORT).unwrap_or_default()
    }

    pub fn scope(&self) -> rustmation_expr::Scope<'_> {
        let mut scope = rustmation_expr::Scope::bare(self.run.run_id, self.run.input);
        scope.node_outputs = self.node_outputs;
        scope.variables = self.run.variables;
        scope
    }

    pub fn item_error(
        &self,
        errors: &mut Vec<ItemError>,
        index: usize,
        item: &Value,
        error: impl std::fmt::Display,
    ) -> Result<(), NodeError> {
        let error = NodeError::item(index, error);
        if !self.collect_item_errors {
            return Err(error);
        }
        errors.push(ItemError {
            item: item.clone(),
            error: error.to_string(),
        });
        Ok(())
    }
}

/// Static description of a node type, used by validation and the editor.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeDescriptor {
    pub kind: Cow<'static, str>,
    pub display_name: Cow<'static, str>,
    pub category: Cow<'static, str>,
    pub description: Cow<'static, str>,
    /// Lucide icon name (kebab-case), e.g. `globe`.
    pub icon: Cow<'static, str>,
    pub inputs: Vec<String>,
    /// Static outputs; see `dynamic_outputs`.
    pub outputs: Vec<String>,
    /// Output ports depend on the config (`Node::output_ports`).
    pub dynamic_outputs: bool,
    pub trigger: bool,
    /// Form description rendered by the editor (see `builtin::schema`).
    pub config_schema: Value,
    pub credentials: &'static [CredentialField],
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct CredentialField {
    pub field: &'static str,
    pub types: &'static [&'static str],
    pub required: bool,
}

#[async_trait]
pub trait Node: Send + Sync {
    fn descriptor(&self) -> NodeDescriptor;

    /// Output ports for a given config. Defaults to the static outputs.
    fn output_ports(&self, _config: &Value) -> Vec<String> {
        self.descriptor().outputs
    }

    fn credential_fields(&self, _config: &Value) -> &'static [CredentialField] {
        self.descriptor().credentials
    }

    fn additional_credentials(
        &self,
        _config: &Value,
    ) -> Result<Vec<rustmation_credentials::Reference>, String> {
        Ok(Vec::new())
    }

    async fn execute(&self, ctx: NodeContext<'_>) -> Result<NodeResult, NodeError>;
}

/// Options for the built-in nodes, read from server and worker config.
#[derive(Debug, Clone, Default)]
pub struct BuiltinOptions {
    /// Register the Shell Execute node (runs commands on the worker host).
    pub enable_shell: bool,
    pub http: HttpOptions,
    pub enable_vector_store: bool,
}

#[derive(Clone, Default)]
pub struct Registry {
    nodes: HashMap<Cow<'static, str>, Arc<dyn Node>>,
    /// Known but switched-off types, with the reason shown to users.
    disabled: HashMap<&'static str, String>,
}

impl Registry {
    pub fn with_builtins(options: &BuiltinOptions) -> Self {
        let mut registry = Self::default();
        builtin::register(&mut registry, options);
        registry
    }

    pub fn register(&mut self, node: Arc<dyn Node>) {
        self.register_all(vec![node])
            .expect("built-in node kind must be unique");
    }

    /// Validate every kind before adding any node from a component.
    pub fn register_all(&mut self, nodes: Vec<Arc<dyn Node>>) -> Result<(), String> {
        let entries: Vec<_> = nodes
            .into_iter()
            .map(|node| (node.descriptor().kind, node))
            .collect();
        let mut kinds = HashSet::new();
        for (kind, _) in &entries {
            if self.nodes.contains_key(kind.as_ref())
                || self.disabled.contains_key(kind.as_ref())
                || !kinds.insert(kind)
            {
                return Err(format!("node type `{kind}` is already registered"));
            }
        }
        self.nodes.extend(entries);
        Ok(())
    }

    pub fn disable(&mut self, kind: &'static str, reason: impl Into<String>) {
        self.nodes.remove(kind);
        self.disabled.insert(kind, reason.into());
    }

    pub fn get(&self, kind: &str) -> Option<Arc<dyn Node>> {
        self.nodes.get(kind).cloned()
    }

    /// Why a type cannot be used, if it cannot.
    pub fn unavailable(&self, kind: &str) -> Option<String> {
        if self.nodes.contains_key(kind) {
            None
        } else {
            Some(
                self.disabled
                    .get(kind)
                    .cloned()
                    .unwrap_or_else(|| format!("unknown node type `{kind}`")),
            )
        }
    }

    /// Descriptors of all usable types, sorted by category and name.
    pub fn descriptors(&self) -> Vec<NodeDescriptor> {
        let mut all: Vec<_> = self.nodes.values().map(|n| n.descriptor()).collect();
        all.sort_by(|a, b| {
            (!a.trigger, &a.category, &a.display_name).cmp(&(
                !b.trigger,
                &b.category,
                &b.display_name,
            ))
        });
        all
    }

    pub fn credential_references(
        &self,
        definition: &rustmation_engine::FlowDefinition,
    ) -> Result<Vec<rustmation_credentials::Reference>, String> {
        let mut references = Vec::new();
        for node in &definition.nodes {
            let Some(implementation) = self.nodes.get(node.kind.as_str()) else {
                continue;
            };
            for field in implementation.credential_fields(&node.config) {
                let id = node
                    .config
                    .get(field.field)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                if id.is_none() && !field.required {
                    continue;
                }
                let id = id.and_then(|id| id.parse().ok()).ok_or_else(|| {
                    format!(
                        "node `{}`: select a credential for `{}`",
                        node.id, field.field
                    )
                })?;
                references.push(rustmation_credentials::Reference {
                    id,
                    allowed_types: field.types,
                });
            }
            references.extend(
                implementation
                    .additional_credentials(&node.config)
                    .map_err(|error| format!("node `{}`: {error}", node.id))?,
            );
        }
        Ok(references)
    }
}

impl NodeCatalog for Registry {
    fn check(&self, kind: &str) -> Result<(), String> {
        self.unavailable(kind).map_or(Ok(()), Err)
    }

    fn is_trigger(&self, kind: &str) -> bool {
        self.nodes.get(kind).is_some_and(|n| n.descriptor().trigger)
    }

    fn input_ports(&self, node: &rustmation_engine::Node) -> Vec<String> {
        self.nodes
            .get(node.kind.as_str())
            .map(|n| n.descriptor().inputs)
            .unwrap_or_default()
    }

    fn output_ports(&self, node: &rustmation_engine::Node) -> Vec<String> {
        let mut ports = self
            .nodes
            .get(node.kind.as_str())
            .map(|n| n.output_ports(&node.config))
            .unwrap_or_default();
        let extra = match node.settings.on_error {
            OnError::Stop => None,
            OnError::Continue => Some(MAIN_PORT),
            OnError::ErrorOutput => Some(ERROR_PORT),
        };
        if let Some(extra) = extra
            && !ports.iter().any(|port| port == extra)
        {
            ports.push(extra.into());
        }
        ports
    }
}
