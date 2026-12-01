use std::fmt;
use std::str::FromStr;

use anyhow::{Context, Result, ensure};
use valence_protocol::encode::PacketWriter;
use valence_protocol::packets::login::LoginHelloC2s;
use valence_protocol::uuid::Uuid;
use valence_protocol::{Decode, Encode, Packet, PacketState, VarInt, WritePacket, packet_id};

use crate::Frame;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeAddress {
    pub host: String,
    pub port: u16,
}

impl FromStr for RuntimeAddress {
    type Err = anyhow::Error;

    fn from_str(addr: &str) -> Result<Self> {
        let (host, port) = addr.rsplit_once(':').with_context(|| {
            format!("invalid address {addr} (expected host:port or [ipv6]:port)")
        })?;
        let host = host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
            .unwrap_or(host);
        ensure!(!host.is_empty(), "invalid address {addr}: empty host");
        Ok(Self {
            host: host.to_owned(),
            port: port
                .parse()
                .with_context(|| format!("invalid address {addr}: bad port"))?,
        })
    }
}

impl fmt::Display for RuntimeAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

#[derive(Clone, Debug, Encode, Decode, Packet, PartialEq)]
#[packet(id = packet_id::HANDSHAKE_C2S, state = PacketState::Handshaking)]
pub struct HandshakeC2s {
    pub protocol_version: VarInt,
    pub server_address: String,
    pub server_port: u16,
    pub next_state: HandshakeNextState,
}

impl HandshakeC2s {
    pub fn rewrite_addr(&mut self, addr: &RuntimeAddress) {
        let end = self
            .server_address
            .find('\0')
            .unwrap_or(self.server_address.len());
        self.server_address.replace_range(..end, &addr.host);
        self.server_port = addr.port;
    }
}

// valence_protocol 基于 1.20.1, 没有 1.20.5 才加入的 Transfer State, 直接反序列化会爆
// https://minecraft.wiki/w/Java_Edition_protocol/Packets#Clientbound
// https://docs.rs/valence_protocol/0.2.0-alpha.1/valence_protocol/packets/handshaking/handshake_c2s/enum.HandshakeNextState.html
#[derive(Copy, Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub enum HandshakeNextState {
    #[packet(tag = 1)]
    Status,
    #[packet(tag = 2)]
    Login,
    #[packet(tag = 3)]
    Transfer,
}

pub fn encode<P: Packet + Encode>(packet: &P) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    PacketWriter::new(&mut buf, None).write_packet_fallible(packet)?;
    Ok(buf)
}

pub fn decode_login_hello(frame: &Frame) -> Result<LoginHelloC2s<'_>> {
    ensure!(
        frame.id == LoginHelloC2s::ID,
        "packet ID mismatch: expected {}, got {}",
        LoginHelloC2s::ID,
        frame.id
    );
    let mut r = frame.body();
    let username = <&str>::decode(&mut r)?;
    ensure!(username.len() <= 64, "username is too long");
    let profile_id = match r.len() {
        16 => Some(Uuid::decode(&mut r)?),
        17 if r[0] <= 1 => Option::<Uuid>::decode(&mut r)?,
        _ => None,
    };
    Ok(LoginHelloC2s {
        username,
        profile_id,
    })
}
