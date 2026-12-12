use std::collections::{BTreeMap, BTreeSet};

use sqlx::types::Json;
use tonic::{Request, Response, Status};
use wormation_app::{bundles, environments, flows, git, version_diff};
use wormation_auth::Scope;
use wormation_credentials::Address;
use wormation_db::{credentials, environments as variable_store, git_sync, versions};

use super::{
    app_err,
    convert::flow_to_pb,
    db_err, parse_id,
    pb::{self, version_service_server::VersionService},
};
use crate::{AppState, auth};

pub struct VersionApi(pub AppState);

fn field(change: version_diff::Field) -> pb::VersionFieldChange {
    pb::VersionFieldChange {
        field: change.name,
        before_json: change.before,
        after_json: change.after,
    }
}

fn edge(edge: wormation_engine::Edge) -> pb::FlowEdge {
    pb::FlowEdge {
        from: edge.from,
        from_port: edge.from_port,
        to: edge.to,
        to_port: edge.to_port,
    }
}

fn database(error: sqlx::Error) -> Status {
    db_err(error.into())
}

fn job_pb(job: git_sync::Job) -> pb::GitSyncJob {
    pb::GitSyncJob {
        id: job.id.to_string(),
        direction: job.direction,
        status: job.status,
        result: job.result.unwrap_or_default(),
    }
}

#[tonic::async_trait]
impl VersionService for VersionApi {
    async fn list_versions(
        &self,
        req: Request<pb::ListVersionsRequest>,
    ) -> Result<Response<pb::ListVersionsResponse>, Status> {
        let principal = auth::principal(&req)?.clone();
        let tenant = principal.tenant_id;
        let input = req.into_inner();
        let id = parse_id(&input.flow_id)?;
        if !principal.allows(Scope::FlowsWrite)
            && wormation_db::packages::membership(&self.0.pool, tenant, id)
                .await
                .map_err(db_err)?
                .is_some()
        {
            return Err(Status::permission_denied(
                "package member inspection requires flow write access",
            ));
        }
        flows::get(&self.0.pool, tenant, id)
            .await
            .map_err(app_err)?;
        let limit = if input.limit == 0 {
            20
        } else {
            input.limit.min(50)
        } as usize;
        let mut rows = versions::history(
            &self.0.pool,
            tenant,
            id,
            (input.before > 0).then_some(input.before),
            limit as i64 + 1,
        )
        .await
        .map_err(db_err)?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        let next_before = if more {
            rows.last().map_or(0, |row| row.version)
        } else {
            0
        };
        Ok(Response::new(pb::ListVersionsResponse {
            next_before,
            versions: rows
                .into_iter()
                .map(|row| pb::VersionEntry {
                    version: row.version,
                    name: row.name,
                    author_id: row.author_id.map(|id| id.to_string()).unwrap_or_default(),
                    message: row.message,
                    created_at: row.created_at.to_rfc3339(),
                })
                .collect(),
        }))
    }

    async fn compare_versions(
        &self,
        req: Request<pb::CompareVersionsRequest>,
    ) -> Result<Response<pb::CompareVersionsResponse>, Status> {
        let principal = auth::principal(&req)?;
        let tenant = principal.tenant_id;
        let include_pins = principal.allows(Scope::RunsRead);
        let can_inspect_package = principal.allows(Scope::FlowsWrite);
        let input = req.into_inner();
        let flow = parse_id(&input.flow_id)?;
        if !can_inspect_package
            && wormation_db::packages::membership(&self.0.pool, tenant, flow)
                .await
                .map_err(db_err)?
                .is_some()
        {
            return Err(Status::permission_denied(
                "package member inspection requires flow write access",
            ));
        }
        if input.from_version < 0 || input.to_version <= 0 {
            return Err(Status::invalid_argument("invalid flow version"));
        }
        let pool = &self.0.pool;
        let before = if input.from_version == 0 {
            None
        } else {
            Some(
                versions::get(pool, tenant, flow, input.from_version)
                    .await
                    .map_err(db_err)?
                    .ok_or_else(|| Status::not_found("base version not found"))?,
            )
        };
        let after = versions::get(pool, tenant, flow, input.to_version)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("version not found"))?;
        let diff = version_diff::compare(before.as_ref(), &after, include_pins);
        Ok(Response::new(pb::CompareVersionsResponse {
            added_nodes: diff.added_nodes,
            removed_nodes: diff.removed_nodes,
            changed_nodes: diff
                .changed_nodes
                .into_iter()
                .map(|(node_id, fields)| pb::NodeVersionChanges {
                    node_id,
                    fields: fields.into_iter().map(field).collect(),
                })
                .collect(),
            added_edges: diff.added_edges.into_iter().map(edge).collect(),
            removed_edges: diff.removed_edges.into_iter().map(edge).collect(),
            fields: diff.fields.into_iter().map(field).collect(),
            edge_order_changed: diff.edge_order_changed,
            node_order_changed: diff.node_order_changed,
        }))
    }

    async fn restore_version(
        &self,
        req: Request<pb::RestoreVersionRequest>,
    ) -> Result<Response<pb::RestoreVersionResponse>, Status> {
        let principal = auth::principal(&req)?.clone();
        let input = req.into_inner();
        if input.expected_draft_version <= 0 {
            return Err(Status::invalid_argument("expected draft version required"));
        }
        let id = parse_id(&input.flow_id)?;
        let tenant = principal.tenant_id;
        let pool = &self.0.pool;
        let row = versions::get(pool, tenant, id, input.version)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("version not found"))?;
        let registry = self.0.tenant_nodes(tenant, None).await?;
        let flow = flows::save_version(
            pool,
            &registry,
            tenant,
            flows::Save {
                id: Some(id),
                name: &row.entry.name,
                enabled: false,
                definition: &row.definition.0,
                settings: Some(&row.settings.0),
                expected_updated_at: None,
            },
            versions::Edit {
                actor: principal.user_id,
                table_authority: principal.internal_table_authority(),
                message: &format!("Restore version {}", row.entry.version),
                expected_version: Some(input.expected_draft_version),
                ..Default::default()
            },
        )
        .await
        .map_err(app_err)?;
        Ok(Response::new(pb::RestoreVersionResponse {
            flow: Some(flow_to_pb(flow)),
        }))
    }

    async fn publish_flow(
        &self,
        req: Request<pb::PublishFlowRequest>,
    ) -> Result<Response<pb::PublishFlowResponse>, Status> {
        let principal = auth::require_scope(&req, wormation_auth::publish_scope())?;
        let tenant = principal.tenant_id;
        let input = req.get_ref();
        let pool = &self.0.pool;
        let row = flows::get(pool, tenant, parse_id(&input.flow_id)?)
            .await
            .map_err(app_err)?;
        if row.draft_version != input.expected_draft_version
            || row.published_version.unwrap_or_default() != input.expected_published_version
        {
            return Err(Status::aborted(
                "flow changed; reload and review the diff before publishing",
            ));
        }
        let registry = self.0.tenant_nodes(tenant, None).await?;
        let flow = flows::publish(pool, &registry, &row, principal.internal_table_authority())
            .await
            .map_err(app_err)?;
        Ok(Response::new(pb::PublishFlowResponse {
            flow: Some(flow_to_pb(flow)),
        }))
    }

    async fn set_flow_active(
        &self,
        req: Request<pb::SetFlowActiveRequest>,
    ) -> Result<Response<pb::SetFlowActiveResponse>, Status> {
        let principal = auth::principal(&req)?;
        let tenant = principal.tenant_id;
        let input = req.get_ref();
        let pool = &self.0.pool;
        let row = flows::get(pool, tenant, parse_id(&input.flow_id)?)
            .await
            .map_err(app_err)?;
        if row.published_version.unwrap_or_default() != input.expected_published_version {
            return Err(Status::aborted("publication changed; reload the flow"));
        }
        let registry = if input.enabled {
            self.0.tenant_nodes(tenant, None).await?
        } else {
            self.0.registry.clone()
        };
        let flow = flows::set_active(
            pool,
            &registry,
            &row,
            principal.internal_table_authority(),
            input.enabled,
        )
        .await
        .map_err(app_err)?;
        Ok(Response::new(pb::SetFlowActiveResponse {
            flow: Some(flow_to_pb(flow)),
        }))
    }

    async fn list_environments(
        &self,
        req: Request<pb::ListEnvironmentsRequest>,
    ) -> Result<Response<pb::ListEnvironmentsResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let names = environments::list(&self.0.pool, tenant)
            .await
            .map_err(app_err)?;
        Ok(Response::new(pb::ListEnvironmentsResponse { names }))
    }

    async fn create_environment(
        &self,
        req: Request<pb::CreateEnvironmentRequest>,
    ) -> Result<Response<pb::CreateEnvironmentResponse>, Status> {
        let caller = auth::principal(&req)?;
        environments::create(
            &self.0.pool,
            caller.tenant_id,
            caller.user_id,
            &req.get_ref().name,
        )
        .await
        .map_err(app_err)?;
        Ok(Response::new(pb::CreateEnvironmentResponse {}))
    }

    async fn list_variables(
        &self,
        req: Request<pb::ListVariablesRequest>,
    ) -> Result<Response<pb::ListVariablesResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let variables = environments::list_variables(
            &self.0.pool,
            tenant,
            req.get_ref().environment.as_deref(),
        )
        .await
        .map_err(app_err)?
        .into_iter()
        .map(|row| pb::EnvironmentVariable {
            environment: row.environment,
            name: row.name,
            value_json: row.value.0.to_string(),
        })
        .collect();
        Ok(Response::new(pb::ListVariablesResponse { variables }))
    }

    async fn set_variable(
        &self,
        req: Request<pb::SetVariableRequest>,
    ) -> Result<Response<pb::SetVariableResponse>, Status> {
        let caller = auth::principal(&req)?;
        let input = req.get_ref();
        let variable = input
            .variable
            .as_ref()
            .ok_or_else(|| Status::invalid_argument("variable required"))?;
        let mode = environments::VariableChange::from_flags(input.remove, input.create_only)
            .map_err(app_err)?;
        let value = mode.parse_value(&variable.value_json).map_err(app_err)?;
        environments::change(
            &self.0.pool,
            caller.tenant_id,
            caller.user_id,
            variable_store::Variable::new(
                variable.environment.clone(),
                variable.name.clone(),
                value,
            ),
            mode,
        )
        .await
        .map_err(app_err)?;
        Ok(Response::new(pb::SetVariableResponse {}))
    }

    async fn export_bundle(
        &self,
        req: Request<pb::ExportBundleRequest>,
    ) -> Result<Response<pb::ExportBundleResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let input = req.into_inner();
        let pool = &self.0.pool;
        if input.published_fleet {
            if !input.flow_ids.is_empty() || !input.environment.is_empty() {
                return Err(Status::invalid_argument(
                    "fleet export takes all published flows and does not include variables",
                ));
            }
            let rows = versions::portable(
                pool,
                tenant,
                None,
                true,
                bundles::MAX_FLEET_FLOWS as i64 + 1,
            )
            .await
            .map_err(db_err)?;
            let registry = self.0.tenant_nodes(tenant, None).await?;
            let metadata = credentials::list(pool, tenant).await.map_err(db_err)?;
            let bundle_json = bundles::export_fleet(rows, &metadata, &registry).map_err(app_err)?;
            if bundle_json.len() > bundles::MAX_BYTES {
                return Err(Status::resource_exhausted("fleet bundle exceeds 2 MiB"));
            }
            return Ok(Response::new(pb::ExportBundleResponse { bundle_json }));
        }
        let ids = input
            .flow_ids
            .iter()
            .map(|id| parse_id(id))
            .collect::<Result<BTreeSet<_>, _>>()?
            .into_iter()
            .collect::<Vec<_>>();
        let filter = (!ids.is_empty()).then_some(ids.as_slice());
        let rows = versions::portable(pool, tenant, filter, false, bundles::MAX_FLOWS as i64 + 1)
            .await
            .map_err(db_err)?;
        if filter.is_some_and(|ids| ids.len() != rows.len()) {
            return Err(Status::not_found("one or more flows are unavailable"));
        }
        let registry = self.0.tenant_nodes(tenant, None).await?;
        let metadata = credentials::list(pool, tenant).await.map_err(db_err)?;
        let workflows = bundles::export_workflows(rows, &metadata, &registry).map_err(app_err)?;
        let variables = if input.environment.is_empty() {
            BTreeMap::new()
        } else {
            let values = environments::values(pool, tenant, Some(&input.environment))
                .await
                .map_err(app_err)?;
            serde_json::from_value(values)
                .map_err(|_| Status::internal("variable storage is invalid"))?
        };
        let bundle_json = bundles::canonical_json(&bundles::bundle(workflows, variables))
            .map_err(|_| Status::internal("bundle could not be serialized"))?;
        if bundle_json.len() > bundles::MAX_BYTES {
            return Err(Status::resource_exhausted(
                "bundle exceeds 2 MiB; select fewer flows",
            ));
        }
        Ok(Response::new(pb::ExportBundleResponse { bundle_json }))
    }

    async fn import_bundle(
        &self,
        req: Request<pb::ImportBundleRequest>,
    ) -> Result<Response<pb::ImportBundleResponse>, Status> {
        let caller = auth::principal(&req)?;
        let tenant = caller.tenant_id;
        let input = req.get_ref();
        let bundle = bundles::decode(&input.bundle_json).map_err(app_err)?;
        if !bundle.variables.is_empty() {
            auth::require_scope(&req, Scope::Admin)?;
        }
        let environment = if input.environment.is_empty() {
            environments::DEFAULT
        } else {
            &input.environment
        };
        environments::validate_name(environment).map_err(app_err)?;
        let pool = &self.0.pool;
        let keys = bundle.flows.iter().map(|flow| flow.key).collect::<Vec<_>>();
        if !bundles::existing(pool, tenant, &keys)
            .await
            .map_err(app_err)?
            .is_empty()
        {
            return Err(Status::already_exists(
                "this tenant already has a flow from the bundle",
            ));
        }
        let metadata = credentials::list(pool, tenant).await.map_err(db_err)?;
        let registry = self.0.tenant_nodes(tenant, None).await?;
        let imports = bundles::prepare_import(
            bundle.flows,
            Some(environment),
            &BTreeMap::new(),
            &metadata,
            &registry,
        )
        .map_err(app_err)?;
        let mut tx = pool.begin().await.map_err(database)?;
        if !bundle.variables.is_empty() {
            bundles::write_variables(&mut tx, tenant, environment, bundle.variables)
                .await
                .map_err(app_err)?;
        }
        let saved = bundles::write_authorized(
            &mut tx,
            tenant,
            &imports,
            caller.internal_table_authority(),
            "Import bundle",
        )
        .await
        .map_err(app_err)?;
        tx.commit().await.map_err(database)?;
        Ok(Response::new(pb::ImportBundleResponse {
            flow_ids: saved.into_iter().map(|(_, id, _)| id.to_string()).collect(),
        }))
    }

    async fn get_git_config(
        &self,
        req: Request<pb::GetGitConfigRequest>,
    ) -> Result<Response<pb::GetGitConfigResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let pool = &self.0.pool;
        let config = git_sync::config(pool, tenant)
            .await
            .map_err(db_err)?
            .map(|config| pb::GitConfig {
                repository_url: config.repository_url,
                branch: config.branch,
                credential_id: config.credential_id.to_string(),
                push_on_publish: config.push_on_publish,
                environment: config.environment,
            });
        let last_job = git_sync::status(pool, tenant, None)
            .await
            .map_err(db_err)?
            .map(job_pb);
        Ok(Response::new(pb::GetGitConfigResponse { config, last_job }))
    }

    async fn save_git_config(
        &self,
        req: Request<pb::SaveGitConfigRequest>,
    ) -> Result<Response<pb::SaveGitConfigResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let input = req
            .get_ref()
            .config
            .as_ref()
            .ok_or_else(|| Status::invalid_argument("Git configuration required"))?;
        let url = git::repository(&input.repository_url).map_err(app_err)?;
        git::validate_branch(&input.branch).map_err(app_err)?;
        let environment = if input.environment.is_empty() {
            environments::DEFAULT
        } else {
            &input.environment
        };
        environments::validate_name(environment).map_err(app_err)?;
        let credential_id = parse_id(&input.credential_id)?;
        let metadata = credentials::get(
            &self.0.pool,
            Address {
                tenant,
                credential: credential_id,
            },
        )
        .await
        .map_err(db_err)?
        .ok_or_else(|| Status::not_found("Git credential not found"))?;
        let origin = metadata
            .public_meta
            .0
            .get("origin")
            .and_then(|value| url::Url::parse(value).ok());
        if metadata.kind != "httpBasic"
            || !origin.is_some_and(|origin| origin.origin() == url.origin())
        {
            return Err(Status::invalid_argument(
                "select an HTTP Basic credential for the repository origin",
            ));
        }
        let configured = git_sync::configure(
            &self.0.pool,
            git_sync::Config {
                tenant_id: tenant,
                repository_url: url.to_string(),
                branch: input.branch.clone(),
                credential_id,
                environment: environment.into(),
                push_on_publish: input.push_on_publish,
                baseline: Json(BTreeMap::new()),
            },
        )
        .await
        .map_err(db_err)?;
        if !configured {
            return Err(Status::failed_precondition(
                "wait for the current Git sync job to finish",
            ));
        }
        Ok(Response::new(pb::SaveGitConfigResponse {}))
    }

    async fn start_git_sync(
        &self,
        req: Request<pb::StartGitSyncRequest>,
    ) -> Result<Response<pb::StartGitSyncResponse>, Status> {
        let caller = auth::principal(&req)?;
        let direction = match pb::GitSyncDirection::try_from(req.get_ref().direction) {
            Ok(pb::GitSyncDirection::Pull) => "pull",
            Ok(pb::GitSyncDirection::Push) => "push",
            _ => return Err(Status::invalid_argument("select push or pull")),
        };
        let id = git_sync::enqueue(
            &self.0.pool,
            caller.tenant_id,
            caller.user_id,
            direction,
            false,
        )
        .await
        .map_err(db_err)?
        .ok_or_else(|| Status::failed_precondition("configure a Git repository first"))?;
        Ok(Response::new(pb::StartGitSyncResponse {
            job_id: id.to_string(),
        }))
    }

    async fn get_git_sync(
        &self,
        req: Request<pb::GetGitSyncRequest>,
    ) -> Result<Response<pb::GetGitSyncResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let id = parse_id(&req.get_ref().job_id)?;
        let job = git_sync::status(&self.0.pool, tenant, Some(id))
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("Git sync job not found"))?;
        Ok(Response::new(pb::GetGitSyncResponse {
            job: Some(job_pb(job)),
        }))
    }
}
