pub mod config;
mod hooks;
mod network;
mod relay;
mod session;
mod transport;

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use arc_swap::ArcSwap;

pub use config::Config;
pub use hooks::{LoginResult, PrismHooks};
pub use network::get_client_rtt_ms;
pub use session::ConnectionSession;
pub use transport::run;

pub struct PrismContext<H> {
    config: ArcSwap<Config>,
    hooks: H,
    online: AtomicUsize,
}

impl<H: PrismHooks> PrismContext<H> {
    pub fn new(config: Config, hooks: H) -> Self {
        Self {
            config: ArcSwap::from_pointee(network::canonicalize(config)),
            hooks,
            online: AtomicUsize::new(0),
        }
    }

    pub fn hooks(&self) -> &H {
        &self.hooks
    }

    pub fn update_config(&self, config: Config) {
        self.config.store(Arc::new(network::canonicalize(config)));
    }
}
