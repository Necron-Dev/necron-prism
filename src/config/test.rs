use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use prism::config::RelayMode;

use super::ApiMode;
use super::loader::{load, parse};

#[test]
fn parse_minimal_config() {
    let config = parse(
        r#"[network.socket]
listen_addr = "127.0.0.1:25565"

[network.relay]

[api]
mode = "mock"
mock_target_addr = "127.0.0.1"
"#,
    )
    .unwrap();

    assert_eq!(config.api.mode, ApiMode::Mock);
    assert_eq!(config.prism.network.socket.listen_addr, "127.0.0.1:25565");
    assert_eq!(config.prism.network.relay.mode, RelayMode::Async);
}

#[cfg_attr(miri, ignore)]
#[test]
fn loader_writes_default_config_when_missing() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("necron-prism-config-{unique}"));
    fs::create_dir_all(&dir).unwrap();
    let config_path = dir.join("config.toml");

    let config = load(&config_path);
    let written = fs::read_to_string(&config_path);
    let _ = fs::remove_dir_all(&dir);
    let (config, written) = (config.unwrap(), written.unwrap());

    assert!(written.starts_with("#:schema ./config.schema.json"));
    assert!(written.contains("[network.relay]"));
    assert!(written.contains("mode = \"async\""));
    assert!(written.contains("[network.socket]"));
    assert!(written.contains("[api]"));
    assert!(written.contains("[logging]"));
    assert!(written.contains("level = \"info\""));
    assert_eq!(config.prism.network.socket.listen_addr, "0.0.0.0:25565");
}

#[test]
fn validate_requires_http_base_url() {
    let result = parse(
        r#"[network.socket]
listen_addr = "127.0.0.1:25565"

[api]
mode = "http"

[network.relay]
"#,
    );
    assert!(result.is_err());
}

#[test]
fn parse_explicit_relay_modes() {
    for (name, mode) in [
        ("splice", RelayMode::Splice),
        ("io_uring", RelayMode::IoUring),
    ] {
        let config = parse(&format!(
            r#"[network.socket]
listen_addr = "127.0.0.1:25565"

[network.relay]
mode = "{name}"

[api]
mode = "mock"
mock_target_addr = "127.0.0.1"
"#
        ))
        .unwrap();

        assert_eq!(config.prism.network.relay.mode, mode);
    }
}

#[test]
fn parse_ignores_removed_keys() {
    let config = parse(
        r#"[network.socket]
listen_addr = "127.0.0.1:25565"

[logging]
stats_log_interval_secs = 42

[api]
mode = "mock"
mock_target_addr = "127.0.0.1"
"#,
    )
    .unwrap();

    assert_eq!(config.logging.level, "info");
    assert_eq!(config.prism.network.relay.mode, RelayMode::Async);
}
