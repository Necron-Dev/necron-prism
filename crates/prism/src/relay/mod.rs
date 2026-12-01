#[cfg(all(target_os = "linux", feature = "linux-accel"))]
mod linux;

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{ReadHalf, WriteHalf};

use crate::config::Config;
use crate::session::ConnectionSession;

pub(crate) async fn relay(
    mut client: TcpStream,
    mut upstream: TcpStream,
    session: &ConnectionSession,
    config: &Config,
) -> io::Result<()> {
    let buffer = &config.network.buffer;
    tracing::trace!(relay_mode = %config.network.relay.mode, "starting bidirectional relay");

    #[cfg(all(target_os = "linux", feature = "linux-accel"))]
    match config.network.relay.mode {
        crate::config::RelayMode::Async => {}
        crate::config::RelayMode::IoUring => match linux::io_uring_worker() {
            Some(worker) => {
                return linux::relay_io_uring(
                    worker,
                    client,
                    upstream,
                    session,
                    buffer.io_uring_buffer_size,
                )
                .await;
            }
            None => tracing::debug!("io_uring relay unavailable, falling back to async relay"),
        },
        crate::config::RelayMode::Splice => match linux::pipes() {
            Ok(pipes) => {
                return session
                    .until_closed(linux::relay_splice(
                        &client,
                        &upstream,
                        pipes,
                        session,
                        buffer.splice_pipe_chunk_size,
                    ))
                    .await
                    .unwrap_or(Ok(()));
            }
            Err(error) => {
                tracing::warn!(error = %error, "splice pipes unavailable, falling back to async relay");
            }
        },
    }

    let (mut client_read, mut client_write) = client.split();
    let (mut upstream_read, mut upstream_write) = upstream.split();
    session
        .until_closed(async {
            tokio::try_join!(
                copy(
                    &mut client_read,
                    &mut upstream_write,
                    session.upload_counter(),
                    buffer.relay_buffer_size,
                ),
                copy(
                    &mut upstream_read,
                    &mut client_write,
                    session.download_counter(),
                    buffer.relay_buffer_size,
                ),
            )
            .map(drop)
        })
        .await
        .unwrap_or(Ok(()))
}

async fn copy(
    reader: &mut ReadHalf<'_>,
    writer: &mut WriteHalf<'_>,
    counter: &AtomicU64,
    buffer_size: usize,
) -> io::Result<()> {
    let mut buf = vec![0; buffer_size];
    loop {
        let read = reader.read(&mut buf).await?;
        if read == 0 {
            let _ = writer.shutdown().await;
            return Ok(());
        }
        writer.write_all(&buf[..read]).await?;
        counter.fetch_add(read as u64, Ordering::Relaxed);
    }
}
