use anyhow::Result;
use prism_minecraft::{HandshakeC2s, LoginHelloC2s, PacketIo, RuntimeAddress};
use tokio::net::TcpStream;

use crate::config::Config;
use crate::session::ConnectionSession;

pub trait PrismHooks: Send + Sync + 'static {
    fn on_legacy_ping(
        &self,
        client: &mut TcpStream,
        config: &Config,
        online: usize,
    ) -> impl Future<Output = Result<()>> + Send;

    fn on_status_request(
        &self,
        packet_io: &mut PacketIo,
        client: &mut TcpStream,
        handshake: &HandshakeC2s,
        config: &Config,
        online: usize,
    ) -> impl Future<Output = Result<()>> + Send;

    fn on_login(
        &self,
        session: &ConnectionSession,
        handshake: &HandshakeC2s,
        login: &LoginHelloC2s<'_>,
        online: usize,
    ) -> impl Future<Output = Result<LoginResult>> + Send;

    fn on_connection_finished(
        &self,
        session: &ConnectionSession,
    ) -> impl Future<Output = ()> + Send;
}

pub enum LoginResult {
    Allow {
        target_addr: RuntimeAddress,
        rewrite_addr: Option<RuntimeAddress>,
    },
    Deny {
        kick_reason: String,
    },
}
