use std::ffi::CString;
use std::io;
use std::os::fd::AsRawFd;

use socket2::{Domain, Protocol, SockRef, Socket, Type};
use tracing::warn;

use crate::config::NetworkSocketConfig;

pub(super) fn canonicalize(config: &mut NetworkSocketConfig) {
    if config.multipath_tcp
        && let Err(error) = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::MPTCP))
            .and_then(|socket| super::configure_stream(SockRef::from(&socket), config))
    {
        warn!(
            option = "network.socket.multipath_tcp",
            error = %error,
            "multipath tcp unavailable with the configured socket options, ignoring"
        );
        config.multipath_tcp = false;
    }
}

pub(super) fn socket(domain: Domain, config: &NetworkSocketConfig) -> io::Result<Socket> {
    if config.multipath_tcp
        && let Ok(socket) = Socket::new(domain, Type::STREAM, Some(Protocol::MPTCP))
    {
        return Ok(socket);
    }
    Socket::new(domain, Type::STREAM, Some(Protocol::TCP))
}

pub(super) fn configure_listener(socket: &Socket, config: &NetworkSocketConfig) -> io::Result<()> {
    socket.set_reuse_port(config.reuse_port)?;
    configure(socket, config)?;
    if config.tcp_fastopen {
        let queue = config.tcp_fastopen_queue.unwrap_or(1024);
        best_effort(
            "TCP_FASTOPEN",
            setsockopt(socket, libc::IPPROTO_TCP, libc::TCP_FASTOPEN, queue),
        );
    }
    Ok(())
}

pub(super) fn configure_connect(socket: &Socket, config: &NetworkSocketConfig) -> io::Result<()> {
    configure(socket, config)?;
    if config.tcp_fastopen {
        best_effort(
            "TCP_FASTOPEN_CONNECT",
            setsockopt(socket, libc::IPPROTO_TCP, libc::TCP_FASTOPEN_CONNECT, 1),
        );
    }
    Ok(())
}

pub(super) fn configure_stream(socket: &Socket, config: &NetworkSocketConfig) -> io::Result<()> {
    if config.tcp_quickack {
        best_effort("TCP_QUICKACK", socket.set_tcp_quickack(true));
    }
    if let Some(tos) = config.ip_tos {
        best_effort("IP_TOS", socket.set_tos_v4(tos.into()));
    }
    if let Some(lowat) = config.tcp_notsent_lowat {
        best_effort("TCP_NOTSENT_LOWAT", socket.set_tcp_notsent_lowat(lowat));
    }
    if let Some(usecs) = config.so_busy_poll {
        best_effort("SO_BUSY_POLL", socket.set_busy_poll(usecs));
    }
    Ok(())
}

fn configure(socket: &Socket, config: &NetworkSocketConfig) -> io::Result<()> {
    if let Some(interface) = &config.bind_interface {
        socket.bind_device(Some(CString::new(interface.as_str())?.as_bytes()))?;
    }
    if let Some(mark) = config.fwmark {
        socket.set_mark(mark)?;
    }
    if let Some(algorithm) = &config.congestion_control {
        best_effort(
            "TCP_CONGESTION",
            socket.set_tcp_congestion(CString::new(algorithm.as_str())?.as_bytes()),
        );
    }
    Ok(())
}

fn best_effort(option: &str, result: io::Result<()>) {
    if let Err(error) = result {
        warn!(option, error = %error, "failed to set socket option");
    }
}

fn setsockopt(
    socket: &Socket,
    level: libc::c_int,
    name: libc::c_int,
    value: u32,
) -> io::Result<()> {
    let ret = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            level,
            name,
            (&raw const value).cast(),
            size_of::<u32>() as libc::socklen_t,
        )
    };
    if ret == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
