use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use prism::config::MotdConfig;
use prism_minecraft::{HandshakeC2s, RuntimeAddress};
use tokio::net::TcpStream;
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
        // Only Local MOTD mode renders latency placeholders; resolve addresses and
        // probe the upstream, reusing a short-lived cache so client list refreshes do
        // not hammer the target with fresh TCP connections.
        let Some(target_addr) = ping_target_addr(config) else {
            debug!("[CONNECT/MOTD] upstream latency skipped: invalid ping target address");
            return Latency {
                client_rtt_ms,
                upstream_ping_ms: None,
            };
        };
        let Some(rewrite_addr) = rewrite_addr(config) else {
            debug!("[CONNECT/MOTD] upstream latency skipped: invalid rewrite address");
            return Latency {
                client_rtt_ms,
                upstream_ping_ms: None,
            };
        };
        let cache_key = CacheKey {
            target_addr: target_addr.to_string(),
            rewrite_addr: rewrite_addr.to_string(),
        };

        if let Some(cached) = cached_upstream_latency(&cache_key) {
            cached
        } else {
            let probe = match UpstreamStatus::connect(&cache_key.target_addr, handshake, config)
                .await
            {
                Ok(mut session) => {
                    let started = Instant::now();
                    match session.ping(0).await {
                        Ok(_) => Some(started.elapsed().as_millis() as u32),
                        Err(error) => {
                            debug!(error = %error, "[CONNECT/MOTD] upstream latency probe failed");
                            None
                        }
                    }
                }
                Err(error) => {
                    debug!(error = %error, "[CONNECT/MOTD] upstream latency probe failed");
                    None
                }
            };
            store_upstream_latency(cache_key, probe);
            probe
        }
    };

    Latency {
        client_rtt_ms,
        upstream_ping_ms,
    }
}

fn cached_upstream_latency(cache_key: &CacheKey) -> Option<Option<u32>> {
    let cache = UPSTREAM_LATENCY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let guard = cache.lock().ok()?;
    let cached = guard.get(cache_key)?;

    if cached.measured_at.elapsed() < UPSTREAM_LATENCY_TTL {
        Some(cached.value)
    } else {
        None
    }
}

fn store_upstream_latency(cache_key: CacheKey, value: Option<u32>) {
    let cache = UPSTREAM_LATENCY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = cache.lock() {
        guard.insert(
            cache_key,
            CachedLatency {
                measured_at: Instant::now(),
                value,
            },
        );
    }
}

fn ping_target_addr(config: &MotdConfig) -> Option<RuntimeAddress> {
    config
        .ping_target_addr
        .as_deref()
        .unwrap_or(&config.upstream_addr)
        .parse()
        .map_err(|error| debug!(%error, "[CONNECT/MOTD] invalid latency ping target address"))
        .ok()
}

fn rewrite_addr(config: &MotdConfig) -> Option<RuntimeAddress> {
    config
        .upstream_addr
        .parse()
        .map_err(|error| debug!(%error, "[CONNECT/MOTD] invalid latency rewrite address"))
        .ok()
}
