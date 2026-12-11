use rustmation_app::imports;
use rustmation_auth::Scope;
use rustmation_n8n_import::Conversion;
use tonic::{Request, Response, Status};

use super::{
    app_err, convert,
    pb::{self, import_service_server::ImportService},
};
use crate::{AppState, auth};

pub struct ImportApi(pub AppState);

#[tonic::async_trait]
impl ImportService for ImportApi {
    async fn import_n8n(
        &self,
        req: Request<pb::ImportN8nRequest>,
    ) -> Result<Response<pb::ImportN8nResponse>, Status> {
        let principal = auth::require_scope(&req, Scope::FlowsWrite)?;
        let tenant = principal.tenant_id;
        let actor = principal.user_id;
        let req = req.into_inner();
        let registry = &self.0.registry;
        let import = imports::preview(
            registry,
            &req.workflow_json,
            &req.credentials.into_iter().collect(),
        )
        .map_err(app_err)?;
        let validation = imports::validation(registry, &import);
        let credentials = import
            .credentials
            .iter()
            .map(|placeholder| {
                let field = imports::credential_field(registry, &import, placeholder);
                pb::ImportCredential {
                    node_id: placeholder.node_id.clone(),
                    field: placeholder.field.clone(),
                    source_type: placeholder.source_type.clone(),
                    name: placeholder.name.clone(),
                    allowed_types: field
                        .map(|field| field.types.iter().map(|name| (*name).into()).collect())
                        .unwrap_or_default(),
                    required: field.is_some_and(|field| field.required),
                }
            })
            .collect();
        let validation_error = validation
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default();
        let flow = if req.save {
            validation.map_err(app_err)?;
            convert::flow_to_pb(
                imports::save(&self.0.pool, registry, tenant, &import, actor)
                    .await
                    .map_err(app_err)?,
            )
        } else {
            let (nodes, edges) = convert::definition_to_pb(import.definition);
            pb::Flow {
                name: import.name,
                nodes,
                edges,
                ..Default::default()
            }
        };
        Ok(Response::new(pb::ImportN8nResponse {
            flow: Some(flow),
            credentials,
            validation_error,
            issues: import.issues,
            nodes: import
                .nodes
                .into_iter()
                .map(|node| pb::ImportNodeReport {
                    node_id: node.node_id,
                    name: node.name,
                    original_type: node.original_type,
                    original_version: node.original_version,
                    status: match node.status {
                        Conversion::Converted => "converted",
                        Conversion::Partial => "partial",
                        Conversion::Unsupported => "unsupported",
                    }
                    .into(),
                    issues: node.issues,
                })
                .collect(),
        }))
    }
}
