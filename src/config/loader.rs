use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use prism::config::{LatencyNeeds, MotdFaviconMode, MotdMode};

use super::{ApiMode, NecronPrismConfig};

pub(crate) fn load(path: &Path) -> Result<NecronPrismConfig> {
    if !path.exists() {
        let content = toml::to_string_pretty(&NecronPrismConfig::default())
            .context("failed to serialize default config")?;
        fs::write(path, format!("#:schema ./config.schema.json\n\n{content}"))
            .with_context(|| format!("failed to write default config {}", path.display()))?;
    }
    let content = fs::read_to_string(path)
        .with_context(|| format!("failed to read config {}", path.display()))?;
    parse(&content).with_context(|| format!("failed to parse config {}", path.display()))
}

pub(super) fn parse(content: &str) -> Result<NecronPrismConfig> {
    let mut config: NecronPrismConfig = toml::from_str(content)?;
    let (socket, motd, api) = (
        &config.prism.network.socket,
        &config.prism.motd,
        &config.api,
    );
    ensure!(
        !socket.listen_addr.is_empty(),
        "network.socket.listen_addr cannot be empty"
    );
    ensure!(
        !motd.local_json.is_empty(),
        "motd.local_json cannot be empty"
    );
    ensure!(
        motd.mode != MotdMode::Local || motd.local_json.contains('{'),
        "motd.local_json must contain template placeholders (e.g. {{online_player}})"
    );
    ensure!(
        !motd.upstream_addr.is_empty(),
        "motd.upstream_addr cannot be empty"
    );
    ensure!(
        !api.mock_target_addr.is_empty(),
        "api.mock_target_addr cannot be empty"
    );
    ensure!(
        api.mode != ApiMode::Http || api.base_url.is_some(),
        "api.base_url is required when api.mode is \"http\""
    );
    ensure!(
        motd.favicon.mode != MotdFaviconMode::Path || motd.favicon.path.is_some(),
        "motd.favicon.path is required when motd.favicon.mode is \"path\""
    );

    config.prism.motd.latency_needs = LatencyNeeds::for_config(&config.prism.motd);
    Ok(config)
}
