mod binary;
mod brokers;
mod csv;
mod database;
pub mod events;
mod http;
mod imap;
mod kv;
mod mqtt;
mod rss;
mod s3;
mod sftp;
mod smtp;
mod ssh_command;

pub use binary::PostgresBinaryStore;
pub use database::browse as browse_database;
pub use ssh_command::SshCommands;

use std::time::Duration;
use wormation_credentials::Resolved;
use wormation_nodes::{NodeContext, NodeError, Registry};

const TIMEOUT: Duration = Duration::from_secs(30);

fn field<'a>(credential: &'a Resolved, name: &str) -> Result<&'a str, String> {
    credential
        .public
        .get(name)
        .filter(|value| !value.is_empty())
        .map(String::as_str)
        .ok_or_else(|| format!("credential is missing `{name}`"))
}

fn port(credential: &Resolved, default: u16) -> Result<u16, String> {
    credential
        .public
        .get("port")
        .filter(|value| !value.is_empty())
        .map_or(Ok(default), |value| {
            value
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| "invalid credential port".into())
        })
}

fn tls(credential: &Resolved) -> Result<bool, String> {
    match credential.public.get("tls").map(String::as_str) {
        None | Some("" | "verify-full") => Ok(true),
        Some("disable") => Ok(false),
        Some(_) => Err("choose verify-full or disable for TLS".into()),
    }
}

async fn credential(ctx: &NodeContext<'_>, kind: &str) -> Result<Resolved, NodeError> {
    let id = ctx.config["credential"]
        .as_str()
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| NodeError::Config("select a valid credential".into()))?;
    let credential = ctx
        .credentials
        .resolve(id)
        .await
        .map_err(|error| NodeError::Execution(error.to_string()))?;
    if credential.kind != kind {
        return Err(NodeError::Config(format!("select a {kind} credential")));
    }
    Ok(credential)
}

pub fn register(registry: &mut Registry, pool: wormation_db::PgPool, ssh_commands: SshCommands) {
    http::register(registry);
    database::register(registry);
    brokers::register(registry);
    events::register(registry);
    kv::register(registry);
    rss::register(registry);
    smtp::register(registry);
    imap::register(registry, pool.clone());
    csv::register(registry, pool.clone());
    s3::register(registry, pool.clone());
    sftp::register(registry, pool);
    ssh_commands.register(registry);
}

pub enum ConnectionTest {
    Passed,
    UntrustedSftpHostKey(String),
}

pub async fn test_credential(credential: &Resolved) -> Option<Result<ConnectionTest, String>> {
    let result = match credential.kind.as_str() {
        "postgres" | "mysql" => database::test(credential).await,
        "redis" => kv::test(credential).await,
        "smtp" => smtp::test(credential).await,
        "s3" => s3::test(credential).await,
        "sftp" => return Some(sftp::test(credential).await),
        "imap" => imap::test(credential).await,
        "kafka" => brokers::test_kafka(credential).await,
        "mqtt" => mqtt::test(credential).await,
        _ => return None,
    };
    Some(result.map(|()| ConnectionTest::Passed))
}

fn tls_client() -> std::sync::Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    std::sync::Arc::new(
        rustls::ClientConfig::builder_with_provider(
            rustls::crypto::aws_lc_rs::default_provider().into(),
        )
        .with_safe_default_protocol_versions()
        .expect("default TLS protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth(),
    )
}
