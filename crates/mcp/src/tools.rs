use axum::http::request::Parts;
use rmcp::{
    ErrorData, handler::server::tool::Extension, handler::server::wrapper::Parameters,
    model::CallToolResult, tool, tool_router,
};
use rustmation_app::{flows, imports, runs};
use rustmation_auth::Scope;
use rustmation_db::{Uuid, credentials, runs::RunSummary};
use rustmation_engine::FlowDefinition;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Mcp, app_error, tenant};

pub(crate) const RESPONSE_LIMIT: usize = 64 * 1024;
type Tool = Result<CallToolResult, ErrorData>;

fn output(value: Value) -> Tool {
    if value.to_string().len() > RESPONSE_LIMIT {
        return Err(ErrorData::invalid_params(
            "response exceeds 64 KiB; request a smaller page",
            None,
        ));
    }
    Ok(CallToolResult::structured(value))
}

pub(crate) fn id(value: &str) -> Result<Uuid, ErrorData> {
    value
        .parse()
        .map_err(|_| ErrorData::invalid_params("expected a UUID", None))
}

fn graph(graph: Value) -> Result<FlowDefinition, ErrorData> {
    serde_json::from_value(graph).map_err(|error| {
        ErrorData::invalid_params(
            format!("expected a flow definition with nodes and edges: {error}"),
            None,
        )
    })
}

fn run_info(run: &RunSummary) -> Value {
    json!({
        "id": run.id, "flow_id": run.flow_id, "status": run.status.as_str(),
        "trigger": run.trigger, "trigger_node": run.trigger_node, "attempts": run.attempts,
        "parent_run_id": run.parent_run_id, "parent_flow_id": run.parent_flow_id, "parent_node_id": run.parent_node_id,
        "error": run.error, "created_at": run.created_at, "finished_at": run.finished_at,
        "data_discarded": run.data_policy.outputs_discarded(run.status), "flow_version": run.flow_version,
    })
}

fn flow_info(flow: &rustmation_db::flows::FlowRow) -> Value {
    json!({"id": flow.id, "name": flow.name, "active": flow.enabled, "updated_at": flow.updated_at,
           "draft_version": flow.draft_version, "published_version": flow.published_version,
           "node_count": flow.definition.0.nodes.len(), "edge_count": flow.definition.0.edges.len()})
}

fn actor(parts: &Parts) -> Option<rustmation_db::Uuid> {
    parts
        .extensions
        .get::<rustmation_auth::Principal>()
        .and_then(|principal| principal.user_id)
}

#[derive(Deserialize, JsonSchema)]
struct Id {
    /// UUID of the flow or run.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
struct Publish {
    id: String,
    /// Draft version the caller reviewed.
    draft_version: i64,
    /// Published version the caller compared against, or null for a first publication.
    published_version: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
struct Page {
    offset: Option<u32>,
    /// Page size, default 20 and maximum 50.
    limit: Option<u32>,
}

impl Page {
    fn limits(&self, max: u32) -> (i64, i64) {
        (
            i64::from(self.offset.unwrap_or_default()),
            i64::from(self.limit.unwrap_or(20).clamp(1, max)),
        )
    }
}

#[derive(Deserialize, JsonSchema)]
struct NodeType {
    /// The node type ID returned by list_node_types, for example core.set.
    r#type: String,
}

#[derive(Deserialize, JsonSchema)]
struct FlowPage {
    id: String,
    node_offset: Option<usize>,
    edge_offset: Option<usize>,
    /// Maximum nodes and edges to include per section, default 20 and maximum 50.
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct CreateFlow {
    name: String,
    /// Optional ordered patch applied to a new manual Start flow.
    #[serde(default)]
    operations: Vec<flows::Patch>,
}

#[derive(Deserialize, JsonSchema)]
struct N8nImport {
    /// One n8n workflow export as JSON text.
    workflow_json: String,
    /// Keys are node_id:field; values are existing Rustmation credential IDs.
    #[serde(default)]
    credentials: std::collections::BTreeMap<String, String>,
    /// Save an inactive draft. Defaults to preview.
    #[serde(default)]
    save: bool,
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct PatchFlow {
    id: String,
    /// Ordered operations that must leave the graph valid; applied as a single save.
    operations: Vec<flows::Patch>,
}

#[derive(Deserialize, JsonSchema)]
struct Validate {
    /// Graph JSON: {"nodes":[{"id":"start","type":"trigger.start"}],"edges":[]}.
    definition: Value,
}

#[derive(Deserialize, JsonSchema)]
struct Start {
    flow_id: String,
    /// Optional JSON object or array received by the trigger.
    input: Option<Value>,
    /// Optional graph with nodes and edges. This does not save the graph.
    draft: Option<Value>,
    /// Defaults to the first trigger in the graph.
    trigger_node: Option<String>,
    /// Wait up to this many seconds for the status, maximum 30.
    wait_seconds: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct ListRuns {
    flow_id: String,
    offset: Option<u32>,
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct NodeData {
    run_id: String,
    node_id: String,
    /// Choose "input" or "output"; defaults to "output".
    side: Option<String>,
    /// Upstream node ID for an input port.
    source_node: Option<String>,
    port: Option<String>,
    offset: Option<u32>,
    /// Default and maximum 20 items. Items larger than 2 KiB are replaced with a size marker.
    limit: Option<u32>,
}

#[tool_router]
impl Mcp {
    #[tool(
        description = "Preview an exported n8n workflow, or save it as an inactive Rustmation draft. Returns a paged conversion report and credential placeholders.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn import_n8n_workflow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<N8nImport>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let import = imports::preview(&self.registry, &input.workflow_json, &input.credentials)
            .map_err(app_error)?;
        if input.save {
            let saved = imports::save(&self.pool, &self.registry, tenant, &import, actor(&parts))
                .await
                .map_err(app_error)?;
            return output(json!({"flow":flow_info(&saved),"converted_nodes":import.nodes.len()}));
        }
        let offset = input.offset.unwrap_or_default();
        let limit = input.limit.unwrap_or(20).clamp(1, 50);
        let validation_error = imports::validation(&self.registry, &import)
            .err()
            .map(|error| error.to_string());
        output(json!({
            "name":import.name, "total_nodes":import.nodes.len(), "validation_error":validation_error,
            "nodes":import.nodes.iter().skip(offset).take(limit).collect::<Vec<_>>(),
            "issues":import.issues.iter().skip(offset).take(limit).collect::<Vec<_>>(),
            "credentials":import.credentials.iter().skip(offset).take(limit).collect::<Vec<_>>(),
        }))
    }

    #[tool(
        description = "List enabled node types and their ports. Use describe_node_type for the full configuration schema.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_node_types(&self, Extension(parts): Extension<Parts>) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsRead)?;
        let registry = self.tenant_nodes(tenant).await?;
        output(
            json!({"node_types": registry.descriptors().into_iter().map(|node| json!({
            "type": node.kind, "name": node.display_name, "category": node.category, "trigger": node.trigger,
            "inputs": node.inputs, "outputs": node.outputs,
        })).collect::<Vec<_>>()}),
        )
    }

    #[tool(
        description = "Describe one enabled node type, including field schema, ports, and allowed credential types.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn describe_node_type(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<NodeType>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsRead)?;
        self.node_type(tenant, &query.r#type).await.and_then(output)
    }

    #[tool(
        description = "List flows in the token's tenant, ordered by name. Use get_flow to read their graphs.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_flows(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(page): Parameters<Page>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsRead)?;
        let (offset, limit) = page.limits(50);
        let mut flows = flows::list_page(&self.pool, tenant, offset, limit + 1)
            .await
            .map_err(app_error)?;
        let next_offset = (flows.len() as i64 > limit).then_some(offset + limit);
        flows.truncate(limit as usize);
        output(json!({"flows": flows, "next_offset": next_offset}))
    }

    #[tool(
        description = "Read a flow definition by ID, paging nodes and edges independently.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(page): Parameters<FlowPage>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsRead)?;
        let mut flow = flows::get(&self.pool, tenant, id(&page.id)?)
            .await
            .map_err(app_error)?;
        if !parts
            .extensions
            .get::<rustmation_auth::Principal>()
            .is_some_and(|principal| principal.allows(Scope::RunsRead))
        {
            for node in &mut flow.definition.0.nodes {
                node.pin_data = Default::default();
            }
        }
        output(Self::flow_page(
            &flow,
            page.node_offset.unwrap_or_default(),
            page.edge_offset.unwrap_or_default(),
            page.limit.unwrap_or(20).clamp(1, 50),
        ))
    }

    #[tool(
        description = "Create an inactive flow with a Start node. Optionally apply graph operations in the same save.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<CreateFlow>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let mut name = input.name;
        let mut definition = flows::default_definition();
        flows::apply(&mut name, &mut definition, input.operations).map_err(app_error)?;
        let registry = self.tenant_nodes(tenant).await?;
        let flow = flows::save_version(
            &self.pool,
            &registry,
            tenant,
            flows::Save {
                id: None,
                name: &name,
                enabled: false,
                definition: &definition,
                settings: None,
                expected_updated_at: None,
            },
            rustmation_db::versions::Edit {
                actor: actor(&parts),
                message: "Create flow from MCP",
                ..Default::default()
            },
        )
        .await
        .map_err(app_error)?;
        output(flow_info(&flow))
    }

    #[tool(
        description = "Atomically edit a flow with add_node, remove_node, set_config, set_node_disabled, connect, disconnect, rename, and move operations. A disabled node forwards items unchanged. Explain invalid operations without saving partial edits.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn patch_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PatchFlow>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let registry = self.tenant_nodes(tenant).await?;
        let flow = flows::patch(
            &self.pool,
            &registry,
            tenant,
            id(&input.id)?,
            input.operations,
            actor(&parts),
        )
        .await
        .map_err(app_error)?;
        output(flow_info(&flow))
    }

    #[tool(
        description = "Publish a reviewed draft version. Existing production triggers begin using it immediately.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn publish_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Publish>,
    ) -> Tool {
        let tenant = tenant(&parts, rustmation_auth::publish_scope())?;
        let row = flows::get(&self.pool, tenant, id(&input.id)?)
            .await
            .map_err(app_error)?;
        if row.draft_version != input.draft_version
            || row.published_version != input.published_version
        {
            return Err(app_error(rustmation_app::Error::Conflict(
                "the draft or published version changed; review it before publishing",
            )));
        }
        let registry = self.tenant_nodes(tenant).await?;
        let flow = flows::publish(&self.pool, &registry, &row, actor(&parts))
            .await
            .map_err(app_error)?;
        output(flow_info(&flow))
    }

    #[tool(
        description = "Validate a draft graph, including node types, ports, trigger configuration, and credential reference syntax, without saving it.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn validate_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Validate>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsRead)?;
        let definition = graph(input.definition)?;
        let registry = self.tenant_nodes(tenant).await?;
        flows::validate(&registry, &definition).map_err(app_error)?;
        registry
            .credential_references(&definition)
            .map_err(|error| ErrorData::invalid_params(error, None))?;
        rustmation_triggers::registrations(&definition)
            .map_err(|error| ErrorData::invalid_params(error.to_string(), None))?;
        let warnings: Vec<_> = definition
            .nodes
            .iter()
            .filter(|node| {
                !rustmation_engine::NodeCatalog::is_trigger(&registry, &node.kind)
                    && definition.incoming(&node.id).next().is_none()
            })
            .map(|node| {
                format!(
                    "node `{}` has no incoming connections and will be skipped",
                    node.id
                )
            })
            .collect();
        output(json!({"valid": true, "warnings": warnings}))
    }

    #[tool(
        description = "Queue an execution of a saved flow or a supplied draft, then optionally wait up to 30 seconds. Nodes can make external calls or changes.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn run_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Start>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::RunsExecute)?;
        if input.draft.is_some() {
            crate::tenant(&parts, Scope::FlowsWrite)?;
        }
        if input.wait_seconds.unwrap_or_default() > 0 {
            crate::tenant(&parts, Scope::RunsRead)?;
        }
        let draft = input.draft.map(graph).transpose()?;
        let empty = json!({});
        let registry = self.tenant_nodes(tenant).await?;
        let run = runs::start(
            &self.pool,
            &registry,
            tenant,
            runs::Start {
                flow: id(&input.flow_id)?,
                draft: draft.as_ref(),
                trigger_node: input.trigger_node.as_deref(),
                target_node: None,
                reuse_run: None,
                settings: None,
                input: input.input.as_ref().unwrap_or(&empty),
            },
        )
        .await
        .map_err(app_error)?;
        let seconds = input.wait_seconds.unwrap_or_default();
        if seconds == 0 {
            output(json!({"run_id": run, "status": "queued"}))
        } else {
            let record = runs::wait(&self.pool, &self.events, tenant, run, seconds)
                .await
                .map_err(app_error)?;
            output(json!({"run_id": run, "run": run_info(&record)}))
        }
    }

    #[tool(
        description = "Read execution status, node statuses, and item counts without downloading item data.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_run(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Id>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::RunsRead)?;
        let (run, nodes) = runs::state(&self.pool, tenant, id(&input.id)?)
            .await
            .map_err(app_error)?
            .ok_or_else(|| ErrorData::invalid_params("run not found", None))?;
        let nodes: Vec<_> = nodes.into_iter().map(|node| json!({
            "id": node.node_id, "status": node.status.as_str(), "item_counts": node.item_counts.0,
            "error": node.error, "attempts": node.attempts, "error_count": node.error_count,
            "usage": node.usage.map(|usage| usage.0),
        })).collect();
        output(json!({"run": run_info(&run), "nodes": nodes}))
    }

    #[tool(
        description = "List recent executions of one flow, newest first, with optional pagination.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_runs(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<ListRuns>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::RunsRead)?;
        let offset = i64::from(input.offset.unwrap_or_default());
        let limit = i64::from(input.limit.unwrap_or(20).clamp(1, 50));
        let (runs, total) = runs::list(&self.pool, tenant, id(&input.flow_id)?, limit, offset)
            .await
            .map_err(app_error)?;
        let next_offset = (offset + limit < total).then_some(offset + limit);
        output(
            json!({"runs": runs.iter().map(run_info).collect::<Vec<_>>(), "total": total, "next_offset": next_offset}),
        )
    }

    #[tool(
        description = "Return one bounded page of node input or output for a run. Oversized items are marked with their original byte size.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_node_data(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<NodeData>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::RunsRead)?;
        let side = match input.side.as_deref().unwrap_or("output") {
            "input" => runs::Side::Input,
            "output" => runs::Side::Output,
            _ => {
                return Err(ErrorData::invalid_params(
                    "side must be input or output",
                    None,
                ));
            }
        };
        let offset = i64::from(input.offset.unwrap_or_default());
        let limit = i64::from(input.limit.unwrap_or(20).clamp(1, 20));
        let data = runs::node_data(
            &self.pool,
            &self.registry,
            tenant,
            runs::Page {
                run: id(&input.run_id)?,
                node: &input.node_id,
                side,
                source: input.source_node.as_deref().unwrap_or_default(),
                port: input.port.as_deref().unwrap_or_default(),
                offset,
                limit,
                max_item_bytes: Some(2048),
            },
        )
        .await
        .map_err(app_error)?;
        output(json!({
            "items": data.items, "sources": data.sources, "selected": data.selected, "total": data.total,
            "next_offset": (offset + limit < data.total).then_some(offset + limit), "data_discarded": data.data_discarded,
            "node_disabled": data.node_disabled,
        }))
    }

    #[tool(
        description = "Activate a saved flow and register its production triggers. Subsequent webhook and cron events can start executions.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn activate_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Id>,
    ) -> Tool {
        self.set_active(&parts, &input.id, true).await
    }

    #[tool(
        description = "Deactivate a saved flow and unregister its production triggers.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn deactivate_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Id>,
    ) -> Tool {
        self.set_active(&parts, &input.id, false).await
    }

    #[tool(
        description = "List credential IDs, names, and types in the token's tenant. Secret fields and public connection settings are omitted.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_credentials(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(page): Parameters<Page>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::CredentialsRead)?;
        let (offset, limit) = page.limits(50);
        let mut rows = credentials::list_page(&self.pool, tenant, offset, limit + 1)
            .await
            .map_err(|error| app_error(error.into()))?;
        let next_offset = (rows.len() as i64 > limit).then_some(offset + limit);
        rows.truncate(limit as usize);
        output(json!({"credentials": rows, "next_offset": next_offset}))
    }
}

impl Mcp {
    pub(crate) fn new(
        pool: rustmation_db::PgPool,
        registry: rustmation_nodes::Registry,
        events: rustmation_app::events::RunEvents,
    ) -> Self {
        Self {
            pool,
            registry,
            plugins: rustmation_plugin_host::tenant::Catalog::default(),
            events,
            tool_router: Self::tool_router(),
        }
    }

    async fn set_active(&self, parts: &Parts, flow: &str, active: bool) -> Tool {
        let tenant = tenant(parts, Scope::FlowsWrite)?;
        let registry = self.tenant_nodes(tenant).await?;
        let mut flow = flows::get(&self.pool, tenant, id(flow)?)
            .await
            .map_err(app_error)?;
        if active && flow.published_version.is_none() {
            super::tenant(parts, rustmation_auth::publish_scope())?;
            flow = flows::publish(&self.pool, &registry, &flow, actor(parts))
                .await
                .map_err(app_error)?;
        }
        let flow = flows::set_active(&self.pool, &registry, &flow, actor(parts), active)
            .await
            .map_err(app_error)?;
        output(flow_info(&flow))
    }

    async fn tenant_nodes(
        &self,
        tenant: rustmation_db::Uuid,
    ) -> Result<rustmation_nodes::Registry, ErrorData> {
        self.plugins
            .registry(&self.pool, tenant, &self.registry, None)
            .await
            .map_err(|error| {
                tracing::warn!(%error, %tenant, "could not load MCP tenant plugins");
                ErrorData::internal_error("could not load tenant plugin versions", None)
            })
    }

    pub(crate) async fn node_type(
        &self,
        tenant: rustmation_db::Uuid,
        kind: &str,
    ) -> Result<Value, ErrorData> {
        let only = [kind].into_iter().collect();
        let registry = self
            .plugins
            .registry(&self.pool, tenant, &self.registry, Some(&only))
            .await
            .map_err(|error| {
                tracing::warn!(%error, %tenant, "could not load MCP tenant plugin");
                ErrorData::internal_error("could not load tenant plugin version", None)
            })?;
        let node = registry.get(kind).ok_or_else(|| {
            ErrorData::invalid_params(format!("node type `{kind}` is unavailable"), None)
        })?;
        serde_json::to_value(node.descriptor())
            .map_err(|_| ErrorData::internal_error("node descriptor could not be serialized", None))
    }

    pub(crate) fn flow_page(
        flow: &rustmation_db::flows::FlowRow,
        nodes: usize,
        edges: usize,
        limit: usize,
    ) -> Value {
        let definition = &flow.definition.0;
        let node_end = nodes.saturating_add(limit);
        let edge_end = edges.saturating_add(limit);
        json!({
            "flow": flow_info(flow), "settings": flow.settings.0,
            "nodes": definition.nodes.iter().skip(nodes).take(limit).collect::<Vec<_>>(),
            "edges": definition.edges.iter().skip(edges).take(limit).collect::<Vec<_>>(),
            "next_node_offset": (node_end < definition.nodes.len()).then_some(node_end),
            "next_edge_offset": (edge_end < definition.edges.len()).then_some(edge_end),
        })
    }
}
