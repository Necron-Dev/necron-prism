use std::borrow::Cow;
use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use prism_minecraft::{
    Frame, HandshakeC2s, HandshakeNextState, LoginDisconnectS2c, MAGIC, MAX_HANDSHAKE_PACKET_SIZE,
    MAX_LOGIN_PACKET_SIZE, PacketIo, Text, decode_login_hello, encode,
};
use socket2::SockRef;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::{Instrument, debug, info, trace, warn};

use crate::config::Config;
use crate::hooks::{LoginResult, PrismHooks};
use crate::session::ConnectionSession;
use crate::{PrismContext, network, relay};

pub async fn run<H: PrismHooks>(ctx: Arc<PrismContext<H>>) -> Result<()> {
    let config = ctx.config.load_full();
    let listener = network::listen(&config.network.socket)
        .await
        .context("bind listener")?;
    loop {
        match listener.accept().await {
            Ok((stream, peer_addr)) => {
                let session = ConnectionSession::new(peer_addr);
                let span = session.span().clone();
                tokio::spawn(handle(ctx.clone(), stream, session).instrument(span));
            }
            Err(error) => {
                warn!(error = %error, "failed to accept inbound connection");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

async fn handle<H: PrismHooks>(
    ctx: Arc<PrismContext<H>>,
    mut client: TcpStream,
    session: ConnectionSession,
) {
    let started = Instant::now();
    let config = ctx.config.load_full();
    if let Err(error) = network::configure_stream(SockRef::from(&client), &config.network.socket) {
        warn!(error = %error, "failed to apply inbound socket options");
    }

    let deadline = Duration::from_millis(config.network.socket.first_packet_timeout_ms);
    let login = match timeout(deadline, greet(&ctx, &config, &mut client)).await {
        Ok(Ok(Some(login))) => login,
        Ok(Ok(None)) => {
            debug!(
                elapsed_ms = started.elapsed().as_millis(),
                "connection closed"
            );
            return;
        }
        Ok(Err(error)) if is_disconnect(&error) => {
            debug!(error = format!("{error:#}"), "connection closed");
            return;
        }
        Ok(Err(error)) => {
            warn!(error = format!("{error:#}"), "connection failed");
            return;
        }
        Err(_) => {
            warn!(
                timeout_ms = deadline.as_millis(),
                "client handshake timed out"
            );
            return;
        }
    };

    let result = proxy(&ctx, &config, client, &session, login).await;
    let elapsed_ms = started.elapsed().as_millis();
    let (upload_bytes, download_bytes) = (session.upload(), session.download());
    match result {
        Ok(()) => info!(
            elapsed_ms,
            upload_bytes, download_bytes, "connection closed"
        ),
        Err(error) if is_disconnect(&error) => info!(
            error = format!("{error:#}"),
            elapsed_ms, upload_bytes, download_bytes, "connection closed"
        ),
        Err(error) => warn!(
            error = format!("{error:#}"),
            elapsed_ms, upload_bytes, download_bytes, "connection failed"
        ),
    }
}

async fn greet<H: PrismHooks>(
    ctx: &PrismContext<H>,
    config: &Config,
    client: &mut TcpStream,
) -> Result<Option<(HandshakeC2s, PacketIo, Frame)>> {
    let first = client.read_u8().await.context("read first byte")?;
    if first == 0xFE {
        ctx.hooks
            .on_legacy_ping(client, config, ctx.online.load(Ordering::Relaxed))
            .await
            .context("serve legacy ping")?;
        return Ok(None);
    }

    let mut packet_io = PacketIo::new(config.network.buffer.packet_read_buffer_size);
    packet_io.queue(&[first]);
    let frame = packet_io
        .read_frame(client, MAX_HANDSHAKE_PACKET_SIZE)
        .await
        .context("read handshake")?;
    if frame.id == MAGIC {
        client
            .write_all(b"necron-prism")
            .await
            .context("write magic response")?;
        client.shutdown().await.context("shutdown magic stream")?;
        return Ok(None);
    }

    let handshake = frame.decode::<HandshakeC2s>().context("decode handshake")?;
    trace!(
        protocol_version = handshake.protocol_version.0,
        next_state = ?handshake.next_state,
        server_address = %handshake.server_address,
        server_port = handshake.server_port,
        "handshake decoded"
    );
    if handshake.next_state == HandshakeNextState::Status {
        ctx.hooks
            .on_status_request(
                &mut packet_io,
                client,
                &handshake,
                config,
                ctx.online.load(Ordering::Relaxed),
            )
            .await
            .context("serve status")?;
        return Ok(None);
    }

    let login = packet_io
        .read_frame(client, MAX_LOGIN_PACKET_SIZE)
        .await
        .context("read login start")?;
    Ok(Some((handshake, packet_io, login)))
}

async fn proxy<H: PrismHooks>(
    ctx: &PrismContext<H>,
    config: &Config,
    mut client: TcpStream,
    session: &ConnectionSession,
    (mut handshake, packet_io, login): (HandshakeC2s, PacketIo, Frame),
) -> Result<()> {
    let hello = decode_login_hello(&login).context("decode login start")?;
    let (target_addr, rewrite_addr) = match ctx
        .hooks
        .on_login(
            session,
            &handshake,
            &hello,
            ctx.online.load(Ordering::Relaxed),
        )
        .await?
    {
        LoginResult::Allow {
            target_addr,
            rewrite_addr,
        } => (target_addr, rewrite_addr),
        LoginResult::Deny { kick_reason } => {
            info!(kick_reason = %kick_reason, "player join denied");
            let packet = encode(&LoginDisconnectS2c {
                reason: Cow::Owned(Text::text(kick_reason)),
            })?;
            client
                .write_all(&packet)
                .await
                .context("write login disconnect")?;
            client.shutdown().await.context("shutdown denied stream")?;
            return Ok(());
        }
    };

    session.record_target_addr(&target_addr.to_string());
    handshake.rewrite_addr(rewrite_addr.as_ref().unwrap_or(&target_addr));
    ctx.online.fetch_add(1, Ordering::Relaxed);
    let result = async {
        let Some(upstream) = session
            .until_closed(async {
                let mut head = encode(&handshake).context("encode handshake")?;
                head.extend_from_slice(login.wire());
                head.extend_from_slice(packet_io.buffered());

                let socket = &config.network.socket;
                let mut upstream = timeout(
                    Duration::from_millis(socket.upstream_connect_timeout_ms),
                    network::connect(&target_addr, socket),
                )
                .await
                .with_context(|| {
                    format!(
                        "upstream connect timed out after {}ms",
                        socket.upstream_connect_timeout_ms
                    )
                })?
                .with_context(|| format!("connect to upstream {target_addr}"))?;
                info!("upstream connected");

                upstream
                    .write_all(&head)
                    .await
                    .context("write login to upstream")?;
                anyhow::Ok(upstream)
            })
            .await
        else {
            return Ok(());
        };
        relay::relay(client, upstream?, session, config)
            .await
            .context("relay")
    }
    .await;
    ctx.online.fetch_sub(1, Ordering::Relaxed);
    ctx.hooks.on_connection_finished(session).await;
    result
}

fn is_disconnect(error: &anyhow::Error) -> bool {
    error
        .chain()
        .filter_map(|cause| cause.downcast_ref::<io::Error>())
        .any(|error| {
            matches!(
                error.kind(),
                io::ErrorKind::ConnectionReset
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::UnexpectedEof
            )
        })
}
