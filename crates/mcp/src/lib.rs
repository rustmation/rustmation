use std::sync::Arc;

use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use rmcp::{
    ErrorData,
    handler::server::router::tool::ToolRouter,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use wormation_app::{Error, events::RunEvents};
use wormation_auth::{Principal, Scope, api_tokens};
use wormation_db::{PgPool, Uuid};
use wormation_nodes::Registry;

mod catalogue;
mod tools;
mod workflow_endpoints;

#[derive(Clone)]
pub(crate) struct Mcp {
    pool: PgPool,
    registry: Registry,
    plugins: wormation_plugin_host::tenant::Catalog,
    events: RunEvents,
    editor_trace_detail: bool,
    tool_router: ToolRouter<Self>,
}

pub fn router(
    pool: PgPool,
    registry: Registry,
    events: RunEvents,
    allowed_hosts: Vec<String>,
) -> Router {
    router_with_resource(pool, registry, events, allowed_hosts, None, false)
}

pub fn router_with_resource(
    pool: PgPool,
    registry: Registry,
    events: RunEvents,
    allowed_hosts: Vec<String>,
    resource: Option<url::Url>,
    editor_trace_detail: bool,
) -> Router {
    let mcp = Mcp::new(pool.clone(), registry, events, editor_trace_detail);
    let mut config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .enforce_origin_validation()
        // A 2 MiB package is carried in a JSON-RPC string with escaping and bindings.
        .with_max_request_body_bytes(5 * 1024 * 1024);
    if !allowed_hosts.is_empty() {
        config.allowed_hosts.extend(allowed_hosts);
    }
    let workflows = workflow_endpoints::router(mcp.clone(), config.allowed_hosts.clone());
    let service = StreamableHttpService::new(
        move || Ok(mcp.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    Router::new()
        .route_service("/mcp", service)
        .route_layer(middleware::from_fn_with_state(
            (pool, resource),
            authenticate,
        ))
        .merge(workflows)
}

async fn authenticate(
    State((pool, resource)): State<(PgPool, Option<url::Url>)>,
    mut req: Request,
    next: Next,
) -> Response {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|header| header.to_str().ok())
        .and_then(|header| header.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim());
    if let Some(token) = token {
        match api_tokens::authenticate_for(&pool, token, resource.as_ref().map(url::Url::as_str))
            .await
        {
            Ok(Some(identity)) => {
                req.headers_mut().remove(header::AUTHORIZATION);
                req.extensions_mut().insert(identity);
                return next.run(req).await;
            }
            Ok(None) => {}
            Err(error) => {
                tracing::error!(%error, "MCP authentication failed");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        }
    }
    let challenge = resource
        .and_then(|url| url.join("/.well-known/oauth-protected-resource/mcp").ok())
        .map_or_else(
            || "Bearer".to_owned(),
            |url| format!("Bearer resource_metadata=\"{url}\", scope=\"flows:read\""),
        );
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, challenge)],
        "A valid Wormation API token is required",
    )
        .into_response()
}

pub(crate) fn tenant(parts: &Parts, scope: Scope) -> Result<Uuid, ErrorData> {
    let principal = parts
        .extensions
        .get::<Principal>()
        .ok_or_else(|| ErrorData::invalid_request("authentication required", None))?;
    if !principal.allows(scope) {
        return Err(ErrorData::invalid_request(
            format!(
                "API token needs scope `{}` for this operation",
                scope.as_str()
            ),
            None,
        ));
    }
    Ok(principal.tenant_id)
}

pub(crate) fn app_error(error: Error) -> ErrorData {
    if let Error::Database(error) = &error {
        tracing::error!(%error, "MCP application error");
        return ErrorData::internal_error("database operation failed", None);
    }
    ErrorData::invalid_params(error.to_string(), None)
}
