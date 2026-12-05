use prism::Config;
use prism::config::{
    LatencyNeeds, MotdConfig, MotdFaviconMode, MotdMode, RelayMode, StatusPingMode,
};
use serde_json::Value;

use super::latency::Latency;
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
        "{online_player}|{motd_target_addr}|{ping_target_addr}|{favicon_target_addr}|{relay_mode}|{ping_mode}|{favicon_mode}|{upstream_addr}|{client_latency}|{upstream_latency}|{total_latency}",
        RelayMode::Async,
    );
    config.motd.ping_mode = StatusPingMode::Passthrough;
    config.motd.ping_target_addr = Some("ping.example:25565".to_owned());
    config.motd.favicon.mode = MotdFaviconMode::Passthrough;
    config.motd.favicon.target_addr = Some("icon.example:25565".to_owned());

    assert_eq!(
        render(
            &config,
            1,
            Latency {
                client_rtt_ms: Some(12),
                upstream_ping_ms: Some(34),
            },
        ),
        "1|motd.example:25565|ping.example:25565|icon.example:25565|async|passthrough|passthrough|motd.example:25565|12ms|34ms|46ms"
    );
}

#[test]
fn render_latency_placeholders_default_to_unknown() {
    let config = config(
        "{client_latency}|{upstream_latency}|{total_latency}",
        RelayMode::Async,
    );

    assert_eq!(
        render(&config, 0, Latency::default()),
        "unknown|unknown|unknown"
    );
}

#[test]
fn render_total_latency_uses_available_upstream_value() {
    let config = config("{total_latency}", RelayMode::Async);

    let rendered = render(
        &config,
        0,
        Latency {
            client_rtt_ms: None,
            upstream_ping_ms: Some(34),
        },
    );

    assert_eq!(rendered, "34ms");
}

#[test]
fn default_config_precomputes_latency_needs() {
    let config = Config::default();

    assert_eq!(
        config.motd.latency_needs,
        LatencyNeeds::for_config(&config.motd)
    );
    assert!(config.motd.latency_needs.client);
    assert!(config.motd.latency_needs.upstream);
}

#[test]
fn latency_needs_skip_probe_without_latency_placeholders() {
    let config = MotdConfig {
        mode: MotdMode::Local,
        local_json: "{\"description\":{\"text\":\"plain motd\"}}".to_owned(),
        ..MotdConfig::default()
    };

    let needs = LatencyNeeds::for_config(&config);

    assert!(!needs.client);
    assert!(!needs.upstream);
}

#[test]
fn latency_needs_total_placeholder_uses_client_and_upstream() {
    let config = MotdConfig {
        mode: MotdMode::Local,
        local_json: "{\"description\":{\"text\":\"{total_latency}\"}}".to_owned(),
        ..MotdConfig::default()
    };

    let needs = LatencyNeeds::for_config(&config);

    assert!(needs.client);
    assert!(needs.upstream);
}

#[test]
fn latency_needs_ignore_upstream_mode_template() {
    let config = MotdConfig {
        mode: MotdMode::Upstream,
        local_json: "{\"description\":{\"text\":\"{total_latency}\"}}".to_owned(),
        ..MotdConfig::default()
    };

    let needs = LatencyNeeds::for_config(&config);

    assert!(!needs.client);
    assert!(!needs.upstream);
}

#[test]
fn latency_needs_individual_placeholders() {
    let config = MotdConfig {
        mode: MotdMode::Local,
        local_json: "{\"description\":{\"text\":\"{client_latency} {upstream_latency}\"}}"
            .to_owned(),
        ..MotdConfig::default()
    };

    let needs = LatencyNeeds::for_config(&config);

    assert!(needs.client);
    assert!(needs.upstream);
}

#[test]
fn render_uses_relay_label_and_target_fallbacks() {
    let config = config(
        "{motd_target_addr}|{ping_target_addr}|{favicon_target_addr}|{relay_mode}",
        RelayMode::IoUring,
    );

    assert_eq!(
        render(&config, 0, Latency::default()),
        "motd.example:25565|motd.example:25565|motd.example:25565|io_uring"
    );
}

#[test]
fn render_keeps_explicit_favicon_target_even_when_ping_falls_back() {
    let mut config = config("{ping_target_addr}|{favicon_target_addr}", RelayMode::Async);
    config.motd.favicon.target_addr = Some("icon.example:25565".to_owned());

    assert_eq!(
        render(&config, 0, Latency::default()),
        "motd.example:25565|icon.example:25565"
    );
}

#[test]
fn render_default_local_json_stays_valid_json() {
    let json: Value = serde_json::from_str(&render(&Config::default(), 1, Latency::default()))
        .expect("rendered MOTD JSON should parse");
    assert_eq!(json["players"]["online"], 1);
    assert_eq!(json["players"]["max"], 100);
}
