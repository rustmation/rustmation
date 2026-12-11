use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use rustmation_app::{
    bundles,
    git::{self, Repository},
};
use rustmation_credentials::{CredentialResolver, OpenKey};
use rustmation_db::{
    PgPool, Uuid, credentials,
    git_sync::{self as jobs, Baseline, Claim, Config, Synced},
    versions,
};
use rustmation_nodes::Registry;
use sha2::{Digest, Sha256};

use crate::credential_resolver::{Resolver, Services};

pub async fn run(
    pool: PgPool,
    registry: Registry,
    key: Option<Arc<OpenKey>>,
    services: Arc<Services>,
) {
    let plugins = rustmation_plugin_host::tenant::Catalog::default();
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        match jobs::claim(&pool).await {
            Ok(Some(claim)) => {
                let result = tokio::time::timeout(
                    Duration::from_secs(150),
                    execute(
                        &pool,
                        &registry,
                        &plugins,
                        key.as_deref(),
                        &services,
                        &claim,
                    ),
                )
                .await;
                let error = match result {
                    Ok(Ok(())) => continue,
                    Ok(Err(error)) => error,
                    Err(_) => anyhow::anyhow!("Git synchronization timed out"),
                };
                let write = async {
                    let mut tx = pool.begin().await?;
                    jobs::finish(&mut tx, &claim, &error.to_string(), None).await?;
                    tx.commit().await?;
                    Ok::<_, anyhow::Error>(())
                };
                if let Err(error) = write.await {
                    tracing::warn!(%error, "could not record Git sync result");
                }
            }
            Ok(None) => {}
            Err(error) => tracing::debug!(%error, "Git sync queue unavailable"),
        }
    }
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

struct RemoteFlow {
    workflow: bundles::Workflow,
    digest: String,
    size: usize,
}

async fn execute(
    pool: &PgPool,
    registry: &Registry,
    plugins: &rustmation_plugin_host::tenant::Catalog,
    key: Option<&OpenKey>,
    services: &Services,
    claim: &Claim,
) -> Result<()> {
    let config = jobs::config(pool, claim.tenant_id)
        .await?
        .context("Git repository is not configured")?;
    let repo_url = git::repository(&config.repository_url)?;
    let credential = Resolver {
        pool,
        tenant: claim.tenant_id,
        key,
        services,
    }
    .resolve(config.credential_id)
    .await?;
    let origin = credential
        .public
        .get("origin")
        .and_then(|value| reqwest::Url::parse(value).ok());
    ensure!(
        credential.kind == "httpBasic"
            && origin.is_some_and(|origin| origin.origin() == repo_url.origin()),
        "Git credential must match the repository origin"
    );
    let repo = Repository::open(
        &config.repository_url,
        &config.branch,
        credential
            .public
            .get("username")
            .context("Git username is missing")?,
        credential
            .secrets
            .get("password")
            .context("Git token is missing")?,
    )
    .await?;
    drop(credential);
    let head = repo.fetch().await?;
    let mut remote = BTreeMap::new();
    if let Some(head) = &head {
        for (key, blob) in repo.blobs(head).await? {
            let bytes = repo.read(&blob).await?;
            let workflow: bundles::Workflow = serde_json::from_slice(&bytes)
                .with_context(|| format!("invalid Git flow JSON for {key}"))?;
            ensure!(
                workflow.key == key,
                "Git flow key does not match the filename"
            );
            remote.insert(
                key,
                RemoteFlow {
                    workflow,
                    digest: digest(&bytes),
                    size: bytes.len(),
                },
            );
        }
    }
    let registry = plugins
        .registry(pool, claim.tenant_id, registry, None)
        .await?;
    let metadata = credentials::list(pool, claim.tenant_id).await?;
    if claim.direction == "push" {
        let rows = versions::portable(
            pool,
            claim.tenant_id,
            None,
            true,
            bundles::MAX_FLOWS as i64 + 1,
        )
        .await?;
        let versions: BTreeMap<_, _> = rows
            .iter()
            .map(|row| (row.portable_id, row.version))
            .collect();
        let workflows = bundles::export_workflows(rows, &metadata, &registry)?;
        let (updates, baseline) = prepare_push(config.baseline.0, &remote, workflows, &versions)?;
        let count = updates.len();
        repo.push(head.as_deref(), updates).await?;
        let mut tx = pool.begin().await?;
        if jobs::finish(
            &mut tx,
            claim,
            &format!("Pushed {count} changed flow(s)"),
            Some(baseline),
        )
        .await?
        {
            tx.commit().await?;
        }
    } else {
        ensure!(
            head.is_some(),
            "Git branch does not exist; push a published flow first"
        );
        apply_pull(pool, claim, config, remote, &registry, &metadata).await?;
    }
    Ok(())
}

fn prepare_push(
    mut baseline: Baseline,
    remote: &BTreeMap<Uuid, RemoteFlow>,
    workflows: Vec<bundles::Workflow>,
    versions: &BTreeMap<Uuid, i64>,
) -> Result<(BTreeMap<Uuid, Vec<u8>>, Baseline)> {
    let mut updates = BTreeMap::new();
    let mut total_bytes = remote.values().map(|file| file.size).sum::<usize>();
    for flow in workflows {
        let key = flow.key;
        let version = versions[&key];
        let previous = baseline.get(&key);
        let remote_flow = remote.get(&key);
        let mut bytes = bundles::canonical_json(&flow)?.into_bytes();
        bytes.push(b'\n');
        let local_digest = digest(&bytes);
        if let Some(remote) = remote_flow.filter(|remote| remote.workflow == flow) {
            if previous.is_none_or(|entry| version >= entry.version) {
                baseline.insert(
                    key,
                    Synced {
                        digest: remote.digest.clone(),
                        version,
                    },
                );
            }
            continue;
        }
        let remote_changed = match (previous, remote_flow) {
            (None, None) => false,
            (Some(base), Some(remote)) => base.digest != remote.digest,
            _ => true,
        };
        if remote_changed {
            bail!("Git has changed flow {key}; pull and resolve the conflict before pushing");
        }
        if previous.is_some_and(|entry| version <= entry.version) {
            // A newer remote draft has been pulled and is awaiting publication.
            continue;
        }
        total_bytes += bytes.len();
        total_bytes -= remote_flow.map_or(0, |file| file.size);
        baseline.insert(
            key,
            Synced {
                digest: local_digest,
                version,
            },
        );
        updates.insert(key, bytes);
    }
    ensure!(
        remote
            .keys()
            .chain(updates.keys())
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            <= bundles::MAX_FLOWS,
        "Git sync supports up to 50 flow files"
    );
    ensure!(
        total_bytes <= bundles::MAX_BYTES,
        "Git flow files exceed 2 MiB"
    );
    Ok((updates, baseline))
}

async fn apply_pull(
    pool: &PgPool,
    claim: &Claim,
    config: Config,
    remote: BTreeMap<Uuid, RemoteFlow>,
    registry: &Registry,
    metadata: &[credentials::Metadata],
) -> Result<()> {
    let mut baseline = config.baseline.0;
    let keys: Vec<_> = remote.keys().chain(baseline.keys()).copied().collect();
    let local = bundles::existing(pool, claim.tenant_id, &keys).await?;
    for key in baseline.keys().copied().collect::<Vec<_>>() {
        if !remote.contains_key(&key) {
            ensure!(
                !local.contains_key(&key),
                "Git deleted flow {key}; local drafts are not deleted by sync"
            );
            baseline.remove(&key);
        }
    }
    let mut changes = Vec::new();
    let mut digests = BTreeMap::new();
    for (key, item) in remote {
        let previous = baseline.get(&key);
        let local_version = local.get(&key).map(|(_, version)| *version);
        if previous.is_some_and(|previous| previous.digest == item.digest)
            && local_version.is_some()
        {
            continue;
        }
        ensure!(
            local_version.is_none() || previous.map(|previous| previous.version) == local_version,
            "Git and the local draft both changed for flow {key}; resolve the conflict before pulling"
        );
        digests.insert(key, item.digest);
        changes.push(item.workflow);
    }
    let imports = bundles::prepare_import(
        changes,
        Some(&config.environment),
        &local,
        metadata,
        registry,
    )?;
    let mut tx = pool.begin().await?;
    let updated = bundles::write(
        &mut tx,
        claim.tenant_id,
        &imports,
        claim.actor_id,
        "Pull from Git",
    )
    .await?;
    let count = updated.len();
    for (key, _, version) in updated {
        baseline.insert(
            key,
            Synced {
                digest: digests.remove(&key).expect("prepared remote file"),
                version,
            },
        );
    }
    if jobs::finish(
        &mut tx,
        claim,
        &format!("Pulled {count} draft(s)"),
        Some(baseline),
    )
    .await?
    {
        tx.commit().await?;
    }
    Ok(())
}
