use std::{future::Future, path::Path, sync::Arc, time::Duration};

use async_trait::async_trait;
use cap_std::{ambient_authority, fs::Dir};
use rustmation_credentials::Resolved;
use rustmation_db::{
    PgPool, Uuid,
    event_triggers::{self, Claim, Event},
};
use rustmation_nodes::{
    CredentialField, HttpOptions, Node, NodeContext, NodeDescriptor, NodeError, NodeResult,
    Registry,
};
use rustmation_triggers::{
    Kind,
    event::{FILE, IMAP, KAFKA, MQTT, RSS, Source},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 1_000;

struct Trigger {
    kind: &'static str,
    title: &'static str,
    icon: &'static str,
    field: &'static str,
    label: &'static str,
}

pub fn register(registry: &mut Registry) {
    for (kind, title, icon, field, label) in [
        (RSS, "RSS Feed", "rss", "url", "Feed URL"),
        (
            FILE,
            "File Trigger",
            "folder-search",
            "directory",
            "Directory",
        ),
        (IMAP, "IMAP Trigger", "inbox", "mailbox", "Mailbox"),
        (KAFKA, "Kafka Trigger", "brand:kafka", "topic", "Topic"),
        (MQTT, "MQTT Trigger", "brand:mqtt", "topic", "Topic"),
    ] {
        registry.register(Arc::new(Trigger {
            kind,
            title,
            icon,
            field,
            label,
        }));
    }
}

#[async_trait]
impl Node for Trigger {
    fn descriptor(&self) -> NodeDescriptor {
        let credentials: &'static [CredentialField] = match self.kind {
            IMAP => &[CredentialField {
                field: "credential",
                types: &["imap"],
                required: true,
            }],
            KAFKA => &[CredentialField {
                field: "credential",
                types: &["kafka"],
                required: true,
            }],
            MQTT => &[CredentialField {
                field: "credential",
                types: &["mqtt"],
                required: true,
            }],
            _ => &[],
        };
        let mut fields = vec![
            json!({"name":self.field,"label":self.label,"type":"string","required":true}),
            json!({"name":"intervalSeconds","label":"Poll interval (seconds)","type":"number","default":60}),
        ];
        if self.kind == IMAP {
            fields[0]["default"] = json!("INBOX");
        }
        if !credentials.is_empty() {
            fields.push(json!({"name":"credential","label":"Credential","type":"credential","required":true}));
        }
        if self.kind == KAFKA {
            fields
                .push(json!({"name":"partition","label":"Partition","type":"number","default":0}));
        }
        NodeDescriptor {
            kind: self.kind.into(),
            display_name: self.title.into(),
            category: "Triggers".into(),
            description: "Start a run for each newly discovered event.".into(),
            icon: self.icon.into(),
            inputs: Vec::new(),
            outputs: vec!["main".into()],
            dynamic_outputs: false,
            trigger: true,
            config_schema: json!({"fields":fields}),
            credentials,
        }
    }

    async fn execute(&self, ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let items = match ctx.run.input {
            item @ Value::Object(_) => vec![item.clone()],
            Value::Array(items) if items.iter().all(Value::is_object) => items.clone(),
            _ => Vec::new(),
        };
        Ok(NodeResult::main(items))
    }
}

pub async fn run<F>(pool: PgPool, resolve: impl Fn(Uuid, Uuid) -> F + Clone + Send + Sync + 'static)
where
    F: Future<Output = Result<Resolved, String>> + Send + 'static,
{
    let root =
        std::env::var_os("RUSTMATION_EVENT_FILE_ROOT").and_then(
            |path| match Dir::open_ambient_dir(path, ambient_authority()) {
                Ok(dir) => Some(Arc::new(dir)),
                Err(error) => {
                    tracing::warn!(%error, "could not open file trigger root");
                    None
                }
            },
        );
    let policy = HttpOptions {
        deny_private_networks: true,
    };
    let http = policy.authenticated_client();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            result = tasks.join_next(), if !tasks.is_empty() => {
                if let Some(Err(error)) = result {
                    tracing::warn!(%error, "event poll task stopped");
                }
            }
            _ = tick.tick() => {
                while tasks.len() < 4 {
                    match event_triggers::claim(&pool).await {
                        Ok(Some(claim)) => {
                            let (pool, policy, http, root) = (pool.clone(), policy.clone(), http.clone(), root.clone());
                            let resolve = resolve.clone();
                            tasks.spawn(async move { poll(&pool, &policy, &http, root, claim, resolve).await });
                        }
                        Ok(None) => break,
                        Err(error) => {
                            tracing::warn!(%error, "could not claim event triggers");
                            break;
                        }
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct Batch {
    events: Vec<Event>,
    cursor: Option<Value>,
    mqtt: Option<super::brokers::MqttDelivery>,
}

async fn poll<F>(
    pool: &PgPool,
    policy: &HttpOptions,
    client: &reqwest::Client,
    root: Option<Arc<Dir>>,
    claim: Claim,
    resolve: impl Fn(Uuid, Uuid) -> F,
) where
    F: Future<Output = Result<Resolved, String>>,
{
    let Kind::Poll(poll) = &claim.config.0 else {
        return;
    };
    let tenant = claim.tenant_id;
    let credential = |id, kind| {
        let resolve = resolve(tenant, id);
        async move {
            let credential = resolve.await?;
            if credential.kind == kind {
                Ok::<_, String>(credential)
            } else {
                Err("incompatible event credential".into())
            }
        }
    };
    let discover = async {
        let batch = match &poll.source {
            Source::Rss { url } => Batch {
                events: rss(policy, client, url).await?,
                ..Default::default()
            },
            Source::File { directory } => {
                let root = root.ok_or("file triggers need RUSTMATION_EVENT_FILE_ROOT")?;
                let directory = directory.clone();
                let events = tokio::task::spawn_blocking(move || {
                    let tenant = root
                        .open_dir(tenant.to_string())
                        .map_err(|error| error.to_string())?;
                    files(&tenant, Path::new(&directory))
                })
                .await
                .map_err(|error| error.to_string())??;
                Batch {
                    events,
                    ..Default::default()
                }
            }
            Source::Imap {
                credential: id,
                mailbox,
            } => {
                let credential = credential(*id, "imap").await?;
                let (events, cursor) = super::imap::read(&credential, mailbox, &claim.state.0)
                    .await
                    .map_err(|error| credential.secrets.redact(&error))?;
                Batch {
                    events,
                    cursor: Some(cursor),
                    mqtt: None,
                }
            }
            Source::Kafka {
                credential: id,
                topic,
                partition,
            } => {
                let credential = credential(*id, "kafka").await?;
                let (events, cursor) =
                    super::brokers::read_kafka(&credential, topic, *partition, &claim.state.0)
                        .await
                        .map_err(|error| credential.secrets.redact(&error))?;
                Batch {
                    events,
                    cursor: Some(cursor),
                    mqtt: None,
                }
            }
            Source::Mqtt {
                credential: id,
                topic,
            } => {
                let credential = credential(*id, "mqtt").await?;
                let (events, mqtt) =
                    super::brokers::read_mqtt(&credential, topic, claim.generation)
                        .await
                        .map_err(|error| credential.secrets.redact(&error))?;
                Batch {
                    events,
                    cursor: None,
                    mqtt: Some(mqtt),
                }
            }
        };
        Ok::<Batch, String>(batch)
    };
    let batch = match tokio::time::timeout(super::TIMEOUT, discover).await {
        Ok(Ok(batch)) => batch,
        Ok(Err(error)) => {
            tracing::warn!(%error, flow_id = %claim.flow_id, node_id = %claim.node_id, "event poll failed");
            Batch::default()
        }
        Err(_) => {
            tracing::warn!(flow_id = %claim.flow_id, node_id = %claim.node_id, "event poll timed out");
            Batch::default()
        }
    };
    match event_triggers::finish(pool, &claim, batch.events, batch.cursor).await {
        Ok(Some(_)) => {
            if let Some(delivery) = batch.mqtt
                && let Err(error) = delivery.acknowledge().await
            {
                tracing::warn!(%error, flow_id = %claim.flow_id, "could not acknowledge committed MQTT deliveries");
            }
        }
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(%error, flow_id = %claim.flow_id, node_id = %claim.node_id, "could not commit events");
        }
    }
}

async fn rss(
    policy: &HttpOptions,
    client: &reqwest::Client,
    url: &str,
) -> Result<Vec<Event>, String> {
    let url = reqwest::Url::parse(url).map_err(|_| "invalid feed URL")?;
    if !policy.allows(&url) {
        return Err("feed host is blocked by the HTTP network policy".into());
    }
    let mut response = client
        .get(url)
        .timeout(super::TIMEOUT)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| error.without_url().to_string())?;
    if !response.status().is_success() {
        return Err("feed URL returned a redirect".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| error.without_url().to_string())?
    {
        if bytes.len() + chunk.len() > MAX_FEED_BYTES {
            return Err("feed exceeds 2 MiB".into());
        }
        bytes.extend(chunk);
    }
    tokio::task::spawn_blocking(move || parse_feed(&bytes))
        .await
        .map_err(|error| error.to_string())?
}

fn parse_feed(bytes: &[u8]) -> Result<Vec<Event>, String> {
    let feed = feed_rs::parser::parse(bytes).map_err(|_| "invalid RSS or Atom feed")?;
    if feed.entries.len() > MAX_ENTRIES {
        return Err("feed contains more than 1000 entries".into());
    }
    Ok(feed
        .entries
        .into_iter()
        .rev()
        .map(|entry| {
            let key = Sha256::digest(entry.id.as_bytes()).into();
            let input = json!({
                "id": entry.id, "title": entry.title.map(|title| title.content),
                "published": entry.published, "updated": entry.updated,
                "links": entry.links.into_iter().map(|link| link.href).collect::<Vec<_>>(),
                "summary": entry.summary.map(|summary| summary.content),
            });
            Event { key, input }
        })
        .collect())
}

fn files(root: &Dir, directory: &Path) -> Result<Vec<Event>, String> {
    let dir = root
        .open_dir(directory)
        .map_err(|error| error.to_string())?;
    let mut output = Vec::new();
    for (index, entry) in dir
        .entries()
        .map_err(|error| error.to_string())?
        .enumerate()
    {
        if index == MAX_ENTRIES {
            return Err("file trigger directory contains more than 1000 entries".into());
        }
        let entry = entry.map_err(|error| error.to_string())?;
        if !entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_file()
        {
            continue;
        }
        let metadata = entry.metadata().map_err(|error| error.to_string())?;
        let modified = metadata
            .modified()
            .map_err(|error| error.to_string())?
            .into_std();
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let modified = chrono::DateTime::<chrono::Utc>::from(modified);
        let key = Sha256::digest(format!("{name}\0{modified:?}\0{}", metadata.len())).into();
        let input = json!({"name": name, "directory": directory, "modifiedAt": modified, "size": metadata.len()});
        output.push(Event { key, input });
    }
    Ok(output)
}
