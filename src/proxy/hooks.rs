use anyhow::{Context, Result};
use md5::{Digest, Md5};
use prism::{Config, ConnectionSession, LoginResult, PrismHooks};
use prism_minecraft::{HandshakeC2s, LoginHelloC2s, PacketIo};
use tokio::net::TcpStream;
use tracing::{info, warn};
use uuid::Builder;

use super::api::{Api, JoinDecision, JoinRequest};
use super::traffic::Traffic;
use crate::motd;

pub(super) struct NecronPrismHooks {
    pub(super) api: Api,
    pub(super) traffic: Traffic,
    pub(super) entry_node_key: String,
}

impl PrismHooks for NecronPrismHooks {
    async fn on_legacy_ping(
        &self,
        client: &mut TcpStream,
        config: &Config,
        online: usize,
    ) -> Result<()> {
        motd::serve_legacy_ping(client, config, online).await
    }

    async fn on_status_request(
        &self,
        packet_io: &mut PacketIo,
        client: &mut TcpStream,
        handshake: &HandshakeC2s,
        config: &Config,
        online: usize,
    ) -> Result<()> {
        motd::serve(packet_io, client, handshake, config, online).await
    }

    async fn on_login(
        &self,
        session: &ConnectionSession,
        handshake: &HandshakeC2s,
        login: &LoginHelloC2s<'_>,
        online: usize,
    ) -> Result<LoginResult> {
        let player_uuid = login
            .profile_id
            .unwrap_or_else(|| {
                Builder::from_md5_bytes(
                    Md5::digest(format!("OfflinePlayer:{}", login.username)).into(),
                )
                .into_uuid()
            })
            .to_string();
        session.record_player(login.username, &player_uuid);

        let request = JoinRequest {
            player_name: login.username,
            player_uuid: &player_uuid,
            client_addr: session.peer_addr(),
            client_host: &handshake.server_address,
            entry_node_key: &self.entry_node_key,
            prism_online: online,
            protocol_version: handshake.protocol_version.0,
        };
        match self.api.join(&request).await {
            Ok(JoinDecision::Allow {
                target_addr,
                rewrite_addr,
                connection_id,
            }) => {
                info!(
                    target_addr = %target_addr,
                    rewrite_addr = ?rewrite_addr,
                    "API allowed player join"
                );
                let result = LoginResult::Allow {
                    target_addr: target_addr.parse().context("parse login target address")?,
                    rewrite_addr: rewrite_addr
                        .as_deref()
                        .map(str::parse)
                        .transpose()
                        .context("parse login rewrite address")?,
                };
                if let Some(connection_id) = connection_id {
                    session.set_connection_id(connection_id);
                    self.traffic.register(session);
                }
                Ok(result)
            }
            Ok(JoinDecision::Deny { kick_reason }) => Ok(LoginResult::Deny { kick_reason }),
            Err(error) => {
                warn!(
                    error = format!("{error:#}"),
                    "join api failed, denying login"
                );
                Ok(LoginResult::Deny {
                    kick_reason:
                        "Authentication service is temporarily unavailable, please try again later."
                            .to_owned(),
                })
            }
        }
    }

    async fn on_connection_finished(&self, session: &ConnectionSession) {
        self.traffic.finish(&self.api, session).await;
    }
}
