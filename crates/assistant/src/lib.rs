//! Ask a language model for panels, now or whenever a window has changed.
mod model;
mod queue;
pub use model::{Model, Reply, Stats};
pub use queue::{Pace, Queue};

/// All that is sent to the model, apart from its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub system: String,
    pub prompt: String,
}

pub trait Provider: Send + Sync + 'static {
    /// Blocks until the answer is complete. Gives up soon after `stopped` says
    /// so, and then any result will do.
    fn answer(&self, request: &Request, stopped: &dyn Fn() -> bool) -> anyhow::Result<String>;
}
