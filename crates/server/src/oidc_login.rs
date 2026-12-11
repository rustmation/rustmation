use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result};
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use rustmation_auth::{
    Role, new_token,
    oidc::{Config, Provider},
    token_hash,
};
use rustmation_db::{PgPool, oidc, users};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::{AppState, auth};

const STATE_COOKIE: &str = "__Host-rustmation-oidc";

pub async fn configured(pool: &PgPool, public_url: Option<&Url>) -> Result<Option<Arc<Provider>>> {
    let Ok(issuer) = std::env::var("RUSTMATION_OIDC_ISSUER") else {
        return Ok(None);
    };
    if issuer.is_empty() {
        return Ok(None);
    }
    let callback = public_url
        .context("OIDC needs RUSTMATION_PUBLIC_BASE_URL")?
        .join("/auth/oidc/callback")?;
    let slug = std::env::var("RUSTMATION_OIDC_TENANT").unwrap_or_else(|_| "default".into());
    let tenant = users::tenant_by_slug(pool, &slug)
        .await?
        .context("OIDC tenant does not exist")?;
    let groups = std::env::var("RUSTMATION_OIDC_GROUP_ROLES").unwrap_or_else(|_| "{}".into());
    let groups: BTreeMap<String, String> =
        serde_json::from_str(&groups).context("OIDC group roles must be a JSON object")?;
    let group_roles = groups
        .into_iter()
        .map(|(group, role)| Ok((group, role.parse::<Role>().map_err(anyhow::Error::msg)?)))
        .collect::<Result<_>>()?;
    let config = Config {
        tenant,
        issuer,
        callback,
        group_roles,
        label: std::env::var("RUSTMATION_OIDC_LABEL").unwrap_or_else(|_| "Single sign-on".into()),
        client_id: std::env::var("RUSTMATION_OIDC_CLIENT_ID").context("OIDC client ID required")?,
        client_secret: std::env::var("RUSTMATION_OIDC_CLIENT_SECRET")
            .ok()
            .filter(|value| !value.is_empty()),
        group_claim: std::env::var("RUSTMATION_OIDC_GROUP_CLAIM")
            .unwrap_or_else(|_| "groups".into()),
        scopes: std::env::var("RUSTMATION_OIDC_SCOPES")
            .unwrap_or_else(|_| "profile email".into())
            .split_whitespace()
            .map(str::to_owned)
            .collect(),
    };
    Ok(Some(Arc::new(Provider::discover(config).await?)))
}

pub async fn info(State(state): State<AppState>) -> Json<Value> {
    Json(json!({"label":state.oidc.as_ref().map(|provider| &provider.label)}))
}

#[derive(Deserialize)]
pub struct Start {
    #[serde(default)]
    next: String,
}

#[derive(Deserialize)]
pub struct Callback {
    state: String,
    code: String,
}

pub fn return_path(next: &str) -> &str {
    // The browser may resume the authorization request after login. Keep that
    // continuation on this origin and avoid sending session cookies anywhere else.
    if next.len() <= 4096
        && next.starts_with("/oauth/authorize?")
        && !next.contains(['\r', '\n', '#', '\\'])
    {
        next
    } else {
        "/flows"
    }
}

pub async fn start(
    State(state): State<AppState>,
    Query(input): Query<Start>,
) -> Result<Response, StatusCode> {
    let provider = state.oidc.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let browser = new_token();
    let pending = provider.authorize();
    oidc::start(
        &state.pool,
        oidc::Request {
            state_hash: &token_hash(&pending.state),
            browser_hash: &token_hash(&browser),
            nonce: &pending.nonce,
            verifier: &pending.verifier,
            return_to: return_path(&input.next),
        },
    )
    .await
    .map_err(internal)?;
    let mut response = Redirect::to(pending.url.as_str()).into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        auth::cookie_value(STATE_COOKIE, &browser, 600, true),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

pub async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(input): Query<Callback>,
) -> Result<Response, StatusCode> {
    let provider = state.oidc.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let browser = auth::cookie(&headers, STATE_COOKIE).ok_or(StatusCode::UNAUTHORIZED)?;
    let pending = oidc::consume(&state.pool, &token_hash(&input.state), &token_hash(browser))
        .await
        .map_err(internal)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let identity = provider
        .exchange(input.code, pending.verifier, pending.nonce)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "OIDC login rejected");
            StatusCode::UNAUTHORIZED
        })?;
    let user = oidc::provision(
        &state.pool,
        provider.tenant,
        oidc::Identity {
            issuer: &identity.issuer,
            subject: &identity.subject,
            email: &identity.email,
            display_name: &identity.display_name,
            role: identity.role.as_str(),
        },
    )
    .await
    .map_err(internal)?
    .ok_or(StatusCode::CONFLICT)?;
    let session = rustmation_auth::open_session(&state.pool, user, provider.tenant, true, false)
        .await
        .map_err(internal)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let mut response = Redirect::to(return_path(&pending.return_to)).into_response();
    for cookie in auth::browser_cookies(&session) {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response.headers_mut().append(
        header::SET_COOKIE,
        auth::cookie_value(STATE_COOKIE, "", 0, true),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

fn internal(error: impl std::fmt::Display) -> StatusCode {
    tracing::error!(%error, "OIDC login storage failed");
    StatusCode::INTERNAL_SERVER_ERROR
}
