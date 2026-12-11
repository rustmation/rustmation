use std::io;

use bytes::{BufMut, BytesMut};
use futures_util::{SinkExt, StreamExt};
use rumqttc::{Codec, Packet};
use rustmation_db::Uuid;
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    time::{Instant, timeout_at},
};
use tokio_rustls::{TlsConnector, rustls::pki_types::ServerName};
use tokio_util::codec::Framed;

use super::{ConnectionSettings, KEEP_ALIVE, MAX_PACKET};

trait Socket: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Socket for T {}

pub(super) struct Connection {
    wire: Framed<Box<dyn Socket>, Codec>,
    packet_id: u16,
    ping_at: Instant,
    waiting_for_ping: bool,
}

impl Connection {
    pub(super) async fn open(
        settings: &ConnectionSettings<'_>,
        id: Uuid,
        persistent: bool,
    ) -> Result<Self, String> {
        let tcp = TcpStream::connect((settings.host, settings.port))
            .await
            .map_err(|error| error.to_string())?;
        let mut socket: Box<dyn Socket> = if settings.tls {
            let name = ServerName::try_from(settings.host.to_owned())
                .map_err(|_| "invalid MQTT TLS server name")?;
            Box::new(
                TlsConnector::from(crate::tls_client())
                    .connect(name, tcp)
                    .await
                    .map_err(|error| format!("TLS handshake failed: {error}"))?,
            )
        } else {
            Box::new(tcp)
        };
        socket
            .write_all(&connect_packet(&client_id(id), persistent, settings.login)?)
            .await
            .map_err(|error| error.to_string())?;
        Ok(Self {
            wire: Framed::new(
                socket,
                Codec {
                    max_incoming_size: MAX_PACKET,
                    max_outgoing_size: MAX_PACKET,
                },
            ),
            packet_id: 0,
            ping_at: Instant::now() + KEEP_ALIVE,
            waiting_for_ping: false,
        })
    }

    pub(super) fn next_packet_id(&mut self) -> u16 {
        self.packet_id = self.packet_id.checked_add(1).unwrap_or(1);
        self.packet_id
    }

    pub(super) async fn send(&mut self, packet: Packet) -> Result<(), String> {
        self.wire
            .send(packet)
            .await
            .map_err(|error| error.to_string())?;
        if !self.waiting_for_ping {
            self.ping_at = Instant::now() + KEEP_ALIVE;
        }
        Ok(())
    }

    pub(super) async fn recv(&mut self) -> Result<Packet, String> {
        loop {
            match timeout_at(self.ping_at, self.wire.next()).await {
                Ok(Some(Ok(Packet::PingResp))) if self.waiting_for_ping => {
                    self.waiting_for_ping = false;
                    self.ping_at = Instant::now() + KEEP_ALIVE;
                }
                Ok(Some(result)) => return result.map_err(|error| error.to_string()),
                Ok(None) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).to_string()),
                Err(_) if self.waiting_for_ping => return Err("MQTT keepalive timed out".into()),
                Err(_) => {
                    self.send(Packet::PingReq).await?;
                    self.waiting_for_ping = true;
                }
            }
        }
    }
}

fn client_id(id: Uuid) -> String {
    // Twenty-two base-62 digits encode all 128 bits, under MQTT 3.1's 23-character limit.
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut value = id.as_u128();
    let mut encoded = ['0'; 22];
    for digit in encoded.iter_mut().rev() {
        *digit = char::from(DIGITS[(value % 62) as usize]);
        value /= 62;
    }
    std::iter::once('r').chain(encoded).collect()
}

// rumqttc's 3.x codec handles the other packets we use, but writes "MQTT" / level 4
// in CONNECT. MQTT 3.1 requires "MQIsdp" / level 3 and a shorter client ID.
fn connect_packet(
    id: &str,
    persistent: bool,
    login: Option<(&str, &str)>,
) -> Result<BytesMut, String> {
    let mut body = BytesMut::new();
    body.extend_from_slice(b"\0\x06MQIsdp\x03");
    let auth_flags = if login.is_some() { 0xc0 } else { 0 };
    body.put_u8(auth_flags | if persistent { 0 } else { 0x02 });
    body.put_u16(KEEP_ALIVE.as_secs() as u16);
    put_string(&mut body, id)?;
    if let Some((username, password)) = login {
        put_string(&mut body, username)?;
        put_string(&mut body, password)?;
    }
    if body.len() + 5 > MAX_PACKET {
        return Err("MQTT CONNECT exceeds the packet limit".into());
    }
    let mut packet = BytesMut::with_capacity(body.len() + 5);
    packet.put_u8(0x10);
    let mut remaining = body.len();
    while remaining >= 128 {
        packet.put_u8((remaining as u8 & 0x7f) | 0x80);
        remaining >>= 7;
    }
    packet.put_u8(remaining as u8);
    packet.extend_from_slice(&body);
    Ok(packet)
}

fn put_string(buffer: &mut BytesMut, value: &str) -> Result<(), String> {
    let len = u16::try_from(value.len()).map_err(|_| "MQTT CONNECT field is too long")?;
    buffer.put_u16(len);
    buffer.extend_from_slice(value.as_bytes());
    Ok(())
}
