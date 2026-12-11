use std::{collections::BTreeMap, time::Duration};

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet, EndpointNotSet,
    EndpointSet, HttpRequest, HttpResponse, IssuerUrl, Nonce, PkceCodeChallenge, PkceCodeVerifier,
    RedirectUrl, Scope, TokenResponse,
    core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata},
};
use rustmation_db::Uuid;
use serde_json::Value;
use url::Url;

use crate::Role;

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

pub struct Provider {
    pub tenant: Uuid,
    pub label: String,
    issuer: String,
    http: reqwest::Client,
    client: Client,
    group_claim: String,
    group_roles: BTreeMap<String, Role>,
    scopes: Vec<String>,
}

pub struct Config {
    pub tenant: Uuid,
    pub label: String,
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub callback: Url,
    pub group_claim: String,
    pub group_roles: BTreeMap<String, Role>,
    pub scopes: Vec<String>,
}

pub struct Authorization {
    pub url: Url,
    pub state: String,
    pub nonce: String,
    pub verifier: String,
}

pub struct Identity {
    pub issuer: String,
    pub subject: String,
    pub email: String,
    pub display_name: String,
    pub role: Role,
}

pub fn public_http_url(url: &Url) -> bool {
    let loopback = match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(domain)) => domain == "localhost",
        None => false,
    };
    (url.scheme() == "https" || (url.scheme() == "http" && loopback))
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

async fn request(
    http: reqwest::Client,
    request: HttpRequest,
) -> Result<HttpResponse, std::io::Error> {
    checked_request(http, request)
        .await
        .map_err(|error| std::io::Error::other(error.to_string()))
}

async fn checked_request(http: reqwest::Client, request: HttpRequest) -> Result<HttpResponse> {
    let (parts, body) = request.into_parts();
    let url = Url::parse(&parts.uri.to_string())?;
    ensure!(public_http_url(&url), "OIDC endpoint must use HTTPS");
    let mut reply = http
        .request(parts.method, url)
        .headers(parts.headers)
        .body(body)
        .send()
        .await
        .map_err(reqwest::Error::without_url)?;
    let mut result = HttpResponse::new(Vec::new());
    *result.status_mut() = reply.status();
    *result.headers_mut() = reply.headers().clone();
    let bytes = result.body_mut();
    while let Some(chunk) = reply.chunk().await.map_err(reqwest::Error::without_url)? {
        ensure!(
            bytes.len() + chunk.len() <= 1024 * 1024,
            "OIDC response exceeds 1 MiB"
        );
        bytes.extend(chunk);
    }
    Ok(result)
}

impl Provider {
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    pub async fn discover(config: Config) -> Result<Self> {
        ensure!(
            public_http_url(&config.callback),
            "OIDC callback must use HTTPS"
        );
        ensure!(
            config.group_roles.values().all(|role| *role != Role::Owner),
            "OIDC groups cannot automatically grant owner"
        );
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()?;
        let client = |message| request(http.clone(), message);
        let issuer = IssuerUrl::new(config.issuer.clone())?;
        let metadata = CoreProviderMetadata::discover_async(issuer, &client)
            .await
            .map_err(|_| anyhow::anyhow!("could not discover the OIDC provider"))?;
        ensure!(
            public_http_url(metadata.authorization_endpoint().url()),
            "OIDC authorization endpoint must use HTTPS"
        );
        let client = CoreClient::from_provider_metadata(
            metadata,
            ClientId::new(config.client_id),
            config.client_secret.map(ClientSecret::new),
        )
        .set_redirect_uri(RedirectUrl::from_url(config.callback));
        Ok(Self {
            tenant: config.tenant,
            label: config.label,
            issuer: config.issuer,
            http,
            client,
            group_claim: config.group_claim,
            group_roles: config.group_roles,
            scopes: config.scopes,
        })
    }

    pub fn authorize(&self) -> Authorization {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = self
            .client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scopes(self.scopes.iter().cloned().map(Scope::new))
            .set_pkce_challenge(challenge)
            .url();
        Authorization {
            url,
            state: state.secret().to_owned(),
            nonce: nonce.secret().to_owned(),
            verifier: verifier.secret().to_owned(),
        }
    }

    pub async fn exchange(
        &self,
        code: String,
        verifier: String,
        nonce: String,
    ) -> Result<Identity> {
        let http = |message| request(self.http.clone(), message);
        let response = self
            .client
            .exchange_code(AuthorizationCode::new(code))?
            .set_pkce_verifier(PkceCodeVerifier::new(verifier))
            .request_async(&http)
            .await
            .map_err(|_| anyhow::anyhow!("OIDC code exchange failed"))?;
        let id_token = response.id_token().context("missing ID token")?;
        let nonce = Nonce::new(nonce);
        let verifier = self.client.id_token_verifier();
        let claims = id_token
            .claims(&verifier, &nonce)
            .context("invalid ID token")?;
        ensure!(
            claims.email_verified() == Some(true),
            "verified email is required"
        );
        let email = claims
            .email()
            .context("OIDC token must contain email")?
            .as_str()
            .to_owned();
        ensure!(
            email.len() <= 254 && email.contains('@'),
            "invalid OIDC email"
        );

        // The library has verified the JWT. Read configured extra claims from
        // that same signed payload, keeping standard-claim verification in it.
        let encoded = id_token.to_string();
        let payload = encoded.split('.').nth(1).context("invalid token payload")?;
        let payload: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload)?)?;
        let role = if self.group_roles.is_empty() {
            Role::Viewer
        } else {
            payload[&self.group_claim]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(|group| self.group_roles.get(group))
                .copied()
                .max()
                .context("account has no permitted OIDC group")?
        };
        let display_name = payload["name"]
            .as_str()
            .filter(|name| name.len() <= 120)
            .unwrap_or(&email)
            .to_owned();
        Ok(Identity {
            issuer: self.issuer.clone(),
            subject: claims.subject().as_str().to_owned(),
            email,
            display_name,
            role,
        })
    }
}
