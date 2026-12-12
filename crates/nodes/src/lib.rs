//! Node abstraction executed by workers. Built-in nodes live here; WASM
//! plugin nodes (see `wormation-plugin-sdk`) are adapted to the same trait.
//!
//! Nodes exchange lists of items (JSON objects) over named ports; see
//! `wormation_engine` for the graph model.

mod builtin;
mod parameters;
mod util;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use wormation_credentials::CredentialResolver;
use wormation_engine::{MAIN_PORT, NodeCatalog};

pub mod binary;

pub use builtin::http_auth::{HTTP_CREDENTIALS, apply as apply_http_credential};
pub use builtin::{HttpOptions, SHELL_KIND};
pub use parameters::{execute_with_parameters, has_parameter_expressions, parameter_input_port};
pub use wormation_engine::MAIN_PORT as MAIN;

/// A list of items; every item is a JSON object.
pub type Items = Vec<Value>;
/// Items keyed by port name.
pub type PortItems = BTreeMap<String, Items>;

/// An item on a declared input port (both indexes are zero-based).
pub type InputItem = (usize, usize);

/// Input items that contributed to an output row. The common single-input and
/// two-input cases are stored inline.
#[derive(Debug, PartialEq, Eq)]
pub enum ItemParents {
    One(InputItem),
    Two([InputItem; 2]),
    Many(Box<[InputItem]>),
}

impl ItemParents {
    pub fn as_slice(&self) -> &[InputItem] {
        match self {
            Self::One(item) => std::slice::from_ref(item),
            Self::Two(items) => items,
            Self::Many(items) => items,
        }
    }
}
pub type PortParents = BTreeMap<String, Vec<ItemParents>>;

/// A no-op when the run does not use linked references.
pub struct OutputSources(Option<PortParents>);

impl OutputSources {
    pub fn record(&mut self, output: &str, parent: InputItem, other: Option<InputItem>) {
        let parents = match other {
            Some(other) => ItemParents::Two([parent, other]),
            None => ItemParents::One(parent),
        };
        self.push(output, parents);
    }

    pub fn record_many(&mut self, output: &str, items: &[InputItem]) {
        if self.track()
            && let Some(parents) = match items {
                [] => None,
                [one] => Some(ItemParents::One(*one)),
                [first, second] => Some(ItemParents::Two([*first, *second])),
                many => Some(ItemParents::Many(many.into())),
            }
        {
            self.push(output, parents);
        }
    }

    fn push(&mut self, output: &str, parents: ItemParents) {
        if let Some(ports) = &mut self.0 {
            if let Some(rows) = ports.get_mut(output) {
                rows.push(parents);
            } else {
                ports.insert(output.to_owned(), vec![parents]);
            }
        }
    }

    pub fn track(&self) -> bool {
        self.0.is_some()
    }
}

pub struct LineageContext<'a> {
    pub linked: wormation_expr::LinkedItems<'a>,
    pub parents: &'a mut PortParents,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemError {
    pub item: Value,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DedupBatch {
    /// One serialized scalar key for each item, in the same order.
    pub keys: Vec<String>,
    pub items: Items,
    pub ttl_seconds: i32,
    pub generation: i32,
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
        response: wormation_triggers::WebhookResponse,
        output: PortItems,
    },
    /// Pause the run until `until`, then execute the node again with
    /// `NodeContext::resumed` set.
    Suspend { until: DateTime<Utc> },
    /// Ask the worker to open or resume a human approval for this batch.
    Approval {
        approver_email: String,
        prompt: String,
        timeout_seconds: i32,
        items: Items,
    },
    /// Ask the worker to enqueue saved sub-flows through the run queue.
    CallFlow {
        target: wormation_triggers::subflow::Target,
        wait: bool,
        inputs: Vec<Value>,
    },
    /// Ask the worker to claim keys and checkpoint the accepted items together.
    Deduplicate(DedupBatch),
    /// Ask the worker to execute internal table reads or a fenced write batch.
    InternalTable(wormation_engine::internal_table::Batch),
    Ai {
        output: PortItems,
        errors: Vec<ItemError>,
        usage: wormation_ai::Usage,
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

impl From<wormation_expr::ExprError> for NodeError {
    fn from(err: wormation_expr::ExprError) -> Self {
        Self::Execution(err.to_string())
    }
}

/// Facts about the run a node executes in.
#[derive(Debug, Clone, Copy)]
pub struct RunInfo<'a> {
    pub run_id: &'a str,
    pub tenant_id: Option<uuid::Uuid>,
    /// True for a manual run, including editor tests.
    pub manual: bool,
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
    pub lineage: Option<LineageContext<'a>>,
    pub ai: Option<&'a dyn wormation_ai::Runtime>,
}

impl NodeContext<'_> {
    /// Takes the items of the `main` input.
    pub fn take_main(&mut self) -> Items {
        self.inputs.remove(MAIN_PORT).unwrap_or_default()
    }

    pub fn scope(&self) -> wormation_expr::Scope<'_> {
        let mut scope = wormation_expr::Scope::bare(self.run.run_id, self.run.input);
        scope.node_outputs = self.node_outputs;
        scope.variables = self.run.variables;
        scope.linked_items = self.lineage.as_ref().map(|lineage| lineage.linked);
        scope
    }

    pub fn output_sources(&self) -> OutputSources {
        OutputSources(self.lineage.as_ref().map(|_| PortParents::new()))
    }

    pub fn record_sources(&mut self, sources: OutputSources) {
        if let (Some(lineage), Some(parents)) = (&mut self.lineage, sources.0) {
            *lineage.parents = parents;
        }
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
    /// Whether a failed or worker-interrupted invocation can be repeated automatically.
    fn allows_automatic_retry(&self) -> bool {
        true
    }

    fn descriptor(&self) -> NodeDescriptor;

    fn check_config(&self, _config: &Value) -> Result<(), String> {
        Ok(())
    }

    /// Validate config that is already known before runtime bindings are resolved.
    fn check_config_with_bindings(
        &self,
        _config: &Value,
        _bindings: &serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Input ports for a given config. Defaults to the static inputs.
    fn input_ports(&self, _config: &Value) -> Vec<String> {
        self.descriptor().inputs
    }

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
    ) -> Result<Vec<wormation_credentials::Reference>, String> {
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
    pub binary_store: Option<Arc<dyn binary::BinaryStore>>,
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
        let mut all: Vec<_> = self
            .nodes
            .values()
            .map(|n| parameters::describe(n.descriptor()))
            .collect();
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
        definition: &wormation_engine::FlowDefinition,
    ) -> Result<Vec<wormation_credentials::Reference>, String> {
        let mut references = Vec::new();
        for node in &definition.nodes {
            let Some(implementation) = self.nodes.get(node.kind.as_str()) else {
                continue;
            };
            for field in implementation.credential_fields(&node.config) {
                let value = node.config.get(field.field);
                let id = value.and_then(Value::as_str).filter(|s| !s.is_empty());
                if node.disabled && value.is_none_or(|value| value.is_null() || value == "") {
                    continue;
                }
                if !node.disabled && id.is_none() && !field.required {
                    continue;
                }
                let id = id.and_then(|id| id.parse().ok()).ok_or_else(|| {
                    format!(
                        "node `{}`: select a credential for `{}`",
                        node.id, field.field
                    )
                })?;
                references.push(wormation_credentials::Reference {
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

    fn check_config(&self, node: &wormation_engine::Node) -> Result<(), String> {
        if wormation_triggers::subflow::is_batched(node)
            && (node.settings.retry.is_some()
                || node.settings.on_error != wormation_engine::OnError::Stop)
        {
            return Err("serial batches use the On failed batch policy; keep On error set to Stop and disable Retry on failure".into());
        }
        if node.kind == "core.deduplicate"
            && node.config["scope"] == "acrossRuns"
            && (node.settings.retry.is_some()
                || node.settings.on_error != wormation_engine::OnError::Stop)
        {
            return Err("across-run deduplication requires On error set to Stop and Retry on failure disabled".into());
        }
        if node.kind == wormation_engine::APPROVAL_KIND
            && (node.settings.retry.is_some()
                || node.settings.on_error != wormation_engine::OnError::Stop)
        {
            return Err(
                "Approval requires On error set to Stop and Retry on failure disabled".into(),
            );
        }
        self.nodes
            .get(node.kind.as_str())
            .map_or(Ok(()), |implementation| {
                if node.settings.retry.is_some() && !implementation.allows_automatic_retry() {
                    return Err("this node requires Retry on failure to be disabled".into());
                }
                parameters::validate(implementation.as_ref(), &node.config)
            })
    }

    fn is_trigger(&self, kind: &str) -> bool {
        self.nodes.get(kind).is_some_and(|n| n.descriptor().trigger)
    }

    fn input_ports(&self, node: &wormation_engine::Node) -> Vec<String> {
        self.nodes
            .get(node.kind.as_str())
            .map(|n| n.input_ports(&node.config))
            .unwrap_or_default()
    }

    fn declared_output_ports(&self, node: &wormation_engine::Node) -> Vec<String> {
        self.nodes
            .get(node.kind.as_str())
            .map(|n| n.output_ports(&node.config))
            .unwrap_or_default()
    }
}
