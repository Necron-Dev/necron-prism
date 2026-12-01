use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use tokio::sync::watch;
use tracing::field::Empty;
use tracing::{Span, info, info_span};

#[cfg(test)]
mod test;

#[derive(Clone)]
pub struct ConnectionSession(Arc<Inner>);

struct Inner {
    peer_addr: SocketAddr,
    span: Span,
    connection_id: OnceLock<String>,
    close: watch::Sender<bool>,
    upload: AtomicU64,
    download: AtomicU64,
}

impl ConnectionSession {
    pub fn new(peer_addr: SocketAddr) -> Self {
        Self(Arc::new(Inner {
            peer_addr,
            span: info_span!(
                "connection",
                connection_id = Empty,
                peer_addr = %peer_addr,
                player_name = Empty,
                player_uuid = Empty,
                target_addr = Empty,
            ),
            connection_id: OnceLock::new(),
            close: watch::Sender::new(false),
            upload: AtomicU64::new(0),
            download: AtomicU64::new(0),
        }))
    }

    pub fn close(&self) {
        if !self.0.close.send_replace(true) {
            self.0.span.in_scope(|| info!("connection close requested"));
        }
    }

    pub(crate) async fn until_closed<T>(&self, future: impl Future<Output = T>) -> Option<T> {
        let mut close = self.0.close.subscribe();
        tokio::select! {
            biased;
            _ = close.wait_for(|&closed| closed) => None,
            output = future => Some(output),
        }
    }

    pub fn peer_addr(&self) -> SocketAddr {
        self.0.peer_addr
    }

    pub(crate) fn span(&self) -> &Span {
        &self.0.span
    }

    pub fn connection_id(&self) -> Option<&str> {
        self.0.connection_id.get().map(String::as_str)
    }

    pub fn set_connection_id(&self, connection_id: String) {
        let connection_id = self.0.connection_id.get_or_init(|| connection_id);
        self.0.span.record("connection_id", connection_id.as_str());
    }

    pub fn record_player(&self, name: &str, uuid: &str) {
        self.0.span.record("player_name", name);
        self.0.span.record("player_uuid", uuid);
    }

    pub(crate) fn record_target_addr(&self, target_addr: &str) {
        self.0.span.record("target_addr", target_addr);
    }

    pub fn upload(&self) -> u64 {
        self.0.upload.load(Ordering::Relaxed)
    }

    pub fn download(&self) -> u64 {
        self.0.download.load(Ordering::Relaxed)
    }

    pub(crate) fn upload_counter(&self) -> &AtomicU64 {
        &self.0.upload
    }

    pub(crate) fn download_counter(&self) -> &AtomicU64 {
        &self.0.download
    }
}
