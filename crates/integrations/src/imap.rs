mod fetch;
mod mutate;
mod read_limit;

use async_imap::{Client, Session};
use futures_util::TryStreamExt;
use read_limit::ReadLimit;
use rustmation_credentials::Resolved;
use rustmation_db::event_triggers::Event;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_rustls::{TlsConnector, client::TlsStream};

pub use fetch::register;

type MailSession = Session<ReadLimit<TlsStream<TcpStream>>>;

async fn connect(credential: &Resolved) -> Result<MailSession, String> {
    let host = super::field(credential, "host")?;
    let port = super::port(credential, 993)?;
    let user = super::field(credential, "username")?;
    let password = credential
        .secrets
        .get("password")
        .ok_or("missing IMAP password")?;
    let hostname = rustls::pki_types::ServerName::try_from(host.to_owned())
        .map_err(|_| "invalid IMAP hostname")?;
    let socket = TcpStream::connect((host, port))
        .await
        .map_err(|error| error.to_string())?;
    let stream = TlsConnector::from(super::tls_client())
        .connect(hostname, socket)
        .await
        .map_err(|error| error.to_string())?;
    let mut client = Client::new(ReadLimit::new(
        stream,
        fetch::MAX_MESSAGE_BYTES + 128 * 1024,
    ));
    client
        .read_response()
        .await
        .map_err(|error| error.to_string())?
        .ok_or("IMAP server closed the connection")?;
    client
        .login(user, password)
        .await
        .map_err(|(error, _)| credential.secrets.redact(&error.to_string()))
}

pub async fn test(credential: &Resolved) -> Result<(), String> {
    let mut session = connect(credential).await?;
    session.logout().await.map_err(|error| error.to_string())
}

pub async fn read(
    credential: &Resolved,
    mailbox: &str,
    state: &Value,
) -> Result<(Vec<Event>, Value), String> {
    let mut session = connect(credential).await?;
    let selected = session
        .examine(mailbox)
        .await
        .map_err(|error| error.to_string())?;
    let validity = selected.uid_validity.ok_or("mailbox has no UID validity")?;
    let latest = selected
        .uid_next
        .ok_or("mailbox has no next UID")?
        .saturating_sub(1);
    let previous = state["uid"]
        .as_u64()
        .and_then(|uid| u32::try_from(uid).ok())
        .unwrap_or(latest);
    if state["uidValidity"] != validity || previous >= latest {
        return Ok((Vec::new(), json!({"uidValidity":validity,"uid":latest})));
    }
    let end = latest.min(previous.saturating_add(100));
    let uids = format!("{}:{end}", previous + 1);
    let mut messages = session
        .uid_fetch(uids, "(UID INTERNALDATE RFC822.SIZE)")
        .await
        .map_err(|error| error.to_string())?;
    let mut events = Vec::new();
    while let Some(message) = messages
        .try_next()
        .await
        .map_err(|error| error.to_string())?
    {
        let Some(uid) = message.uid else { continue };
        if (previous + 1..=end).contains(&uid) {
            let key = Sha256::digest(format!("{validity}:{uid}")).into();
            let input = json!({
                "mailbox":mailbox,"uid":uid,"uidValidity":validity,
                "receivedAt":message.internal_date(),"size":message.size,
            });
            events.push(Event { key, input });
        }
    }
    Ok((events, json!({"uidValidity":validity,"uid":end})))
}
