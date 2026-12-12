use axum::http::request::Parts;
use rmcp::{
    ErrorData, handler::server::tool::Extension, handler::server::wrapper::Parameters,
    model::CallToolResult, tool, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use wormation_app::{
    credential_inventory, database_catalog, environments, flow_directory, flows, mcp_workflows,
    packages, run_trace, runs,
};
use wormation_auth::Scope;
use wormation_db::{
    Uuid, credentials, internal_tables as table_store, mcp_workflows as workflow_store,
    runs::RunSummary,
};
use wormation_engine::FlowDefinition;

use crate::{Mcp, app_error, tenant};

pub(crate) const RESPONSE_LIMIT: usize = 64 * 1024;
type Tool = Result<CallToolResult, ErrorData>;

fn table_error(error: table_store::Error) -> ErrorData {
    match error {
        table_store::Error::Database(_) | table_store::Error::Audit(_) => {
            tracing::error!(%error, "internal table operation failed");
            ErrorData::internal_error("internal table operation failed", None)
        }
        error => ErrorData::invalid_params(error.to_string(), None),
    }
}

fn table_row_output(row: wormation_app::internal_tables::Row) -> Tool {
    let response = json!(&row);
    if response.to_string().len() > RESPONSE_LIMIT {
        return output(json!(row.data));
    }
    output(response)
}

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
        "breakpoint": run.breakpoint_pause_id.map(|id| json!({
            "id": id, "node_id": run.breakpoint_node, "expires_at": run.breakpoint_expires_at,
        })),
        "historical_source": run.history_run_id.map(|id| json!({
            "run_id": id, "node_id": run.history_node_id,
            "mode": if run.history_test { "test_node" } else { "reuse_output" },
        })),
    })
}

fn flow_info(flow: &wormation_db::flows::FlowRow) -> Value {
    json!({"id": flow.id, "name": flow.name, "active": flow.enabled, "updated_at": flow.updated_at,
           "archived_at": flow.archived_at,
           "draft_version": flow.draft_version, "published_version": flow.published_version,
           "node_count": flow.definition.0.nodes.len(), "edge_count": flow.definition.0.edges.len()})
}

fn actor(parts: &Parts) -> Option<wormation_db::Uuid> {
    parts
        .extensions
        .get::<wormation_auth::Principal>()
        .and_then(|principal| principal.user_id)
}

fn table_authority(parts: &Parts) -> table_store::Authority {
    parts
        .extensions
        .get::<wormation_auth::Principal>()
        .map(wormation_auth::Principal::internal_table_authority)
        .unwrap_or_default()
}

#[derive(Deserialize, JsonSchema)]
struct EnvironmentName {
    name: String,
}

#[derive(Deserialize, JsonSchema)]
struct EnvironmentPage {
    offset: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct EnvironmentVariablesPage {
    environment: String,
    offset: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct SetEnvironmentVariable {
    environment: String,
    name: String,
    /// A JSON value encoded as text, for example `"\"hello\""` or `"null"`. Omit when removing.
    value_json: Option<String>,
    #[serde(default)]
    create_only: bool,
    #[serde(default)]
    remove: bool,
}

#[derive(Deserialize, JsonSchema)]
struct LibraryPage {
    search: Option<String>,
    /// Omit to browse all packages, or pass an exact namespace/name.
    package_name: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct LibraryDraftPage {
    search: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct PackageVersion {
    package: String,
    version: String,
}

#[derive(Deserialize, JsonSchema)]
struct PackageDelete {
    package: String,
    version: String,
    digest: String,
}

#[derive(Deserialize, JsonSchema)]
struct PackageReview {
    package: String,
    /// Omit to review the next major version. Explicit versions use MAJOR.MINOR.PATCH.
    version: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct PackageExport {
    package: String,
    version: String,
    /// Byte offset from the previous response, or zero. Concatenate the text chunks.
    offset: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct PackageImport {
    /// Portable package JSON.
    artifact: String,
    /// Omit for read-only preview. To install, supply environment and credential bindings.
    bindings: Option<Value>,
}

#[derive(Deserialize, JsonSchema)]
struct PackagePublication {
    package: String,
    /// Omit if review selected the next version automatically.
    version: Option<String>,
    revision: String,
    bindings: Value,
    /// When present, test this draft entry instead of publishing.
    test: Option<PackageTest>,
}

#[derive(Deserialize, JsonSchema)]
struct PackageTest {
    entry: String,
    items: Vec<Value>,
}

#[derive(Deserialize, JsonSchema)]
struct PackageMemberTestTarget {
    package: String,
    flow_id: String,
    trigger_node: String,
}

#[derive(Deserialize, JsonSchema)]
struct PackageMemberTestRun {
    target: PackageMemberTestTarget,
    revision: String,
    bindings: Value,
    items: Vec<Value>,
}

#[derive(Deserialize, JsonSchema)]
struct PackageMemberNodeTest {
    target: PackageMemberTestTarget,
    draft: Value,
    node_id: String,
    input: PackageMemberNodeInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum PackageMemberNodeInput {
    Load {
        items: Vec<Value>,
        environment: String,
    },
    Reuse {
        run_id: String,
    },
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
enum PackageDraftAction {
    List {
        search: Option<String>,
        offset: Option<u32>,
    },
    Read {
        package: String,
    },
    Save {
        package: String,
        expected_revision: i64,
        manifest: Value,
    },
    AddMembers {
        package: String,
        expected_revision: i64,
        title: Option<String>,
        flow_ids: Option<Vec<String>>,
        folder: Option<Vec<String>>,
    },
    RemoveMember {
        package: String,
        expected_revision: i64,
        key: String,
    },
    Seed {
        package: String,
        version: String,
    },
}

#[derive(Deserialize, JsonSchema)]
struct ManagePackageDraft {
    operation: PackageDraftAction,
}

fn package_bindings(parts: &Parts, value: Value) -> Result<packages::Bindings, ErrorData> {
    let bindings: packages::Bindings = serde_json::from_value(value)
        .map_err(|error| ErrorData::invalid_params(error.to_string(), None))?;
    if !bindings.credentials.is_empty() {
        tenant(parts, Scope::CredentialsRead)?;
    }
    Ok(bindings)
}

#[derive(Deserialize, JsonSchema)]
struct Id {
    /// UUID of the flow or run.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
struct ArchivePage {
    after_flow_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct TableSearch {
    search: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct TableId {
    table_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct TableSchemaEdit {
    table_id: Option<String>,
    revision: Option<i32>,
    change: table_store::SchemaEdit,
}

#[derive(Deserialize, JsonSchema)]
struct TableRowsQuery {
    table_id: String,
    query: Option<table_store::RowQuery>,
}

#[derive(Deserialize, JsonSchema)]
struct TableViewsQuery {
    table_id: String,
    #[serde(flatten)]
    page: Page,
}

#[derive(Deserialize, JsonSchema)]
struct CreateTableView {
    table_id: String,
    name: String,
    filters: table_store::Filters,
}

#[derive(Deserialize, JsonSchema)]
struct DeleteTableView {
    table_id: String,
    view_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct TableRowId {
    table_id: String,
    row_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct TableRowEdit {
    table_id: String,
    change: table_store::RowEdit,
}

#[derive(Deserialize, JsonSchema)]
struct PurgeSelection {
    id: String,
    archive_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct PurgeSelections {
    selections: Vec<PurgeSelection>,
}

#[derive(Deserialize, JsonSchema)]
struct WorkflowEndpointsPage {
    /// Omit for the first page; otherwise use the preceding next_cursor.
    cursor: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct WorkflowEndpointRevision {
    id: String,
    expected_revision: i64,
}

#[derive(Deserialize, JsonSchema)]
struct PublishWorkflowEndpoint {
    /// Omit to create a new endpoint.
    existing: Option<WorkflowEndpointRevision>,
    name: String,
    tools: Vec<WorkflowTool>,
}

#[derive(Deserialize, JsonSchema)]
struct WorkflowTool {
    name: String,
    description: String,
    /// Self-contained JSON Schema 2020-12 with an object root.
    input_schema: Value,
    /// UUID and current published version of an enabled flow.
    flow: String,
    flow_version: i64,
    trigger_node: String,
    result_node: String,
    result_port: String,
}

fn endpoint_info(tenant: Uuid, row: &workflow_store::Endpoint) -> Value {
    json!({
        "id": row.id, "name": row.name, "revision": row.revision, "published": row.published,
        "path": format!("/mcp/workflows/{tenant}/{}", row.id), "updated_at": row.updated_at,
    })
}

#[derive(Deserialize, JsonSchema)]
struct RetryRun {
    /// UUID of the failed execution.
    id: String,
    /// Start again from the beginning or reuse completed checkpoints.
    from: runs::RetryFrom,
    /// Use the current saved draft instead of the original run definition.
    #[serde(default)]
    use_saved_definition: bool,
}

#[derive(Deserialize, JsonSchema)]
struct RunTracePage {
    /// UUID of the execution.
    id: String,
    /// Cursor returned from a previous page for this execution.
    #[serde(default)]
    cursor: String,
    /// Maximum 50 node rows, default 20.
    #[serde(default)]
    limit: u32,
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

#[derive(Deserialize, JsonSchema)]
struct ListCredentials {
    #[serde(flatten)]
    page: Page,
    /// Include saved-flow reference counts. Requires flows:read and flows:write.
    #[serde(default)]
    include_usage: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ListCredentialFlows {
    credential_id: String,
    offset: Option<u32>,
    /// Defaults to 50. Maximum 100.
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct ListFlows {
    #[serde(flatten)]
    page: Page,
    /// Optional directory filters, including draft/published view and execution activity.
    filters: Option<flow_directory::Filters>,
}

#[derive(Deserialize, JsonSchema)]
struct ListPublishedFleet {
    after_flow_id: Option<String>,
    limit: Option<u32>,
    flow_id: Option<String>,
    detail_offset: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct ListFlowSubflows {
    id: String,
    #[serde(default)]
    version: flow_directory::VersionView,
    #[serde(flatten)]
    page: Page,
}

#[derive(Deserialize, JsonSchema)]
struct SaveFlowFolder {
    /// Omit to create a folder.
    id: Option<String>,
    /// Omit for a root folder.
    parent_id: Option<String>,
    /// Omit when moving an existing folder without renaming it.
    name: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct MoveFlow {
    id: String,
    /// Omit to move the flow to Unfiled.
    folder_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct MoveFlows {
    /// IDs of the flows to move together.
    ids: Vec<String>,
    /// Omit to move the flows to Unfiled.
    folder_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct UpdateFlowTags {
    id: String,
    expected_draft_version: i64,
    tags: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct BeginDatabaseCatalog {
    credential_id: String,
    /// Omit this and relation to list PostgreSQL schemas or MySQL/MariaDB databases.
    namespace: Option<String>,
    /// Omit to list tables and views in namespace; set to list columns.
    relation: Option<String>,
    search: Option<String>,
    offset: Option<u32>,
    /// Maximum 50 names.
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
    folder_id: Option<String>,
    /// Optional ordered patch applied to a new manual Start flow.
    #[serde(default)]
    operations: Vec<flows::Patch>,
}

#[derive(Deserialize, JsonSchema)]
struct PatchFlow {
    id: String,
    /// Ordered operations that must leave the graph valid; applied as a single save.
    operations: Vec<flows::Patch>,
    /// Opt in or out of overlapping independent nodes; omit to preserve the setting.
    parallel_nodes: Option<bool>,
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
    /// Defaults to the first trigger, or the only reachable trigger when loading input.
    trigger_node: Option<String>,
    /// Restrict execution to the target node and its ancestors.
    target_node: Option<String>,
    /// With a draft and target, load the target's input without running it.
    stop_before_target: Option<bool>,
    /// Reuse a completed run's upstream output when testing the target alone.
    reuse_run_id: Option<String>,
    /// Use a retained execution in this flow as test input or in place of a node's output.
    historical_source: Option<HistoricalSource>,
    /// Explicit draft debugger opt-in; IDs of nodes at which to pause before execution.
    #[serde(default)]
    breakpoint_node_ids: Vec<String>,
    /// Wait up to this many seconds for the status, maximum 30.
    wait_seconds: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct HistoricalSource {
    run_id: String,
    node_id: String,
    mode: runs::HistoricalMode,
}

#[derive(Deserialize, JsonSchema)]
struct ContinueRun {
    run_id: String,
    pause_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct ListRuns {
    flow_id: String,
    offset: Option<u32>,
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct ListExecutions {
    /// Omit to show all flows in the active tenant.
    flow_id: Option<String>,
    /// queued, running, waiting, succeeded, failed or cancelled.
    status: Option<String>,
    /// Run source, for example manual, webhook, cron or subflow.
    source: Option<String>,
    /// Inclusive RFC 3339 creation time, paired with to. Defaults to the last 24 hours.
    from: Option<String>,
    /// Exclusive RFC 3339 creation time, paired with from, up to 31 days later.
    to: Option<String>,
    /// Pass next_cursor from a previous page with the same filters and time window.
    cursor: Option<String>,
    /// Defaults to 20, maximum 100. Request fewer rows if the read exceeds 64 KiB.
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
        description = "List installed packages, one row per package. Search by namespace/name or any installed release title.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_library_packages(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<LibraryPage>,
    ) -> Tool {
        let tenant_id = tenant(&parts, Scope::FlowsRead)?;
        let include_drafts = tenant(&parts, Scope::FlowsWrite).is_ok();
        let offset = input.offset.unwrap_or_default();
        let limit = input.limit.unwrap_or(20).clamp(1, 50) as usize;
        let mut packages = packages::library_packages(
            &self.pool,
            tenant_id,
            input.search.as_deref().unwrap_or_default(),
            input.package_name.as_deref().unwrap_or_default(),
            offset,
            include_drafts,
        )
        .await
        .map_err(app_error)?;
        let next_offset = (packages.len() > limit).then(|| offset.saturating_add(limit as u32));
        packages.truncate(limit);
        output(json!({ "packages": packages, "next_offset": next_offset }))
    }

    #[tool(
        description = "List editable package drafts with their titles and whether they have installed releases. Search by namespace/name or draft title.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_library_drafts(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<LibraryDraftPage>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let offset = input.offset.unwrap_or_default();
        let limit = input.limit.unwrap_or(20).clamp(1, 50) as usize;
        let mut drafts = packages::library_drafts(
            &self.pool,
            tenant,
            input.search.as_deref().unwrap_or_default(),
            offset,
        )
        .await
        .map_err(app_error)?;
        let next_offset = (drafts.len() > limit).then(|| offset.saturating_add(limit as u32));
        drafts.truncate(limit);
        output(json!({ "drafts": drafts, "next_offset": next_offset }))
    }

    #[tool(
        description = "List installed package releases and their callable entry contracts. Search by namespace/name or title; results are paged.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_package_releases(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<LibraryPage>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsRead)?;
        let offset = input.offset.unwrap_or_default();
        let limit = input.limit.unwrap_or(4).clamp(1, 10) as usize;
        let mut releases = packages::catalog_filtered(
            &self.pool,
            tenant,
            input.search.as_deref().unwrap_or_default(),
            input.package_name.as_deref().unwrap_or_default(),
            offset,
        )
        .await
        .map_err(app_error)?;
        let next_offset = (releases.len() > limit).then(|| offset.saturating_add(limit as u32));
        releases.truncate(limit);
        output(json!({ "releases": releases, "next_offset": next_offset }))
    }

    #[tool(
        description = "Read or manage package drafts: list, read, save the manifest, add or copy members, remove a member, or seed from a release. Edit member graphs with patch_flow."
    )]
    async fn manage_package_draft(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<ManagePackageDraft>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let state = match input.operation {
            PackageDraftAction::List { search, offset } => {
                let offset = offset.unwrap_or_default();
                let mut names = packages::draft_names(
                    &self.pool,
                    tenant,
                    search.as_deref().unwrap_or_default(),
                    offset,
                )
                .await
                .map_err(app_error)?;
                let next_offset = (names.len() > 50).then(|| offset.saturating_add(50));
                names.truncate(50);
                return output(json!({ "packages": names, "next_offset": next_offset }));
            }
            PackageDraftAction::Read { package } => {
                packages::get_draft(&self.pool, tenant, &package).await
            }
            PackageDraftAction::Save {
                package,
                expected_revision,
                manifest,
            } => {
                if manifest.to_string().len() > 128 * 1024 {
                    return Err(ErrorData::invalid_params(
                        "package manifest exceeds 128 KiB",
                        None,
                    ));
                }
                let draft = serde_json::from_value(manifest)
                    .map_err(|error| ErrorData::invalid_params(error.to_string(), None))?;
                packages::save_draft(&self.pool, tenant, &package, expected_revision, draft).await
            }
            PackageDraftAction::AddMembers {
                package,
                expected_revision,
                title,
                flow_ids,
                folder,
            } => {
                let ids = flow_ids
                    .unwrap_or_default()
                    .iter()
                    .map(|value| id(value))
                    .collect::<Result<Vec<_>, _>>()?;
                let registry = self.tenant_nodes(tenant).await?;
                packages::add_members(
                    &self.pool,
                    &registry,
                    tenant,
                    packages::AddMembers {
                        table_access: table_authority(&parts).access,
                        package: &package,
                        expected: expected_revision,
                        title: title.as_deref().unwrap_or_default(),
                        copy: &ids,
                        folder: folder.as_deref().unwrap_or_default(),
                        actor: actor(&parts),
                    },
                )
                .await
            }
            PackageDraftAction::RemoveMember {
                package,
                expected_revision,
                key,
            } => {
                packages::remove_member(&self.pool, tenant, &package, expected_revision, id(&key)?)
                    .await
            }
            PackageDraftAction::Seed { package, version } => {
                let registry = self.tenant_nodes(tenant).await?;
                packages::seed_authorized(
                    &self.pool,
                    &registry,
                    tenant,
                    &package,
                    &version,
                    table_authority(&parts),
                )
                .await
            }
        }
        .map_err(app_error)?;
        output(json!(state))
    }

    #[tool(
        description = "Review package entries and requirements for the next release before publishing or testing. Pass the returned revision token to publish_package.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn review_package(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PackageReview>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let registry = self.tenant_nodes(tenant).await?;
        let value = packages::review(
            &self.pool,
            &registry,
            tenant,
            &input.package,
            input.version.as_deref().unwrap_or_default(),
        )
        .await
        .map_err(app_error)?;
        output(json!(value))
    }

    #[tool(
        description = "Publish an immutable package release, or run one draft entry test by supplying test.entry and test.items. Supply a reviewed revision and bindings."
    )]
    async fn publish_package(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PackagePublication>,
    ) -> Tool {
        tenant(&parts, Scope::FlowsWrite)?;
        let permission = if input.test.is_some() {
            Scope::RunsExecute
        } else {
            wormation_auth::publish_scope()
        };
        let tenant = tenant(&parts, permission)?;
        let bindings = package_bindings(&parts, input.bindings)?;
        let registry = self.tenant_nodes(tenant).await?;
        let request = packages::Publish {
            table_access: table_authority(&parts).access,
            package: &input.package,
            version: input.version.as_deref().unwrap_or_default(),
            revision: &input.revision,
            bindings,
            actor: actor(&parts),
        };
        if let Some(test) = input.test {
            let (run_id, flow_id) = packages::test_draft(
                &self.pool,
                &registry,
                tenant,
                request,
                &test.entry,
                test.items,
            )
            .await
            .map_err(app_error)?;
            output(json!({ "run_id": run_id, "flow_id": flow_id }))
        } else {
            let value = packages::publish(&self.pool, &registry, tenant, request)
                .await
                .map_err(app_error)?;
            output(json!(value))
        }
    }

    #[tool(
        description = "Review a saved package member and Sub-flow trigger for direct testing, including bindings and the input contract. No public entry is needed.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn review_package_member_test(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PackageMemberTestTarget>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let registry = self.tenant_nodes(tenant).await?;
        let value = packages::review_member_test(
            &self.pool,
            &registry,
            tenant,
            &input.package,
            packages::MemberTest {
                flow_id: id(&input.flow_id)?,
                trigger_node: &input.trigger_node,
            },
        )
        .await
        .map_err(app_error)?;
        output(json!(value))
    }

    #[tool(
        description = "Test a saved package member using a reviewed revision, bindings, and input items. Creates a temporary run snapshot, not an installed release."
    )]
    async fn test_package_member(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PackageMemberTestRun>,
    ) -> Tool {
        tenant(&parts, Scope::FlowsWrite)?;
        let tenant = tenant(&parts, Scope::RunsExecute)?;
        let bindings = package_bindings(&parts, input.bindings)?;
        let registry = self.tenant_nodes(tenant).await?;
        let (run_id, flow_id) = packages::test_member(
            &self.pool,
            &registry,
            tenant,
            packages::Publish {
                table_access: table_authority(&parts).access,
                package: &input.target.package,
                version: "",
                revision: &input.revision,
                bindings,
                actor: actor(&parts),
            },
            packages::MemberTest {
                flow_id: id(&input.target.flow_id)?,
                trigger_node: &input.target.trigger_node,
            },
            input.items,
        )
        .await
        .map_err(app_error)?;
        output(json!({ "run_id": run_id, "flow_id": flow_id }))
    }

    #[tool(
        description = "Load upstream input for a node in an editable package member, or test only that node by reusing a compatible run. Takes the current draft with nodes and edges. Uses configured credentials and an isolated snapshot."
    )]
    async fn test_package_member_node(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PackageMemberNodeTest>,
    ) -> Tool {
        tenant(&parts, Scope::FlowsWrite)?;
        tenant(&parts, Scope::CredentialsRead)?;
        let tenant_id = tenant(&parts, Scope::RunsExecute)?;
        let execution_input = match input.input {
            PackageMemberNodeInput::Load {
                items,
                ref environment,
            } => packages::NodeInput::Load { items, environment },
            PackageMemberNodeInput::Reuse { ref run_id } => {
                tenant(&parts, Scope::RunsRead)?;
                packages::NodeInput::Reuse(id(run_id)?)
            }
        };
        let definition = graph(input.draft)?;
        let registry = self.tenant_nodes(tenant_id).await?;
        let run_id = packages::test_member_node(
            &self.pool,
            &registry,
            tenant_id,
            packages::NodeTest {
                table_access: table_authority(&parts).access,
                package: &input.target.package,
                member: packages::MemberTest {
                    flow_id: id(&input.target.flow_id)?,
                    trigger_node: &input.target.trigger_node,
                },
                definition,
                target_node: &input.node_id,
                input: execution_input,
                actor: actor(&parts),
                trace_detail: false,
            },
        )
        .await
        .map_err(app_error)?;
        output(json!({ "run_id": run_id }))
    }

    #[tool(
        description = "Export an exact package release as portable JSON. Read successive chunks until next_offset is absent.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn export_package(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PackageExport>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let artifact = packages::export(&self.pool, tenant, &input.package, &input.version)
            .await
            .map_err(app_error)?;
        let offset = input.offset.unwrap_or_default();
        if !artifact.is_char_boundary(offset) {
            return Err(ErrorData::invalid_params("invalid artifact offset", None));
        }
        let end = artifact.floor_char_boundary(offset.saturating_add(8 * 1024).min(artifact.len()));
        output(
            json!({ "chunk": &artifact[offset..end], "next_offset": (end < artifact.len()).then_some(end) }),
        )
    }

    #[tool(
        description = "Preview or install a package file. Omit bindings for preview; installation is atomic and never starts a run."
    )]
    async fn import_package(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PackageImport>,
    ) -> Tool {
        let tenant_id = tenant(&parts, Scope::FlowsWrite)?;
        let registry = self.tenant_nodes(tenant_id).await?;
        if let Some(value) = input.bindings {
            tenant(&parts, wormation_auth::publish_scope())?;
            let bindings = package_bindings(&parts, value)?;
            let release = packages::install_authorized(
                &self.pool,
                &registry,
                tenant_id,
                &input.artifact,
                bindings,
                table_authority(&parts),
            )
            .await
            .map_err(app_error)?;
            output(json!(release))
        } else {
            let value = packages::preview(&self.pool, &registry, tenant_id, &input.artifact)
                .await
                .map_err(app_error)?;
            output(json!(value))
        }
    }

    #[tool(
        description = "Deprecate a package release. Existing callers can still use the pinned release."
    )]
    async fn deprecate_package(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PackageVersion>,
    ) -> Tool {
        tenant(&parts, Scope::FlowsWrite)?;
        let tenant = tenant(&parts, wormation_auth::publish_scope())?;
        packages::deprecate(
            &self.pool,
            tenant,
            &input.package,
            &input.version,
            actor(&parts),
        )
        .await
        .map_err(app_error)?;
        output(json!({ "deprecated": true }))
    }

    #[tool(
        description = "Delete an exact deprecated package release from the tenant. Fails if a saved flow, run or other package still references it.",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn delete_package_release(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PackageDelete>,
    ) -> Tool {
        tenant(&parts, Scope::FlowsWrite)?;
        let tenant = tenant(&parts, wormation_auth::publish_scope())?;
        packages::delete_release(
            &self.pool,
            tenant,
            &input.package,
            &input.version,
            &input.digest,
            actor(&parts),
        )
        .await
        .map_err(app_error)?;
        output(json!({ "deleted": true }))
    }

    #[tool(
        description = "List available workflow environment names in the authenticated tenant. Requires flow write scope."
    )]
    async fn list_environments(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<EnvironmentPage>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let names = environments::list(&self.pool, tenant)
            .await
            .map_err(app_error)?;
        let offset = input.offset.unwrap_or_default().min(names.len());
        let end = (offset + 100).min(names.len());
        output(json!({
            "names": &names[offset..end],
            "next_offset": (end < names.len()).then_some(end),
        }))
    }

    #[tool(
        description = "Create a workflow environment in the authenticated tenant. Requires admin scope."
    )]
    async fn create_environment(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<EnvironmentName>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::Admin)?;
        environments::create(&self.pool, tenant, actor(&parts), &input.name)
            .await
            .map_err(app_error)?;
        output(json!({ "name": input.name }))
    }

    #[tool(
        description = "List non-secret variables for one workflow environment. Requires flow write scope."
    )]
    async fn list_environment_variables(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<EnvironmentVariablesPage>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let variables = environments::list_variables(&self.pool, tenant, Some(&input.environment))
            .await
            .map_err(app_error)?;
        let offset = input.offset.unwrap_or_default().min(variables.len());
        let end = (offset + 10).min(variables.len());
        output(json!({
            "variables": &variables[offset..end],
            "next_offset": (end < variables.len()).then_some(end),
        }))
    }

    #[tool(
        description = "Set or remove a non-secret variable in the authenticated tenant. Set create_only to reject an existing key. Requires admin scope.",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn set_environment_variable(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<SetEnvironmentVariable>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::Admin)?;
        let mode = environments::VariableChange::from_flags(input.remove, input.create_only)
            .map_err(app_error)?;
        let value = mode
            .parse_value(input.value_json.as_deref().unwrap_or_default())
            .map_err(app_error)?;
        environments::change(
            &self.pool,
            tenant,
            actor(&parts),
            wormation_db::environments::Variable::new(input.environment, input.name, value),
            mode,
        )
        .await
        .map_err(app_error)?;
        output(json!({ "ok": true }))
    }

    #[tool(
        description = "List versioned workflow MCP endpoints in the authenticated tenant. Requires admin scope."
    )]
    async fn list_workflow_endpoints(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<WorkflowEndpointsPage>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::Admin)?;
        let cursor = input.cursor.as_deref().map(id).transpose()?;
        let mut rows = workflow_store::list(&self.pool, tenant, cursor, 21)
            .await
            .map_err(|error| app_error(error.into()))?;
        let has_more = rows.len() > 20;
        rows.truncate(20);
        output(json!({
            "endpoints": rows.iter().map(|row| endpoint_info(tenant, row)).collect::<Vec<_>>(),
            "next_cursor": if has_more { rows.last().map(|row| row.id) } else { None },
        }))
    }

    #[tool(
        description = "Get a workflow MCP endpoint and its explicit published tool definitions. Requires admin scope."
    )]
    async fn get_workflow_endpoint(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Id>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::Admin)?;
        let row = workflow_store::get(&self.pool, tenant, id(&input.id)?)
            .await
            .map_err(|error| app_error(error.into()))?
            .ok_or_else(|| ErrorData::invalid_params("endpoint not found", None))?;
        let mut detail = endpoint_info(tenant, &row);
        detail["tools"] = json!(row.tools.0);
        output(detail)
    }

    #[tool(
        description = "Publish an explicit revision of a workflow MCP endpoint. Review the selected versions, result ports, and external effects before calling. Requires admin scope."
    )]
    async fn publish_workflow_endpoint(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PublishWorkflowEndpoint>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::Admin)?;
        let existing = input
            .existing
            .map(|revision| Ok::<_, ErrorData>((id(&revision.id)?, revision.expected_revision)))
            .transpose()?;
        let tools = input
            .tools
            .into_iter()
            .map(|tool| {
                Ok(workflow_store::Tool {
                    name: tool.name,
                    description: tool.description,
                    input_schema: tool.input_schema,
                    flow: id(&tool.flow)?,
                    flow_version: tool.flow_version,
                    trigger_node: tool.trigger_node,
                    result_node: tool.result_node,
                    result_port: tool.result_port,
                })
            })
            .collect::<Result<Vec<_>, ErrorData>>()?;
        let registry = self.tenant_nodes(tenant).await?;
        let row = mcp_workflows::publish(
            &self.pool,
            &registry,
            workflow_store::Publish {
                tenant,
                actor: actor(&parts),
                existing,
                name: &input.name,
                tools: &tools,
            },
        )
        .await
        .map_err(app_error)?;
        output(endpoint_info(tenant, &row))
    }

    #[tool(
        description = "Stop a workflow MCP endpoint from accepting new calls. Requires admin scope and the reviewed revision."
    )]
    async fn unpublish_workflow_endpoint(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<WorkflowEndpointRevision>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::Admin)?;
        let row = workflow_store::unpublish(
            &self.pool,
            tenant,
            actor(&parts),
            id(&input.id)?,
            input.expected_revision,
        )
        .await
        .map_err(|error| app_error(error.into()))?
        .ok_or_else(|| {
            ErrorData::invalid_params("endpoint is unpublished or its revision changed", None)
        })?;
        output(endpoint_info(tenant, &row))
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
        description = "List the tenant's internal tables, with optional name search.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_internal_tables(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<TableSearch>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::TablesRead)?;
        let rows = table_store::tables(
            &self.pool,
            tenant,
            input.search.as_deref().unwrap_or_default(),
        )
        .await
        .map_err(table_error)?;
        output(json!({"tables": rows}))
    }

    #[tool(
        description = "Read an internal table's schema, immutable column IDs and keys.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_internal_table(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<TableId>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::TablesRead)?;
        let row = table_store::schema(&self.pool, tenant, id(&input.table_id)?)
            .await
            .map_err(table_error)?;
        output(json!(row))
    }

    #[tool(
        description = "Create, rename or delete an internal table or column. Updates and deletes require the current table revision.",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn edit_internal_table(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<TableSchemaEdit>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::TablesManage)?;
        let row = table_store::update_schema(
            &self.pool,
            tenant,
            actor(&parts),
            input.table_id.as_deref().map(id).transpose()?,
            input.revision,
            input.change,
        )
        .await
        .map_err(table_error)?;
        output(json!({"schema": row}))
    }

    #[tool(
        description = "Page internal table rows in append order. Use query.filters as an AND list or as nested groups with combinator (and/or) and children. Filter operands are literal. Continue with next_cursor; SQL empty values are omitted.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_internal_rows(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<TableRowsQuery>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::TablesRead)?;
        let page = wormation_app::internal_tables::list(
            &self.pool,
            tenant,
            id(&input.table_id)?,
            &input.query.unwrap_or_default(),
            RESPONSE_LIMIT - 512,
            true,
        )
        .await
        .map_err(table_error)?;
        output(json!(page))
    }

    #[tool(
        description = "List saved flat and grouped filters for an internal table. Use next_offset to continue.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_internal_table_views(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<TableViewsQuery>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::TablesRead)?;
        let (offset, limit) = input.page.limits(3);
        let limit = (limit as usize).min(3);
        let mut views = table_store::list_views(&self.pool, tenant, id(&input.table_id)?)
            .await
            .map_err(table_error)?
            .into_iter()
            .skip(offset as usize)
            .take(limit + 1)
            .collect::<Vec<_>>();
        let next_offset = (views.len() > limit).then_some(offset + limit as i64);
        views.truncate(limit);
        output(json!({ "views": views, "next_offset": next_offset }))
    }

    #[tool(
        description = "Save a named internal table view with a flat AND list or a nested filter group. Operands are literal."
    )]
    async fn create_internal_table_view(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<CreateTableView>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::TablesWrite)?;
        let view = table_store::edit_view(
            &self.pool,
            tenant,
            actor(&parts),
            id(&input.table_id)?,
            table_store::ViewEdit::Create {
                name: input.name,
                filters: input.filters,
            },
        )
        .await
        .map_err(table_error)?;
        output(json!({ "view": view }))
    }

    #[tool(
        description = "Delete a saved internal table view by ID without changing table rows.",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn delete_internal_table_view(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<DeleteTableView>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::TablesWrite)?;
        table_store::edit_view(
            &self.pool,
            tenant,
            actor(&parts),
            id(&input.table_id)?,
            table_store::ViewEdit::Delete {
                id: id(&input.view_id)?,
            },
        )
        .await
        .map_err(table_error)?;
        output(json!({ "deleted": true }))
    }

    #[tool(
        description = "Read one row and its revision. Values are keyed by column UUID.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_internal_row(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<TableRowId>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::TablesRead)?;
        let row = wormation_app::internal_tables::get(
            &self.pool,
            tenant,
            id(&input.table_id)?,
            id(&input.row_id)?,
        )
        .await
        .map_err(table_error)?;
        table_row_output(row)
    }

    #[tool(
        description = "Create, update or delete an internal table row. Update and delete require its revision; clear column IDs explicitly.",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn edit_internal_row(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<TableRowEdit>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::TablesWrite)?;
        let row = wormation_app::internal_tables::edit(
            &self.pool,
            tenant,
            actor(&parts),
            id(&input.table_id)?,
            input.change,
        )
        .await
        .map_err(table_error)?;
        table_row_output(row)
    }

    #[tool(
        description = "List flows in the token's tenant, ordered by name. Use get_flow to read their graphs.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_flows(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(query): Parameters<ListFlows>,
    ) -> Tool {
        let tenant_id = tenant(&parts, Scope::FlowsRead)?;
        let (offset, limit) = query.page.limits(50);
        if let Some(filters) = query.filters {
            if filters.needs_activity() {
                tenant(&parts, Scope::RunsRead)?;
            }
            let rows = flow_directory::list(&self.pool, tenant_id, Some(&filters))
                .await
                .map_err(app_error)?;
            let mut page = rows
                .into_iter()
                .skip(offset as usize)
                .take(limit as usize + 1)
                .map(|flow| {
                    let mut data = json!(&flow);
                    data["tags"] = json!(flow.settings.0.tags);
                    data
                })
                .collect::<Vec<_>>();
            let next_offset = (page.len() as i64 > limit).then_some(offset + limit);
            page.truncate(limit as usize);
            return output(json!({"flows": page, "next_offset": next_offset}));
        }
        let mut flows = flows::list_page(&self.pool, tenant_id, offset, limit + 1)
            .await
            .map_err(app_error)?;
        let next_offset = (flows.len() as i64 > limit).then_some(offset + limit);
        flows.truncate(limit as usize);
        output(json!({"flows": flows, "next_offset": next_offset}))
    }

    #[tool(
        description = "List published workflows, latest production runs, trigger health, dependencies, node types and configured AI models. Use next_after for another fleet page or flow_id and next_detail_offset to continue a workflow inventory.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_published_fleet(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<ListPublishedFleet>,
    ) -> Tool {
        let tenant_id = tenant(&parts, Scope::FlowsRead)?;
        tenant(&parts, Scope::RunsRead)?;
        let page = wormation_app::published_fleet::list(
            &self.pool,
            tenant_id,
            wormation_app::published_fleet::Query {
                after: input.after_flow_id.as_deref().map(id).transpose()?,
                flow: input.flow_id.as_deref().map(id).transpose()?,
                limit: Some(input.limit.unwrap_or(4).min(6)),
                detail_offset: input.detail_offset.unwrap_or_default(),
            },
        )
        .await
        .map_err(app_error)?;
        output(json!(page))
    }

    #[tool(
        description = "Archive a standalone workflow. Stops new runs and keeps its history.",
        annotations(
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn archive_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Id>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        wormation_app::workflow_archive::set_archived(
            &self.pool,
            tenant,
            id(&input.id)?,
            actor(&parts),
            true,
        )
        .await
        .map_err(app_error)?;
        output(json!({"archived": true}))
    }

    #[tool(
        description = "Restore a workflow from the archive, leaving it inactive.",
        annotations(
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn restore_archived_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Id>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        wormation_app::workflow_archive::set_archived(
            &self.pool,
            tenant,
            id(&input.id)?,
            actor(&parts),
            false,
        )
        .await
        .map_err(app_error)?;
        output(json!({"restored": true}))
    }

    #[tool(
        description = "Preview archived workflows and any published dependencies that block purge. Use next_after to continue. Dynamic references are warnings.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn preview_flow_purge(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<ArchivePage>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsRead)?;
        let page = wormation_app::workflow_archive::preview(
            &self.pool,
            tenant,
            input.after_flow_id.as_deref().map(id).transpose()?,
            Some(10),
        )
        .await
        .map_err(app_error)?;
        output(json!(page))
    }

    #[tool(
        description = "Permanently remove explicitly selected archived workflows and their history after rechecking dependencies. Use the id and archive_id from preview_flow_purge.",
        annotations(destructive_hint = true, open_world_hint = false)
    )]
    async fn purge_archived_flows(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<PurgeSelections>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsPurge)?;
        let selections = input
            .selections
            .iter()
            .map(|selection| Ok((id(&selection.id)?, id(&selection.archive_id)?)))
            .collect::<Result<_, ErrorData>>()?;
        let results =
            wormation_app::workflow_archive::purge(&self.pool, tenant, actor(&parts), selections)
                .await
                .map_err(app_error)?;
        output(
            json!({"results": results.into_iter().map(|(id, outcome)| json!({"id": id, "outcome": outcome})).collect::<Vec<_>>()}),
        )
    }

    #[tool(
        description = "List folders and available tag labels in the token's tenant.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_flow_folders(&self, Extension(parts): Extension<Parts>) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsRead)?;
        let (folders, tags) = flow_directory::folders(&self.pool, tenant)
            .await
            .map_err(app_error)?;
        output(json!({"folders": folders, "tags": tags}))
    }

    #[tool(
        description = "Create, rename or move a flow folder. Omit parent_id for a root folder.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn save_flow_folder(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<SaveFlowFolder>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let folder = flow_directory::save_folder(
            &self.pool,
            tenant,
            input.id.as_deref().map(id).transpose()?,
            input.parent_id.as_deref().map(id).transpose()?,
            input.name.as_deref(),
        )
        .await
        .map_err(app_error)?;
        output(json!(folder))
    }

    #[tool(
        description = "Delete an empty flow folder.",
        annotations(open_world_hint = false)
    )]
    async fn delete_flow_folder(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Id>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        flow_directory::delete_folder(&self.pool, tenant, id(&input.id)?)
            .await
            .map_err(app_error)?;
        output(json!({"deleted": true}))
    }

    #[tool(
        description = "Move a flow to a folder or to Unfiled without changing its versions.",
        annotations(
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn move_flow(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<MoveFlow>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        flow_directory::move_flow(
            &self.pool,
            tenant,
            id(&input.id)?,
            input.folder_id.as_deref().map(id).transpose()?,
        )
        .await
        .map_err(app_error)?;
        output(json!({"id": input.id, "folder_id": input.folder_id}))
    }

    #[tool(
        description = "Move several flows to a folder or to Unfiled in one operation without changing their versions.",
        annotations(
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn move_flows(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<MoveFlows>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        let ids = input
            .ids
            .iter()
            .map(|value| id(value))
            .collect::<Result<_, _>>()?;
        flow_directory::move_flows(
            &self.pool,
            tenant,
            ids,
            input.folder_id.as_deref().map(id).transpose()?,
        )
        .await
        .map_err(app_error)?;
        output(json!({"ids": input.ids, "folder_id": input.folder_id}))
    }

    #[tool(
        description = "Replace a flow's tags in the expected draft without editing its graph.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn update_flow_tags(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<UpdateFlowTags>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsWrite)?;
        flow_directory::update_tags(
            &self.pool,
            tenant,
            id(&input.id)?,
            input.expected_draft_version,
            &input.tags,
            actor(&parts),
        )
        .await
        .map_err(app_error)?;
        output(json!({"id": input.id}))
    }

    #[tool(
        description = "Page through a flow's direct Execute Flow targets in its saved draft or published version.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_flow_subflows(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<ListFlowSubflows>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsRead)?;
        let (subflows, next_offset) = flow_directory::subflows(
            &self.pool,
            tenant,
            id(&input.id)?,
            input.version,
            input.page.offset.unwrap_or_default(),
            input.page.limit.unwrap_or_default(),
        )
        .await
        .map_err(app_error)?;
        output(json!({"subflows": subflows, "next_offset": next_offset}))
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
        let flow_id = id(&page.id)?;
        if wormation_db::packages::membership(&self.pool, tenant, flow_id)
            .await
            .map_err(|error| app_error(error.into()))?
            .is_some()
        {
            crate::tenant(&parts, Scope::FlowsWrite)?;
        }
        let mut flow = flows::get(&self.pool, tenant, flow_id)
            .await
            .map_err(app_error)?;
        if !parts
            .extensions
            .get::<wormation_auth::Principal>()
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
        description = "Read polling health for a flow's active published event triggers. Reports timing and safe outcome codes without event payloads.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_event_trigger_health(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(arg): Parameters<Id>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::FlowsRead)?;
        let status = flows::trigger_status(&self.pool, tenant, id(&arg.id)?)
            .await
            .map_err(app_error)?;
        let triggers = status
            .registrations
            .into_iter()
            .filter(|registration| registration.is_poll)
            .map(|r| json!({"node_id": r.node_id, "kind": r.kind, "health": r.poll}))
            .collect::<Vec<_>>();
        output(json!({"active": status.active, "triggers": triggers}))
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
            wormation_db::versions::Edit {
                folder: input.folder_id.as_deref().map(id).transpose()?.map(Some),
                actor: actor(&parts),
                message: "Create flow from MCP",
                table_authority: table_authority(&parts),
                ..Default::default()
            },
        )
        .await
        .map_err(app_error)?;
        let mut info = flow_info(&flow);
        info["warnings"] = json!(
            wormation_app::internal_tables::diagnostics(&self.pool, tenant, &definition)
                .await
                .map_err(app_error)?
        );
        output(info)
    }

    #[tool(
        description = "Atomically edit a flow with add_node, remove_node, set_config, set_node_disabled, connect, disconnect, rename, and move operations. Optionally update parallel_nodes. A disabled node forwards items unchanged. Explain invalid operations without saving partial edits.",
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
            input.parallel_nodes,
            table_authority(&parts),
        )
        .await
        .map_err(app_error)?;
        let mut info = flow_info(&flow);
        info["warnings"] = json!(
            wormation_app::internal_tables::diagnostics(&self.pool, tenant, &flow.definition.0)
                .await
                .map_err(app_error)?
        );
        output(info)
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
        let tenant = tenant(&parts, wormation_auth::publish_scope())?;
        let row = flows::get(&self.pool, tenant, id(&input.id)?)
            .await
            .map_err(app_error)?;
        if row.draft_version != input.draft_version
            || row.published_version != input.published_version
        {
            return Err(app_error(wormation_app::Error::Conflict(
                "the draft or published version changed; review it before publishing",
            )));
        }
        let registry = self.tenant_nodes(tenant).await?;
        let flow = flows::publish(&self.pool, &registry, &row, table_authority(&parts))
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
        wormation_triggers::registrations(&definition)
            .map_err(|error| ErrorData::invalid_params(error.to_string(), None))?;
        let mut warnings: Vec<_> = definition
            .nodes
            .iter()
            .filter(|node| {
                !wormation_engine::NodeCatalog::is_trigger(&registry, &node.kind)
                    && definition.incoming(&node.id).next().is_none()
            })
            .map(|node| {
                format!(
                    "node `{}` has no incoming connections and will be skipped",
                    node.id
                )
            })
            .collect();
        wormation_app::internal_tables::require_author(&definition, table_authority(&parts).access)
            .map_err(app_error)?;
        warnings.extend(
            wormation_app::internal_tables::diagnostics(&self.pool, tenant, &definition)
                .await
                .map_err(app_error)?,
        );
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
        if input.reuse_run_id.is_some() || input.historical_source.is_some() {
            crate::tenant(&parts, Scope::RunsRead)?;
        }
        let historical = if let Some(source) = &input.historical_source {
            if input.input.is_some() {
                return Err(ErrorData::invalid_params(
                    "recorded data supplies the run input",
                    None,
                ));
            }
            Some(runs::HistoricalSource {
                run: id(&source.run_id)?,
                node: &source.node_id,
                mode: source.mode,
            })
        } else {
            None
        };
        let draft = input.draft.map(graph).transpose()?;
        let empty = json!({});
        let registry = self.tenant_nodes(tenant).await?;
        let run = runs::start_authorized(
            &self.pool,
            &registry,
            tenant,
            runs::Start {
                flow: id(&input.flow_id)?,
                draft: draft.as_ref(),
                trace_detail: self.editor_trace_detail,
                trigger_node: input.trigger_node.as_deref(),
                target_node: input.target_node.as_deref(),
                stop_before_target: input.stop_before_target.unwrap_or_default(),
                reuse_run: input.reuse_run_id.as_deref().map(id).transpose()?,
                historical,
                breakpoint_nodes: &input.breakpoint_node_ids,
                settings: None,
                input: input.input.as_ref().unwrap_or(&empty),
            },
            table_authority(&parts),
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
        description = "Request cancellation of an active run. A running node may already have performed an external action. Check get_run for the terminal status.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn cancel_run(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Id>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::RunsExecute)?;
        let status = runs::cancel(&self.pool, tenant, id(&input.id)?)
            .await
            .map_err(app_error)?;
        output(json!({"status": status.as_str()}))
    }

    #[tool(
        description = "Continue an execution from a specific debugger pause. This can execute nodes that make external changes.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn continue_run(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<ContinueRun>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::RunsExecute)?;
        runs::continue_breakpoint(&self.pool, tenant, id(&input.run_id)?, id(&input.pause_id)?)
            .await
            .map_err(app_error)?;
        output(json!({"status": "queued"}))
    }

    #[tool(
        description = "Queue a new run from a failed execution, either from the start or the failed node. A retry can repeat external side effects.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn retry_run(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<RetryRun>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::RunsExecute)?;
        let run = runs::retry(
            &self.pool,
            tenant,
            id(&input.id)?,
            input.from,
            input.use_saved_definition,
            table_authority(&parts),
        )
        .await
        .map_err(app_error)?;
        output(json!({"run_id": run}))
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
        description = "Read paginated execution timings with snapshot node labels and a ranking of measured nodes. Does not read item payloads.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_run_trace(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<RunTracePage>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::RunsRead)?;
        let page = run_trace::list(
            &self.pool,
            tenant,
            id(&input.id)?,
            &input.cursor,
            input.limit,
            None,
        )
        .await
        .map_err(app_error)?;
        output(json!(page))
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
        description = "List retained executions across the active tenant, newest first. Filter by flow, status, run source or creation time. Returns trigger nodes and, on the first page, statistics for all matches.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_executions(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<ListExecutions>,
    ) -> Tool {
        let tenant = tenant(&parts, Scope::RunsRead)?;
        let page = runs::list_executions(
            &self.pool,
            tenant,
            runs::ListExecutions {
                flow_id: input.flow_id.as_deref(),
                status: input.status.as_deref(),
                source: input.source.as_deref(),
                from: input.from.as_deref(),
                to: input.to.as_deref(),
                cursor: input.cursor.as_deref(),
                limit: input.limit.unwrap_or_default(),
            },
        )
        .await
        .map_err(app_error)?;
        output(json!(page))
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
        description = "List credential IDs, names, types, and secret storage in the token's tenant. Optionally include saved-flow reference counts. Secret fields and public connection settings are omitted.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_credentials(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<ListCredentials>,
    ) -> Tool {
        let tenant_id = tenant(&parts, Scope::CredentialsRead)?;
        if input.include_usage {
            tenant(&parts, Scope::FlowsRead)?;
            tenant(&parts, Scope::FlowsWrite)?;
        }
        let (offset, limit) = input.page.limits(50);
        let mut rows = credentials::list_page(&self.pool, tenant_id, offset, limit + 1)
            .await
            .map_err(|error| app_error(error.into()))?;
        let next_offset = (rows.len() as i64 > limit).then_some(offset + limit);
        rows.truncate(limit as usize);
        let counts = credential_inventory::flow_counts(
            &self.pool,
            tenant_id,
            input.include_usage,
            rows.iter().map(|row| row.id),
        )
        .await
        .map_err(app_error)?;
        let credentials: Vec<_> = rows
            .into_iter()
            .map(|row| {
                let mut item = json!({
                    "id": row.id,
                    "name": row.name,
                    "type": row.kind,
                    "secret_storage": credential_inventory::SecretStorage::from_sources(
                        row.has_sealed_fields, row.has_external_fields
                    )
                });
                if let Some(counts) = &counts {
                    item["flow_count"] = json!(counts.get(&row.id).copied().unwrap_or_default());
                }
                item
            })
            .collect();
        output(json!({"credentials": credentials, "next_offset": next_offset}))
    }

    #[tool(
        description = "List saved flows that reference a credential, including drafts, published versions, and package members. Requires credentials:read, flows:read, and flows:write.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_credential_flows(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<ListCredentialFlows>,
    ) -> Tool {
        let tenant_id = tenant(&parts, Scope::CredentialsRead)?;
        tenant(&parts, Scope::FlowsRead)?;
        tenant(&parts, Scope::FlowsWrite)?;
        let page = credential_inventory::list_flows(
            &self.pool,
            tenant_id,
            id(&input.credential_id)?,
            input.offset.unwrap_or_default(),
            input.limit,
        )
        .await
        .map_err(app_error)?;
        output(
            json!({"flows": page.flows, "flow_count": page.flow_count, "next_offset": page.next_offset}),
        )
    }

    #[tool(
        description = "Queue a read-only database catalog lookup for a saved credential. Poll get_database_catalog with the returned job ID.",
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn begin_database_catalog(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<BeginDatabaseCatalog>,
    ) -> Tool {
        let tenant_id = tenant(&parts, Scope::CredentialsRead)?;
        tenant(&parts, Scope::FlowsWrite)?;
        let request = database_catalog::Request {
            namespace: input.namespace,
            relation: input.relation,
            search: input.search.unwrap_or_default(),
            offset: input.offset.unwrap_or_default(),
            limit: input.limit.unwrap_or(50),
        };
        let job_id =
            database_catalog::begin(&self.pool, tenant_id, id(&input.credential_id)?, &request)
                .await
                .map_err(app_error)?;
        output(json!({"id": job_id}))
    }

    #[tool(
        description = "Get a database catalog job's status and page of names. A next_offset can be used to queue another lookup.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_database_catalog(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(input): Parameters<Id>,
    ) -> Tool {
        let tenant_id = tenant(&parts, Scope::CredentialsRead)?;
        tenant(&parts, Scope::FlowsWrite)?;
        let job = database_catalog::get(&self.pool, tenant_id, id(&input.id)?)
            .await
            .map_err(app_error)?;
        output(
            json!({"status": job.status, "error": job.error, "page": job.page.map(|page| page.0)}),
        )
    }
}

impl Mcp {
    pub(crate) fn new(
        pool: wormation_db::PgPool,
        registry: wormation_nodes::Registry,
        events: wormation_app::events::RunEvents,
        editor_trace_detail: bool,
    ) -> Self {
        Self {
            pool,
            registry,
            plugins: wormation_plugin_host::tenant::Catalog::default(),
            events,
            editor_trace_detail,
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
            super::tenant(parts, wormation_auth::publish_scope())?;
            flow = flows::publish(&self.pool, &registry, &flow, table_authority(parts))
                .await
                .map_err(app_error)?;
        }
        let flow = flows::set_active(&self.pool, &registry, &flow, table_authority(parts), active)
            .await
            .map_err(app_error)?;
        output(flow_info(&flow))
    }

    pub(crate) async fn tenant_nodes(
        &self,
        tenant: wormation_db::Uuid,
    ) -> Result<wormation_nodes::Registry, ErrorData> {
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
        tenant: wormation_db::Uuid,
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
        flow: &wormation_db::flows::FlowRow,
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
