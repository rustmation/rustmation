use rustmation_app::flows as application;
use rustmation_db::flows;
use rustmation_db::triggers;
use sha2::{Digest, Sha256};
use tonic::{Request, Response, Status};

use super::convert::{
    definition_from_pb, flow_list_to_pb, flow_to_pb, node_type_to_pb, settings_from_pb,
};
use super::pb::{self, flow_service_server::FlowService};
use super::{app_err, db_err, parse_id};
use crate::{AppState, auth};

pub struct FlowApi {
    state: AppState,
}

impl FlowApi {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }
}

#[tonic::async_trait]
impl FlowService for FlowApi {
    async fn list_flows(
        &self,
        req: Request<pb::ListFlowsRequest>,
    ) -> Result<Response<pb::ListFlowsResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let rows = application::list(&self.state.pool, tenant)
            .await
            .map_err(app_err)?;
        Ok(Response::new(pb::ListFlowsResponse {
            flows: rows.into_iter().map(flow_list_to_pb).collect(),
        }))
    }

    async fn get_flow(
        &self,
        req: Request<pb::GetFlowRequest>,
    ) -> Result<Response<pb::GetFlowResponse>, Status> {
        let principal = auth::principal(&req)?;
        let id = parse_id(&req.get_ref().id)?;
        let mut row = application::get(&self.state.pool, principal.tenant_id, id)
            .await
            .map_err(app_err)?;
        if !principal.allows(rustmation_auth::Scope::RunsRead) {
            for node in &mut row.definition.0.nodes {
                node.pin_data = Default::default();
            }
        }
        Ok(Response::new(pb::GetFlowResponse {
            flow: Some(flow_to_pb(row)),
        }))
    }

    async fn create_flow(
        &self,
        req: Request<pb::CreateFlowRequest>,
    ) -> Result<Response<pb::CreateFlowResponse>, Status> {
        let principal = auth::principal(&req)?.clone();
        let tenant = principal.tenant_id;
        let name = req.get_ref().name.trim();
        let name = if name.is_empty() {
            "Untitled flow"
        } else {
            name
        };
        let row = application::save_version(
            &self.state.pool,
            &self.state.registry,
            tenant,
            application::Save {
                id: None,
                name,
                definition: &application::default_definition(),
                enabled: true,
                settings: None,
                expected_updated_at: None,
            },
            rustmation_db::versions::Edit {
                actor: principal.user_id,
                message: "Create flow",
                ..Default::default()
            },
        )
        .await
        .map_err(app_err)?;
        Ok(Response::new(pb::CreateFlowResponse {
            flow: Some(flow_to_pb(row)),
        }))
    }

    async fn save_flow(
        &self,
        req: Request<pb::SaveFlowRequest>,
    ) -> Result<Response<pb::SaveFlowResponse>, Status> {
        let principal = auth::principal(&req)?.clone();
        let tenant = principal.tenant_id;
        let input = req.into_inner();
        let flow = input
            .flow
            .ok_or_else(|| Status::invalid_argument("flow is required"))?;
        let definition = definition_from_pb(&flow)?;
        let kinds = definition
            .nodes
            .iter()
            .map(|node| node.kind.as_str())
            .collect();
        let registry = self.state.tenant_nodes(tenant, Some(&kinds)).await?;
        let settings = flow.settings.as_ref().map(settings_from_pb).transpose()?;
        let id = (!flow.id.is_empty())
            .then(|| parse_id(&flow.id))
            .transpose()?;
        if id.is_none() && flow.enabled && !principal.allows(rustmation_auth::publish_scope()) {
            return Err(Status::permission_denied(
                "publishing requires a tenant administrator",
            ));
        }
        let row = application::save_version(
            &self.state.pool,
            &registry,
            tenant,
            application::Save {
                id,
                name: flow.name.trim(),
                definition: &definition,
                enabled: flow.enabled,
                settings: settings.as_ref(),
                expected_updated_at: None,
            },
            rustmation_db::versions::Edit {
                actor: principal.user_id,
                message: &input.message,
                expected_version: (input.expected_draft_version != 0)
                    .then_some(input.expected_draft_version),
                ..Default::default()
            },
        )
        .await
        .map_err(app_err)?;
        Ok(Response::new(pb::SaveFlowResponse {
            flow: Some(flow_to_pb(row)),
        }))
    }

    async fn delete_flow(
        &self,
        req: Request<pb::DeleteFlowRequest>,
    ) -> Result<Response<pb::DeleteFlowResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let id = parse_id(&req.get_ref().id)?;
        application::delete(&self.state.pool, tenant, id)
            .await
            .map_err(app_err)?;
        Ok(Response::new(pb::DeleteFlowResponse {}))
    }

    async fn list_node_types(
        &self,
        req: Request<pb::ListNodeTypesRequest>,
    ) -> Result<Response<pb::ListNodeTypesResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let registry = self.state.tenant_nodes(tenant, None).await?;
        Ok(Response::new(pb::ListNodeTypesResponse {
            types: registry
                .descriptors()
                .into_iter()
                .map(node_type_to_pb)
                .collect(),
        }))
    }

    async fn inspect_node_ports(
        &self,
        req: Request<pb::InspectNodePortsRequest>,
    ) -> Result<Response<pb::InspectNodePortsResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let input = req.into_inner();
        let kinds = [input.r#type.as_str()].into_iter().collect();
        let registry = self.state.tenant_nodes(tenant, Some(&kinds)).await?;
        let node = registry
            .get(&input.r#type)
            .ok_or_else(|| Status::not_found("unknown node type"))?;
        if input.config_json.len() > 1024 * 1024 {
            return Err(Status::invalid_argument("node configuration exceeds 1 MiB"));
        }
        let config = if input.config_json.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_str(&input.config_json).map_err(|error| {
                Status::invalid_argument(format!("invalid config JSON: {error}"))
            })?
        };
        let permit = self
            .state
            .node_preview_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| Status::resource_exhausted("too many node port requests"))?;
        let outputs = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            node.output_ports(&config)
        })
        .await
        .map_err(|_| Status::internal("could not inspect output ports"))?;
        Ok(Response::new(pb::InspectNodePortsResponse { outputs }))
    }

    async fn rotate_legacy_webhook_secret(
        &self,
        req: Request<pb::RotateLegacyWebhookSecretRequest>,
    ) -> Result<Response<pb::RotateLegacyWebhookSecretResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let flow = parse_id(&req.get_ref().flow_id)?;
        let secret = hex::encode(rand::random::<[u8; 32]>());
        let digest = Sha256::digest(secret.as_bytes());
        if !triggers::rotate_legacy_secret(&self.state.pool, tenant, flow, &digest)
            .await
            .map_err(db_err)?
        {
            return Err(Status::not_found("flow not found"));
        }
        Ok(Response::new(pb::RotateLegacyWebhookSecretResponse {
            secret,
        }))
    }

    async fn get_flow_triggers(
        &self,
        req: Request<pb::GetFlowTriggersRequest>,
    ) -> Result<Response<pb::GetFlowTriggersResponse>, Status> {
        let tenant = auth::tenant(&req)?;
        let flow = parse_id(&req.get_ref().flow_id)?;
        let pool = &self.state.pool;
        if flows::get(pool, tenant, flow)
            .await
            .map_err(db_err)?
            .is_none()
        {
            return Err(Status::not_found("flow not found"));
        }
        let slug = triggers::tenant_slug(pool, tenant)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("tenant not found"))?;
        let registrations = triggers::list(pool, tenant, flow)
            .await
            .map_err(db_err)?
            .into_iter()
            .map(|r| pb::TriggerRegistration {
                node_id: r.node_id,
                path: if r.kind == "webhook" {
                    r.key
                } else {
                    String::new()
                },
                kind: r.kind,
                next_fire_at: super::convert::time(r.next_fire_at),
            })
            .collect();
        Ok(Response::new(pb::GetFlowTriggersResponse {
            tenant_slug: slug,
            registrations,
        }))
    }

    async fn listen_for_webhook(
        &self,
        req: Request<pb::ListenForWebhookRequest>,
    ) -> Result<Response<pb::ListenForWebhookResponse>, Status> {
        let caller = auth::principal(&req)?;
        let (tenant, user) = (caller.tenant_id, auth::session_user(&req)?);
        let req = req.into_inner();
        let flow = parse_id(&req.flow_id)?;
        let draft = req
            .draft
            .ok_or_else(|| Status::invalid_argument("draft is required"))?;
        let definition = definition_from_pb(&draft)?;
        let settings = draft.settings.as_ref().map(settings_from_pb).transpose()?;
        let kinds = definition
            .nodes
            .iter()
            .map(|node| node.kind.as_str())
            .collect();
        let registry = self.state.tenant_nodes(tenant, Some(&kinds)).await?;
        application::validate(&registry, &definition).map_err(app_err)?;
        let node = definition
            .select_trigger(&registry, Some(&req.node_id))
            .map_err(|error| Status::invalid_argument(error.to_string()))?;
        if node.kind != rustmation_triggers::WEBHOOK {
            return Err(Status::invalid_argument("select a Webhook trigger"));
        }
        let config = rustmation_triggers::Webhook::parse(&node.config)
            .map_err(|error| Status::invalid_argument(error.to_string()))?;
        let pool = &self.state.pool;
        flows::validate_error_flow(pool, tenant, Some(flow), settings.as_ref())
            .await
            .map_err(db_err)?;
        let slug = triggers::tenant_slug(pool, tenant)
            .await
            .map_err(db_err)?
            .ok_or_else(|| Status::not_found("tenant not found"))?;
        let token = hex::encode(rand::random::<[u8; 32]>());
        let hash = Sha256::digest(token.as_bytes());
        let id = triggers::listen(
            pool,
            triggers::Listen {
                tenant,
                user,
                flow,
                node: &node.id,
                config: &config,
                token_hash: &hash,
                definition: &definition,
                settings: settings.as_ref(),
            },
        )
        .await
        .map_err(db_err)?
        .ok_or_else(|| Status::not_found("flow not found"))?;
        Ok(Response::new(pb::ListenForWebhookResponse {
            listener_id: id.to_string(),
            path: format!("/webhook-test/{slug}/{token}/{}", config.path),
        }))
    }

    async fn get_webhook_listener(
        &self,
        req: Request<pb::GetWebhookListenerRequest>,
    ) -> Result<Response<pb::GetWebhookListenerResponse>, Status> {
        let caller = auth::principal(&req)?;
        let id = parse_id(&req.get_ref().listener_id)?;
        let run = triggers::listener_status(
            &self.state.pool,
            caller.tenant_id,
            auth::session_user(&req)?,
            id,
        )
        .await
        .map_err(db_err)?
        .ok_or_else(|| Status::not_found("webhook listener expired"))?;
        Ok(Response::new(pb::GetWebhookListenerResponse {
            run_id: run.map(|id| id.to_string()).unwrap_or_default(),
        }))
    }

    async fn cancel_webhook_listener(
        &self,
        req: Request<pb::CancelWebhookListenerRequest>,
    ) -> Result<Response<pb::CancelWebhookListenerResponse>, Status> {
        let caller = auth::principal(&req)?;
        let id = parse_id(&req.get_ref().listener_id)?;
        triggers::cancel_listener(
            &self.state.pool,
            caller.tenant_id,
            auth::session_user(&req)?,
            id,
        )
        .await
        .map_err(db_err)?;
        Ok(Response::new(pb::CancelWebhookListenerResponse {}))
    }

    async fn list_expression_functions(
        &self,
        req: Request<pb::ListExpressionFunctionsRequest>,
    ) -> Result<Response<pb::ListExpressionFunctionsResponse>, Status> {
        auth::principal(&req)?;
        Ok(Response::new(super::expressions::catalog()))
    }

    async fn preview_expression(
        &self,
        req: Request<pb::PreviewExpressionRequest>,
    ) -> Result<Response<pb::PreviewExpressionResponse>, Status> {
        if !req.get_ref().run_id.is_empty() {
            auth::require_scope(&req, rustmation_auth::Scope::RunsRead)?;
        }
        let tenant = auth::tenant(&req)?;
        super::expressions::preview(&self.state.pool, tenant, req.into_inner())
            .await
            .map(Response::new)
    }
}
