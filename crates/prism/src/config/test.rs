use super::{Config, RelayMode};

#[test]
fn default_config_has_expected_values() {
    let config = Config::default();
    assert_eq!(config.network.socket.listen_addr, "0.0.0.0:25565");
    assert_eq!(config.network.relay.mode, RelayMode::Async);
}

#[test]
fn canonicalize_keeps_relay_mode_only_when_supported() {
    for mode in [RelayMode::IoUring, RelayMode::Splice] {
        let mut config = Config::default();
        config.network.relay.mode = mode;
        let config = crate::network::canonicalize(config);

        #[cfg(all(target_os = "linux", feature = "linux-accel"))]
        assert_eq!(config.network.relay.mode, mode);
        #[cfg(not(all(target_os = "linux", feature = "linux-accel")))]
        assert_eq!(config.network.relay.mode, RelayMode::Async);
    }
}

#[test]
fn relay_mode_display_matches_config_names() {
    for (mode, expected) in [
        (RelayMode::Async, "async"),
        (RelayMode::IoUring, "io_uring"),
        (RelayMode::Splice, "splice"),
    ] {
        assert_eq!(mode.to_string(), expected);
    }
}
