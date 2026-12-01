#[cfg(test)]
mod test;

use std::collections::{BTreeMap, HashMap};
use std::mem;
use std::sync::Mutex;
use std::time::Duration;

use futures_util::future::join_all;
use prism::ConnectionSession;
use tokio::sync::Semaphore;
use tracing::{debug, info, warn};

use super::api::{Api, TrafficBody};

const CLOSED_REPORT_CONCURRENCY: u32 = 16;

pub(super) struct Traffic {
    sessions: Mutex<HashMap<String, Tracked>>,
    closed_limiter: Semaphore,
}

struct Tracked {
    session: ConnectionSession,
    reported: TrafficBody,
    sampled: TrafficBody,
}

impl Default for Traffic {
    fn default() -> Self {
        Self {
            sessions: Mutex::default(),
            closed_limiter: Semaphore::new(CLOSED_REPORT_CONCURRENCY as usize),
        }
    }
}

impl Traffic {
    pub(super) fn register(&self, session: &ConnectionSession) {
        let Some(cid) = session.connection_id() else {
            return;
        };
        let mut sessions = self.sessions.lock().unwrap();
        sessions.insert(
            cid.to_owned(),
            Tracked {
                session: session.clone(),
                reported: TrafficBody::default(),
                sampled: TrafficBody::default(),
            },
        );
        debug!(
            active = sessions.len(),
            "registered connection for traffic reporting"
        );
    }

    pub(super) async fn finish(&self, api: &Api, session: &ConnectionSession) {
        let Some(cid) = session.connection_id() else {
            return;
        };
        let _permit = self.closed_limiter.acquire().await;
        if self.sessions.lock().unwrap().remove(cid).is_some() {
            report_closed(api, cid, session).await;
        }
    }

    pub(super) async fn finish_all(&self, api: &Api) {
        let sessions = mem::take(&mut *self.sessions.lock().unwrap());
        info!(
            active = sessions.len(),
            "reporting active connections as closed"
        );
        join_all(sessions.iter().map(|(cid, tracked)| async {
            let _permit = self.closed_limiter.acquire().await;
            report_closed(api, cid, &tracked.session).await;
        }))
        .await;
        let _ = self
            .closed_limiter
            .acquire_many(CLOSED_REPORT_CONCURRENCY)
            .await;
    }

    pub(super) async fn report(&self, api: &Api, elapsed: Duration) {
        let mut total = TrafficBody::default();
        let mut delta = TrafficBody::default();
        let (active, entries): (_, BTreeMap<_, _>) = {
            let mut sessions = self.sessions.lock().unwrap();
            let entries = sessions
                .iter_mut()
                .filter_map(|(cid, tracked)| {
                    let current = TrafficBody {
                        send_bytes: tracked.session.upload(),
                        recv_bytes: tracked.session.download(),
                    };
                    total.send_bytes += current.send_bytes;
                    total.recv_bytes += current.recv_bytes;
                    delta.send_bytes += current.send_bytes - tracked.sampled.send_bytes;
                    delta.recv_bytes += current.recv_bytes - tracked.sampled.recv_bytes;
                    tracked.sampled = current;
                    (current != tracked.reported).then(|| (cid.clone(), current))
                })
                .collect();
            (sessions.len(), entries)
        };
        if active == 0 {
            return;
        }
        let mbps = |bytes: u64| bytes as f64 * 8.0 / elapsed.as_secs_f64() / 1_000_000.0;
        info!(
            active,
            upload_mbps = mbps(delta.send_bytes),
            download_mbps = mbps(delta.recv_bytes),
            total_upload_bytes = total.send_bytes,
            total_download_bytes = total.recv_bytes,
            "traffic report"
        );
        if entries.is_empty() {
            return;
        }

        match api.traffic(&entries).await {
            Ok(connections_to_end) => {
                let mut sessions = self.sessions.lock().unwrap();
                for (cid, body) in entries {
                    if let Some(tracked) = sessions.get_mut(&cid) {
                        tracked.reported = body;
                    }
                }
                for cid in &connections_to_end {
                    if let Some(tracked) = sessions.get(cid) {
                        tracked.session.close();
                    }
                }
                if !connections_to_end.is_empty() {
                    info!(
                        close_count = connections_to_end.len(),
                        "closing connections requested by traffic api"
                    );
                }
            }
            Err(error) => warn!(
                error = format!("{error:#}"),
                report_count = entries.len(),
                "failed to report traffic"
            ),
        }
    }
}

async fn report_closed(api: &Api, cid: &str, session: &ConnectionSession) {
    if let Err(error) = api.closed(cid, session.upload(), session.download()).await {
        warn!(
            cid,
            error = format!("{error:#}"),
            "failed to report closed connection"
        );
    }
}
