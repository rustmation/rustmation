//! Tenant packages are immutable. The editor saves the qualified kind rather
//! than a floating version, so the worker can resolve it from a run snapshot.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, ensure};
use ed25519_dalek::{Signature, VerifyingKey};
use rustmation_db::{PgPool, Uuid, plugins};
use rustmation_nodes::{CredentialField, HTTP_CREDENTIALS, HttpOptions, Node, Registry};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{Compiled, ComponentNode, Limits, Runtime, valid_identifier};

const PREFIX: &str = "tenantpkg.";
const MAX_UPLOAD_BYTES: usize = 24 * 1024 * 1024;
const CACHE_ENTRIES: usize = 16;
const CREDENTIAL_FIELDS: &[CredentialField] = &[CredentialField {
    field: "credential",
    types: HTTP_CREDENTIALS,
    required: false,
}];

type Fingerprint = [u8; 32];
type Loaded = (Arc<Runtime>, Arc<Compiled>);

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub kinds: BTreeSet<String>,
    #[serde(default)]
    pub hosts: BTreeSet<String>,
    #[serde(default)]
    pub http_credential: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

pub struct Prepared {
    pub manifest: Manifest,
    pub digest: Fingerprint,
    pub qualified_kinds: Vec<String>,
}

impl Manifest {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.id.len() <= 64 && valid_identifier(&self.id),
            "invalid plugin package id"
        );
        ensure!(self.version.len() <= 64, "plugin version is too long");
        semver::Version::parse(&self.version).context("use a semantic version such as 1.0.0")?;
        ensure!(
            (1..=64).contains(&self.kinds.len()) && self.kinds.iter().all(|kind| kind.len() <= 100),
            "declare 1 to 64 plugin node kinds"
        );
        ensure!(
            self.hosts.len() <= 32,
            "plugin may request up to 32 HTTP hosts"
        );
        for host in &self.hosts {
            let url = reqwest::Url::parse(&format!("https://{host}"));
            ensure!(
                !host.contains('*')
                    && host.len() <= 253
                    && url.is_ok_and(|url| url.host_str() == Some(host)),
                "use an exact host name without a path, wildcard or port"
            );
        }
        ensure!(
            !self.http_credential || !self.hosts.is_empty(),
            "HTTP credentials require at least one requested host"
        );
        Ok(())
    }

    fn verify(&mut self, digest: Fingerprint) -> Result<()> {
        let signature = self.signature.take();
        let trusted = std::env::var("RUSTMATION_PLUGIN_SIGNING_KEY")
            .ok()
            .filter(|key| !key.is_empty());
        match (trusted, signature) {
            (Some(trusted), Some(signature)) => {
                let trusted: [u8; 32] = hex::decode(trusted)?
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("expected a 32-byte Ed25519 public key"))?;
                let signature = Signature::from_slice(&hex::decode(signature)?)?;
                VerifyingKey::from_bytes(&trusted)?
                    .verify_strict(&self.signing_message(digest)?, &signature)
                    .context("plugin signature is invalid")
            }
            (Some(_), None) => anyhow::bail!("this installation requires a signed plugin"),
            (None, Some(_)) => anyhow::bail!("no plugin signing key is trusted"),
            (None, None) => Ok(()),
        }
    }

    pub(crate) fn signing_message(&self, digest: Fingerprint) -> Result<Vec<u8>> {
        let mut signed = b"rustmation-plugin-v1\0".to_vec();
        signed.extend_from_slice(&serde_json::to_vec(self)?);
        signed.extend_from_slice(&digest);
        Ok(signed)
    }
}

pub fn is_qualified(kind: &str) -> bool {
    kind.starts_with(PREFIX)
}

fn qualify(package: &str, version: &str, digest: &[u8], kind: &str) -> String {
    format!("{PREFIX}{package}.{kind}@{version}:{}", hex::encode(digest))
}

#[derive(Clone)]
pub struct Catalog {
    cache: Arc<Mutex<Cache>>,
    compiler: Arc<tokio::sync::Semaphore>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            cache: Arc::new(Mutex::new(Cache::default())),
            compiler: Arc::new(tokio::sync::Semaphore::new(1)),
        }
    }
}

#[derive(Default)]
struct Cache {
    runtime: Option<Arc<Runtime>>,
    compiled: VecDeque<(Fingerprint, Arc<Compiled>)>,
}

impl Catalog {
    /// Validates syntax, signature and exported kind names before a package is stored.
    pub async fn prepare(&self, mut manifest: Manifest, bytes: Arc<[u8]>) -> Result<Prepared> {
        manifest.validate()?;
        ensure!(
            !bytes.is_empty() && bytes.len() <= MAX_UPLOAD_BYTES,
            "component upload must be 1 byte to 24 MiB"
        );
        let digest = Sha256::digest(&bytes).into();
        manifest.verify(digest)?;
        let (_, compiled) = self.compile(digest, bytes).await?;
        let kinds = compiled
            .descriptors
            .iter()
            .map(|descriptor| descriptor.kind.as_ref())
            .collect::<BTreeSet<_>>();
        ensure!(
            kinds == manifest.kinds.iter().map(String::as_str).collect(),
            "manifest kinds do not match the component exports"
        );
        let qualified_kinds = kinds
            .into_iter()
            .map(|kind| qualify(&manifest.id, &manifest.version, &digest, kind))
            .collect();
        Ok(Prepared {
            manifest,
            digest,
            qualified_kinds,
        })
    }

    fn cached(&self, digest: Fingerprint) -> Result<Option<Loaded>> {
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| anyhow::anyhow!("plugin cache poisoned"))?;
        Ok(touch(&mut cache, digest))
    }

    async fn compile(&self, digest: Fingerprint, bytes: Arc<[u8]>) -> Result<Loaded> {
        if let Some(compiled) = self.cached(digest)? {
            return Ok(compiled);
        }
        let permit = self.compiler.clone().acquire_owned().await?;
        if let Some(compiled) = self.cached(digest)? {
            return Ok(compiled);
        }
        let catalog = self.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let runtime = {
                let mut cache = catalog
                    .cache
                    .lock()
                    .map_err(|_| anyhow::anyhow!("plugin cache poisoned"))?;
                match &cache.runtime {
                    Some(runtime) => runtime.clone(),
                    None => {
                        let runtime = Runtime::new(
                            Limits::default(),
                            HttpOptions {
                                deny_private_networks: true,
                            },
                            None,
                        )?;
                        cache.runtime = Some(runtime.clone());
                        runtime
                    }
                }
            };
            let compiled = Arc::new(runtime.compile(&bytes)?);
            let mut cache = catalog
                .cache
                .lock()
                .map_err(|_| anyhow::anyhow!("plugin cache poisoned"))?;
            if cache.compiled.len() >= CACHE_ENTRIES {
                cache.compiled.pop_front();
            }
            cache.compiled.push_back((digest, compiled.clone()));
            Ok((runtime, compiled))
        })
        .await
        .context("plugin compiler stopped")?
    }

    /// Snapshot of enabled plugins scoped to this tenant. Grant checks always
    /// read the current database rows, even when code is in the compiler cache.
    pub async fn registry(
        &self,
        pool: &PgPool,
        tenant: Uuid,
        base: &Registry,
        only: Option<&HashSet<&str>>,
    ) -> Result<Registry> {
        let mut registry = base.clone();
        if only.is_some_and(|kinds| !kinds.iter().any(|kind| is_qualified(kind))) {
            return Ok(registry);
        }
        for version in plugins::list(pool, tenant).await? {
            if !version.enabled
                || only.is_some_and(|only| {
                    !version
                        .kinds
                        .iter()
                        .any(|kind| only.contains(kind.as_str()))
                })
            {
                continue;
            }
            let digest: Fingerprint = version
                .digest
                .as_slice()
                .try_into()
                .context("invalid stored plugin digest")?;
            let (runtime, compiled) = match self.cached(digest)? {
                Some(cached) => cached,
                None => {
                    let Some(bytes) = plugins::component(
                        pool,
                        tenant,
                        &version.package,
                        &version.version,
                        &digest,
                    )
                    .await?
                    else {
                        continue;
                    };
                    self.compile(digest, bytes.into()).await?
                }
            };
            let hosts = Arc::new(version.approved_hosts.into_iter().collect::<HashSet<_>>());
            let nodes = compiled.descriptors.iter().map(|descriptor| {
                let guest_kind = descriptor.kind.to_string();
                let mut descriptor = descriptor.clone();
                descriptor.kind = qualify(&version.package, &version.version, &digest, &guest_kind).into();
                descriptor.display_name = format!("{} · {}", descriptor.display_name, version.version).into();
                if version.allow_credential {
                    descriptor.credentials = CREDENTIAL_FIELDS;
                    if let Some(fields) = descriptor.config_schema["fields"].as_array_mut() {
                        fields.retain(|field| field["name"] != "credential");
                        fields.push(json!({"name":"credential","label":"HTTP credential","type":"credential"}));
                    }
                }
                Arc::new(ComponentNode {
                    guest_kind, descriptor, component: compiled.instance.clone(), runtime: runtime.clone(),
                    hosts: hosts.clone(), credential: version.allow_credential,
                }) as Arc<dyn Node>
            }).collect();
            registry.register_all(nodes).map_err(anyhow::Error::msg)?;
        }
        Ok(registry)
    }
}

fn touch(cache: &mut Cache, digest: Fingerprint) -> Option<Loaded> {
    let runtime = cache.runtime.as_ref()?.clone();
    let index = cache
        .compiled
        .iter()
        .position(|(existing, _)| *existing == digest)?;
    let entry = cache.compiled.remove(index)?;
    let compiled = entry.1.clone();
    cache.compiled.push_back(entry);
    Some((runtime, compiled))
}
