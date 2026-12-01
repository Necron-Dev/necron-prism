mod packet_io;
mod protocol;
#[cfg(test)]
mod test;

pub use packet_io::{Frame, PacketIo};
pub use protocol::{HandshakeC2s, HandshakeNextState, RuntimeAddress, decode_login_hello, encode};
pub use valence_protocol::packets::login::{LoginDisconnectS2c, LoginHelloC2s};
pub use valence_protocol::packets::status::{
    QueryPingC2s, QueryPongS2c, QueryRequestC2s, QueryResponseS2c,
};
pub use valence_protocol::{Text, VarInt};

pub const MAX_HANDSHAKE_PACKET_SIZE: usize = 4096;
pub const MAX_STATUS_PACKET_SIZE: usize = 1024;
pub const MAX_STATUS_RESPONSE_SIZE: usize = 128 * 1024;
pub const MAX_LOGIN_PACKET_SIZE: usize = 1024;

pub const MAGIC: i32 = 0xDEAD0721u32 as i32;
