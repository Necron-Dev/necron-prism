mod latency;
#[cfg(test)]
mod test;

use std::fmt::Display;
use std::time::Duration;

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use prism::Config;
use prism::config::{MotdConfig, MotdFaviconMode, MotdMode, MotdProtocol, StatusPingMode};
use prism_minecraft::{
    HandshakeC2s, HandshakeNextState, MAX_STATUS_PACKET_SIZE, MAX_STATUS_RESPONSE_SIZE, PacketIo,
    QueryPingC2s, QueryPongS2c, QueryRequestC2s, QueryResponseS2c, VarInt, encode,
};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::warn;

use self::latency::Latency;

pub(crate) async fn serve(
    packet_io: &mut PacketIo,
    client: &mut TcpStream,
    handshake: &HandshakeC2s,
    config: &Config,
    online: usize,
) -> Result<()> {
    let motd = &config.motd;
    packet_io
        .read_frame(client, MAX_STATUS_PACKET_SIZE)
        .await?
        .decode::<QueryRequestC2s>()
        .context("decode status request")?;

    let mut upstream = None;
    let latency = latency::measure(client, motd, handshake).await;
    let json = status_json(config, handshake, online, latency, &mut upstream).await?;
    let mut response = encode(&QueryResponseS2c { json: &json })?;
    let ping_upstream = match motd.ping_mode {
        StatusPingMode::ZeroMs => {
            response.extend(encode(&QueryPongS2c { payload: 0 })?);
            return Ok(client.write_all(&response).await?);
        }
        StatusPingMode::Disconnect => return Ok(client.write_all(&response).await?),
        StatusPingMode::Local => None,
        StatusPingMode::Passthrough => {
            let target = motd
                .ping_target_addr
                .as_deref()
                .unwrap_or(&motd.upstream_addr);
            Some(UpstreamStatus::reuse(&mut upstream, target, handshake, motd).await?)
        }
    };
    client.write_all(&response).await?;

    let mut payload = packet_io
        .read_frame(client, MAX_STATUS_PACKET_SIZE)
        .await?
        .decode::<QueryPingC2s>()
        .context("decode ping request")?
        .payload;
    if let Some(upstream) = ping_upstream {
        payload = upstream.ping(payload).await?;
    }
    client
        .write_all(&encode(&QueryPongS2c { payload })?)
        .await?;
    Ok(())
}

pub(crate) async fn serve_legacy_ping(
    client: &mut TcpStream,
    config: &Config,
    online: usize,
) -> Result<()> {
    let motd = &config.motd;
    let json = match motd.mode {
        MotdMode::Local => render(config, online, Latency::default()),
        MotdMode::Upstream => {
            let handshake = HandshakeC2s {
                protocol_version: VarInt(-1),
                server_address: String::new(),
                server_port: 0,
                next_state: HandshakeNextState::Status,
            };
            UpstreamStatus::connect(&motd.upstream_addr, &handshake, motd)
                .await?
                .json
        }
    };

    let text: Vec<u16> = serde_json::from_str::<Value>(&json)
        .ok()
        .and_then(|status| status.get("description").map(legacy_text))
        .unwrap_or(json)
        .encode_utf16()
        .collect();
    let mut response = vec![0xFF];
    response.extend(
        u16::try_from(text.len())
            .context("legacy ping response is too long")?
            .to_be_bytes(),
    );
    response.extend(text.iter().flat_map(|unit| unit.to_be_bytes()));
    client.write_all(&response).await?;
    client.shutdown().await?;
    tokio::io::copy(client, &mut tokio::io::sink()).await?;
    Ok(())
}

fn render(config: &Config, online: usize, latency: Latency) -> String {
    let motd = &config.motd;
    let upstream = motd.upstream_addr.as_str();
    let client_latency = render_latency(latency.client_rtt_ms);
    let upstream_latency = render_latency(latency.upstream_ping_ms);
    let total_latency = render_latency(latency.total_ms());
    let replacements: [(&str, &dyn Display); 11] = [
        ("{online_player}", &online),
        ("{motd_target_addr}", &upstream),
        (
            "{ping_target_addr}",
            &motd.ping_target_addr.as_deref().unwrap_or(upstream),
        ),
        (
            "{favicon_target_addr}",
            &motd.favicon.target_addr.as_deref().unwrap_or(upstream),
        ),
        ("{relay_mode}", &config.network.relay.mode),
        ("{ping_mode}", &motd.ping_mode),
        ("{favicon_mode}", &motd.favicon.mode),
        ("{upstream_addr}", &upstream),
        ("{client_latency}", &client_latency),
        ("{upstream_latency}", &upstream_latency),
        ("{total_latency}", &total_latency),
    ];
    replacements
        .into_iter()
        .filter(|(placeholder, _)| motd.local_json.contains(placeholder))
        .fold(motd.local_json.clone(), |json, (placeholder, value)| {
            json.replace(placeholder, &value.to_string())
        })
}

fn render_latency(value: Option<u32>) -> String {
    value
        .map(|ms| format!("{ms}ms"))
        .unwrap_or_else(|| "unknown".to_owned())
}

async fn status_json(
    config: &Config,
    handshake: &HandshakeC2s,
    online: usize,
    latency: Latency,
    upstream: &mut Option<UpstreamStatus>,
) -> Result<String> {
    let motd = &config.motd;
    let json = match motd.mode {
        MotdMode::Local => render(config, online, latency),
        MotdMode::Upstream => UpstreamStatus::reuse(upstream, &motd.upstream_addr, handshake, motd)
            .await?
            .json
            .clone(),
    };
    let Ok(Value::Object(mut status)) = serde_json::from_str(&json) else {
        return Ok(json);
    };
    if let Some(Value::Object(version)) = status.get_mut("version") {
        let protocol = match motd.protocol {
            MotdProtocol::Client => handshake.protocol_version.0,
            MotdProtocol::NegativeOne => -1,
        };
        version.insert("protocol".to_owned(), protocol.into());
    }

    match motd.favicon.mode {
        MotdFaviconMode::Json => {}
        MotdFaviconMode::Remove => {
            status.remove("favicon");
        }
        MotdFaviconMode::Path => {
            if let Some(path) = &motd.favicon.path {
                match tokio::fs::read(path).await {
                    Ok(bytes) => {
                        let mime = mime_guess::from_path(path).first_or_octet_stream();
                        let favicon = format!(
                            "data:{};base64,{}",
                            mime.essence_str(),
                            STANDARD.encode(bytes)
                        );
                        status.insert("favicon".to_owned(), favicon.into());
                    }
                    Err(error) => {
                        warn!(path = %path.display(), error = %error, "failed to read favicon");
                    }
                }
            }
        }
        MotdFaviconMode::Passthrough => {
            let target = motd
                .favicon
                .target_addr
                .as_deref()
                .unwrap_or(&motd.upstream_addr);
            let upstream_json = &UpstreamStatus::reuse(upstream, target, handshake, motd)
                .await?
                .json;
            if let Ok(Value::Object(mut upstream_status)) = serde_json::from_str(upstream_json)
                && let Some(favicon) = upstream_status.remove("favicon")
            {
                status.insert("favicon".to_owned(), favicon);
            }
        }
    }
    Ok(Value::Object(status).to_string())
}

fn legacy_text(component: &Value) -> String {
    match component {
        Value::String(text) => text.clone(),
        Value::Array(components) => components.iter().map(legacy_text).collect(),
        Value::Object(component) => format!(
            "{}{}",
            component
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            component.get("extra").map(legacy_text).unwrap_or_default()
        ),
        _ => String::new(),
    }
}

struct UpstreamStatus {
    target: String,
    stream: TcpStream,
    packet_io: PacketIo,
    json: String,
}

impl UpstreamStatus {
    async fn connect(target: &str, handshake: &HandshakeC2s, motd: &MotdConfig) -> Result<Self> {
        let mut handshake = handshake.clone();
        handshake.rewrite_addr(
            &motd
                .upstream_addr
                .parse()
                .context("parse motd.upstream_addr")?,
        );
        let mut request = encode(&handshake)?;
        request.extend(encode(&QueryRequestC2s)?);

        let mut stream = timeout(
            Duration::from_millis(motd.upstream_ping_timeout_ms),
            TcpStream::connect(target),
        )
        .await
        .unwrap_or_else(|elapsed| Err(elapsed.into()))
        .with_context(|| format!("connect to status upstream {target}"))?;
        stream.set_nodelay(true)?;
        stream
            .write_all(&request)
            .await
            .context("write upstream status request")?;

        let mut packet_io = PacketIo::default();
        let json = packet_io
            .read_frame(&mut stream, MAX_STATUS_RESPONSE_SIZE)
            .await
            .context("read upstream status response")?
            .decode::<QueryResponseS2c>()?
            .json
            .to_owned();
        Ok(Self {
            target: target.to_owned(),
            stream,
            packet_io,
            json,
        })
    }

    async fn reuse<'a>(
        slot: &'a mut Option<Self>,
        target: &str,
        handshake: &HandshakeC2s,
        motd: &MotdConfig,
    ) -> Result<&'a mut Self> {
        if let Some(status) = slot.take().filter(|status| status.target == target) {
            return Ok(slot.insert(status));
        }
        Ok(slot.insert(Self::connect(target, handshake, motd).await?))
    }

    async fn ping(&mut self, payload: u64) -> Result<u64> {
        self.stream
            .write_all(&encode(&QueryPingC2s { payload })?)
            .await
            .context("write upstream ping")?;
        Ok(self
            .packet_io
            .read_frame(&mut self.stream, MAX_STATUS_PACKET_SIZE)
            .await
            .context("read upstream pong")?
            .decode::<QueryPongS2c>()?
            .payload)
    }
}
