use std::io;
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use rustix::io::retry_on_intr;
use rustix::pipe::{PipeFlags, SpliceFlags, pipe_with, splice};
use socket2::SockRef;
use tokio::io::Interest;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_uring::buf::BoundedBuf;

use crate::session::ConnectionSession;

const SPLICE_FLAGS: SpliceFlags = SpliceFlags::MOVE.union(SpliceFlags::NONBLOCK);

pub(super) struct Job {
    client: std::net::TcpStream,
    upstream: std::net::TcpStream,
    session: ConnectionSession,
    buffer_size: usize,
    done: oneshot::Sender<io::Result<()>>,
}

pub(super) fn io_uring_worker() -> Option<mpsc::Permit<'static, Job>> {
    static WORKER: OnceLock<Option<mpsc::Sender<Job>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            start_io_uring_worker()
                .inspect_err(
                    |error| tracing::warn!(error = %error, "failed to start io_uring worker"),
                )
                .ok()
        })
        .as_ref()?
        .try_reserve()
        .ok()
}

fn start_io_uring_worker() -> io::Result<mpsc::Sender<Job>> {
    let (sender, mut receiver) = mpsc::channel::<Job>(1024);
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
    thread::Builder::new()
        .name("relay-io-uring".to_owned())
        .spawn(move || {
            let runtime = match tokio_uring::Runtime::new(&tokio_uring::builder()) {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(()));
            runtime.block_on(async move {
                while let Some(job) = receiver.recv().await {
                    tokio_uring::spawn(async move {
                        let result =
                            relay_uring(job.client, job.upstream, &job.session, job.buffer_size)
                                .await;
                        let _ = job.done.send(result);
                    });
                }
            });
        })?;
    ready_rx
        .recv()
        .map_err(|_| io::Error::other("io_uring worker exited during startup"))??;
    Ok(sender)
}

pub(super) async fn relay_io_uring(
    worker: mpsc::Permit<'static, Job>,
    client: TcpStream,
    upstream: TcpStream,
    session: &ConnectionSession,
    buffer_size: usize,
) -> io::Result<()> {
    let (done, result) = oneshot::channel();
    worker.send(Job {
        client: client.into_std()?,
        upstream: upstream.into_std()?,
        session: session.clone(),
        buffer_size,
        done,
    });
    result
        .await
        .map_err(|_| io::Error::other("io_uring worker dropped relay"))?
}

async fn relay_uring(
    client: std::net::TcpStream,
    upstream: std::net::TcpStream,
    session: &ConnectionSession,
    buffer_size: usize,
) -> io::Result<()> {
    client.set_nonblocking(false)?;
    upstream.set_nonblocking(false)?;
    let client = tokio_uring::net::TcpStream::from_std(client);
    let upstream = tokio_uring::net::TcpStream::from_std(upstream);
    let result = session
        .until_closed(async {
            tokio::try_join!(
                uring_copy(&client, &upstream, session.upload_counter(), buffer_size),
                uring_copy(&upstream, &client, session.download_counter(), buffer_size),
            )
            .map(drop)
        })
        .await
        .unwrap_or(Ok(()));
    let _ = client.shutdown(Shutdown::Both);
    let _ = upstream.shutdown(Shutdown::Both);
    result
}

async fn uring_copy(
    reader: &tokio_uring::net::TcpStream,
    writer: &tokio_uring::net::TcpStream,
    counter: &AtomicU64,
    buffer_size: usize,
) -> io::Result<()> {
    let mut buf = vec![0_u8; buffer_size];
    loop {
        let (read, next) = reader.read(buf).await;
        buf = next;
        let read = read?;
        if read == 0 {
            let _ = writer.shutdown(Shutdown::Write);
            return Ok(());
        }
        let (written, next) = writer.write_all(buf.slice(..read)).await;
        buf = next.into_inner();
        written?;
        counter.fetch_add(read as u64, Ordering::Relaxed);
    }
}

pub(super) fn pipes() -> io::Result<[(OwnedFd, OwnedFd); 2]> {
    Ok([
        pipe_with(PipeFlags::CLOEXEC)?,
        pipe_with(PipeFlags::CLOEXEC)?,
    ])
}

pub(super) async fn relay_splice(
    client: &TcpStream,
    upstream: &TcpStream,
    [upload, download]: [(OwnedFd, OwnedFd); 2],
    session: &ConnectionSession,
    chunk_size: usize,
) -> io::Result<()> {
    tokio::try_join!(
        splice_copy(
            client,
            upstream,
            upload,
            session.upload_counter(),
            chunk_size
        ),
        splice_copy(
            upstream,
            client,
            download,
            session.download_counter(),
            chunk_size
        ),
    )?;
    Ok(())
}

async fn splice_copy(
    src: &TcpStream,
    dst: &TcpStream,
    (pipe_read, pipe_write): (OwnedFd, OwnedFd),
    counter: &AtomicU64,
    chunk_size: usize,
) -> io::Result<()> {
    loop {
        let read = src
            .async_io(Interest::READABLE, || {
                splice_once(src, &pipe_write, chunk_size)
            })
            .await?;
        if read == 0 {
            let _ = SockRef::from(dst).shutdown(Shutdown::Write);
            return Ok(());
        }
        let mut pending = read;
        while pending > 0 {
            let written = dst
                .async_io(Interest::WRITABLE, || splice_once(&pipe_read, dst, pending))
                .await?;
            pending -= written;
            counter.fetch_add(written as u64, Ordering::Relaxed);
        }
    }
}

fn splice_once(src: impl AsFd, dst: impl AsFd, len: usize) -> io::Result<usize> {
    let (src, dst) = (src.as_fd(), dst.as_fd());
    Ok(retry_on_intr(|| {
        splice(src, None, dst, None, len, SPLICE_FLAGS)
    })?)
}
