use std::{sync::Arc, time::Duration};

use rustmation_credentials::{CredentialResolver, OpenKey, oauth};
use rustmation_db::{
    PgPool,
    credential_jobs::{self, Job},
};
use rustmation_integrations::ConnectionTest;
use rustmation_nodes::{HttpOptions, NodeContext, PortItems, Registry, RunInfo};
use serde_json::json;

use crate::credential_resolver::{OAuth, Resolver};

pub async fn run(
    pool: PgPool,
    registry: Registry,
    key: Arc<OpenKey>,
    oauth: Arc<OAuth>,
    network: HttpOptions,
) {
    let http = network.authenticated_client();
    loop {
        match credential_jobs::claim(&pool).await {
            Ok(Some(job)) => {
                let resolver = Resolver {
                    pool: &pool,
                    tenant: job.tenant_id,
                    key: Some(&key),
                    oauth: &oauth,
                };
                let execution = tokio::time::timeout(
                    Duration::from_secs(75),
                    execute(&registry, &key, &resolver, &job, &network, &http),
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
    registry: &Registry,
    key: &OpenKey,
    resolver: &Resolver<'_>,
    job: &Job,
    network: &HttpOptions,
    http: &reqwest::Client,
) -> Result<(), String> {
    if job.kind == "oauth_exchange" {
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
        let (version, credential) = resolver
            .load(key, job.credential())
            .await
            .map_err(|err| err.to_string())?;
        if credential.kind != oauth::AUTHORIZATION_CODE {
            return Err("this credential does not use authorization code".into());
        }
        let tokens = resolver
            .oauth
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
        return match result? {
            ConnectionTest::Passed => credential_jobs::finish(resolver.pool, job, None).await,
            ConnectionTest::UntrustedSftpHostKey(fingerprint) => {
                credential_jobs::finish_sftp_host_key_discovery(resolver.pool, job, &fingerprint)
                    .await
            }
        }
        .map_err(|_| "could not record connection test".into());
    }
    let origin = credential
        .public
        .get("origin")
        .ok_or("this credential has no connection test")?;
    let node = registry
        .get("core.http")
        .ok_or("HTTP Request is unavailable")?;
    let segments = if credential.kind == "telegramBot" {
        vec!["getMe"]
    } else {
        Vec::new()
    };
    let config = json!({
        "authMode": "credential", "credential": job.credential_id.to_string(),
        "url": origin, "pathSegments": segments,
    });
    let run_id = job.id.to_string();
    let input = json!({});
    node.execute(NodeContext {
        node_id: "credential-test",
        config: &config,
        inputs: PortItems::from([("main".into(), vec![input.clone()])]),
        run: RunInfo {
            tenant_id: Some(job.tenant_id),
            run_id: &run_id,
            input: &input,
            variables: &serde_json::Value::Null,
        },
        resumed: false,
        credentials: resolver,
        collect_item_errors: false,
        cancellation: Default::default(),
        node_outputs: None,
        ai: None,
    })
    .await
    .map_err(|_| "connection test did not receive a successful response")?;
    credential_jobs::finish(resolver.pool, job, None)
        .await
        .map_err(|_| "could not record connection test".into())
}
