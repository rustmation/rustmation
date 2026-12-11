use std::{sync::Arc, time::Duration};

use rustmation_credentials::{CredentialResolver, OpenKey, Resolved, descriptor, oauth};
use rustmation_db::{
    PgPool,
    credential_jobs::{self, Job},
};
use rustmation_integrations::ConnectionTest;
use rustmation_nodes::{HttpOptions, apply_http_credential};

use crate::credential_resolver::{Resolver, Services};

pub async fn run(pool: PgPool, key: Arc<OpenKey>, services: Arc<Services>, network: HttpOptions) {
    let http = network.authenticated_client();
    loop {
        match credential_jobs::claim(&pool).await {
            Ok(Some(job)) => {
                let resolver = Resolver {
                    pool: &pool,
                    tenant: job.tenant_id,
                    key: Some(&key),
                    services: &services,
                };
                let execution = tokio::time::timeout(
                    Duration::from_secs(75),
                    execute(&key, &resolver, &job, &network, &http),
                )
                .await;
                let error = match execution {
                    Ok(Ok(())) => continue,
                    Ok(Err(error)) => error,
                    Err(_) => "credential operation timed out".into(),
                };
                if let Err(err) = credential_jobs::finish(&pool, &job, Some(&error)).await {
                    tracing::warn!(job_id = %job.id, %err, "could not finish credential operation");
                }
                continue;
            }
            Ok(None) => {}
            Err(err) => tracing::warn!(%err, "could not claim credential operation"),
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn execute(
    key: &OpenKey,
    resolver: &Resolver<'_>,
    job: &Job,
    network: &HttpOptions,
    http: &reqwest::Client,
) -> Result<(), String> {
    if job.kind == "oauth_exchange" {
        let (version, credential) = resolver
            .load(job.credential())
            .await
            .map_err(|err| err.to_string())?;
        if credential.kind != oauth::AUTHORIZATION_CODE {
            return Err("this credential does not use authorization code".into());
        }
        let payload = key
            .open_fields(job.payload(), &job.sealed_payload.0)
            .map_err(|err| err.to_string())?;
        let code = payload.get("code").ok_or("authorization code missing")?;
        let verifier = payload
            .get("verifier")
            .ok_or("authorization verifier missing")?;
        let redirect_uri = job
            .redirect_uri
            .as_deref()
            .ok_or("authorization callback URL missing")?;
        let tokens = resolver
            .services
            .exchange(
                &credential,
                oauth::Grant::AuthorizationCode {
                    code,
                    verifier,
                    redirect_uri,
                },
            )
            .await
            .map_err(|err| err.to_string())?;
        let public = key.public();
        let sealed = public
            .seal_fields(job.credential(), &tokens)
            .map_err(|err| err.to_string())?;
        return credential_jobs::finish_oauth(resolver.pool, job, version, &public.id(), &sealed)
            .await
            .map_err(|_| "could not record authorization".into());
    }

    if let Some(request) = &job.database_catalog_request {
        let (version, credential) = resolver
            .load(job.credential())
            .await
            .map_err(|err| err.to_string())?;
        if Some(version) != job.credential_version {
            return Err("credential changed; reload the database catalog".into());
        }
        let page = rustmation_integrations::browse_database(&credential, request).await?;
        return credential_jobs::finish_database_catalog(resolver.pool, job, &page)
            .await
            .map_err(|_| "could not record the database catalog page".into());
    }

    let credential = resolver
        .resolve(job.credential_id)
        .await
        .map_err(|err| err.to_string())?;
    if job.kind == "models" {
        let client = rustmation_ai::Client::from_credential(http.clone(), &credential)
            .map_err(|error| error.to_string())?;
        if !network.allows(client.base_url()) {
            return Err("the provider endpoint is blocked by the network policy".into());
        }
        let models = client
            .models(job.model_purpose())
            .await
            .map_err(|error| error.to_string())?;
        return credential_jobs::finish_models(resolver.pool, job, &models)
            .await
            .map_err(|_| "could not record available models".into());
    }
    if let Some(result) = rustmation_integrations::test_credential(&credential).await {
        return match result.map_err(|error| credential.secrets.redact(&error))? {
            ConnectionTest::Passed => credential_jobs::finish(resolver.pool, job, None).await,
            ConnectionTest::UntrustedSftpHostKey(fingerprint) => {
                credential_jobs::finish_sftp_host_key_discovery(resolver.pool, job, &fingerprint)
                    .await
            }
        }
        .map_err(|_| "could not record connection test".into());
    }
    test_http(network, http, &credential).await?;
    credential_jobs::finish(resolver.pool, job, None)
        .await
        .map_err(|_| "could not record connection test".into())
}

async fn test_http(
    network: &HttpOptions,
    http: &reqwest::Client,
    credential: &Resolved,
) -> Result<(), String> {
    let origin = credential
        .public
        .get("origin")
        .ok_or("this credential has no connection test")?;
    let mut url = reqwest::Url::parse(origin).map_err(|_| "invalid credential origin")?;
    if !network.allows(&url) {
        return Err("the test endpoint is blocked by the worker's HTTP network policy".into());
    }
    let path = if credential.kind == "telegramBot" {
        "/getMe"
    } else {
        credential
            .public
            .get("testPath")
            .filter(|path| !path.is_empty())
            .map_or("/", String::as_str)
    };
    descriptor::validate_test_path(path).map_err(|error| error.to_string())?;
    url.set_path(path);
    let mut request = http
        .get(url)
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "could not build the HTTP test request")?;
    apply_http_credential(&mut request, credential)?;
    let status = http
        .execute(request)
        .await
        .map_err(|_| "could not reach the HTTP test endpoint")?
        .status();
    if !status.is_success() {
        return Err(format!(
            "HTTP test endpoint returned status {}",
            status.as_u16()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use axum::{
        Json, Router,
        extract::Request,
        http::StatusCode,
        response::Redirect,
        routing::{get, post},
    };
    use rustmation_credentials::{Address, SecretFields};
    use rustmation_db::{DEFAULT_TENANT_ID, Uuid, credentials, users};
    use serde_json::json;

    use super::*;

    #[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
    #[ignore = "needs Postgres (just test-db)"]
    async fn http_credential_tests_use_the_configured_endpoint_and_auth(pool: PgPool) {
        let app = Router::new()
            .route(
                "/check",
                get(|request: Request| async move {
                    let authorized = match request.headers().get("authorization") {
                        Some(value) => matches!(
                            value.to_str().unwrap(),
                            "Bearer fixture-token" | "Basic Zml4dHVyZTpwYXNz"
                        ),
                        None => {
                            request.headers().get("x-fixture").is_some_and(|value| value == "secret")
                                || request.uri().query() == Some("key=space+%26")
                        }
                    };
                    if authorized { StatusCode::NO_CONTENT } else { StatusCode::UNAUTHORIZED }
                }),
            )
            .route("/redirect", get(|| async { Redirect::temporary("/check") }))
            .route("/bot123:fixture/getMe", get(|| async { StatusCode::OK }))
            .route("/token", post(|body: String| async move {
                assert!(body.contains("grant_type=client_credentials"));
                assert!(body.contains("client_secret=fixture-client-secret"));
                Json(json!({"access_token": "fixture-token", "token_type": "Bearer", "expires_in": 3600}))
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let tenant = DEFAULT_TENANT_ID;
        let user = users::create(&pool, tenant, "test@example.invalid", "Test", "unused")
            .await
            .unwrap();
        let key = OpenKey::generate();
        let network = HttpOptions::default();
        let services = Services::new(network.clone(), Default::default());
        let http = network.authenticated_client();
        let resolver = Resolver {
            pool: &pool,
            tenant,
            key: Some(&key),
            services: &services,
        };
        type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], Option<&'a str>);
        let cases: &[Case<'_>] = &[
            ("httpBearer", "/check", &[("token", "fixture-token")], None),
            (
                "httpBasic",
                "/check",
                &[("username", "fixture"), ("password", "pass")],
                None,
            ),
            (
                "httpHeader",
                "/check",
                &[("header", "x-fixture"), ("value", "secret")],
                None,
            ),
            (
                "httpQueryKey",
                "/check",
                &[("parameter", "key"), ("value", "space &")],
                None,
            ),
            ("telegramBot", "", &[("token", "123:fixture")], None),
            ("httpBearer", "", &[("token", "fixture-token")], Some("404")),
            (
                "httpBearer",
                "/redirect",
                &[("token", "fixture-token")],
                Some("307"),
            ),
            (
                "httpBearer",
                "/check",
                &[("token", "wrong-token")],
                Some("401"),
            ),
            (oauth::CLIENT_CREDENTIALS, "/check", &[], None),
            (oauth::AUTHORIZATION_CODE, "/check", &[], None),
        ];
        for &(kind, path, fields, expected_error) in cases {
            let address = Address {
                tenant,
                credential: Uuid::new_v4(),
            };
            let ty = descriptor::by_id(kind).unwrap();
            let mut input = fields
                .iter()
                .copied()
                .chain([("origin", origin.as_str())])
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect::<credentials::PublicMeta>();
            if !path.is_empty() {
                input.insert("testPath".into(), path.into());
            }
            if matches!(kind, oauth::CLIENT_CREDENTIALS | oauth::AUTHORIZATION_CODE) {
                input.extend([
                    ("clientId".into(), "fixture".into()),
                    ("clientSecret".into(), "fixture-client-secret".into()),
                    ("tokenUrl".into(), format!("{origin}/token")),
                ]);
            }
            if kind == oauth::AUTHORIZATION_CODE {
                input.insert("authorizationUrl".into(), format!("{origin}/authorize"));
            }
            let (public_meta, mut secrets) = ty.split(input, true).unwrap();
            if kind == oauth::AUTHORIZATION_CODE {
                // A short-lived token is still usable even without a refresh token.
                secrets.extend(SecretFields::from_strings(
                    [
                        ("accessToken".into(), "fixture-token".into()),
                        (
                            "expiresAt".into(),
                            (chrono::Utc::now() + chrono::Duration::seconds(25)).to_rfc3339(),
                        ),
                    ]
                    .into(),
                ));
            }
            let public = key.public();
            let original_key = if kind == "httpBearer" && expected_error.is_none() {
                OpenKey::generate().public()
            } else {
                key.public()
            };
            let saved = credentials::create(
                &pool,
                credentials::Create {
                    address,
                    owner: user.id,
                    name: &address.credential.to_string(),
                    kind,
                    key_id: &original_key.id(),
                    sealed_fields: &original_key.seal_fields(address, &secrets).unwrap(),
                    public_meta: &public_meta,
                    inbound_verifier: None,
                },
            )
            .await
            .unwrap();
            if saved.key_id != public.id() {
                let failed_id = Uuid::new_v4();
                credential_jobs::test(&pool, address, failed_id)
                    .await
                    .unwrap();
                let job = credential_jobs::claim(&pool).await.unwrap().unwrap();
                assert_eq!(job.id, failed_id);
                let error = execute(&key, &resolver, &job, &network, &http)
                    .await
                    .unwrap_err();
                assert_eq!(
                    error,
                    rustmation_credentials::ResolveError::KeyMismatch.to_string()
                );
                credential_jobs::finish(&pool, &job, Some(&error))
                    .await
                    .unwrap();
                credentials::replace_secrets(
                    &pool,
                    address,
                    saved.updated_at,
                    &public.id(),
                    &public.seal_fields(address, &secrets).unwrap(),
                    None,
                )
                .await
                .unwrap()
                .unwrap();
            }
            let id = Uuid::new_v4();
            credential_jobs::test(&pool, address, id).await.unwrap();
            let job = credential_jobs::claim(&pool).await.unwrap().unwrap();
            assert_eq!(job.id, id);
            let result = execute(&key, &resolver, &job, &network, &http).await;
            match expected_error {
                Some(code) => assert_eq!(
                    result.unwrap_err(),
                    format!("HTTP test endpoint returned status {code}")
                ),
                None => {
                    result.unwrap_or_else(|error| panic!("{kind}: {error}"));
                    assert_eq!(
                        credential_jobs::status(&pool, tenant, id)
                            .await
                            .unwrap()
                            .unwrap()
                            .status,
                        "succeeded"
                    );
                }
            }
        }
    }
}
