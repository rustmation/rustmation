use chrono::{DateTime, Utc};
use reqwest::{Client, Url};
use serde::Deserialize;
use zeroize::Zeroizing;

use crate::{Resolved, SecretFields};

pub const CLIENT_CREDENTIALS: &str = "oauth2ClientCredentials";
pub const AUTHORIZATION_CODE: &str = "oauth2AuthorizationCode";

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("the OAuth credential is incomplete")]
    Incomplete,
    #[error("authorize this credential before using it")]
    NotAuthorized,
    #[error("the OAuth provider request failed")]
    Transport,
    #[error("the OAuth token URL is blocked by worker network policy")]
    NetworkPolicy,
    #[error("the OAuth provider rejected the token request ({0})")]
    Rejected(u16),
    #[error("the OAuth provider returned an invalid token response")]
    Response,
}

pub enum Grant<'a> {
    ClientCredentials,
    AuthorizationCode {
        code: &'a str,
        verifier: &'a str,
        redirect_uri: &'a str,
    },
    Refresh(&'a str),
}

/// True for a token that does not expire in the next 30 seconds. When the
/// provider omits `expires_in`, try again after the configured fallback TTL.
pub fn token_is_fresh(fields: &SecretFields) -> bool {
    fields.get("accessToken").is_some()
        && fields
            .get("expiresAt")
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .is_some_and(|expires| expires.to_utc() > Utc::now() + chrono::Duration::seconds(30))
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    token_type: String,
    expires_in: Option<i64>,
}

pub async fn exchange(
    client: &Client,
    credential: &Resolved,
    grant: Grant<'_>,
) -> Result<SecretFields, Error> {
    let public = |key| {
        credential
            .public
            .get(key)
            .map(String::as_str)
            .ok_or(Error::Incomplete)
    };
    let url = Url::parse(public("tokenUrl")?).map_err(|_| Error::Incomplete)?;
    let client_id = public("clientId")?;
    let client_secret = credential
        .secrets
        .get("clientSecret")
        .ok_or(Error::Incomplete)?;
    let mut params = vec![("client_id", client_id), ("client_secret", client_secret)];
    let saved_refresh = match grant {
        Grant::ClientCredentials => {
            params.push(("grant_type", "client_credentials"));
            if let Some(scope) = credential.public.get("scope").filter(|s| !s.is_empty()) {
                params.push(("scope", scope));
            }
            None
        }
        Grant::AuthorizationCode {
            code,
            verifier,
            redirect_uri,
        } => {
            params.extend([
                ("grant_type", "authorization_code"),
                ("code", code),
                ("code_verifier", verifier),
                ("redirect_uri", redirect_uri),
            ]);
            None
        }
        Grant::Refresh(refresh) => {
            params.extend([("grant_type", "refresh_token"), ("refresh_token", refresh)]);
            Some(refresh)
        }
    };
    let mut response = client
        .post(url)
        .timeout(std::time::Duration::from_secs(30))
        .form(&params)
        .send()
        .await
        .map_err(|_| Error::Transport)?;
    if !response.status().is_success() {
        return Err(Error::Rejected(response.status().as_u16()));
    }
    let mut clear = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Transport)? {
        if clear.len() + chunk.len() > 64 * 1024 {
            return Err(Error::Response);
        }
        clear.extend_from_slice(&chunk);
    }
    let response: TokenResponse = serde_json::from_slice(&clear).map_err(|_| Error::Response)?;
    let token = Zeroizing::new(response.access_token);
    let refresh_token = response.refresh_token.map(Zeroizing::new);
    if token.is_empty() || !response.token_type.eq_ignore_ascii_case("bearer") {
        return Err(Error::Response);
    }
    let seconds = response.expires_in.unwrap_or(300).clamp(1, 31_536_000);
    let expiry = Utc::now() + chrono::Duration::seconds(seconds);
    let mut tokens = SecretFields::default();
    tokens.insert("accessToken".into(), &token);
    tokens.insert("expiresAt".into(), &expiry.to_rfc3339());
    if let Some(refresh) = refresh_token
        .as_deref()
        .map(String::as_str)
        .or(saved_refresh)
    {
        tokens.insert("refreshToken".into(), refresh);
    }
    Ok(tokens)
}
