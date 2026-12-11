use std::sync::Arc;

use async_trait::async_trait;
use rskafka::{
    client::{
        Client, ClientBuilder, Credentials, SaslConfig,
        partition::{Compression, OffsetAt, UnknownTopicHandling},
    },
    record::Record,
};
use rustmation_credentials::Resolved;
use rustmation_db::event_triggers;
use rustmation_expr::{Scope, render_string};
use rustmation_nodes::{
    CredentialField, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems, Registry,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::mqtt;

const MQTT_CREDENTIAL: &[CredentialField] = &[CredentialField {
    field: "credential",
    types: &["mqtt"],
    required: true,
}];
const KAFKA_CREDENTIAL: &[CredentialField] = &[CredentialField {
    field: "credential",
    types: &["kafka"],
    required: true,
}];

#[derive(Clone, Copy)]
enum Broker {
    Mqtt,
    Kafka,
}

pub fn register(registry: &mut Registry) {
    registry.register(Arc::new(Broker::Mqtt));
    registry.register(Arc::new(Broker::Kafka));
}

async fn kafka(credential: &Resolved) -> Result<Client, String> {
    let host = super::field(credential, "host")?;
    let port = super::port(credential, 9092)?;
    let hostname = if host.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{host}]")
    } else {
        host.into()
    };
    let mut builder =
        ClientBuilder::new(vec![format!("{hostname}:{port}")]).max_message_size(4 * 1024 * 1024);
    if super::tls(credential)? {
        builder = builder.tls_config(super::tls_client());
    }
    if let Ok(user) = super::field(credential, "username") {
        let password = credential
            .secrets
            .get("password")
            .ok_or("missing Kafka password")?;
        builder = builder.sasl_config(SaslConfig::Plain(Credentials::new(
            user.into(),
            password.into(),
        )));
    }
    tokio::time::timeout(super::TIMEOUT, builder.build())
        .await
        .map_err(|_| "Kafka connection timed out")?
        .map_err(|error| credential.secrets.redact(&error.to_string()))
}

pub async fn test_kafka(credential: &Resolved) -> Result<(), String> {
    kafka(credential).await.map(|_| ())
}

pub async fn read_kafka(
    credential: &Resolved,
    topic: &str,
    partition: i32,
    state: &Value,
) -> Result<(Vec<event_triggers::Event>, Value), String> {
    let client = kafka(credential).await?;
    let client = client
        .partition_client(topic, partition, UnknownTopicHandling::Error)
        .await
        .map_err(|error| error.to_string())?;
    let minimum = client
        .get_offset(OffsetAt::Earliest)
        .await
        .map_err(|error| error.to_string())?;
    let offset = state["offset"].as_i64().unwrap_or(minimum).max(minimum);
    let (records, _) = client
        .fetch_records(offset, 1..524_288, 500)
        .await
        .map_err(|error| error.to_string())?;
    let mut next = offset;
    let mut events = Vec::new();
    for row in records.into_iter().take(100) {
        next = row.offset.saturating_add(1);
        let key = Sha256::digest(row.offset.to_le_bytes()).into();
        let payload = row.record.value.as_deref().map(payload_value);
        let message_key = row.record.key.as_deref().map(payload_value);
        let input = json!({
            "topic":topic,"partition":partition,"offset":row.offset,"key":message_key,
            "payload":payload,"timestamp":row.record.timestamp,
        });
        events.push(event_triggers::Event { key, input });
    }
    Ok((events, json!({"offset":next})))
}

pub(super) fn payload_value(value: &[u8]) -> Value {
    serde_json::from_slice(value)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(value).into_owned()))
}

impl Broker {
    fn message(config: &Value, scope: &Scope<'_>) -> Result<(String, String), String> {
        let value = |field: &str, default: &str| {
            render_string(config[field].as_str().unwrap_or(default), scope)
                .map_err(|error| error.to_string())
        };
        let topic = value("topic", "")?;
        if topic.is_empty() || topic.len() > 256 || topic.contains(['#', '+', '\0']) {
            return Err("invalid broker topic".into());
        }
        let payload = value("payload", "{{ $json }}")?;
        if payload.len() > mqtt::MAX_PAYLOAD {
            return Err("broker payload exceeds 256 KiB".into());
        }
        Ok((topic, payload))
    }
}

#[async_trait]
impl Node for Broker {
    fn descriptor(&self) -> NodeDescriptor {
        let (kind, name, auth, icon) = match self {
            Self::Mqtt => (
                "integration.mqtt",
                "MQTT Publish",
                MQTT_CREDENTIAL,
                "brand:mqtt",
            ),
            Self::Kafka => (
                "integration.kafka",
                "Kafka Produce",
                KAFKA_CREDENTIAL,
                "brand:kafka",
            ),
        };
        let mut fields = vec![
            json!({"name":"credential","label":"Broker credential","type":"credential","required":true}),
            json!({"name":"topic","label":"Topic","type":"string","expression":true,"required":true}),
            json!({"name":"payload","label":"Payload","type":"text","expression":true,"default":"{{ $json }}"}),
        ];
        if matches!(self, Self::Kafka) {
            fields
                .push(json!({"name":"partition","label":"Partition","type":"number","default":0}));
            fields.push(
                json!({"name":"key","label":"Message key","type":"string","expression":true}),
            );
        }
        NodeDescriptor {
            kind: kind.into(),
            display_name: name.into(),
            category: "Integrations".into(),
            description: "Publish one message per input item and wait for broker acknowledgement."
                .into(),
            icon: icon.into(),
            inputs: vec!["main".into()],
            outputs: vec!["main".into()],
            dynamic_outputs: false,
            trigger: false,
            config_schema: json!({"fields":fields}),
            credentials: auth,
        }
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let kind = match self {
            Self::Mqtt => "mqtt",
            Self::Kafka => "kafka",
        };
        let credential = super::credential(&ctx, kind).await?;
        let mut mqtt = if matches!(self, Self::Mqtt) {
            Some(mqtt::Publisher::new(&credential).map_err(NodeError::Config)?)
        } else {
            None
        };
        let kafka_client = if matches!(self, Self::Kafka) {
            Some(kafka(&credential).await.map_err(NodeError::Execution)?)
        } else {
            None
        };
        let partition = ctx.config["partition"].as_i64().unwrap_or(0);
        let partition = i32::try_from(partition)
            .ok()
            .filter(|partition| *partition >= 0)
            .ok_or_else(|| NodeError::Config("partition must be nonnegative".into()))?;
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut output = Vec::new();
        let mut errors = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let scope = scope.item(item, &items, index);
            let result = tokio::time::timeout(super::TIMEOUT, async {
                let (topic, payload) = Self::message(ctx.config, &scope)?;
                if let Some(publisher) = &mut mqtt {
                    publisher.publish(&topic, payload).await
                } else if let Some(client) = &kafka_client {
                    if !rustmation_triggers::event::topic_valid(&topic) {
                        return Err("invalid Kafka topic".into());
                    }
                    let client = client
                        .partition_client(&topic, partition, UnknownTopicHandling::Error)
                        .await
                        .map_err(|error| error.to_string())?;
                    let key = ctx.config["key"]
                        .as_str()
                        .map(|value| render_string(value, &scope))
                        .transpose()
                        .map_err(|error| error.to_string())?;
                    let record = Record {
                        key: key.map(String::into_bytes),
                        value: Some(payload.into_bytes()),
                        headers: Default::default(),
                        timestamp: chrono::Utc::now(),
                    };
                    let offsets = client
                        .produce(vec![record], Compression::NoCompression)
                        .await
                        .map_err(|error| error.to_string())?;
                    Ok(json!({"topic":topic,"partition":partition,"offset":offsets.first()}))
                } else {
                    unreachable!("the selected broker has a client")
                }
            })
            .await
            .unwrap_or_else(|_| Err("broker operation timed out".into()));
            match result {
                Ok(value) => output.push(value),
                Err(mut error) => {
                    if let Some(publisher) = &mut mqtt {
                        error = publisher.discard_session(&error);
                    }
                    ctx.item_error(&mut errors, index, item, credential.secrets.redact(&error))?;
                }
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([("main".into(), output)]),
            errors,
        ))
    }
}
