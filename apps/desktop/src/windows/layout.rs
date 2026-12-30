//! The host supplies committed transitions. The restore plan handles matching
//! and ordering, and the storage adapter handles versioned files.
mod identity;
mod plan;
mod storage;
mod writer;

use super::{Area, Content, Placement, WindowBindings};
use crate::{App, Mode};
use anyhow::Result;
use identity::Key;
pub use identity::Launches;
use plan::Plan;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use storage::Store;
use writer::Writer;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Layout {
    #[default]
    Tiled,
    Solo,
    Floating,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    window: Key,
    // The array follows focus order. A null tile slot means minimized.
    slot: Option<usize>,
    placement: Option<Placement>,
    #[serde(default)]
    maximized: bool,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Snapshot {
    layout: Layout,
    windows: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    closed: Vec<Key>,
}

pub struct LayoutSession {
    launches: Launches,
    plan: Plan,
    writer: Option<Writer>,
}

impl LayoutSession {
    pub fn default_path(mode: Mode, embedded: bool, include_app: bool) -> Option<PathBuf> {
        Store::default_path(mode, embedded, include_app)
    }

    pub fn open(path: PathBuf, launches: Launches, writable: bool, fresh: bool) -> Result<Self> {
        let (previous, store) = Store::open(path, writable)?;
        let plan = Plan::new(if fresh { Snapshot::default() } else { previous });
        let writer = store
            .map(|store| Writer::start(move |snapshot| store.write(snapshot)))
            .transpose()?;
        Ok(Self {
            launches,
            plan,
            writer,
        })
    }

    pub fn restore(&mut self, ws: &mut WindowBindings, area: Area) {
        ws.shell.resize(area);
        self.plan.restore(ws, &self.launches);
    }

    pub fn restore_arrival(&mut self, ws: &mut WindowBindings, window: Content) -> bool {
        let Some(id) = ws.lookup(window) else {
            return false;
        };
        let Some((saved, original_front)) = self
            .launches
            .key(window)
            .and_then(|k| self.plan.claim(&k, id))
        else {
            return false;
        };
        ws.shell.restore_arrival(saved, original_front);
        true
    }

    pub fn forget(&mut self, content: Content) {
        if let Some(key) = self.launches.key(content) {
            self.plan.forget(&key);
        }
    }

    pub fn reset(&mut self) {
        self.plan.reset();
    }

    pub fn commit(&mut self, ws: &WindowBindings) {
        let Some(writer) = &self.writer else { return };
        let next = self.plan.snapshot(ws, &self.launches);
        if next != *self.plan.previous {
            self.plan.previous = Arc::new(next);
            writer.submit(self.plan.previous.clone());
        }
    }

    #[cfg(test)]
    pub fn flush(&self) -> Result<()> {
        if let Some(writer) = &self.writer {
            writer.flush()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
