use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use smart_default::SmartDefault;
use strum::Display;

#[cfg(feature = "schema")]
use schemars::JsonSchema;

#[cfg(test)]
mod test;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(default)]
pub struct Config {
    pub network: NetworkConfig,
    pub motd: MotdConfig,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(default)]
pub struct NetworkConfig {
    pub socket: NetworkSocketConfig,
    pub relay: RelayConfig,
    pub buffer: BufferConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize, SmartDefault)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(default)]
pub struct NetworkSocketConfig {
    #[default("0.0.0.0:25565".to_owned())]
    pub listen_addr: String,
    #[default = true]
    pub multipath_tcp: bool,
    #[default = 5_000]
    pub first_packet_timeout_ms: u64,
    #[default = 5_000]
    pub upstream_connect_timeout_ms: u64,
    #[default = true]
    pub tcp_nodelay: bool,
    #[default = true]
    pub tcp_keepalive: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[default(Some(30))]
    pub keepalive_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[default(Some(5))]
    pub keepalive_interval_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[default(Some(3))]
    pub keepalive_retries: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recv_buffer_size: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_buffer_size: Option<usize>,
    #[default = true]
    pub reuse_address: bool,
    #[default = true]
    pub reuse_port: bool,
    #[default = 1024]
    pub listen_backlog: u32,
    #[default = true]
    pub tcp_fastopen: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tcp_fastopen_queue: Option<u32>,
    #[default = true]
    pub tcp_quickack: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[default(Some(0xB8))]
    pub ip_tos: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub congestion_control: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bind_interface: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fwmark: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[default(Some(16384))]
    pub tcp_notsent_lowat: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub so_busy_poll: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, SmartDefault)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(default)]
pub struct BufferConfig {
    #[default(64 * 1024)]
    pub relay_buffer_size: usize,
    #[default(64 * 1024)]
    pub io_uring_buffer_size: usize,
    #[default(64 * 1024)]
    pub splice_pipe_chunk_size: usize,
    #[default(16 * 1024)]
    pub packet_read_buffer_size: usize,
}

const DEFAULT_LOCAL_JSON: &str = concat!(
    r#"{"version":{"name":"§bnecron-prism §7status","protocol":-1},"#,
    r#""players":{"max":100,"online":{online_player},"sample":["#,
    r#"{"name":"§7mode §8> §f{relay_mode}","id":"00000000-0000-0000-0000-000000000001"},"#,
    r#"{"name":"§7ping §8> §b{ping_mode}","id":"00000000-0000-0000-0000-000000000002"},"#,
    r#"{"name":"§7target §8> §f{motd_target_addr}","id":"00000000-0000-0000-0000-000000000003"}]},"#,
    r#""description":{"text":"§bnecron-prism §8» §fclean minecraft relay\n"#,
    r#"§7online §f{online_player} §8| §7favicon §f{favicon_mode} §8| §7ping §b{ping_mode}\n"#,
    r#"§7latency §b{total_latency} §8| §7entry §f{client_latency} §8| §7upstream §f{upstream_latency}"}}"#,
);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LatencyNeeds {
    pub client: bool,
    pub upstream: bool,
}

impl LatencyNeeds {
    // The default MOTD template renders all latency placeholders.
    const DEFAULT_CONFIG: Self = Self {
        client: true,
        upstream: true,
    };

    pub fn for_config(config: &MotdConfig) -> Self {
        if config.mode != MotdMode::Local {
            return Self::default();
        }

        let template = &config.local_json;
        let needs_total = template.contains("{total_latency}");

        Self {
            client: needs_total || template.contains("{client_latency}"),
            upstream: needs_total || template.contains("{upstream_latency}"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, SmartDefault)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(default)]
pub struct MotdConfig {
    pub mode: MotdMode,
    #[default(DEFAULT_LOCAL_JSON.to_owned())]
    pub local_json: String,
    #[default("mc.hypixel.net:25565".to_owned())]
    pub upstream_addr: String,
    pub protocol: MotdProtocol,
    pub ping_mode: StatusPingMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ping_target_addr: Option<String>,
    #[default = 1_500]
    pub upstream_ping_timeout_ms: u64,
    pub favicon: MotdFaviconConfig,
    #[serde(skip)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    #[default(LatencyNeeds::DEFAULT_CONFIG)]
    pub latency_needs: LatencyNeeds,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(default)]
pub struct MotdFaviconConfig {
    pub mode: MotdFaviconMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_addr: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(default)]
pub struct RelayConfig {
    pub mode: RelayMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Display, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum RelayMode {
    #[default]
    Async,
    IoUring,
    Splice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Display, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum MotdMode {
    #[default]
    Local,
    Upstream,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Display, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum MotdProtocol {
    #[default]
    Client,
    #[strum(serialize = "-1")]
    NegativeOne,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Display, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum StatusPingMode {
    #[default]
    Local,
    #[strum(serialize = "0ms")]
    ZeroMs,
    Passthrough,
    Disconnect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Display, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum MotdFaviconMode {
    #[default]
    Json,
    Path,
    Passthrough,
    Remove,
}
