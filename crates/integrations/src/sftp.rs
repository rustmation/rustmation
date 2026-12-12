use std::sync::Arc;

use async_trait::async_trait;
use futures_util::TryStreamExt;
use russh::{
    Preferred, client,
    keys::{Algorithm, HashAlg, PublicKeyOrCertificate},
};
use russh_sftp::client::SftpSession;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;
use wormation_credentials::Resolved;
use wormation_db::{PgPool, Uuid, binary};
use wormation_expr::render_string;
use wormation_nodes::{
    CredentialField, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems, Registry,
};

struct Sftp(PgPool);

pub(super) enum HostKey {
    Pinned(String),
    Discover,
}

#[derive(Debug)]
pub(super) enum ConnectError {
    UntrustedHostKey(String),
    Failed(String),
}

impl From<russh::Error> for ConnectError {
    fn from(error: russh::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

impl ConnectError {
    fn message(self) -> String {
        match self {
            Self::UntrustedHostKey(_) => "SFTP server host key is untrusted".into(),
            Self::Failed(message) => message,
        }
    }
}

impl client::Handler for HostKey {
    type Error = ConnectError;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        match self {
            Self::Pinned(expected) if *expected == fingerprint => Ok(true),
            Self::Pinned(_) => Err(ConnectError::Failed(
                "SFTP server host key does not match the saved fingerprint".into(),
            )),
            // End the SSH connection during key exchange, before user authentication.
            Self::Discover => Err(ConnectError::UntrustedHostKey(fingerprint)),
        }
    }
}

pub fn register(registry: &mut Registry, pool: PgPool) {
    registry.register(Arc::new(Sftp(pool)));
}

async fn open_ssh(
    credential: &Resolved,
    host_key: HostKey,
) -> Result<client::Handle<HostKey>, ConnectError> {
    let host = super::field(credential, "host").map_err(ConnectError::Failed)?;
    let port = super::port(credential, 22).map_err(ConnectError::Failed)?;
    let mut preferred = Preferred::default();
    // RSA host keys are supported with SHA-2; exclude the legacy SHA-1 signature.
    preferred
        .key
        .to_mut()
        .retain(|key| !matches!(key, Algorithm::Rsa { hash: None }));
    let config = Arc::new(client::Config {
        inactivity_timeout: Some(super::TIMEOUT),
        preferred,
        ..Default::default()
    });
    client::connect(config, (host, port), host_key).await
}

pub(super) async fn authenticate_pinned(
    credential: &Resolved,
) -> Result<client::Handle<HostKey>, String> {
    let fingerprint = super::field(credential, "fingerprint")
        .map_err(|_| "SFTP host key is not trusted yet; test the credential to approve it")?;
    let user = super::field(credential, "username")?;
    let password = credential
        .secrets
        .get("password")
        .ok_or("missing SFTP password")?;
    let mut ssh = open_ssh(credential, HostKey::Pinned(fingerprint.into()))
        .await
        .map_err(ConnectError::message)?;
    let auth = ssh
        .authenticate_password(user, password)
        .await
        .map_err(|error| error.to_string())?;
    if !auth.success() {
        return Err("SFTP authentication failed".into());
    }
    Ok(ssh)
}

async fn connect(credential: &Resolved) -> Result<(client::Handle<HostKey>, SftpSession), String> {
    tokio::time::timeout(super::TIMEOUT, async {
        let ssh = authenticate_pinned(credential).await?;
        let channel = ssh
            .channel_open_session()
            .await
            .map_err(|error| error.to_string())?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|error| error.to_string())?;
        let sftp = SftpSession::new(channel.into_stream())
            .await
            .map_err(|error| error.to_string())?;
        Ok((ssh, sftp))
    })
    .await
    .map_err(|_| "SFTP connection timed out")?
}

pub async fn test(credential: &Resolved) -> Result<super::ConnectionTest, String> {
    if super::field(credential, "fingerprint").is_err() {
        let result = tokio::time::timeout(super::TIMEOUT, open_ssh(credential, HostKey::Discover))
            .await
            .map_err(|_| "SFTP connection timed out")?;
        return match result {
            Err(ConnectError::UntrustedHostKey(fingerprint)) => {
                Ok(super::ConnectionTest::UntrustedSftpHostKey(fingerprint))
            }
            Err(error) => Err(error.message()),
            Ok(_) => Err("SFTP server did not present a host key".into()),
        };
    }
    let (_ssh, session) = connect(credential).await?;
    session
        .canonicalize(".")
        .await
        .map_err(|error| error.to_string())?;
    Ok(super::ConnectionTest::Passed)
}

async fn upload(
    pool: &PgPool,
    session: &SftpSession,
    tenant: Uuid,
    id: Uuid,
    path: &str,
) -> Result<i64, String> {
    let size = binary::size(pool, tenant, id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or("binary object not found")?;
    let temporary = format!("{path}.wormation-{}", Uuid::new_v4());
    let result = async {
        let mut file = session
            .create(temporary.as_str())
            .await
            .map_err(|error| error.to_string())?;
        let mut source = binary::chunks(pool, tenant, id);
        let mut copied = 0i64;
        while let Some(bytes) = source.try_next().await.map_err(|error| error.to_string())? {
            copied += bytes.len() as i64;
            file.write_all(&bytes)
                .await
                .map_err(|error| error.to_string())?;
        }
        if copied != size {
            return Err("binary object disappeared during transfer".into());
        }
        file.close().await.map_err(|error| error.to_string())?;
        session
            .rename(temporary.as_str(), path)
            .await
            .map_err(|error| error.to_string())?;
        Ok(size)
    }
    .await;
    if result.is_err() {
        let _ = session.remove_file(temporary.as_str()).await;
    }
    result
}

#[async_trait]
impl Node for Sftp {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            kind: "integration.sftp".into(),
            display_name: "SFTP".into(),
            category: "Integrations".into(),
            description: "Transfer files over SSH using a pinned host key and binary references."
                .into(),
            icon: "folder-lock".into(),
            inputs: vec!["main".into()],
            outputs: vec!["main".into()],
            dynamic_outputs: false,
            trigger: false,
            config_schema: json!({"fields":[
                {"name":"credential","label":"SFTP credential","type":"credential","required":true},
                {"name":"operation","label":"Operation","type":"select","default":"download",
                 "options":[{"value":"download","label":"Download"},{"value":"upload","label":"Upload"},{"value":"delete","label":"Delete"}]},
                {"name":"path","label":"Remote path","type":"string","expression":true,"required":true},
                {"name":"binaryId","label":"Binary object ID","type":"string","expression":true,"default":"{{ $json.binary.id }}",
                 "showIf":{"field":"operation","values":["upload"]}}
            ]}),
            credentials: &[CredentialField {
                field: "credential",
                types: &["sftp"],
                required: true,
            }],
        }
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let tenant = ctx
            .run
            .tenant_id
            .ok_or_else(|| NodeError::Execution("tenant required".into()))?;
        let run = ctx
            .run
            .run_id
            .parse()
            .map_err(|_| NodeError::Execution("execution ID required".into()))?;
        let credential = super::credential(&ctx, "sftp").await?;
        let (_ssh, session) = connect(&credential)
            .await
            .map_err(|error| NodeError::Execution(credential.secrets.redact(&error)))?;
        let path = ctx.config["path"]
            .as_str()
            .ok_or_else(|| NodeError::Config("remote path required".into()))?;
        let operation = ctx.config["operation"].as_str().unwrap_or("download");
        let reference = ctx.config["binaryId"]
            .as_str()
            .unwrap_or("{{ $json.binary.id }}");
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut output = Vec::new();
        let mut errors = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let scope = scope.item(item, &items, index);
            let result: Result<Value, String> = async {
                let path = render_string(path, &scope).map_err(|error| error.to_string())?;
                if path.is_empty() || path.len() > 4096 || path.contains('\0') {
                    return Err("remote path must have 1 to 4096 bytes without a NUL".into());
                }
                match operation {
                    "download" => {
                        let file = session
                            .open(path.as_str())
                            .await
                            .map_err(|error| error.to_string())?;
                        let source = ReaderStream::with_capacity(file, 64 * 1024)
                            .map_err(|error| error.to_string());
                        let saved = binary::write(&self.0, tenant, run, source)
                            .await
                            .map_err(|error| error.to_string())?;
                        Ok(json!({"path": path, "binary": saved}))
                    }
                    "upload" => {
                        let reference =
                            render_string(reference, &scope).map_err(|error| error.to_string())?;
                        let id = reference
                            .parse()
                            .map_err(|_| "binary object reference is invalid")?;
                        let size = upload(&self.0, &session, tenant, id, &path).await?;
                        Ok(json!({"path":path, "size":size}))
                    }
                    "delete" => {
                        session
                            .remove_file(path.as_str())
                            .await
                            .map_err(|error| error.to_string())?;
                        Ok(json!({"path":path, "deleted":true}))
                    }
                    _ => Err("select an SFTP operation".into()),
                }
            }
            .await;
            match result {
                Ok(item) => output.push(item),
                Err(error) => {
                    ctx.item_error(&mut errors, index, item, credential.secrets.redact(&error))?
                }
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([("main".into(), output)]),
            errors,
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };

    use russh::{
        keys::{PrivateKey, ssh_key::private::Ed25519Keypair},
        server,
    };
    use tokio::net::TcpListener;
    use wormation_credentials::SecretFields;

    use super::*;

    struct PasswordCounter(Arc<AtomicUsize>);

    impl server::Handler for PasswordCounter {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(server::Auth::reject())
        }
    }

    #[tokio::test]
    async fn only_a_matching_host_key_allows_password_authentication() {
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
        assert_password_auth_requires_a_matching_host_key(key).await;
    }

    #[tokio::test]
    async fn rsa_sha2_host_keys_can_be_discovered_and_pinned() {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Rsa { hash: None }).unwrap();
        assert_password_auth_requires_a_matching_host_key(key).await;
    }

    async fn assert_password_auth_requires_a_matching_host_key(key: PrivateKey) {
        let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let config = Arc::new(server::Config {
            keys: vec![key],
            auth_rejection_time: Duration::ZERO,
            ..Default::default()
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut credential = Resolved {
            kind: "sftp".into(),
            public: BTreeMap::from([
                ("host".into(), "127.0.0.1".into()),
                (
                    "port".into(),
                    listener.local_addr().unwrap().port().to_string(),
                ),
                ("username".into(), "test".into()),
            ]),
            secrets: SecretFields::from_strings(BTreeMap::from([(
                "password".into(),
                "fixture".into(),
            )])),
        };
        let attempts = Arc::new(AtomicUsize::new(0));
        let server_attempts = attempts.clone();
        let server = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                server::run_stream(
                    config.clone(),
                    stream,
                    PasswordCounter(server_attempts.clone()),
                )
                .await
                .unwrap();
            }
        });

        assert!(super::connect(&credential).await.is_err());
        assert!(matches!(
            test(&credential).await,
            Ok(crate::ConnectionTest::UntrustedSftpHostKey(observed)) if observed == fingerprint
        ));
        assert_eq!(attempts.load(Ordering::SeqCst), 0);

        credential
            .public
            .insert("fingerprint".into(), "SHA256:other".into());
        assert!(matches!(
            test(&credential).await,
            Err(error) if error.contains("does not match the saved fingerprint")
        ));
        assert_eq!(attempts.load(Ordering::SeqCst), 0);

        credential.public.insert("fingerprint".into(), fingerprint);
        assert!(
            matches!(test(&credential).await, Err(error) if error == "SFTP authentication failed")
        );
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
        server.abort();
    }
}
