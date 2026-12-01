use prism::Config;
use prism::config::{MotdFaviconMode, RelayMode, StatusPingMode};
use serde_json::Value;

use super::render;

fn config(local_json: &str, relay: RelayMode) -> Config {
    let mut config = Config::default();
    config.motd.local_json = local_json.to_owned();
    config.motd.upstream_addr = "motd.example:25565".to_owned();
    config.network.relay.mode = relay;
    config
}

#[test]
fn render_replaces_all_supported_placeholders() {
    let mut config = config(
        "{online_player}|{motd_target_addr}|{ping_target_addr}|{favicon_target_addr}|{relay_mode}|{ping_mode}|{favicon_mode}|{upstream_addr}",
        RelayMode::Async,
    );
    config.motd.ping_mode = StatusPingMode::Passthrough;
    config.motd.ping_target_addr = Some("ping.example:25565".to_owned());
    config.motd.favicon.mode = MotdFaviconMode::Passthrough;
    config.motd.favicon.target_addr = Some("icon.example:25565".to_owned());

    assert_eq!(
        render(&config, 1),
        "1|motd.example:25565|ping.example:25565|icon.example:25565|async|passthrough|passthrough|motd.example:25565"
    );
}

#[test]
fn render_uses_relay_label_and_target_fallbacks() {
    let config = config(
        "{motd_target_addr}|{ping_target_addr}|{favicon_target_addr}|{relay_mode}",
        RelayMode::IoUring,
    );

    assert_eq!(
        render(&config, 0),
        "motd.example:25565|motd.example:25565|motd.example:25565|io_uring"
    );
}

#[test]
fn render_keeps_explicit_favicon_target_even_when_ping_falls_back() {
    let mut config = config("{ping_target_addr}|{favicon_target_addr}", RelayMode::Async);
    config.motd.favicon.target_addr = Some("icon.example:25565".to_owned());

    assert_eq!(render(&config, 0), "motd.example:25565|icon.example:25565");
}

#[test]
fn render_default_local_json_stays_valid_json() {
    let json: Value = serde_json::from_str(&render(&Config::default(), 1))
        .expect("rendered MOTD JSON should parse");
    assert_eq!(json["players"]["online"], 1);
    assert_eq!(json["players"]["max"], 100);
}
