mod api;
mod hooks;
mod traffic;

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use acta::{
    AsyncMode, Format, Icons, JsonOptions, LevelLabels, Style, TracingGuard, Writer, WriterTarget,
};
use anyhow::{Context, Result};
use prism::PrismContext;
use tracing::level_filters::LevelFilter;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use self::api::Api;
use self::hooks::NecronPrismHooks;
use self::traffic::Traffic;
use crate::config::{self, ApiMode, LoggingConfig};

const CONFIG_PATH: &str = "config.toml";
const RELOAD_PATH: &str = ".reload";

pub async fn run() -> Result<()> {
    let config = config::load(Path::new(CONFIG_PATH))?;
    let guard = init_logging(&config.logging)?;
    info!(
        version = env!("CARGO_PKG_VERSION"),
        "starting necron-prism proxy"
    );

    if config.api.mode == ApiMode::Http && config.api.entry_node_key.is_none() {
        warn!(
            option = "api.entry_node_key",
            reason = "ENTRY_NODE_KEY should be specific when API_MODE is HTTP",
            "config option suppressed"
        );
    }
    let traffic_interval = Duration::from_millis(config.api.traffic_interval_ms);
    let ctx = Arc::new(PrismContext::new(
        config.prism,
        NecronPrismHooks {
            api: Api::new(&config.api)?,
            traffic: Traffic::default(),
            entry_node_key: config
                .api
                .entry_node_key
                .unwrap_or_else(|| "default".to_owned()),
        },
    ));

    tokio::select! {
        result = prism::run(ctx.clone()) => result?,
        () = async {
            let mut sampled_at = Instant::now();
            loop {
                tokio::time::sleep(traffic_interval).await;
                let elapsed = sampled_at.elapsed();
                sampled_at = Instant::now();
                let hooks = ctx.hooks();
                hooks.traffic.report(&hooks.api, elapsed).await;
            }
        } => {}
        () = watch_reload(&ctx, &guard) => {}
        result = shutdown_signal() => {
            result.context("listen for shutdown signal")?;
            info!("received shutdown signal, initiating graceful shutdown...");
            let hooks = ctx.hooks();
            if tokio::time::timeout(Duration::from_secs(5), hooks.traffic.finish_all(&hooks.api))
                .await
                .is_err()
            {
                warn!("timed out reporting closed connections");
            }
        }
    }
    info!("necron-prism shutdown complete");
    Ok(())
}

fn init_logging(logging: &LoggingConfig) -> Result<TracingGuard> {
    let stdout = Writer::stdout()
        .with_stacktrace(LevelFilter::OFF)
        .with_target(if logging.async_enabled {
            WriterTarget::AsyncStdout(AsyncMode::Custom { buffer_size: 4096 })
        } else {
            WriterTarget::Stdout
        })
        .with_format(match logging.format.clone() {
            Format::Compact(formatter) => Format::Compact(formatter.with_style(Style {
                icons: Icons::NERD,
                labels: LevelLabels::SHORT,
                ..Style::default()
            })),
            format => format,
        });
    let file = logging.file.clone().map(|file| {
        Writer::default()
            .with_stacktrace(LevelFilter::OFF)
            .with_target(WriterTarget::File(file))
            .with_format(Format::Json(JsonOptions {
                target: true,
                file: true,
                line_number: true,
                current_span: true,
                span_list: true,
                flatten_event: true,
            }))
    });
    Ok(acta::init(
        acta::Config::builder()
            .with_filter(EnvFilter::try_new(&logging.level)?)
            .with_writers([stdout].into_iter().chain(file))
            .build(),
    )?)
}

async fn watch_reload(ctx: &PrismContext<NecronPrismHooks>, guard: &TracingGuard) {
    let modified = || {
        fs::metadata(RELOAD_PATH)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    };
    let mut last = modified();
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let now = modified();
        if now <= last {
            continue;
        }
        last = now;
        info!("detected {RELOAD_PATH} file touch, reloading...");
        let reloaded = config::load(Path::new(CONFIG_PATH)).and_then(|config| {
            guard.set_filter(EnvFilter::try_new(&config.logging.level)?)?;
            Ok(config)
        });
        match reloaded {
            Ok(config) => ctx.update_config(config.prism),
            Err(error) => warn!(error = format!("{error:#}"), "reload failed"),
        }
    }
}

async fn shutdown_signal() -> io::Result<()> {
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?
            .recv()
            .await;
        Ok(())
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending();

    tokio::select! {
        result = tokio::signal::ctrl_c() => result,
        result = terminate => result,
    }
}
