//! Explicit per-launch registration and provider process ownership.
mod manifest;
mod transport;
use anyhow::{Context, Result, ensure};
pub use manifest::Manifest;
use std::{collections::BTreeMap, os::unix::net::UnixStream, path::PathBuf};
pub use transport::Connection;
pub enum Endpoint {
    App,
    Sidecar(PathBuf),
}
#[derive(Default)]
pub struct Registrations {
    endpoints: BTreeMap<usize, Endpoint>,
    pub inspect: Option<usize>,
}
impl Registrations {
    pub fn take_endpoints(&mut self) -> BTreeMap<usize, Endpoint> {
        std::mem::take(&mut self.endpoints)
    }

    pub fn parse(options: Vec<String>, inspect: Option<usize>, count: usize) -> Result<Self> {
        let mut endpoints = BTreeMap::new();
        for entry in options {
            let (index, source) = entry
                .split_once('=')
                .context("Use --plugin N=app or N=./path")?;
            let number: usize = index.parse()?;
            ensure!(
                (1..=count).contains(&number),
                "Plugin target must be a 1-based --embed number"
            );
            let endpoint = if source == "app" {
                Endpoint::App
            } else if let Some(file) = source.strip_prefix("manifest:") {
                let (spec, path) = Manifest::read(std::path::Path::new(file))
                    .with_context(|| format!("Loading plugin manifest {file}"))?;
                eprintln!(
                    "Launch {number} selected plugin {} (protocol {})",
                    spec.id, spec.protocol
                );
                Endpoint::Sidecar(path)
            } else {
                let path = PathBuf::from(source);
                ensure!(
                    path.components().count() > 1 && path.is_file(),
                    "Use an explicit path to a trusted plugin"
                );
                Endpoint::Sidecar(path.canonicalize()?)
            };
            ensure!(
                endpoints.insert(number - 1, endpoint).is_none(),
                "Duplicate plugin for launch {number}"
            );
        }
        let inspect = inspect
            .map(|n| {
                ensure!(
                    n > 0 && endpoints.contains_key(&(n - 1)),
                    "--inspect needs a matching --plugin"
                );
                Ok(n - 1)
            })
            .transpose()?;
        Ok(Self { endpoints, inspect })
    }
    pub fn channels(&self) -> Result<Channels> {
        let mut channels = Channels::default();
        for (&index, endpoint) in &self.endpoints {
            if matches!(endpoint, Endpoint::App) {
                let (local, remote) = UnixStream::pair()?;
                channels.host.insert(index, local);
                channels.guests.insert(index, remote);
            }
        }
        Ok(channels)
    }
}
#[derive(Default)]
pub struct Channels {
    pub host: BTreeMap<usize, UnixStream>,
    pub guests: BTreeMap<usize, UnixStream>,
}
