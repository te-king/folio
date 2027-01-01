//! The host supplies committed transitions. The restore plan handles matching
//! and ordering, and the storage adapter handles versioned files.
mod identity;
mod plan;

use super::{Area, Content, WindowBindings};
use crate::{App, Mode};
use anyhow::Result;
use folio_layout::{Entry, Key, Layout, Snapshot, Store, Writer};
use identity::Ambiguous;
pub use identity::Launches;
use plan::Plan;

use std::path::PathBuf;
use std::sync::Arc;

pub struct LayoutSession {
    launches: Launches,
    plan: Plan,
    writer: Option<Writer>,
}

impl LayoutSession {
    pub fn default_path(mode: Mode, embedded: bool, include_app: bool) -> Option<PathBuf> {
        let state_dir = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .map(|p| p.join(".local/state"))
            })?;
        let profile = match (embedded, include_app, mode) {
            (true, false, _) => "clients",
            (_, _, Mode::Calendar) => "calendar",
            (_, _, Mode::Files) => "files",
            (_, _, Mode::Both) => "desktop",
            (_, _, Mode::Session(_)) => return None,
        };
        let suffix = if embedded && include_app {
            "-clients"
        } else {
            ""
        };
        Some(
            state_dir
                .join("folio")
                .join(format!("{profile}{suffix}.json")),
        )
    }

    pub fn explicit(
        mode: Mode,
        path: PathBuf,
        launches: Launches,
        live: bool,
        fresh: bool,
    ) -> Result<Self> {
        // Session apps have no durable window key. Their snapshot could erase
        // the user's existing built-in windows even on the first commit.
        Self::open(
            path,
            launches,
            live && !matches!(mode, Mode::Session(_)),
            fresh,
        )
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
