use axum::{
    Form, Json, Router,
    extract::{DefaultBodyLimit, OriginalUri, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;
use wormation_auth::{Principal, Scope, api_tokens, new_token, oidc::public_http_url, token_hash};
use wormation_db::{
    Uuid,
    mcp_oauth::{self, Client, Grant},
};

use crate::{AppState, auth};

const READ: &str = "flows:read";
const SCOPES: [Scope; 8] = [
    Scope::FlowsRead,
    Scope::FlowsWrite,
    Scope::RunsRead,
    Scope::RunsExecute,
    Scope::CredentialsRead,
    Scope::TablesRead,
    Scope::TablesWrite,
    Scope::TablesManage,
];

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(protected_resource),
        )
        .route(
            "/.well-known/oauth-protected-resource",
            get(protected_resource),
        )
        .route("/.well-known/oauth-authorization-server", get(metadata))
        .route("/oauth/register", post(register))
        .route("/oauth/authorize", get(authorize).post(consent))
        .route("/oauth/token", post(exchange))
        .layer(DefaultBodyLimit::max(16 * 1024))
}

pub fn resource(base: &Url) -> Option<Url> {
    public_http_url(base).then(|| base.join("/mcp").expect("public URL has a host"))
}

fn issuer(state: &AppState) -> Result<&Url, StatusCode> {
    state
        .public_url
        .as_ref()
        .filter(|url| public_http_url(url))
        .ok_or(StatusCode::NOT_FOUND)
}

async fn protected_resource(State(state): State<AppState>) -> Result<Json<Value>, StatusCode> {
    let base = issuer(&state)?;
    Ok(Json(json!({
        "resource": base.join("/mcp").expect("public URL"),
        "authorization_servers": [base.origin().ascii_serialization()],
        "bearer_methods_supported": ["header"],
        "scopes_supported": [READ]
    })))
}

async fn metadata(State(state): State<AppState>) -> Result<Json<Value>, StatusCode> {
    let base = issuer(&state)?;
    Ok(Json(json!({
        "issuer": base.origin().ascii_serialization(),
        "authorization_endpoint": base.join("/oauth/authorize").expect("public URL"),
        "token_endpoint": base.join("/oauth/token").expect("public URL"),
        "registration_endpoint": base.join("/oauth/register").expect("public URL"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code"],
        "token_endpoint_auth_methods_supported": ["none"],
        "code_challenge_methods_supported": ["S256"],
        "scopes_supported": SCOPES.map(Scope::as_str)
    })))
}

fn protocol_error(status: StatusCode, error: &str) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "error": error })),
    )
        .into_response()
}

fn internal(error: impl std::fmt::Display) -> StatusCode {
    tracing::error!(%error, "MCP OAuth storage error");
    StatusCode::INTERNAL_SERVER_ERROR
}

#[derive(Deserialize)]
struct Registration {
    client_name: Option<String>,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: Option<String>,
}

async fn register(
    State(state): State<AppState>,
    Json(input): Json<Registration>,
) -> Result<Response, StatusCode> {
    issuer(&state)?;
    if input
        .token_endpoint_auth_method
        .as_deref()
        .is_some_and(|method| method != "none")
    {
        return Ok(protocol_error(
            StatusCode::BAD_REQUEST,
            "invalid_client_metadata",
        ));
    }
    if input.redirect_uris.is_empty()
        || input.redirect_uris.len() > 8
        || input.redirect_uris.iter().any(|raw| {
            raw.len() > 2048
                || Url::parse(raw).ok().is_none_or(|url| {
                    !public_http_url(&url)
                        || url
                            .query_pairs()
                            .any(|(key, _)| matches!(key.as_ref(), "code" | "state" | "error"))
                })
        })
    {
        return Ok(protocol_error(
            StatusCode::BAD_REQUEST,
            "invalid_redirect_uri",
        ));
    }
    let name = input
        .client_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("MCP client");
    if name.len() > 96 {
        return Ok(protocol_error(
            StatusCode::BAD_REQUEST,
            "invalid_client_metadata",
        ));
    }
    let client = mcp_oauth::register(&state.pool, name, &input.redirect_uris)
        .await
        .map_err(internal)?;
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "client_id": client.id,
            "client_name": client.name,
            "redirect_uris": client.redirect_uris,
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code"],
            "response_types": ["code"]
        })),
    )
        .into_response())
}

#[derive(Deserialize)]
struct Authorization {
    client_id: Uuid,
    redirect_uri: String,
    resource: String,
    response_type: String,
    code_challenge_method: String,
    code_challenge: String,
    scope: Option<String>,
    state: Option<String>,
}

fn valid_resource(base: &Url, input: &str) -> bool {
    Url::parse(input).ok() == resource(base)
}

async fn request_client(state: &AppState, input: &Authorization) -> Result<Client, StatusCode> {
    if input.response_type != "code"
        || input.code_challenge_method != "S256"
        || input
            .state
            .as_deref()
            .is_some_and(|value| value.len() > 1024)
        || input.code_challenge.len() != 43
        || URL_SAFE_NO_PAD.decode(&input.code_challenge).is_err()
        || !valid_resource(issuer(state)?, &input.resource)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    mcp_oauth::client(&state.pool, input.client_id)
        .await
        .map_err(internal)?
        .filter(|client| client.redirect_uris.contains(&input.redirect_uri))
        .ok_or(StatusCode::BAD_REQUEST)
}

fn requested_scopes(
    input: &Authorization,
    principal: &Principal,
) -> Result<Vec<String>, StatusCode> {
    let mut scopes = vec![];
    for raw in input
        .scope
        .as_deref()
        .filter(|scope| !scope.is_empty())
        .unwrap_or(READ)
        .split_ascii_whitespace()
    {
        let scope = raw.parse::<Scope>().map_err(|_| StatusCode::BAD_REQUEST)?;
        if !SCOPES.contains(&scope) || !principal.allows(scope) {
            return Err(StatusCode::FORBIDDEN);
        }
        scopes.push(scope.as_str().to_owned());
    }
    scopes.sort_unstable();
    scopes.dedup();
    if scopes.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(scopes)
}

async fn browser(
    state: &AppState,
    headers: &HeaderMap,
    csrf: &str,
) -> Result<Option<Principal>, StatusCode> {
    let Some(token) = auth::cookie(headers, auth::SESSION_COOKIE) else {
        return Ok(None);
    };
    wormation_auth::authenticate_cookie(&state.pool, token, csrf)
        .await
        .map_err(internal)
}

fn html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

async fn authorize(
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    Query(input): Query<Authorization>,
) -> Result<Response, StatusCode> {
    let client = request_client(&state, &input).await?;
    let csrf = auth::cookie(&headers, auth::CSRF_COOKIE).unwrap_or_default();
    let Some(principal) = browser(&state, &headers, csrf).await? else {
        let next = uri.path_and_query().map_or("", |path| path.as_str());
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("redirect", next)
            .finish();
        return Ok(Redirect::to(&format!("/login?{query}")).into_response());
    };
    let scopes = requested_scopes(&input, &principal)?;
    let tenant = wormation_db::team::memberships(
        &state.pool,
        principal.user_id.ok_or(StatusCode::UNAUTHORIZED)?,
    )
    .await
    .map_err(internal)?
    .into_iter()
    .find(|tenant| tenant.id == principal.tenant_id)
    .ok_or(StatusCode::UNAUTHORIZED)?;
    let body = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Authorize MCP client</title>\
         <h1>Authorize MCP client</h1><p>Client: <b>{}</b></p><p>Redirect: {}</p>\
         <p>Tenant: {} ({})</p><p>Permissions: {}</p><form method=\"post\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{}\">\
         <input type=\"hidden\" name=\"tenant\" value=\"{}\">\
         <button name=\"decision\" value=\"approve\">Authorize</button> \
         <button name=\"decision\" value=\"deny\">Deny</button></form></html>",
        html(&client.name),
        html(&input.redirect_uri),
        html(&tenant.name),
        html(&tenant.slug),
        html(&scopes.join(", ")),
        html(csrf),
        tenant.id,
    );
    // Chromium applies form-action to redirects after a form submission.
    let callback = Url::parse(&input.redirect_uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    let policy = format!(
        "default-src 'none'; form-action 'self' {}; frame-ancestors 'none'; base-uri 'none'",
        callback.origin().ascii_serialization()
    );
    Ok((
        [
            (header::CACHE_CONTROL, "no-store".to_owned()),
            (header::CONTENT_SECURITY_POLICY, policy),
            (header::REFERRER_POLICY, "no-referrer".to_owned()),
        ],
        Html(body),
    )
        .into_response())
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Decision {
    Approve,
    Deny,
}

#[derive(Deserialize)]
struct Consent {
    csrf: String,
    tenant: Uuid,
    decision: Decision,
}

async fn consent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(input): Query<Authorization>,
    Form(form): Form<Consent>,
) -> Result<Response, StatusCode> {
    let client = request_client(&state, &input).await?;
    let principal = browser(&state, &headers, &form.csrf)
        .await?
        .ok_or(StatusCode::FORBIDDEN)?;
    if principal.tenant_id != form.tenant {
        return Err(StatusCode::CONFLICT);
    }
    let mut redirect = Url::parse(&input.redirect_uri).map_err(|_| StatusCode::BAD_REQUEST)?;
    if form.decision == Decision::Approve {
        let scopes = requested_scopes(&input, &principal)?;
        let code = new_token();
        let resource = resource(issuer(&state)?).ok_or(StatusCode::NOT_FOUND)?;
        mcp_oauth::authorize(
            &state.pool,
            Grant {
                client: client.id,
                redirect_uri: &input.redirect_uri,
                resource: resource.as_str(),
                challenge: &input.code_challenge,
            },
            &token_hash(&code),
            principal.tenant_id,
            principal.user_id.ok_or(StatusCode::UNAUTHORIZED)?,
            &scopes,
        )
        .await
        .map_err(internal)?;
        redirect.query_pairs_mut().append_pair("code", &code);
    } else {
        redirect
            .query_pairs_mut()
            .append_pair("error", "access_denied");
    }
    if let Some(state) = input.state {
        redirect.query_pairs_mut().append_pair("state", &state);
    }
    Ok((
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Redirect::to(redirect.as_str()),
    )
        .into_response())
}

#[derive(Deserialize)]
struct Exchange {
    grant_type: String,
    code: String,
    client_id: Uuid,
    redirect_uri: String,
    resource: String,
    code_verifier: String,
}

async fn exchange(
    State(state): State<AppState>,
    Form(input): Form<Exchange>,
) -> Result<Response, StatusCode> {
    let base = issuer(&state)?;
    if input.grant_type != "authorization_code" {
        return Ok(protocol_error(
            StatusCode::BAD_REQUEST,
            "unsupported_grant_type",
        ));
    }
    if !valid_resource(base, &input.resource) {
        return Ok(protocol_error(StatusCode::BAD_REQUEST, "invalid_target"));
    }
    if !(43..=128).contains(&input.code_verifier.len())
        || !input
            .code_verifier
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-._~".contains(&c))
        || input.code.len() != 64
    {
        return Ok(protocol_error(StatusCode::BAD_REQUEST, "invalid_grant"));
    }
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(input.code_verifier.as_bytes()));
    let resource = resource(base).ok_or(StatusCode::NOT_FOUND)?;
    let secret = api_tokens::generate();
    let Some(scopes) = mcp_oauth::exchange(
        &state.pool,
        Grant {
            client: input.client_id,
            redirect_uri: &input.redirect_uri,
            resource: resource.as_str(),
            challenge: &challenge,
        },
        &token_hash(&input.code),
        &token_hash(&secret),
    )
    .await
    .map_err(internal)?
    else {
        return Ok(protocol_error(StatusCode::BAD_REQUEST, "invalid_grant"));
    };
    Ok(([(header::CACHE_CONTROL, "no-store"), (header::PRAGMA, "no-cache")], Json(json!({
        "access_token": secret, "token_type": "Bearer", "expires_in": 3600, "scope": scopes.join(" ")
    }))).into_response())
}
