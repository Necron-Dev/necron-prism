use std::borrow::Cow;
use std::io::Cursor;
use std::str::FromStr;

use valence_protocol::uuid::Uuid;
use valence_protocol::{Encode, Text, VarInt};

use super::{
    Frame, HandshakeC2s, HandshakeNextState, LoginDisconnectS2c, LoginHelloC2s,
    MAX_HANDSHAKE_PACKET_SIZE, MAX_LOGIN_PACKET_SIZE, MAX_STATUS_PACKET_SIZE, PacketIo,
    QueryPongS2c, QueryRequestC2s, QueryResponseS2c, decode_login_hello, encode,
};

fn sample_handshake(server_address: &str, next_state: HandshakeNextState) -> HandshakeC2s {
    HandshakeC2s {
        protocol_version: VarInt(760),
        server_address: server_address.to_owned(),
        server_port: 25565,
        next_state,
    }
}

async fn read_frame(packet: Vec<u8>, max_size: usize) -> Frame {
    PacketIo::default()
        .read_frame(&mut Cursor::new(packet), max_size)
        .await
        .unwrap()
}

fn raw_login_packet(body: &[u8]) -> Vec<u8> {
    let mut packet = Vec::new();
    VarInt((1 + body.len()) as i32).encode(&mut packet).unwrap();
    VarInt(0).encode(&mut packet).unwrap();
    packet.extend_from_slice(body);
    packet
}

#[tokio::test]
async fn handshake_round_trip() {
    for next_state in [HandshakeNextState::Login, HandshakeNextState::Transfer] {
        let handshake = sample_handshake("example.com", next_state);
        let packet = encode(&handshake).unwrap();
        let frame = read_frame(packet.clone(), MAX_HANDSHAKE_PACKET_SIZE).await;

        assert_eq!(frame.decode::<HandshakeC2s>().unwrap(), handshake);
        assert_eq!(frame.wire(), packet);
    }
}

#[test]
fn rewrite_preserves_fml_suffix() {
    let mut handshake = sample_handshake("old.example\0FML\0", HandshakeNextState::Login);
    handshake.rewrite_addr(&"mc.hypixel.net:25566".parse().unwrap());

    assert_eq!(handshake.server_address, "mc.hypixel.net\0FML\0");
    assert_eq!(handshake.server_port, 25566);
}

#[tokio::test]
async fn status_packets_round_trip() {
    let frame = read_frame(encode(&QueryRequestC2s).unwrap(), MAX_STATUS_PACKET_SIZE).await;
    frame.decode::<QueryRequestC2s>().unwrap();

    let json = "{\"text\":\"hello\"}";
    let frame = read_frame(
        encode(&QueryResponseS2c { json }).unwrap(),
        MAX_STATUS_PACKET_SIZE,
    )
    .await;
    assert_eq!(frame.decode::<QueryResponseS2c>().unwrap().json, json);

    let frame = read_frame(
        encode(&QueryPongS2c { payload: 42 }).unwrap(),
        MAX_STATUS_PACKET_SIZE,
    )
    .await;
    assert_eq!(frame.decode::<QueryPongS2c>().unwrap().payload, 42);
}

#[tokio::test]
async fn login_disconnect_round_trip() {
    let packet = encode(&LoginDisconnectS2c {
        reason: Cow::Owned(Text::text("blocked")),
    })
    .unwrap();
    let frame = read_frame(packet, MAX_LOGIN_PACKET_SIZE).await;

    assert_eq!(
        *frame.decode::<LoginDisconnectS2c>().unwrap().reason,
        Text::from_str("{\"text\":\"blocked\"}").unwrap()
    );
}

#[tokio::test]
async fn decode_login_hello_formats() {
    let profile_id = Uuid::from_bytes([1; 16]);
    let mut name = Vec::new();
    "Me0wo".encode(&mut name).unwrap();

    let modern = encode(&LoginHelloC2s {
        username: "Me0wo",
        profile_id: Some(profile_id),
    })
    .unwrap();
    let without_profile = raw_login_packet(&name);
    let uuid_without_flag = raw_login_packet(&[name.as_slice(), &profile_id.into_bytes()].concat());

    for (packet, expected) in [
        (modern, Some(profile_id)),
        (without_profile, None),
        (uuid_without_flag, Some(profile_id)),
    ] {
        let frame = read_frame(packet, MAX_LOGIN_PACKET_SIZE).await;
        let login = decode_login_hello(&frame).unwrap();
        assert_eq!(login.username, "Me0wo");
        assert_eq!(login.profile_id, expected);
    }
}
