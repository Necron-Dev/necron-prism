use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use prism::config::MotdConfig;
use prism_minecraft::HandshakeC2s;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::debug;

use super::UpstreamStatus;

const UPSTREAM_LATENCY_TTL: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Latency {
    pub client_rtt_ms: Option<u32>,
    pub upstream_ping_ms: Option<u32>,
}

impl Latency {
    pub(super) fn total_ms(self) -> Option<u32> {
        match (self.client_rtt_ms, self.upstream_ping_ms) {
            (Some(client), Some(upstream)) => client.checked_add(upstream),
            (Some(client), None) => Some(client),
            (None, Some(upstream)) => Some(upstream),
            (None, None) => None,
        }
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct CacheKey {
    target_addr: String,
    rewrite_addr: String,
}

#[derive(Clone, Copy, Debug)]
struct CachedLatency {
    measured_at: Instant,
    value: Option<u32>,
}

static UPSTREAM_LATENCY_CACHE: OnceLock<Mutex<HashMap<CacheKey, CachedLatency>>> = OnceLock::new();

pub(super) async fn measure(
    client: &TcpStream,
    config: &MotdConfig,
    handshake: &HandshakeC2s,
) -> Latency {
    let needs = config.latency_needs;
    let client_rtt_ms = if needs.client {
        prism::get_client_rtt_ms(client)
    } else {
        None
    };

    let upstream_ping_ms = if !needs.upstream {
        None
    } else {
        let target_addr = config
            .ping_target_addr
            .as_deref()
            .unwrap_or(&config.upstream_addr);
        let cache_key = CacheKey {
            target_addr: target_addr.to_owned(),
            rewrite_addr: config.upstream_addr.clone(),
        };

        let cached = {
            let cache = UPSTREAM_LATENCY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
            cache.lock().ok().and_then(|guard| {
                guard
                    .get(&cache_key)
                    .filter(|cached| cached.measured_at.elapsed() < UPSTREAM_LATENCY_TTL)
                    .map(|cached| cached.value)
            })
        };

        if let Some(cached) = cached {
            cached
        } else {
            let probe_timeout = Duration::from_millis(config.upstream_ping_timeout_ms);
            let measured = match timeout(probe_timeout, async {
                let mut session = UpstreamStatus::connect(target_addr, handshake, config).await?;
                let started = Instant::now();
                session.ping(0).await?;
                Ok::<u32, anyhow::Error>(started.elapsed().as_millis() as u32)
            })
            .await
            {
                Ok(Ok(ms)) => Some(ms),
                Ok(Err(error)) => {
                    debug!(error = %error, "[CONNECT/MOTD] upstream latency probe failed");
                    None
                }
                Err(_) => {
                    debug!(
                        timeout_ms = config.upstream_ping_timeout_ms,
                        "[CONNECT/MOTD] upstream latency probe timed out"
                    );
                    None
                }
            };
            if let Ok(mut cache) = UPSTREAM_LATENCY_CACHE
                .get_or_init(|| Mutex::new(HashMap::new()))
                .lock()
            {
                cache.insert(
                    cache_key,
                    CachedLatency {
                        measured_at: Instant::now(),
                        value: measured,
                    },
                );
            }
            measured
        }
    };

    Latency {
        client_rtt_ms,
        upstream_ping_ms,
    }
}
