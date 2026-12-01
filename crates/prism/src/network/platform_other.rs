use std::io;

use socket2::{Domain, Protocol, Socket, Type};

use super::unsupported;
use crate::config::NetworkSocketConfig;

pub(super) fn canonicalize(config: &mut NetworkSocketConfig) {
    unsupported(&mut config.multipath_tcp, "network.socket.multipath_tcp");
    unsupported(&mut config.reuse_port, "network.socket.reuse_port");
    unsupported(&mut config.tcp_fastopen, "network.socket.tcp_fastopen");
    unsupported(&mut config.tcp_quickack, "network.socket.tcp_quickack");
    unsupported(&mut config.ip_tos, "network.socket.ip_tos");
    unsupported(
        &mut config.congestion_control,
        "network.socket.congestion_control",
    );
    unsupported(&mut config.bind_interface, "network.socket.bind_interface");
    unsupported(&mut config.fwmark, "network.socket.fwmark");
    unsupported(
        &mut config.tcp_notsent_lowat,
        "network.socket.tcp_notsent_lowat",
    );
    unsupported(&mut config.so_busy_poll, "network.socket.so_busy_poll");
}

pub(super) fn socket(domain: Domain, _: &NetworkSocketConfig) -> io::Result<Socket> {
    Socket::new(domain, Type::STREAM, Some(Protocol::TCP))
}

pub(super) fn configure_listener(_: &Socket, _: &NetworkSocketConfig) -> io::Result<()> {
    Ok(())
}

pub(super) fn configure_connect(_: &Socket, _: &NetworkSocketConfig) -> io::Result<()> {
    Ok(())
}

pub(super) fn configure_stream(_: &Socket, _: &NetworkSocketConfig) -> io::Result<()> {
    Ok(())
}
