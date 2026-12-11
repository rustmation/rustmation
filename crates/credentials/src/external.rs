//! Deployment-owned provider connections. Tenant requests carry aliases only.

use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use aws_config::{BehaviorVersion, sts::AssumeRoleProvider};
use aws_sdk_secretsmanager::{
    Client as AwsClient,
    config::{Region, timeout::TimeoutConfig},
    error::ProvideErrorMetadata,
};
use reqwest::{Client, StatusCode, Url, header::HeaderValue};
use serde::Deserialize;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::{ExternalFields, ResolveError, SecretFields};
use uuid::Uuid;

const TIMEOUT: Duration = Duration::from_secs(8);
const MAX_RESPONSE: usize = 256 * 1024;
const MAX_FIELD: usize = 16 * 1024;

#[derive(Default)]
pub struct Store(BTreeMap<Uuid, Tenant>);

struct Tenant {
    providers: BTreeMap<String, Provider>,
    references: BTreeMap<String, Reference>,
}

enum Provider {
    Vault {
        http: Client,
        origin: Url,
        mount: String,
        token_file: PathBuf,
    },
    Aws(AwsClient),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TenantConfig {
    providers: BTreeMap<String, ProviderConfig>,
    references: BTreeMap<String, Reference>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum ProviderConfig {
    VaultKv2 {
        origin: String,
        mount: String,
        token_file: PathBuf,
    },
    AwsSecretsManager {
        region: String,
        role_arn: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    provider: String,
    path: String,
    key: String,
}

impl Store {
    pub async fn from_file(path: Option<&std::path::Path>) -> Result<Self, ResolveError> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        let text = tokio::fs::read(path)
            .await
            .map_err(|_| ResolveError::ExternalUnavailable)?;
        let configs: BTreeMap<Uuid, TenantConfig> =
            serde_json::from_slice(&text).map_err(|_| ResolveError::ExternalInvalid)?;
        let mut tenants = BTreeMap::new();
        for (tenant, config) in configs {
            let mut providers = BTreeMap::new();
            for (name, spec) in config.providers {
                providers.insert(name, Provider::new(spec).await?);
            }
            for reference in config.references.values() {
                let provider = providers
                    .get(&reference.provider)
                    .ok_or(ResolveError::ExternalInvalid)?;
                if reference.key.is_empty()
                    || reference.key.len() > 200
                    || !provider.allows(&reference.path)
                {
                    return Err(ResolveError::ExternalInvalid);
                }
            }
            tenants.insert(
                tenant,
                Tenant {
                    providers,
                    references: config.references,
                },
            );
        }
        Ok(Self(tenants))
    }

    pub async fn resolve(
        &self,
        tenant: Uuid,
        refs: &ExternalFields,
    ) -> Result<SecretFields, ResolveError> {
        // Validate every alias before sending any request.
        let config = self.0.get(&tenant).ok_or(ResolveError::ExternalDenied)?;
        let mut requested = BTreeMap::<_, Vec<_>>::new();
        for (field, alias) in refs {
            let reference = config
                .references
                .get(alias)
                .ok_or(ResolveError::ExternalDenied)?;
            requested
                .entry((&reference.provider, &reference.path))
                .or_default()
                .push((field, &reference.key));
        }
        let mut resolved = SecretFields::default();
        for ((provider, path), fields) in requested {
            let data = config.providers[provider].read(path).await?;
            for (field, key) in fields {
                let value = data
                    .get(key)
                    .filter(|value| !value.is_empty() && value.len() <= MAX_FIELD)
                    .ok_or(ResolveError::ExternalInvalid)?;
                resolved.insert(field.clone(), value);
            }
        }
        Ok(resolved)
    }
}

impl Provider {
    async fn new(config: ProviderConfig) -> Result<Self, ResolveError> {
        match config {
            ProviderConfig::VaultKv2 {
                origin,
                mount,
                token_file,
            } => {
                let origin = Url::parse(&origin).map_err(|_| ResolveError::ExternalInvalid)?;
                let loopback = origin
                    .host_str()
                    .is_some_and(|host| matches!(host, "localhost" | "127.0.0.1" | "[::1]"));
                if (origin.scheme() != "https" && !(loopback && origin.scheme() == "http"))
                    || origin.host().is_none()
                    || !origin.username().is_empty()
                    || origin.password().is_some()
                    || origin.path() != "/"
                    || origin.query().is_some()
                    || origin.fragment().is_some()
                    || !vault_path(&mount)
                    || !token_file.is_absolute()
                {
                    return Err(ResolveError::ExternalInvalid);
                }
                let http = Client::builder()
                    .timeout(TIMEOUT)
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .build()
                    .map_err(|_| ResolveError::ExternalUnavailable)?;
                Ok(Self::Vault {
                    http,
                    origin,
                    mount,
                    token_file,
                })
            }
            ProviderConfig::AwsSecretsManager { region, role_arn } => {
                let config = aws_config::defaults(BehaviorVersion::latest())
                    .region(Region::new(region))
                    .timeout_config(TimeoutConfig::builder().operation_timeout(TIMEOUT).build())
                    .load()
                    .await;
                let mut builder = aws_sdk_secretsmanager::config::Builder::from(&config);
                if let Some(role) = role_arn {
                    let provider = AssumeRoleProvider::builder(role)
                        .session_name("rustmation-worker")
                        .configure(&config)
                        .build()
                        .await;
                    builder = builder.credentials_provider(provider);
                }
                Ok(Self::Aws(AwsClient::from_conf(builder.build())))
            }
        }
    }

    fn allows(&self, path: &str) -> bool {
        match self {
            Self::Vault { .. } => vault_path(path),
            Self::Aws(_) => {
                path.len() <= 2048
                    && path.starts_with("arn:")
                    && path.contains(":secretsmanager:")
                    && path.contains(":secret:")
                    && path
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_/:+=.@".contains(&c))
            }
        }
    }

    async fn read(&self, path: &str) -> Result<SecretFields, ResolveError> {
        match self {
            Self::Vault {
                http,
                origin,
                mount,
                token_file,
            } => {
                let token = Zeroizing::new(
                    tokio::fs::read_to_string(token_file)
                        .await
                        .map_err(|_| ResolveError::ExternalUnavailable)?,
                );
                if token.trim().is_empty() {
                    return Err(ResolveError::ExternalDenied);
                }
                let mut header = HeaderValue::from_str(token.trim())
                    .map_err(|_| ResolveError::ExternalInvalid)?;
                header.set_sensitive(true);
                let mut url = origin.clone();
                url.path_segments_mut()
                    .map_err(|_| ResolveError::ExternalInvalid)?
                    .pop_if_empty()
                    .push("v1")
                    .extend(mount.split('/'))
                    .push("data")
                    .extend(path.split('/'));
                let mut response = http
                    .get(url)
                    .header("x-vault-token", header)
                    .send()
                    .await
                    .map_err(|_| ResolveError::ExternalUnavailable)?;
                match response.status() {
                    StatusCode::OK => {}
                    StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => {
                        return Err(ResolveError::ExternalDenied);
                    }
                    _ => return Err(ResolveError::ExternalUnavailable),
                }
                let mut bytes = Zeroizing::new(Vec::new());
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|_| ResolveError::ExternalUnavailable)?
                {
                    if bytes.len() + chunk.len() > MAX_RESPONSE {
                        return Err(ResolveError::ExternalInvalid);
                    }
                    bytes.extend_from_slice(&chunk);
                }
                let mut payload: Value =
                    serde_json::from_slice(&bytes).map_err(|_| ResolveError::ExternalInvalid)?;
                parse_fields(payload.pointer_mut("/data/data").map(Value::take))
            }
            Self::Aws(client) => {
                let response = client
                    .get_secret_value()
                    .secret_id(path)
                    .send()
                    .await
                    .map_err(|error| {
                        match error
                            .as_service_error()
                            .and_then(ProvideErrorMetadata::code)
                        {
                            Some(
                                "AccessDeniedException"
                                | "ResourceNotFoundException"
                                | "DecryptionFailure",
                            ) => ResolveError::ExternalDenied,
                            _ => ResolveError::ExternalUnavailable,
                        }
                    })?;
                let data = response
                    .secret_string()
                    .filter(|value| value.len() <= MAX_RESPONSE)
                    .ok_or(ResolveError::ExternalInvalid)?;
                let payload =
                    serde_json::from_str(data).map_err(|_| ResolveError::ExternalInvalid)?;
                parse_fields(Some(payload))
            }
        }
    }
}

fn parse_fields(payload: Option<Value>) -> Result<SecretFields, ResolveError> {
    let Some(Value::Object(fields)) = payload else {
        return Err(ResolveError::ExternalInvalid);
    };
    Ok(SecretFields::from_strings(
        fields
            .into_iter()
            .filter_map(|(name, value)| {
                if let Value::String(value) = value {
                    Some((name, value))
                } else {
                    None
                }
            })
            .collect(),
    ))
}

fn vault_path(path: &str) -> bool {
    path.len() <= 1024
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        })
}
