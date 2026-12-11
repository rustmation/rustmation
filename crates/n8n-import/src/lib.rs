//! Translate exported workflow definitions without running JavaScript.

mod mapping;

use std::collections::{BTreeMap, HashSet};

use rustmation_engine::{Edge, FlowDefinition, Node, Position};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("invalid n8n export: {0}")]
    Json(#[from] serde_json::Error),
    #[error("import expects one workflow with 1 to 500 nodes and at most 2 MiB of JSON")]
    Size,
    #[error("node names must be nonempty and unique")]
    Names,
}

type PortConnections = Vec<Option<Vec<Connection>>>;

#[derive(Deserialize)]
struct Workflow {
    #[serde(default)]
    name: String,
    nodes: Vec<Source>,
    #[serde(default)]
    connections: BTreeMap<String, BTreeMap<String, PortConnections>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default = "one")]
    type_version: f64,
    #[serde(default)]
    position: Option<[f64; 2]>,
    #[serde(default)]
    parameters: Value,
    #[serde(default)]
    credentials: BTreeMap<String, SourceCredential>,
    #[serde(default)]
    disabled: bool,
}

fn one() -> f64 {
    1.0
}

#[derive(Deserialize)]
struct SourceCredential {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct Connection {
    node: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    index: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Conversion {
    Converted,
    Partial,
    Unsupported,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub node_id: String,
    pub name: String,
    pub original_type: String,
    pub original_version: f64,
    pub status: Conversion,
    pub issues: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Credential {
    pub node_id: String,
    pub field: String,
    pub source_type: String,
    pub name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub name: String,
    pub definition: FlowDefinition,
    pub nodes: Vec<Notice>,
    pub credentials: Vec<Credential>,
    pub issues: Vec<String>,
}

impl Imported {
    /// Apply only selections for placeholders emitted by this conversion.
    pub fn bind(&mut self, selections: &BTreeMap<String, String>) {
        for credential in &self.credentials {
            let key = format!("{}:{}", credential.node_id, credential.field);
            if let Some(selected) = selections.get(&key)
                && let Some(node) = self
                    .definition
                    .nodes
                    .iter_mut()
                    .find(|node| node.id == credential.node_id)
            {
                node.config[&credential.field] = json!(selected);
            }
        }
    }
}

pub fn convert(json: &str) -> Result<Imported, Error> {
    if json.len() > 2 * 1024 * 1024 {
        return Err(Error::Size);
    }
    let workflow: Workflow = serde_json::from_str(json)?;
    if !(1..=500).contains(&workflow.nodes.len()) {
        return Err(Error::Size);
    }
    let mut by_name = BTreeMap::new();
    for (index, node) in workflow.nodes.iter().enumerate() {
        if node.name.trim().is_empty()
            || by_name
                .insert(node.name.as_str(), (index, format!("n{}", index + 1)))
                .is_some()
        {
            return Err(Error::Names);
        }
    }
    let ids: BTreeMap<_, _> = by_name
        .iter()
        .map(|(name, (_, id))| (*name, id.as_str()))
        .collect();
    let mut result = Imported {
        name: if workflow.name.trim().is_empty() {
            "Imported n8n workflow".into()
        } else {
            workflow.name
        },
        definition: FlowDefinition::default(),
        nodes: Vec::new(),
        credentials: Vec::new(),
        issues: Vec::new(),
    };
    let mut annotations = Vec::new();
    for source in &workflow.nodes {
        let id = ids[source.name.as_str()];
        let mut issues = Vec::new();
        let translated = if source.disabled {
            issues
                .push("The original node is disabled; it is represented as a pass-through.".into());
            None
        } else {
            mapping::node(source, &mut issues)
        };
        let (kind, mut config, status) = match translated {
            Some((kind, mut config)) => {
                if kind != "core.code" && kind != "core.note" && kind != "core.shell" {
                    mapping::expressions(&mut config, &ids, &mut issues);
                }
                for (typ, original) in &source.credentials {
                    let Some(field) = mapping::credential_field(kind, typ) else {
                        issues.push(format!("Configure the original {typ} credential manually."));
                        continue;
                    };
                    if result
                        .credentials
                        .iter()
                        .any(|entry| entry.node_id == id && entry.field == field)
                    {
                        issues.push(format!("Multiple n8n credentials map to {field}; choose the required credential."));
                        continue;
                    }
                    result.credentials.push(Credential {
                        node_id: id.into(),
                        field: field.into(),
                        source_type: typ.clone(),
                        name: original.name.clone(),
                    });
                }
                let status = if issues.is_empty() {
                    Conversion::Converted
                } else {
                    Conversion::Partial
                };
                (kind, config, status)
            }
            None => {
                if issues.is_empty() {
                    issues.push("This node type or version has no automatic conversion.".into());
                }
                ("core.noop", json!({}), Conversion::Unsupported)
            }
        };
        let position = source.position.map(|[x, y]| Position { x, y });
        if status == Conversion::Unsupported {
            // Imported review notes intentionally omit parameter values, which may contain secrets.
            let keys = source
                .parameters
                .as_object()
                .map(|fields| {
                    fields
                        .keys()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            annotations.push(new_node(
                format!("note-{id}"),
                "core.note",
                "Review imported node",
                json!({"text":format!("{} ({}, v{})\n{}\nOriginal parameter names: {keys}",
                    source.name, source.kind, source.type_version, issues.join("\n"))}),
                position.map(|pos| Position {
                    x: pos.x,
                    y: pos.y - 145.0,
                }),
            ));
        }
        if !config.is_object() {
            config = json!({});
        }
        result
            .definition
            .nodes
            .push(new_node(id.into(), kind, &source.name, config, position));
        result.nodes.push(Notice {
            node_id: id.into(),
            name: source.name.clone(),
            original_type: source.kind.clone(),
            original_version: source.type_version,
            status,
            issues,
        });
    }
    let mut seen = HashSet::new();
    for (source, groups) in &workflow.connections {
        let Some((from, _)) = by_name.get(source.as_str()) else {
            result
                .issues
                .push(format!("Connections refer to unknown node `{source}`."));
            continue;
        };
        for (group, ports) in groups {
            if group != "main" {
                result.nodes[*from].issues.push(format!(
                    "Connections of type `{group}` need manual configuration."
                ));
                continue;
            }
            for (output, connections) in ports.iter().enumerate() {
                for edge in connections.iter().flatten() {
                    let Some((to, _)) = by_name.get(edge.node.as_str()) else {
                        result.issues.push(format!(
                            "Connection from `{source}` to unknown node `{}`.",
                            edge.node
                        ));
                        continue;
                    };
                    let source_node = &result.definition.nodes[*from];
                    let target = &result.definition.nodes[*to];
                    let to_port = match (target.kind.as_str(), edge.index) {
                        ("core.merge", 0) => Some("input1"),
                        ("core.merge", 1) => Some("input2"),
                        ("core.merge" | "core.note", _) => None,
                        (_, 0) => Some("main"),
                        _ => None,
                    };
                    let port = mapping::output(source_node, output);
                    if let (Some(port), Some(to_port)) = (port, to_port)
                        && matches!(edge.kind.as_str(), "" | "main")
                        && !target.kind.starts_with("trigger.")
                    {
                        let edge = Edge::new(&source_node.id, &target.id).ports(&port, to_port);
                        if seen.insert(edge.clone()) {
                            result.definition.edges.push(edge);
                        }
                    } else {
                        result.nodes[*from].issues.push(format!(
                            "Reconnect output {} to `{}` manually.",
                            output + 1,
                            target.name
                        ));
                    }
                }
            }
        }
    }
    for notice in &mut result.nodes {
        if notice.status == Conversion::Converted && !notice.issues.is_empty() {
            notice.status = Conversion::Partial;
        }
    }
    if !result
        .definition
        .nodes
        .iter()
        .any(|node| node.kind.starts_with("trigger."))
    {
        result.definition.nodes.push(new_node(
            "manual".into(),
            "trigger.start",
            "Start",
            json!({}),
            None,
        ));
        result.issues.push(
            "No supported trigger was found. Connect the added Start node before running.".into(),
        );
    }
    result.definition.nodes.extend(annotations);
    if let Err(error) = result.definition.execution_order() {
        result
            .issues
            .push(format!("Resolve graph validation: {error}."));
    }
    Ok(result)
}

fn new_node(id: String, kind: &str, name: &str, config: Value, position: Option<Position>) -> Node {
    Node {
        id,
        kind: kind.into(),
        name: name.into(),
        config,
        disabled: false,
        position,
        settings: Default::default(),
        pin_data: Default::default(),
    }
}
