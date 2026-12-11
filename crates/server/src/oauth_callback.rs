use std::collections::BTreeMap;

use axum::{
    extract::{Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use rustmation_credentials::SecretFields;
use rustmation_db::credential_jobs;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

use crate::AppState;

pub fn redirect_url(base: &str) -> anyhow::Result<Url> {
    let url = Url::parse(base)?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "RUSTMATION_PUBLIC_BASE_URL must be an HTTP(S) URL without user information, query, or fragment",
    );
    Ok(url.join("/oauth/callback")?)
}

#[derive(Deserialize)]
pub struct Callback {
    state: String,
    code: Option<String>,
    error: Option<String>,
}

pub async fn callback(
    State(state): State<AppState>,
    Query(input): Query<Callback>,
) -> impl IntoResponse {
    let status = submit(state, input).await;
    let message = if status == StatusCode::ACCEPTED {
        "Authorization received. You can close this tab and return to Rustmation."
    } else {
        "This authorization could not be accepted. Return to Rustmation and start again."
    };
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        message,
    )
}

async fn submit(state: AppState, input: Callback) -> StatusCode {
    if input.state.len() != 64 || !input.state.bytes().all(|b| b.is_ascii_hexdigit()) {
        return StatusCode::BAD_REQUEST;
    }
    let Some(key) = &state.credential_key else {
        return StatusCode::SERVICE_UNAVAILABLE;
    };
    let digest = Sha256::digest(input.state.as_bytes());
    let address = match credential_jobs::callback_address(&state.pool, &digest).await {
        Ok(Some(address)) => address,
        Ok(None) => return StatusCode::BAD_REQUEST,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR,
    };
    let code = if input.error.is_some() {
        None
    } else {
        let Some(code) = input
            .code
            .filter(|code| !code.is_empty() && code.len() <= 16_384)
        else {
            return StatusCode::BAD_REQUEST;
        };
        let fields = SecretFields::from_strings(BTreeMap::from([("code".into(), code)]));
        match key.seal_fields(address, &fields) {
            Ok(code) => Some(code),
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR,
        }
    };
    match credential_jobs::callback(&state.pool, address, &digest, code).await {
        Ok(true) => StatusCode::ACCEPTED,
        Ok(false) => StatusCode::BAD_REQUEST,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
