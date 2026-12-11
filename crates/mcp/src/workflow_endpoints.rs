use std::sync::Arc;

use axum::{
    Router,
    extract::{Path, Request, State},
    http::{StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use rmcp::{
    ErrorData, ServerHandler,
    handler::server::common::reject_cursor,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
    },
    service::{RequestContext, RoleServer},
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use rustmation_app::{Error, mcp_workflows as app};
use rustmation_auth::{api_tokens::WORKFLOW_PREFIX, token_hash};
use rustmation_db::{
    PgPool, RunStatus, Uuid,
    mcp_workflows::{self as store, CallStatus, Identity},
};
use serde_json::{Value, json};

use crate::{Mcp, app_error};

#[derive(Clone)]
struct WorkflowMcp(Mcp);

pub(super) fn router(shared: Mcp, hosts: Vec<String>) -> Router {
    let pool = shared.pool.clone();
    let mut config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .enforce_origin_validation()
        .with_max_request_body_bytes(128 * 1024);
    config.allowed_hosts = hosts;
    let service = StreamableHttpService::new(
        move || Ok(WorkflowMcp(shared.clone())),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    Router::new()
        .route_service("/mcp/workflows/{tenant}/{endpoint}", service)
        .route_layer(middleware::from_fn_with_state(pool, authenticate))
}

async fn authenticate(
    State(pool): State<PgPool>,
    Path((tenant, endpoint)): Path<(Uuid, Uuid)>,
    mut req: Request,
    next: Next,
) -> Response {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|header| header.to_str().ok())
        .and_then(|header| header.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
        .filter(|token| {
            token.strip_prefix(WORKFLOW_PREFIX).is_some_and(|suffix| {
                suffix.len() == 43 && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
        });
    if let Some(token) = token {
        match store::authenticate(&pool, tenant, endpoint, &token_hash(token)).await {
            Ok(Some(identity)) => {
                req.headers_mut().remove(header::AUTHORIZATION);
                req.extensions_mut().insert(identity);
                return next.run(req).await;
            }
            Ok(None) => {}
            Err(error) => {
                tracing::error!(%error, "workflow endpoint authentication failed");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        }
    }
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
    )
        .into_response()
}

fn identity(context: &RequestContext<RoleServer>) -> Result<Identity, ErrorData> {
    context
        .extensions
        .get::<Parts>()
        .and_then(|parts| parts.extensions.get::<Identity>())
        .copied()
        .ok_or_else(|| {
            ErrorData::invalid_request("workflow endpoint authentication required", None)
        })
}

fn call_result(id: Uuid, result: CallStatus) -> CallToolResult {
    let mut output = json!({
        "call_id": id, "status": result.status.as_str(),
        "flow_version": result.flow_version,
    });
    match (result.status, result.result) {
        (RunStatus::Succeeded, Some(data)) if data.0["limit_exceeded"] == true => {
            output["message"] = json!(
                "The chosen result exceeds 1,000 items or 32 KiB. Return fewer items from the flow."
            );
            CallToolResult::structured_error(output)
        }
        (RunStatus::Succeeded, Some(data)) => {
            output["items"] = data.0["items"].clone();
            CallToolResult::structured(output)
        }
        (RunStatus::Failed | RunStatus::Cancelled, _) => {
            output["message"] = json!(
                "The workflow did not complete successfully. Ask the endpoint administrator to inspect it."
            );
            CallToolResult::structured_error(output)
        }
        (RunStatus::Succeeded, None) => {
            output["message"] = json!("The result is unavailable.");
            CallToolResult::structured_error(output)
        }
        _ => CallToolResult::structured(output),
    }
}

fn failure(error: Error) -> Result<CallToolResult, ErrorData> {
    match error {
        Error::Database(_) | Error::NotFound("tool") => Err(app_error(error)),
        other => Ok(CallToolResult::structured_error(
            json!({"message": other.to_string()}),
        )),
    }
}

impl ServerHandler for WorkflowMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions("Run explicitly published workflows. If a call is still queued or running, use get_call_status with its call ID.")
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let identity = identity(&context)?;
        let entries = store::available_tools(&self.0.pool, identity)
            .await
            .map_err(|error| app_error(error.into()))?;
        let mut tools = Vec::with_capacity(entries.len() + 1);
        for entry in entries {
            let Value::Object(schema) = entry.input_schema else {
                return Err(ErrorData::internal_error(
                    "invalid published input schema",
                    None,
                ));
            };
            tools.push(Tool::new(entry.name, entry.description, schema));
        }
        tools.push(
            Tool::new(
                app::STATUS_TOOL,
                "Return the status and result of a call made with this token.",
                json!({"type":"object", "required":["call_id"], "additionalProperties":false,
                "properties":{"call_id":{"type":"string", "format":"uuid"}}})
                .as_object()
                .unwrap()
                .clone(),
            )
            .with_annotations(ToolAnnotations::new().read_only(true).open_world(false)),
        );
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let identity = identity(&context)?;
        let args = request.arguments.unwrap_or_default();
        if request.name == app::STATUS_TOOL {
            let run = args
                .get("call_id")
                .and_then(Value::as_str)
                .filter(|_| args.len() == 1)
                .and_then(|id| id.parse().ok())
                .ok_or_else(|| ErrorData::invalid_params("provide a call_id UUID", None))?;
            return match app::status(&self.0.pool, identity, run).await {
                Ok(result) => Ok(call_result(run, result)),
                Err(error) => failure(error),
            }
            .map(Into::into);
        }
        let registry = self.0.tenant_nodes(identity.tenant).await?;
        match app::call(
            &self.0.pool,
            &registry,
            &self.0.events,
            identity,
            &request.name,
            &Value::Object(args),
        )
        .await
        {
            Ok((run, result)) => Ok(call_result(run, result)),
            Err(error) => failure(error),
        }
        .map(Into::into)
    }
}
