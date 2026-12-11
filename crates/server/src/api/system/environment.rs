use std::ffi::OsString;

use axum::http::uri::Authority;
use url::Url;

use super::pb::{DeploymentEnvironmentVariable, deployment_environment_variable::Configured};

enum Exposure {
    Plain,
    Endpoint,
    HostPort,
    Secret,
}

use Exposure::{Endpoint, HostPort, Plain, Secret};

// Keep this catalog in sync with the runtime options. Every entry explicitly
// declares how its value may be exposed; never enumerate the process environment.
const VARIABLES: &[(&str, &[(&str, Exposure)])] = &[
    (
        "Server and worker",
        &[
            ("DATABASE_URL", Secret),
            ("RUST_LOG", Plain),
            ("RUSTMATION_CODE_COMPONENT", Plain),
            ("RUSTMATION_ENABLE_SHELL_NODE", Plain),
            ("RUSTMATION_ENABLE_VECTOR_STORE", Plain),
            ("RUSTMATION_PLUGIN_CACHE_CONFIG", Plain),
            ("RUSTMATION_PLUGIN_DIR", Plain),
            ("RUSTMATION_PLUGIN_HTTP_ALLOW", Plain),
            ("RUSTMATION_PLUGIN_MAX_MEMORY_MB", Plain),
            ("RUSTMATION_PLUGIN_MAX_OUTPUT_MB", Plain),
            ("RUSTMATION_PLUGIN_TIMEOUT_MS", Plain),
        ],
    ),
    (
        "Server",
        &[
            ("RUSTMATION_BOOTSTRAP_ADMIN_EMAIL", Plain),
            ("RUSTMATION_BOOTSTRAP_ADMIN_PASSWORD", Secret),
            ("RUSTMATION_CREDENTIALS_PUBLIC_KEY", Plain),
            ("RUSTMATION_DB_MAX_CONNECTIONS", Plain),
            ("RUSTMATION_LISTEN", Plain),
            ("RUSTMATION_MCP_ALLOWED_HOSTS", Plain),
            ("RUSTMATION_OIDC_CLIENT_ID", Plain),
            ("RUSTMATION_OIDC_CLIENT_SECRET", Secret),
            ("RUSTMATION_OIDC_GROUP_CLAIM", Plain),
            ("RUSTMATION_OIDC_GROUP_ROLES", Plain),
            ("RUSTMATION_OIDC_ISSUER", Endpoint),
            ("RUSTMATION_OIDC_LABEL", Plain),
            ("RUSTMATION_OIDC_SCOPES", Plain),
            ("RUSTMATION_OIDC_TENANT", Plain),
            ("RUSTMATION_PLUGIN_SIGNING_KEY", Plain), // Trusted Ed25519 public key.
            ("RUSTMATION_PUBLIC_BASE_URL", Endpoint),
            ("RUSTMATION_PUBLISH_ADMIN_ONLY", Plain),
            ("RUSTMATION_WEBHOOK_MAX_BODY_BYTES", Plain),
        ],
    ),
    (
        "Worker",
        &[
            ("RUSTMATION_CREDENTIALS_PRIVATE_KEY", Secret),
            ("RUSTMATION_CREDENTIALS_PRIVATE_KEY_FILE", Plain),
            ("RUSTMATION_EVENT_FILE_ROOT", Plain),
            ("RUSTMATION_GIT_CA_FILE", Plain),
            ("RUSTMATION_HTTP_DENY_PRIVATE_NETWORKS", Plain),
            ("RUSTMATION_MAX_NODE_OUTPUT_BYTES", Plain),
            ("RUSTMATION_MAX_RUN_ATTEMPTS", Plain),
            ("RUSTMATION_WORKER_CONCURRENCY", Plain),
            ("RUSTMATION_WORKER_PARALLEL_NODE_SLOTS", Plain),
            ("RUSTMATION_WORKER_ID", Plain),
            ("RUSTMATION_WORKER_METRICS_LISTEN", Plain),
            ("RUSTMATION_WORKER_POLL_SECS", Plain),
        ],
    ),
    (
        "PostgreSQL client",
        &[
            ("PGAPPNAME", Plain),
            ("PGDATABASE", Plain),
            ("PGHOST", Plain),
            ("PGHOSTADDR", Plain),
            ("PGOPTIONS", Secret),
            ("PGPASSFILE", Plain),
            ("PGPASSWORD", Secret),
            ("PGPORT", Plain),
            ("PGSSLCERT", Plain),
            ("PGSSLKEY", Secret),
            ("PGSSLMODE", Plain),
            ("PGSSLROOTCERT", Plain),
            ("PGUSER", Plain),
        ],
    ),
    (
        "OpenTelemetry",
        &[
            ("OTEL_BSP_MAX_EXPORT_BATCH_SIZE", Plain),
            ("OTEL_BSP_MAX_QUEUE_SIZE", Plain),
            ("OTEL_BSP_SCHEDULE_DELAY", Plain),
            ("OTEL_EXPORTER_OTLP_COMPRESSION", Plain),
            ("OTEL_EXPORTER_OTLP_ENDPOINT", Endpoint),
            ("OTEL_EXPORTER_OTLP_HEADERS", Secret),
            ("OTEL_EXPORTER_OTLP_INSECURE", Plain),
            ("OTEL_EXPORTER_OTLP_PROTOCOL", Plain),
            ("OTEL_EXPORTER_OTLP_TIMEOUT", Plain),
            ("OTEL_EXPORTER_OTLP_TRACES_COMPRESSION", Plain),
            ("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT", Endpoint),
            ("OTEL_EXPORTER_OTLP_TRACES_HEADERS", Secret),
            ("OTEL_EXPORTER_OTLP_TRACES_INSECURE", Plain),
            ("OTEL_EXPORTER_OTLP_TRACES_PROTOCOL", Plain),
            ("OTEL_EXPORTER_OTLP_TRACES_TIMEOUT", Plain),
            ("OTEL_RESOURCE_ATTRIBUTES", Secret),
            ("OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT", Plain),
            ("OTEL_SPAN_EVENT_COUNT_LIMIT", Plain),
            ("OTEL_SPAN_LINK_COUNT_LIMIT", Plain),
            ("OTEL_TRACES_SAMPLER", Plain),
            ("OTEL_TRACES_SAMPLER_ARG", Plain),
        ],
    ),
    (
        "MCP bridge",
        &[
            ("RUSTMATION_API_TOKEN", Secret),
            ("RUSTMATION_MCP_URL", Endpoint),
        ],
    ),
    (
        "User management CLI",
        &[("RUSTMATION_USER_PASSWORD", Secret)],
    ),
    (
        "Admin UI",
        &[
            ("RUSTMATION_API", Endpoint),
            ("RUSTMATION_API_UPSTREAM", HostPort),
            ("VITE_API_BASE_URL", Endpoint),
        ],
    ),
    (
        "Docker Compose",
        &[("RUSTMATION_PLUGIN_HOST_DIRECTORY", Plain)],
    ),
];

pub(super) fn list(
    read_env: impl Fn(&str) -> Option<OsString>,
) -> Vec<DeploymentEnvironmentVariable> {
    let mut variables: Vec<_> = VARIABLES
        .iter()
        .flat_map(|(component, entries)| {
            entries
                .iter()
                .map(|(name, exposure)| DeploymentEnvironmentVariable {
                    name: (*name).into(),
                    component: (*component).into(),
                    configured: read_env(name).map(|value| exposure.configured(value)),
                })
        })
        .collect();
    variables.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    variables
}

impl Exposure {
    fn configured(&self, value: OsString) -> Configured {
        let Ok(value) = value.into_string() else {
            return Configured::Masked(());
        };
        if value.is_empty() {
            return Configured::Value(value);
        }
        let visible = match self {
            Self::Plain => true,
            Self::Secret => false,
            Self::HostPort => value
                .parse::<Authority>()
                .is_ok_and(|host| !host.as_str().contains('@')),
            Self::Endpoint => Url::parse(&value).is_ok_and(|url| {
                matches!(url.scheme(), "http" | "https")
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
            }),
        };
        if visible {
            Configured::Value(value)
        } else {
            Configured::Masked(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_known_settings_and_masks_secrets_before_serialization() {
        let variables = list(|name| {
            let value = match name {
                "DATABASE_URL" => "postgres://user:password@db/rustmation",
                "RUSTMATION_BOOTSTRAP_ADMIN_PASSWORD" => "bootstrap-password",
                "RUSTMATION_OIDC_CLIENT_SECRET" => "oauth-secret",
                "RUSTMATION_CREDENTIALS_PRIVATE_KEY" => "private-key",
                "RUSTMATION_API_TOKEN" => "api-token",
                "OTEL_EXPORTER_OTLP_HEADERS" => "authorization=trace-token",
                "RUSTMATION_OIDC_ISSUER" => "https://id.example.test/realms/main",
                "RUSTMATION_PUBLIC_BASE_URL" => "https://user:password@example.test",
                "OTEL_EXPORTER_OTLP_ENDPOINT" => "https://collector.example.test?key=trace-token",
                "RUSTMATION_API_UPSTREAM" => "user:password@server:8080",
                "RUSTMATION_WORKER_CONCURRENCY" => "8",
                "RUSTMATION_PLUGIN_DIR" => "",
                "UNRELATED_TOKEN" => panic!("read an unrelated environment variable"),
                _ => return None,
            };
            Some(value.into())
        });
        let configured = |name| {
            &variables
                .iter()
                .find(|var| var.name == name)
                .unwrap()
                .configured
        };

        for name in [
            "DATABASE_URL",
            "RUSTMATION_BOOTSTRAP_ADMIN_PASSWORD",
            "RUSTMATION_OIDC_CLIENT_SECRET",
            "RUSTMATION_CREDENTIALS_PRIVATE_KEY",
            "RUSTMATION_API_TOKEN",
            "OTEL_EXPORTER_OTLP_HEADERS",
            "RUSTMATION_PUBLIC_BASE_URL",
            "OTEL_EXPORTER_OTLP_ENDPOINT",
            "RUSTMATION_API_UPSTREAM",
        ] {
            assert_eq!(configured(name), &Some(Configured::Masked(())), "{name}");
        }
        assert_eq!(
            configured("RUSTMATION_OIDC_ISSUER"),
            &Some(Configured::Value(
                "https://id.example.test/realms/main".into()
            ))
        );
        assert_eq!(
            configured("RUSTMATION_WORKER_CONCURRENCY"),
            &Some(Configured::Value("8".into()))
        );
        assert_eq!(
            configured("RUSTMATION_PLUGIN_DIR"),
            &Some(Configured::Value(String::new()))
        );
        assert_eq!(configured("RUSTMATION_WORKER_ID"), &None);
        assert!(variables.windows(2).all(|pair| pair[0].name < pair[1].name));
    }
}
