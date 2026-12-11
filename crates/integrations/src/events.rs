use std::{future::Future, path::Path, sync::Arc, time::Duration};

use async_trait::async_trait;
use cap_std::{ambient_authority, fs::Dir};
use feed_rs::model::Entry;
use rustmation_credentials::Resolved;
use rustmation_db::{
    PgPool, Uuid,
    event_triggers::{self, Claim, Event},
};
use rustmation_nodes::{
    CredentialField, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, Registry,
};
use rustmation_triggers::{
    Kind,
    event::{FILE, IMAP, KAFKA, MQTT, RSS, Source},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::rss::{ReadMode, RssClient};

const MAX_FILE_ENTRIES: usize = 1_000;

struct Trigger {
    kind: &'static str,
    title: &'static str,
    icon: &'static str,
    field: &'static str,
    label: &'static str,
    rss: Arc<RssClient>,
}

pub fn register(registry: &mut Registry) {
    let rss = Arc::new(RssClient::new());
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
            rss: rss.clone(),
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
            description: if self.kind == RSS {
                "Start a run for each new feed entry. Run manually to fetch the latest entry."
            } else {
                "Start a run for each newly discovered event."
            }
            .into(),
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
        if self.kind == RSS
            && ctx.run.manual
            && (ctx.run.input.is_null()
                || ctx.run.input.as_object().is_some_and(|obj| obj.is_empty()))
        {
            let url = ctx.config["url"]
                .as_str()
                .ok_or_else(|| NodeError::Config("enter a feed URL".into()))?;
            let entries = self.rss.read(url, ReadMode::Trigger).await?;
            // max_by_key takes the last entry on ties; prefer the first in feed order.
            let latest = entries
                .into_iter()
                .rev()
                .max_by_key(|entry| entry.published.or(entry.updated))
                .ok_or_else(|| NodeError::Execution("feed contains no entries".into()))?;
            return Ok(NodeResult::main(vec![rss_event(latest).input]));
        }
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
    let rss = Arc::new(RssClient::new());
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
                            let (pool, rss, root) = (pool.clone(), rss.clone(), root.clone());
                            let resolve = resolve.clone();
                            tasks.spawn(async move { poll(&pool, &rss, root, claim, resolve).await });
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
    mqtt: Option<super::mqtt::MqttDelivery>,
}

async fn poll<F>(
    pool: &PgPool,
    rss: &RssClient,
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
                events: rss
                    .read(url, ReadMode::Trigger)
                    .await
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .rev()
                    .map(rss_event)
                    .collect(),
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
                let (events, mqtt) = super::mqtt::read(&credential, topic, claim.mqtt_session_id())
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
    let (result, delivery) = match tokio::time::timeout(super::TIMEOUT, discover).await {
        Ok(Ok(batch)) => (
            event_triggers::PollResult::Success {
                events: batch.events,
                cursor: batch.cursor,
            },
            batch.mqtt,
        ),
        Ok(Err(error)) => {
            tracing::warn!(%error, flow_id = %claim.flow_id, node_id = %claim.node_id, "event poll failed");
            (event_triggers::PollResult::SourceError, None)
        }
        Err(_) => {
            tracing::warn!(flow_id = %claim.flow_id, node_id = %claim.node_id, "event poll timed out");
            (event_triggers::PollResult::TimedOut, None)
        }
    };
    match event_triggers::finish(pool, &claim, result).await {
        Ok(Some(_)) => {
            if let Some(delivery) = delivery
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

fn rss_event(entry: Entry) -> Event {
    let key = Sha256::digest(entry.id.as_bytes()).into();
    let input = json!({
        "id": entry.id, "title": entry.title.map(|title| title.content),
        "published": entry.published, "updated": entry.updated,
        "links": entry.links.into_iter().map(|link| link.href).collect::<Vec<_>>(),
        "summary": entry.summary.map(|summary| summary.content),
    });
    Event { key, input }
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
        if index == MAX_FILE_ENTRIES {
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

#[cfg(test)]
mod tests {
    use super::*;
    use rustmation_credentials::NoCredentials;
    use rustmation_nodes::{HttpOptions, RunInfo};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[tokio::test]
    async fn manual_rss_without_sample_fetches_only_the_newest_entry() {
        let feed = r#"<rss version="2.0"><channel>
            <title>Example</title><link>https://example.com/</link><description>Example feed</description>
            <item><guid>older</guid><title>Older</title><pubDate>Mon, 7 Dec 2026 10:00:00 GMT</pubDate></item>
            <item><guid>newest</guid><title>Newest</title><pubDate>Wed, 9 Dec 2026 10:00:00 GMT</pubDate></item>
            <item><guid>undated</guid><title>Undated</title></item>
        </channel></rss>"#;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let config = json!({"url": format!("http://{}/feed", listener.local_addr().unwrap())});
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            assert!(socket.read(&mut request).await.unwrap() > 0);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{feed}",
                feed.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        let trigger = Trigger {
            kind: RSS,
            title: "RSS Feed",
            icon: "rss",
            field: "url",
            label: "Feed URL",
            rss: Arc::new(RssClient::with_policy(HttpOptions::default())),
        };
        let empty = json!({});
        let sample = json!({"id": "sample"});
        let context = |manual, input| NodeContext {
            node_id: "rss",
            config: &config,
            inputs: Default::default(),
            run: RunInfo {
                run_id: "run",
                tenant_id: None,
                manual,
                input,
                variables: &Value::Null,
            },
            resumed: false,
            credentials: &NoCredentials,
            collect_item_errors: false,
            cancellation: Default::default(),
            node_outputs: None,
            lineage: None,
            ai: None,
        };
        let NodeResult::Output(output) = trigger.execute(context(true, &empty)).await.unwrap()
        else {
            panic!("expected preview output");
        };
        server.await.unwrap();
        assert_eq!(output["main"].len(), 1);
        assert_eq!(output["main"][0]["id"], "newest");

        for (manual, input) in [(true, &sample), (false, &empty)] {
            let NodeResult::Output(output) = trigger.execute(context(manual, input)).await.unwrap()
            else {
                panic!("expected run input to pass through");
            };
            assert_eq!(output["main"], vec![input.clone()]);
        }
    }

    #[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
    #[ignore = "needs Postgres and a broker on RUSTMATION_TEST_MQTT_PORT"]
    async fn mqtt_versions_enqueue_offline_messages_once(pool: PgPool) {
        use crate::mqtt::tests::{VERSIONS, credential, publish_fixture};
        use rustmation_credentials::descriptor::MqttVersion;
        use rustmation_db::{DEFAULT_TENANT_ID, flows, triggers};

        let Ok(port) = std::env::var("RUSTMATION_TEST_MQTT_PORT") else {
            return;
        };
        let port = port.parse().unwrap();
        let tenant = DEFAULT_TENANT_ID;
        let rss = RssClient::new();
        for version in VERSIONS {
            // Exercise the same new broker with a pre-change credential as well.
            let selected = (version != MqttVersion::V311).then_some(version);
            let broker = credential(port, selected);
            crate::mqtt::test(&broker).await.unwrap();

            let credential_id = Uuid::new_v4();
            let topic = format!("rustmation/test/{credential_id}");
            let definition = serde_json::from_value(json!({
                "nodes":[{"id":"mqtt","type":"trigger.mqtt","config":{
                    "topic":topic,"credential":credential_id
                }}]
            }))
            .unwrap();
            let flow = flows::save(
                &pool,
                tenant,
                flows::Save {
                    id: None,
                    name: "MQTT version fixture",
                    definition: &definition,
                    enabled: true,
                    settings: None,
                    credentials: &[],
                    registrations: &rustmation_triggers::registrations(&definition).unwrap(),
                },
            )
            .await
            .unwrap()
            .unwrap();
            let due = || {
                sqlx::query(
                    "UPDATE trigger_registrations SET next_fire_at = now() \
                 WHERE tenant_id = $1 AND flow_id = $2",
                )
                .bind(tenant)
                .bind(flow.id)
            };
            let resolver = |tenant_id, id| async move {
                assert_eq!((tenant_id, id), (tenant, credential_id));
                Ok(credential(port, selected))
            };
            let claim = event_triggers::claim(&pool).await.unwrap().unwrap();
            poll(&pool, &rss, None, claim, resolver).await;

            publish_fixture(&broker, &topic).await;
            due().execute(&pool).await.unwrap();
            let stale = event_triggers::claim(&pool).await.unwrap().unwrap();
            // Cancel the lease before this worker reads the delivery. It must leave the
            // delivery pending at the broker because it cannot commit under this claim.
            sqlx::query(
                "UPDATE trigger_registrations SET next_fire_at = now(), poll_lease_until = NULL \
                 WHERE tenant_id = $1 AND flow_id = $2",
            )
            .bind(tenant)
            .bind(flow.id)
            .execute(&pool)
            .await
            .unwrap();
            poll(&pool, &rss, None, stale, resolver).await;
            let current = event_triggers::claim(&pool).await.unwrap().unwrap();
            let (events, delivery) = crate::mqtt::read(&broker, &topic, current.mqtt_session_id())
                .await
                .unwrap();
            assert_eq!(
                events.len(),
                1,
                "stale claim must not acknowledge the delivery"
            );
            let result = event_triggers::PollResult::Success {
                events,
                cursor: None,
            };
            assert_eq!(
                event_triggers::finish(&pool, &current, result)
                    .await
                    .unwrap(),
                Some(1)
            );
            // A worker can lose its connection after the database commit and before PUBACK.
            drop(delivery);
            let health = triggers::list(&pool, tenant, flow.id).await.unwrap();
            assert_eq!(
                health[0].poll.outcome,
                Some(event_triggers::Outcome::RunsEnqueued)
            );

            due().execute(&pool).await.unwrap();
            let duplicate = event_triggers::claim(&pool).await.unwrap().unwrap();
            let session_id = duplicate.mqtt_session_id();
            poll(&pool, &rss, None, duplicate, resolver).await;
            let health = triggers::list(&pool, tenant, flow.id).await.unwrap();
            assert_eq!(
                health[0].poll.outcome,
                Some(event_triggers::Outcome::NoRuns)
            );
            let (remaining, _) = crate::mqtt::read(&broker, &topic, session_id)
                .await
                .unwrap();
            assert!(
                remaining.is_empty(),
                "committed redeliveries must be acknowledged"
            );
            let runs: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM runs WHERE tenant_id = $1 AND flow_id = $2",
            )
            .bind(tenant)
            .bind(flow.id)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(runs, 1, "MQTT {}", version.as_str());
        }
    }
}
