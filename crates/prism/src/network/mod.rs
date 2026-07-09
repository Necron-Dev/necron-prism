#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(not(target_os = "linux"), path = "platform_other.rs")]
mod platform;
#[cfg(target_os = "windows")]
mod windows;

use std::io;
use std::time::Duration;

use prism_minecraft::RuntimeAddress;
use socket2::{Domain, SockRef, TcpKeepalive};
use tokio::net::{TcpListener, TcpSocket, TcpStream, lookup_host};
use tracing::{debug, info};

use crate::config::{Config, NetworkSocketConfig};

pub(crate) fn canonicalize(mut config: Config) -> Config {
    #[cfg(not(all(target_os = "linux", feature = "linux-accel")))]
    unsupported(&mut config.network.relay.mode, "network.relay.mode");
    platform::canonicalize(&mut config.network.socket);
    config
}

#[cfg(not(all(target_os = "linux", feature = "linux-accel")))]
fn unsupported<T: Default + PartialEq>(value: &mut T, option: &str) {
    if std::mem::take(value) != T::default() {
        tracing::warn!(option, "config option unsupported by this build, ignoring");
    }
}

pub(crate) async fn listen(config: &NetworkSocketConfig) -> io::Result<TcpListener> {
    let addr = lookup_host(&config.listen_addr)
        .await?
        .next()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::AddrNotAvailable,
                "no socket address resolved",
            )
        })?;
    let socket = platform::socket(Domain::for_address(addr), config)?;
    socket.set_reuse_address(config.reuse_address)?;
    platform::configure_listener(&socket, config)?;
    socket.bind(&addr.into())?;
    socket.listen(config.listen_backlog as i32)?;
    socket.set_nonblocking(true)?;
    info!(
        listen_addr = %addr,
        multipath_tcp = config.multipath_tcp,
        "bound listener to socket address"
    );
    TcpListener::from_std(socket.into())
}

pub(crate) async fn connect(
    addr: &RuntimeAddress,
    config: &NetworkSocketConfig,
) -> io::Result<TcpStream> {
    let mut last_error = None;
    for resolved in lookup_host((addr.host.as_str(), addr.port)).await? {
        let attempt = async {
            let socket = platform::socket(Domain::for_address(resolved), config)?;
            socket.set_nonblocking(true)?;
            configure_stream(SockRef::from(&socket), config)?;
            platform::configure_connect(&socket, config)?;
            TcpSocket::from_std_stream(socket.into())
                .connect(resolved)
                .await
        };
        match attempt.await {
            Ok(stream) => return Ok(stream),
            Err(error) => {
                debug!(resolved_addr = %resolved, error = %error, "upstream connect attempt failed");
                last_error = Some(error);
            }
        }
    }
    Err(last_error.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            "no socket address resolved",
        )
    }))
}

pub(crate) fn configure_stream(
    socket: SockRef<'_>,
    config: &NetworkSocketConfig,
) -> io::Result<()> {
    socket.set_tcp_nodelay(config.tcp_nodelay)?;
    socket.set_keepalive(config.tcp_keepalive)?;
    if config.tcp_keepalive
        && let Some(secs) = config.keepalive_secs.filter(|&secs| secs > 0)
    {
        let mut keepalive = TcpKeepalive::new().with_time(Duration::from_secs(secs));
        if let Some(secs) = config.keepalive_interval_secs.filter(|&secs| secs > 0) {
            keepalive = keepalive.with_interval(Duration::from_secs(secs));
        }
        if let Some(retries) = config.keepalive_retries.filter(|&retries| retries > 0) {
            keepalive = keepalive.with_retries(retries);
        }
        socket.set_tcp_keepalive(&keepalive)?;
    }
    if let Some(size) = config.recv_buffer_size {
        socket.set_recv_buffer_size(size)?;
    }
    if let Some(size) = config.send_buffer_size {
        socket.set_send_buffer_size(size)?;
    }
    platform::configure_stream(&socket, config)
}

#[cfg(target_os = "linux")]
pub fn get_client_rtt_ms(stream: &TcpStream) -> Option<u32> {
    let mut info: libc::tcp_info = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::tcp_info>() as libc::socklen_t;
    let ret = unsafe {
        use std::os::fd::AsRawFd;

        libc::getsockopt(
            stream.as_raw_fd(),
            libc::IPPROTO_TCP,
            libc::TCP_INFO,
            &mut info as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    if ret != 0 || info.tcpi_rtt == 0 {
        return None;
    }

    micros_to_millis_ceil(info.tcpi_rtt)
}

#[cfg(target_os = "windows")]
pub fn get_client_rtt_ms(stream: &TcpStream) -> Option<u32> {
    windows::get_client_rtt_ms(stream)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn get_client_rtt_ms(_stream: &TcpStream) -> Option<u32> {
    None
}

fn micros_to_millis_ceil(micros: u32) -> Option<u32> {
    (micros != 0).then_some(micros.saturating_add(999) / 1000)
}
