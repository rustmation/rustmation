use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

pub(crate) const VERSIONS: [MqttVersion; 3] =
    [MqttVersion::V31, MqttVersion::V311, MqttVersion::V5];
const TOPIC: &str = "test/mqtt";
const INPUT: &str = r#"{"id":"message"}"#;

pub(crate) fn credential(port: u16, version: Option<MqttVersion>) -> Resolved {
    let mut credential = Resolved {
        kind: "mqtt".into(),
        public: [
            ("host".into(), "127.0.0.1".into()),
            ("port".into(), port.to_string()),
            ("tls".into(), "disable".into()),
        ]
        .into(),
        secrets: Default::default(),
    };
    if let Some(version) = version {
        credential
            .public
            .insert(MQTT_PROTOCOL_VERSION.into(), version.as_str().into());
    }
    credential
}

async fn packet(socket: &mut TcpStream) -> (u8, Vec<u8>) {
    let header = socket.read_u8().await.unwrap();
    let mut len = 0;
    for shift in [0, 7, 14, 21] {
        let byte = socket.read_u8().await.unwrap();
        len |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            let mut body = vec![0; len];
            socket.read_exact(&mut body).await.unwrap();
            return (header, body);
        }
    }
    panic!("invalid MQTT remaining length");
}

async fn connect(
    socket: &mut TcpStream,
    version: MqttVersion,
    persistent: bool,
    resumed: bool,
    reason: u8,
) -> String {
    let (header, body) = packet(socket).await;
    assert_eq!(header, 0x10);
    let prefix = match version {
        MqttVersion::V31 => &b"\0\x06MQIsdp\x03"[..],
        MqttVersion::V311 => b"\0\x04MQTT\x04",
        MqttVersion::V5 => b"\0\x04MQTT\x05",
    };
    assert!(body.starts_with(prefix));
    assert_eq!(body[prefix.len()] & 0x02 != 0, !persistent);
    let mut offset = prefix.len() + 3;
    if version == MqttVersion::V5 {
        let len = body[offset] as usize;
        let expiry_property = [0x11, 0, 0x09, 0x3a, 0x80];
        let properties = &body[offset + 1..][..len];
        if persistent {
            assert!(
                properties
                    .windows(5)
                    .any(|property| property == expiry_property)
            );
        }
        offset += len + 1;
    }
    let len = u16::from_be_bytes(body[offset..offset + 2].try_into().unwrap()) as usize;
    let client = std::str::from_utf8(&body[offset + 2..][..len]).unwrap();
    if version == MqttVersion::V31 {
        assert!(client.len() <= 23 && client.bytes().all(|byte| byte.is_ascii_alphanumeric()));
    }
    let session_present = u8::from(resumed && version != MqttVersion::V31);
    let connack = if version == MqttVersion::V5 {
        vec![0x20, 3, session_present, reason, 0]
    } else {
        vec![0x20, 2, session_present, reason]
    };
    socket.write_all(&connack).await.unwrap();
    client.into()
}

#[tokio::test]
async fn connection_tests_use_the_selected_wire_protocol_and_surface_refusal() {
    for version in VERSIONS {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            for reason in [0, if version == MqttVersion::V5 { 0x84 } else { 1 }] {
                let (mut socket, _) = listener.accept().await.unwrap();
                connect(&mut socket, version, false, false, reason).await;
            }
        });
        test(&credential(port, Some(version))).await.unwrap();
        let error = test(&credential(port, Some(version))).await.unwrap_err();
        assert!(error.starts_with(&format!("MQTT {}: ", version.as_str())));
        server.await.unwrap();
    }
}

#[tokio::test]
async fn mqtt5_distinguishes_rejected_publish_from_no_matching_subscribers() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        for reason in [0x87, 0x10] {
            let (mut socket, _) = listener.accept().await.unwrap();
            connect(&mut socket, MqttVersion::V5, false, false, 0).await;
            let (header, body) = packet(&mut socket).await;
            assert_eq!(header, 0x32);
            assert_eq!(&body[2..2 + TOPIC.len()], TOPIC.as_bytes());
            let id = &body[2 + TOPIC.len()..][..2];
            socket
                .write_all(&[0x40, 4, id[0], id[1], reason, 0])
                .await
                .unwrap();
            assert_eq!(socket.read(&mut [0]).await.unwrap(), 0);
        }
    });
    let credential = credential(port, Some(MqttVersion::V5));
    let mut publisher = Publisher::new(&credential).unwrap();
    let error = publisher.publish(TOPIC, INPUT.into()).await.unwrap_err();
    assert!(error.contains("NotAuthorized"), "{error}");
    publisher.discard_session(&error);
    assert_eq!(
        publisher.publish(TOPIC, INPUT.into()).await.unwrap()["published"],
        true
    );
    drop(publisher);
    server.await.unwrap();
}

async fn deliver(socket: &mut TcpStream, version: MqttVersion, subscribed: bool, sub_reason: u8) {
    let subscription = if subscribed {
        None
    } else {
        let (header, body) = packet(socket).await;
        assert_eq!(header, 0x82);
        Some([body[0], body[1]])
    };
    // Queued or retained messages may arrive before the subscription acknowledgement.
    let id = [0, 42];
    let mut body = vec![0, TOPIC.len() as u8];
    body.extend_from_slice(TOPIC.as_bytes());
    body.extend_from_slice(&id);
    if version == MqttVersion::V5 {
        body.push(0); // No PUBLISH properties.
    }
    body.extend_from_slice(INPUT.as_bytes());
    socket.write_all(&[0x32, body.len() as u8]).await.unwrap();
    socket.write_all(&body).await.unwrap();
    if let Some(id) = subscription {
        let ack = if version == MqttVersion::V5 {
            vec![0x90, 4, id[0], id[1], 0, sub_reason]
        } else {
            vec![0x90, 3, id[0], id[1], sub_reason]
        };
        socket.write_all(&ack).await.unwrap();
    }
}

#[tokio::test]
async fn negative_or_downgraded_suback_does_not_ack_pending_messages() {
    for (version, reason) in [
        (MqttVersion::V31, 0),
        (MqttVersion::V311, 0x80),
        (MqttVersion::V5, 0x87),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let broker = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            connect(&mut socket, version, true, false, 0).await;
            deliver(&mut socket, version, false, reason).await;
            assert_eq!(socket.read(&mut [0]).await.unwrap(), 0);
        });
        let credential = credential(port, Some(version));
        let Err(error) = read(&credential, TOPIC, Uuid::new_v4()).await else {
            panic!("trigger accepted an unconfirmed subscription");
        };
        assert!(error.contains("did not grant a QoS 1 subscription"));
        broker.await.unwrap();
    }
}

#[tokio::test]
async fn mqtt5_refuses_a_zero_expiry_trigger_session() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let broker = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        assert_eq!(packet(&mut socket).await.0, 0x10);
        socket
            .write_all(&[0x20, 8, 0, 0, 5, 0x11, 0, 0, 0, 0])
            .await
            .unwrap();
    });
    let credential = credential(port, Some(MqttVersion::V5));
    let Err(error) = read(&credential, TOPIC, Uuid::new_v4()).await else {
        panic!("zero expiry unexpectedly allowed");
    };
    assert!(error.contains("session expiry is zero"));
    broker.await.unwrap();
}

#[tokio::test]
async fn mqtt5_respects_the_brokers_packet_size_limit() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let broker = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        assert_eq!(packet(&mut socket).await.0, 0x10);
        socket
            .write_all(&[0x20, 8, 0, 0, 5, 0x27, 0, 0, 0, 32])
            .await
            .unwrap();
        assert_eq!(socket.read(&mut [0]).await.unwrap(), 0);
    });
    let credential = credential(port, Some(MqttVersion::V5));
    let mut publisher = Publisher::new(&credential).unwrap();
    let error = publisher.publish(TOPIC, "x".repeat(32)).await.unwrap_err();
    assert!(error.to_lowercase().contains("packet size"), "{error}");
    drop(publisher);
    broker.await.unwrap();
}

#[tokio::test]
#[ignore = "needs a TLS broker on RUSTMATION_TEST_MQTT_TLS_PORT with the test account and an IP-only certificate"]
async fn mqtt_versions_verify_tls_and_authentication() {
    let Ok(port) = std::env::var("RUSTMATION_TEST_MQTT_TLS_PORT") else {
        return;
    };
    for version in VERSIONS {
        let mut credential = credential(port.parse().unwrap(), Some(version));
        credential.public.insert("tls".into(), "verify-full".into());
        credential
            .public
            .insert("username".into(), "rustmation-test".into());
        credential.secrets = rustmation_credentials::SecretFields::from_strings(
            [("password".into(), "mqtt-fixture-password".into())].into(),
        );
        test(&credential).await.unwrap();

        credential.public.insert("host".into(), "localhost".into());
        let error = test(&credential).await.unwrap_err();
        assert!(error.to_lowercase().contains("certificate"), "{error}");

        credential.public.insert("host".into(), "127.0.0.1".into());
        credential.secrets = rustmation_credentials::SecretFields::from_strings(
            [("password".into(), "incorrect-test-password".into())].into(),
        );
        let error = test(&credential).await.unwrap_err();
        assert!(
            error.contains("refused") && !error.contains("incorrect-test-password"),
            "{error}"
        );
    }
}

pub(crate) async fn publish_fixture(credential: &Resolved, topic: &str) {
    let mut publisher = Publisher::new(credential).unwrap();
    assert_eq!(
        publisher.publish(topic, INPUT.into()).await.unwrap()["published"],
        true,
    );
}

#[tokio::test]
async fn resumable_trigger_sessions_only_ack_after_delivery_is_accepted() {
    let tests = VERSIONS.map(|version| {
        tokio::spawn(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let generation = Uuid::new_v4();
            let broker = tokio::spawn(async move {
                let (mut first, _) = listener.accept().await.unwrap();
                let id = connect(&mut first, version, true, false, 0).await;
                if version == MqttVersion::V311 {
                    assert_eq!(id, generation.simple().to_string());
                }
                deliver(&mut first, version, false, 1).await;
                assert_eq!(
                    first.read(&mut [0]).await.unwrap(),
                    0,
                    "sent PUBACK before accepting"
                );

                let (mut second, _) = listener.accept().await.unwrap();
                assert_eq!(connect(&mut second, version, true, true, 0).await, id);
                deliver(&mut second, version, version != MqttVersion::V31, 1).await;
                assert_eq!(packet(&mut second).await, (0x40, vec![0, 42]));
            });
            // Cover a saved 3.1.1 credential with no version field.
            let credential = credential(port, (version != MqttVersion::V311).then_some(version));
            let (first, abandoned) = read(&credential, TOPIC, generation).await.unwrap();
            assert_eq!(first.len(), 1);
            drop(abandoned);
            let (second, accepted) = read(&credential, TOPIC, generation).await.unwrap();
            assert_eq!(second.len(), 1);
            assert_eq!(first[0].key, second[0].key);
            assert_eq!(
                second[0].input,
                json!({"topic": TOPIC, "payload": {"id": "message"}})
            );
            accepted.acknowledge().await.unwrap();
            broker.await.unwrap();
        })
    });
    for test in tests {
        test.await.unwrap();
    }
}
