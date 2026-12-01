use std::net::SocketAddr;

use prism::ConnectionSession;

use super::Traffic;
use crate::config::ApiConfig;
use crate::proxy::api::Api;

fn session(cid: Option<&str>) -> ConnectionSession {
    let session = ConnectionSession::new(SocketAddr::from(([127, 0, 0, 1], 25565)));
    if let Some(cid) = cid {
        session.set_connection_id(cid.to_owned());
    }
    session
}

#[tokio::test]
async fn register_and_finish_track_active_connections() {
    let api = Api::new(&ApiConfig::default()).unwrap();
    let traffic = Traffic::default();
    let (first, second) = (session(Some("mock-1")), session(Some("mock-2")));
    let active = || traffic.sessions.lock().unwrap().len();

    traffic.register(&first);
    traffic.register(&second);
    assert_eq!(active(), 2);

    traffic.finish(&api, &first).await;
    assert_eq!(active(), 1);
    traffic.finish(&api, &first).await;
    assert_eq!(active(), 1);
}

#[tokio::test]
async fn sessions_without_connection_id_are_ignored() {
    let api = Api::new(&ApiConfig::default()).unwrap();
    let traffic = Traffic::default();
    let session = session(None);

    traffic.register(&session);
    assert!(traffic.sessions.lock().unwrap().is_empty());
    traffic.finish(&api, &session).await;
    assert!(traffic.sessions.lock().unwrap().is_empty());
}
