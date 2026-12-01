use std::io;

use anyhow::{Context, Result, bail, ensure};
use tokio::io::{AsyncRead, AsyncReadExt};
use valence_protocol::var_int::VarIntDecodeError;
use valence_protocol::{Decode, Packet, VarInt};

pub struct PacketIo {
    buf: Vec<u8>,
    read_size: usize,
}

impl Default for PacketIo {
    fn default() -> Self {
        Self::new(16 * 1024)
    }
}

impl PacketIo {
    pub fn new(read_size: usize) -> Self {
        Self {
            buf: Vec::new(),
            read_size,
        }
    }

    pub fn queue(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn buffered(&self) -> &[u8] {
        &self.buf
    }

    pub async fn read_frame<R: AsyncRead + Unpin>(
        &mut self,
        reader: &mut R,
        max_size: usize,
    ) -> Result<Frame> {
        loop {
            if let Some(frame) = self.next_frame(max_size)? {
                return Ok(frame);
            }
            self.buf.reserve(self.read_size);
            if reader
                .read_buf(&mut self.buf)
                .await
                .context("read packet frame")?
                == 0
            {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof))
                    .context("read packet frame");
            }
        }
    }

    fn next_frame(&mut self, max_size: usize) -> Result<Option<Frame>> {
        let mut r = self.buf.as_slice();
        let len = match VarInt::decode_partial(&mut r) {
            Ok(len) => len,
            Err(VarIntDecodeError::Incomplete) => return Ok(None),
            Err(VarIntDecodeError::TooLarge) => bail!("malformed packet length"),
        };
        ensure!(len >= 0, "negative packet length {len}");
        let header = self.buf.len() - r.len();
        let size = header + len as usize;
        ensure!(
            size <= max_size,
            "packet is too large: {size} bytes > {max_size} bytes"
        );
        if self.buf.len() < size {
            return Ok(None);
        }

        let wire: Vec<u8> = self.buf.drain(..size).collect();
        let mut body = &wire[header..];
        let id = VarInt::decode(&mut body).context("decode packet id")?.0;
        let body_start = size - body.len();
        Ok(Some(Frame {
            id,
            wire,
            body_start,
        }))
    }
}

pub struct Frame {
    pub id: i32,
    wire: Vec<u8>,
    body_start: usize,
}

impl Frame {
    pub fn wire(&self) -> &[u8] {
        &self.wire
    }

    pub(crate) fn body(&self) -> &[u8] {
        &self.wire[self.body_start..]
    }

    pub fn decode<'a, P: Packet + Decode<'a>>(&'a self) -> Result<P> {
        ensure!(
            P::ID == self.id,
            "packet ID mismatch: expected {}, got {}",
            P::ID,
            self.id
        );
        let mut r = self.body();
        let packet = P::decode(&mut r)?;
        ensure!(
            r.is_empty(),
            "missed {} bytes while decoding packet {}",
            r.len(),
            P::NAME
        );
        Ok(packet)
    }
}
