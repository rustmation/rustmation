use std::{sync::Arc, time::Duration};

use rustmation_credentials::{CredentialResolver, OpenKey};
use rustmation_db::{PgPool, assistant as jobs};
use rustmation_nodes::HttpOptions;

use crate::credential_resolver::{Resolver, Services};

pub async fn run(pool: PgPool, key: Arc<OpenKey>, services: Arc<Services>, network: HttpOptions) {
    let client = network.authenticated_client();
    let mut cleanup = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            _ = cleanup.tick() => {
                if let Err(error) = jobs::prune(&pool).await {
                    tracing::warn!(%error, "could not prune assistant jobs");
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(350)) => {}
        }
        let job = match jobs::claim(&pool).await {
            Ok(Some(job)) => job,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(%error, "could not claim assistant job");
                continue;
            }
        };
        let resolver = Resolver {
            pool: &pool,
            tenant: job.tenant_id,
            key: Some(&key),
            services: &services,
        };
        let error = match tokio::time::timeout(
            Duration::from_secs(65),
            execute(&job, &resolver, &network, &client),
        )
        .await
        {
            Ok(Ok(())) => continue,
            Ok(Err(message)) => message,
            Err(_) => "assistant model request timed out".into(),
        };
        if let Err(error) = jobs::fail(&pool, &job, &error).await {
            tracing::warn!(job_id = %job.id, %error, "could not record assistant error");
        }
    }
}

async fn execute(
    job: &jobs::Job,
    resolver: &Resolver<'_>,
    network: &HttpOptions,
    http: &reqwest::Client,
) -> Result<(), String> {
    if !rustmation_db::ai::within_budget(resolver.pool, job.tenant_id)
        .await
        .map_err(|_| "could not check assistant token budget")?
    {
        return Err("tenant reached its monthly AI token budget".into());
    }
    let credential = resolver
        .resolve(job.credential_id)
        .await
        .map_err(|error| error.to_string())?;
    let client = rustmation_ai::Client::from_credential(http.clone(), &credential)
        .map_err(|error| error.to_string())?;
    if !network.allows(client.base_url()) {
        return Err("assistant provider is blocked by the network policy".into());
    }
    let model = if job.model.is_empty() {
        client
            .default_model()
            .or((credential.kind == "anthropicApi").then_some("claude-sonnet-5-5"))
            .ok_or("choose an assistant model or set the credential's default model")?
    } else {
        &job.model
    };
    let mut result = rustmation_assistant::request(&client, model, job.prompt.clone())
        .await
        .map_err(|error| error.to_string())?;
    if !job.allow_patch {
        result.reply.operations.clear();
    }
    let value =
        serde_json::to_value(&result).map_err(|_| "could not encode the assistant result")?;
    if jobs::complete(resolver.pool, job, &value, &result.usage)
        .await
        .map_err(|_| "could not record the assistant result")?
    {
        rustmation_observability::metrics::ai_usage(
            result.usage.input_tokens,
            result.usage.output_tokens,
        );
    }
    Ok(())
}
