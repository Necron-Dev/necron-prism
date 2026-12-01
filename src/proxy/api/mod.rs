#[cfg(feature = "http-api")]
mod http;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Result;
use serde::Serialize;

use crate::config::{ApiConfig, ApiMode};

#[derive(Serialize)]
pub(super) struct JoinRequest<'a> {
    pub player_name: &'a str,
    pub player_uuid: &'a str,
    pub client_addr: SocketAddr,
    pub client_host: &'a str,
    pub entry_node_key: &'a str,
    pub prism_online: usize,
    pub protocol_version: i32,
}

pub(super) enum JoinDecision {
    Allow {
        target_addr: String,
        rewrite_addr: Option<String>,
        connection_id: Option<String>,
    },
    Deny {
        kick_reason: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(super) struct TrafficBody {
    pub send_bytes: u64,
    pub recv_bytes: u64,
}

pub(super) enum Api {
    #[cfg(feature = "http-api")]
    Http(http::HttpApi),
    Mock {
        config: ApiConfig,
        sequence: AtomicU64,
    },
}

#[cfg_attr(not(feature = "http-api"), allow(unused_variables))]
impl Api {
    pub(super) fn new(config: &ApiConfig) -> Result<Self> {
        Ok(match config.mode {
            #[cfg(feature = "http-api")]
            ApiMode::Http => Self::Http(http::HttpApi::new(config)?),
            #[cfg(not(feature = "http-api"))]
            ApiMode::Http => anyhow::bail!("http api support is disabled at compile time"),
            ApiMode::Mock => Self::Mock {
                config: config.clone(),
                sequence: AtomicU64::new(0),
            },
        })
    }

    pub(super) async fn join(&self, request: &JoinRequest<'_>) -> Result<JoinDecision> {
        Ok(match self {
            #[cfg(feature = "http-api")]
            Self::Http(api) => api.join(request).await?,
            Self::Mock { config, sequence } => match &config.mock_kick_reason {
                Some(kick_reason) => JoinDecision::Deny {
                    kick_reason: kick_reason.clone(),
                },
                None => JoinDecision::Allow {
                    target_addr: config.mock_target_addr.clone(),
                    rewrite_addr: config.mock_rewrite_addr.clone(),
                    connection_id: Some(format!(
                        "{}-{}",
                        config.mock_connection_id_prefix,
                        sequence.fetch_add(1, Ordering::Relaxed) + 1
                    )),
                },
            },
        })
    }

    pub(super) async fn traffic(
        &self,
        entries: &BTreeMap<String, TrafficBody>,
    ) -> Result<Vec<String>> {
        match self {
            #[cfg(feature = "http-api")]
            Self::Http(api) => api.traffic(entries).await,
            Self::Mock { .. } => Ok(Vec::new()),
        }
    }

    pub(super) async fn closed(&self, cid: &str, send: u64, recv: u64) -> Result<()> {
        match self {
            #[cfg(feature = "http-api")]
            Self::Http(api) => api.closed(cid, send, recv).await,
            Self::Mock { .. } => Ok(()),
        }
    }
}
