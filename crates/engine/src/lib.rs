//! Flow model shared by server (validation on save) and worker (execution).
//!
//! Data flows between nodes as lists of *items* (JSON objects). Every node has
//! named input and output *ports*; edges connect an output port of one node to
//! an input port of another. Single-port nodes use [`MAIN_PORT`].

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

pub mod internal_table;
mod node_settings;
pub use node_settings::{Backoff, ERROR_PORT, MAX_NODE_TIMEOUT_MS, NodeSettings, OnError, Retry};

/// Default port name for nodes with one input or output.
pub const MAIN_PORT: &str = "main";
pub const APPROVAL_KIND: &str = "core.approval";
pub const MAX_PIN_BYTES: usize = 1024 * 1024;

fn main_port() -> String {
    MAIN_PORT.to_owned()
}

fn is_main(port: &str) -> bool {
    port == MAIN_PORT
}

fn is_false(value: &bool) -> bool {
    !value
}

/// A flow definition: a directed acyclic graph of nodes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlowDefinition {
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub edges: Vec<Edge>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Unique within the flow.
    pub id: String,
    /// Node type, resolved against the node registry (e.g. `core.set`).
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub config: serde_json::Value,
    /// Skip execution and forward incoming items unchanged.
    #[serde(default, skip_serializing_if = "is_false")]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "NodeSettings::is_default")]
    pub settings: NodeSettings,
    /// Editor canvas position; ignored by execution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    /// Per-port editor fixtures, ignored in production runs.
    #[serde(
        default,
        rename = "pinData",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub pin_data: BTreeMap<String, Vec<serde_json::Value>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    /// Output port of `from`. Older definitions called this `branch`.
    #[serde(
        default = "main_port",
        alias = "branch",
        skip_serializing_if = "is_main"
    )]
    pub from_port: String,
    /// Input port of `to`.
    #[serde(default = "main_port", skip_serializing_if = "is_main")]
    pub to_port: String,
}

impl Edge {
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            from_port: main_port(),
            to_port: main_port(),
        }
    }

    pub fn ports(mut self, from_port: &str, to_port: &str) -> Self {
        self.from_port = from_port.into();
        self.to_port = to_port.into();
        self
    }
}

/// What validation needs to know about node types. Implemented by the node
/// registry; kept as a trait so the engine does not depend on node code.
pub trait NodeCatalog {
    /// `Err(reason)` if the type is unknown or disabled on this installation.
    fn check(&self, kind: &str) -> Result<(), String>;
    fn check_config(&self, _node: &Node) -> Result<(), String> {
        Ok(())
    }
    fn is_trigger(&self, kind: &str) -> bool;
    fn input_ports(&self, node: &Node) -> Vec<String>;
    /// Output ports, which may depend on the node's config (e.g. Switch).
    fn declared_output_ports(&self, node: &Node) -> Vec<String>;

    fn output_ports(&self, node: &Node) -> Vec<String> {
        let mut ports = self.declared_output_ports(node);
        let main = node.settings.on_error == OnError::Continue
            || (node.settings.emit_empty_success && ports.iter().any(|port| port != ERROR_PORT));
        let error = node.settings.on_error == OnError::ErrorOutput;
        for extra in [main.then_some(MAIN_PORT), error.then_some(ERROR_PORT)]
            .into_iter()
            .flatten()
        {
            if !ports.iter().any(|port| port == extra) {
                ports.push(extra.into());
            }
        }
        ports
    }

    /// Ignore synthetic ports when choosing the pass-through route.
    fn bypass_output(&self, node: &Node) -> Option<String> {
        let ports = self.declared_output_ports(node);
        let main = ports.iter().position(|port| port == MAIN_PORT);
        let index = main.or_else(|| ports.iter().position(|port| port != ERROR_PORT))?;
        ports.into_iter().nth(index)
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ValidationError {
    #[error("flow has no nodes")]
    Empty,
    #[error("duplicate node id `{0}`")]
    DuplicateNode(String),
    #[error("edge references unknown node `{0}`")]
    UnknownNode(String),
    #[error("flow contains a cycle")]
    Cycle,
    #[error("node `{node}`: {reason}")]
    InvalidType { node: String, reason: String },
    #[error("node `{node}`: {reason}")]
    InvalidSettings { node: String, reason: &'static str },
    #[error(
        "node `{0}` cannot be disabled: pass-through requires a non-trigger node with an input and a normal output"
    )]
    CannotDisable(String),
    #[error(
        "node `{0}` has invalid pinned data (expected object items on valid ports, at most 1 MiB)"
    )]
    InvalidPin(String),
    #[error("flow needs at least one trigger node")]
    MissingTrigger,
    #[error("node `{0}` is not a trigger in this flow")]
    InvalidTrigger(String),
    #[error("trigger node `{0}` cannot have incoming connections")]
    EdgeIntoTrigger(String),
    #[error("node `{node}` has no {direction} port `{port}`")]
    UnknownPort {
        node: String,
        direction: &'static str,
        port: String,
    },
    #[error("input `{port}` of node `{node}` accepts only one connection")]
    InputTaken { node: String, port: String },
    #[error("duplicate connection {0}")]
    DuplicateEdge(String),
}

impl FlowDefinition {
    /// Validates the graph structure and returns the nodes in a topological
    /// order. Use [`FlowDefinition::validate`] to also check node types.
    pub fn execution_order(&self) -> Result<Vec<&Node>, ValidationError> {
        if self.nodes.is_empty() {
            return Err(ValidationError::Empty);
        }
        let mut by_id: BTreeMap<&str, &Node> = BTreeMap::new();
        for node in &self.nodes {
            if by_id.insert(node.id.as_str(), node).is_some() {
                return Err(ValidationError::DuplicateNode(node.id.clone()));
            }
        }

        let mut in_degree: HashMap<&str, usize> = by_id.keys().map(|id| (*id, 0)).collect();
        let mut successors: HashMap<&str, Vec<&str>> = HashMap::new();
        for edge in &self.edges {
            for end in [&edge.from, &edge.to] {
                if !by_id.contains_key(end.as_str()) {
                    return Err(ValidationError::UnknownNode(end.clone()));
                }
            }
            successors.entry(&edge.from).or_default().push(&edge.to);
            *in_degree.get_mut(edge.to.as_str()).expect("checked above") += 1;
        }

        // Kahn's algorithm; BTreeMap order keeps the result deterministic.
        let mut ready: Vec<&str> = by_id
            .keys()
            .copied()
            .filter(|id| in_degree[id] == 0)
            .collect();
        ready.reverse();
        let mut order = Vec::with_capacity(self.nodes.len());
        while let Some(id) = ready.pop() {
            order.push(by_id[id]);
            for next in successors.get(id).into_iter().flatten() {
                let deg = in_degree.get_mut(next).expect("checked above");
                *deg -= 1;
                if *deg == 0 {
                    ready.push(next);
                }
            }
        }
        if order.len() != self.nodes.len() {
            return Err(ValidationError::Cycle);
        }
        Ok(order)
    }

    pub fn select_trigger(
        &self,
        catalog: &dyn NodeCatalog,
        id: Option<&str>,
    ) -> Result<&Node, ValidationError> {
        let mut triggers = self
            .nodes
            .iter()
            .filter(|node| catalog.is_trigger(&node.kind));
        match id {
            Some(id) => triggers
                .find(|node| node.id == id)
                .ok_or_else(|| ValidationError::InvalidTrigger(id.into())),
            None => triggers.next().ok_or(ValidationError::MissingTrigger),
        }
    }

    /// The target and every node with an edge path to it.
    pub fn path_to<'a>(&'a self, target: &'a str) -> HashSet<&'a str> {
        let mut incoming = HashMap::<&str, Vec<&str>>::new();
        for edge in &self.edges {
            incoming.entry(&edge.to).or_default().push(&edge.from);
        }
        let mut seen = HashSet::new();
        let mut pending = vec![target];
        while let Some(node) = pending.pop() {
            if seen.insert(node) {
                pending.extend(incoming.get(node).into_iter().flatten().copied());
            }
        }
        seen
    }

    pub fn run_scope<'a>(&'a self, target: &'a str, stop_before: bool) -> HashSet<&'a str> {
        let mut path = self.path_to(target);
        if stop_before {
            path.remove(target);
        }
        path
    }

    /// Full validation: graph structure, node types, trigger roots, and
    /// that every edge connects existing ports.
    pub fn validate(&self, catalog: &dyn NodeCatalog) -> Result<Vec<&Node>, ValidationError> {
        self.validate_scope(catalog, None, false)
    }

    pub fn validate_before(
        &self,
        catalog: &dyn NodeCatalog,
        target: &str,
    ) -> Result<Vec<&Node>, ValidationError> {
        self.validate_scope(catalog, Some(target), true)
    }

    pub fn validate_through(
        &self,
        catalog: &dyn NodeCatalog,
        target: &str,
    ) -> Result<Vec<&Node>, ValidationError> {
        self.validate_scope(catalog, Some(target), false)
    }

    fn validate_scope(
        &self,
        catalog: &dyn NodeCatalog,
        target: Option<&str>,
        stop_before: bool,
    ) -> Result<Vec<&Node>, ValidationError> {
        let order = self.execution_order()?;
        let scope = target.map(|target| self.run_scope(target, stop_before));
        let mut output_ports = HashMap::new();
        for node in &self.nodes {
            if scope
                .as_ref()
                .is_some_and(|scope| !scope.contains(node.id.as_str()))
            {
                continue;
            }
            node.settings
                .validate()
                .map_err(|reason| ValidationError::InvalidSettings {
                    node: node.id.clone(),
                    reason,
                })?;
            catalog
                .check(&node.kind)
                .map_err(|reason| ValidationError::InvalidType {
                    node: node.id.clone(),
                    reason,
                })?;
            if node.kind == APPROVAL_KIND && (node.disabled || !node.pin_data.is_empty()) {
                return Err(ValidationError::InvalidSettings {
                    node: node.id.clone(),
                    reason: "Approval nodes cannot be disabled or pinned",
                });
            }
            if node.disabled
                && (catalog.is_trigger(&node.kind)
                    || catalog.input_ports(node).is_empty()
                    || catalog.bypass_output(node).is_none())
            {
                return Err(ValidationError::CannotDisable(node.id.clone()));
            }
            if !node.disabled {
                catalog
                    .check_config(node)
                    .map_err(|reason| ValidationError::InvalidType {
                        node: node.id.clone(),
                        reason,
                    })?;
            }
            if node.name.chars().count() > 120 {
                return Err(ValidationError::InvalidSettings {
                    node: node.id.clone(),
                    reason: "display name exceeds 120 characters",
                });
            }
            if !node.pin_data.is_empty() {
                let ports = output_ports
                    .entry(node.id.as_str())
                    .or_insert_with(|| catalog.output_ports(node));
                let invalid = node.pin_data.iter().any(|(port, items)| {
                    !ports.contains(port) || items.iter().any(|item| !item.is_object())
                });
                if invalid
                    || serde_json::to_vec(&node.pin_data)
                        .map_or(true, |value| value.len() > MAX_PIN_BYTES)
                {
                    return Err(ValidationError::InvalidPin(node.id.clone()));
                }
            }
        }
        self.select_trigger(catalog, None)?;

        let by_id: HashMap<&str, &Node> = self.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let mut seen_edges = HashSet::new();
        let mut taken_inputs = HashSet::new();
        for edge in &self.edges {
            if scope.as_ref().is_some_and(|scope| {
                !scope.contains(edge.to.as_str()) && target != Some(edge.to.as_str())
            }) {
                continue;
            }
            let (from, to) = (by_id[edge.from.as_str()], by_id[edge.to.as_str()]);
            if catalog.is_trigger(&to.kind) {
                return Err(ValidationError::EdgeIntoTrigger(to.id.clone()));
            }
            if !output_ports
                .entry(from.id.as_str())
                .or_insert_with(|| catalog.output_ports(from))
                .contains(&edge.from_port)
            {
                return Err(ValidationError::UnknownPort {
                    node: from.id.clone(),
                    direction: "output",
                    port: edge.from_port.clone(),
                });
            }
            if !catalog.input_ports(to).contains(&edge.to_port) {
                return Err(ValidationError::UnknownPort {
                    node: to.id.clone(),
                    direction: "input",
                    port: edge.to_port.clone(),
                });
            }
            if !seen_edges.insert(edge) {
                return Err(ValidationError::DuplicateEdge(format!(
                    "{}:{} -> {}:{}",
                    edge.from, edge.from_port, edge.to, edge.to_port
                )));
            }
            // Named inputs (e.g. Merge's input1/input2) take one edge each;
            // `main` concatenates everything connected to it.
            if edge.to_port != MAIN_PORT
                && !taken_inputs.insert((edge.to.as_str(), edge.to_port.as_str()))
            {
                return Err(ValidationError::InputTaken {
                    node: to.id.clone(),
                    port: edge.to_port.clone(),
                });
            }
        }
        Ok(order)
    }

    /// Incoming edges of a node, in definition order.
    pub fn incoming<'a>(&'a self, node_id: &'a str) -> impl Iterator<Item = &'a Edge> {
        self.edges.iter().filter(move |e| e.to == node_id)
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, kind: &str) -> Node {
        Node {
            id: id.into(),
            kind: kind.into(),
            name: String::new(),
            pin_data: Default::default(),
            config: serde_json::Value::Null,
            disabled: false,
            settings: NodeSettings::default(),
            position: None,
        }
    }

    fn edge(from: &str, to: &str) -> Edge {
        Edge::new(from, to)
    }

    /// `start` is the trigger, `if` has true/false, `merge` has input1/input2.
    struct Catalog;

    impl NodeCatalog for Catalog {
        fn check(&self, kind: &str) -> Result<(), String> {
            match kind {
                "start" | "noop" | "if" | "merge" | "note" => Ok(()),
                "shell" => Err("node type `shell` is disabled".into()),
                other => Err(format!("unknown node type `{other}`")),
            }
        }
        fn is_trigger(&self, kind: &str) -> bool {
            kind == "start"
        }
        fn input_ports(&self, node: &Node) -> Vec<String> {
            match node.kind.as_str() {
                "start" | "note" => vec![],
                "merge" => vec!["input1".into(), "input2".into()],
                _ => vec![MAIN_PORT.into()],
            }
        }
        fn declared_output_ports(&self, node: &Node) -> Vec<String> {
            match node.kind.as_str() {
                "if" => vec!["true".into(), "false".into()],
                "note" => vec![],
                _ => vec![MAIN_PORT.into()],
            }
        }
    }

    #[test]
    fn disabled_nodes_keep_their_declared_ports_and_legacy_nodes_default_to_enabled() {
        let mut flow: FlowDefinition = serde_json::from_value(serde_json::json!({
            "nodes": [{"id":"start","type":"start"}, {"id":"branch","type":"if","disabled":true},
                      {"id":"note","type":"note"}, {"id":"next","type":"noop"}],
            "edges": [{"from":"start","to":"branch"}, {"from":"branch","from_port":"false","to":"next"}]
        }))
        .unwrap();
        assert!(!flow.nodes[0].disabled);
        assert!(flow.nodes[1].disabled);
        let json = serde_json::to_value(&flow).unwrap();
        assert!(json["nodes"][0].get("disabled").is_none());
        assert_eq!(json["nodes"][1]["disabled"], true);
        flow.nodes[1].settings.on_error = OnError::Continue;
        assert_eq!(
            Catalog.bypass_output(&flow.nodes[1]).as_deref(),
            Some("true")
        );
        assert!(flow.validate(&Catalog).is_ok());

        flow.nodes[0].disabled = true;
        assert_eq!(
            flow.validate(&Catalog).unwrap_err(),
            ValidationError::CannotDisable("start".into())
        );
        flow.nodes[0].disabled = false;
        flow.nodes[2].disabled = true;
        assert_eq!(
            flow.validate(&Catalog).unwrap_err(),
            ValidationError::CannotDisable("note".into())
        );
    }

    #[test]
    fn orders_diamond() {
        let flow = FlowDefinition {
            nodes: vec![
                node("d", "noop"),
                node("b", "noop"),
                node("c", "noop"),
                node("a", "noop"),
            ],
            edges: vec![
                edge("a", "b"),
                edge("a", "c"),
                edge("b", "d"),
                edge("c", "d"),
            ],
        };
        let order: Vec<_> = flow
            .execution_order()
            .unwrap()
            .iter()
            .map(|n| n.id.as_str())
            .collect();
        assert_eq!(order.first(), Some(&"a"));
        assert_eq!(order.last(), Some(&"d"));
    }

    #[test]
    fn rejects_cycle() {
        let flow = FlowDefinition {
            nodes: vec![node("a", "noop"), node("b", "noop")],
            edges: vec![edge("a", "b"), edge("b", "a")],
        };
        assert_eq!(flow.execution_order().unwrap_err(), ValidationError::Cycle);
    }

    #[test]
    fn rejects_unknown_node() {
        let flow = FlowDefinition {
            nodes: vec![node("a", "noop")],
            edges: vec![edge("a", "x")],
        };
        assert_eq!(
            flow.execution_order().unwrap_err(),
            ValidationError::UnknownNode("x".into())
        );
    }

    #[test]
    fn rejects_duplicates() {
        let flow = FlowDefinition {
            nodes: vec![node("a", "noop"), node("a", "noop")],
            edges: vec![],
        };
        assert_eq!(
            flow.execution_order().unwrap_err(),
            ValidationError::DuplicateNode("a".into())
        );
    }

    #[test]
    fn validates_ports_and_merge_inputs() {
        let mut flow = FlowDefinition {
            nodes: vec![node("s", "start"), node("i", "if"), node("m", "merge")],
            edges: vec![
                edge("s", "i"),
                edge("i", "m").ports("true", "input1"),
                edge("i", "m").ports("false", "input2"),
            ],
        };
        assert!(flow.validate(&Catalog).is_ok());

        flow.edges[2] = edge("i", "m").ports("false", "input1");
        assert_eq!(
            flow.validate(&Catalog).unwrap_err(),
            ValidationError::InputTaken {
                node: "m".into(),
                port: "input1".into()
            }
        );

        flow.edges[2] = edge("i", "m").ports("maybe", "input2");
        assert!(matches!(
            flow.validate(&Catalog).unwrap_err(),
            ValidationError::UnknownPort {
                direction: "output",
                ..
            }
        ));
    }

    #[test]
    fn requires_a_trigger_without_inputs() {
        let none = FlowDefinition {
            nodes: vec![node("a", "noop")],
            edges: vec![],
        };
        assert_eq!(
            none.validate(&Catalog).unwrap_err(),
            ValidationError::MissingTrigger
        );

        let into_trigger = FlowDefinition {
            nodes: vec![node("a", "noop"), node("s", "start")],
            edges: vec![edge("a", "s")],
        };
        assert_eq!(
            into_trigger.validate(&Catalog).unwrap_err(),
            ValidationError::EdgeIntoTrigger("s".into())
        );
    }

    #[test]
    fn supports_multiple_trigger_roots_and_selects_one() {
        let flow = FlowDefinition {
            nodes: vec![
                node("manual", "start"),
                node("web", "start"),
                node("work", "noop"),
            ],
            edges: vec![edge("manual", "work"), edge("web", "work")],
        };
        assert!(flow.validate(&Catalog).is_ok());
        assert_eq!(flow.select_trigger(&Catalog, None).unwrap().id, "manual");
        assert_eq!(
            flow.select_trigger(&Catalog, Some("web")).unwrap().id,
            "web"
        );
        assert!(matches!(
            flow.select_trigger(&Catalog, Some("work")),
            Err(ValidationError::InvalidTrigger(_))
        ));
    }

    #[test]
    fn rejects_disabled_and_unknown_types() {
        let flow = FlowDefinition {
            nodes: vec![node("s", "start"), node("x", "shell")],
            edges: vec![edge("s", "x")],
        };
        assert!(matches!(
            flow.validate(&Catalog).unwrap_err(),
            ValidationError::InvalidType { .. }
        ));
    }

    #[test]
    fn reads_legacy_branch_field() {
        let e: Edge = serde_json::from_str(r#"{"from":"a","to":"b","branch":"true"}"#).unwrap();
        assert_eq!(e.from_port, "true");
        assert_eq!(e.to_port, MAIN_PORT);
        let plain: Edge = serde_json::from_str(r#"{"from":"a","to":"b"}"#).unwrap();
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"from":"a","to":"b"}"#
        );
    }
}
