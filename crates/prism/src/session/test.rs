use std::net::SocketAddr;
use std::sync::atomic::Ordering;

use super::ConnectionSession;

fn session() -> ConnectionSession {
    ConnectionSession::new(SocketAddr::from(([127, 0, 0, 1], 25565)))
}

#[test]
fn clones_share_traffic_counters() {
    let session = session();
    assert_eq!((session.upload(), session.download()), (0, 0));

    let clone = session.clone();
    session.upload_counter().fetch_add(100, Ordering::Relaxed);
    clone.download_counter().fetch_add(200, Ordering::Relaxed);

    assert_eq!((session.upload(), session.download()), (100, 200));
    assert_eq!((clone.upload(), clone.download()), (100, 200));
}

#[test]
fn concurrent_traffic_updates() {
    let session = session();
    std::thread::scope(|scope| {
        for i in 1..=4 {
            let session = &session;
            scope.spawn(move || {
                session
                    .upload_counter()
                    .fetch_add(100 * i, Ordering::Relaxed);
                session
                    .download_counter()
                    .fetch_add(50 * i, Ordering::Relaxed);
            });
        }
    });

    assert_eq!((session.upload(), session.download()), (1000, 500));
}

#[test]
fn keeps_first_connection_id() {
    let session = session();
    assert_eq!(session.connection_id(), None);

    session.set_connection_id("mock-1".to_owned());
    session.set_connection_id("mock-2".to_owned());

    assert_eq!(session.connection_id(), Some("mock-1"));
}
