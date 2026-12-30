//! The desktop and the headless evaluator send identical, bounded requests.
//! Only the approved guide, previous generated source and prompt go on the wire.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

/// Optional server measurements. Ollama reports its durations in nanoseconds.
#[derive(Debug, Deserialize, Serialize)]
pub struct Stats {
    pub model: Option<String>,
    pub done_reason: Option<String>,
    pub prompt_eval_count: Option<u64>,
    pub eval_count: Option<u64>,
    pub load_duration: Option<u64>,
    pub prompt_eval_duration: Option<u64>,
    pub eval_duration: Option<u64>,
    pub total_duration: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct Generation {
    done: bool,
    pub response: String,
    #[serde(flatten)]
    pub stats: Stats,
}

pub const DEFAULT_PORT: u16 = 11434;

/// A loopback HTTP session. Clones share a shutdown boundary, so a caller
/// that needs independent cancellation should use a fresh client per turn.
#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    port: u16,
}

impl Default for Client {
    fn default() -> Self {
        Self::loopback(DEFAULT_PORT)
    }
}

impl Client {
    pub fn loopback(port: u16) -> Self {
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            // Shutdown interrupts reads and writes, but cannot interrupt
            // address resolution or a TCP connect already in progress.
            .timeout_resolve(Some(Duration::from_secs(2)))
            .timeout_connect(Some(Duration::from_secs(2)))
            .timeout_global(Some(Duration::from_secs(90)))
            .build()
            .into();
        Self { agent, port }
    }

    /// Close this session's open sockets and refuse any later requests,
    /// including through clones held by a worker.
    pub fn shutdown(self) {
        self.agent.shutdown();
    }

    pub fn generate(
        &self,
        model: &str,
        prompt: &str,
        system: &str,
        format: Option<&serde_json::Value>,
    ) -> Result<Generation> {
        ensure!(
            !model.trim().is_empty() && !model.to_ascii_lowercase().contains("cloud"),
            "Use an installed local Ollama model"
        );
        let mut payload = json!({
            "model":model,"stream":false,"system":system,
            "prompt":prompt,
            "options":{"temperature":0,"num_predict":1024}
        });
        if let Some(schema) = format {
            payload["format"] = schema.clone();
        }
        let mut reply = self
            .agent
            .post(format!("http://127.0.0.1:{}/api/generate", self.port))
            .send_json(payload)
            .context("Local Ollama request failed. Check the server and installed model")?;
        ensure!(
            reply.status().is_success(),
            "Unexpected status from local Ollama"
        );
        let mut body: Generation = reply.body_mut().with_config().limit(65536).read_json()?;
        ensure!(body.done, "Incomplete Ollama reply");
        body.response = body.response.trim().to_owned();
        Ok(body)
    }
}

#[cfg(test)]
mod tests;
