//! The programs that the user lets Folio watch, and what it sees of them.
use crate::{
    panels::Act,
    state::{Message, Outbox},
};
use anyhow::{Context as _, Result};
use folio_context::{Seen, Target, Watch};
use folio_wayland::WindowId;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Watching {
    /// The process of each running program.
    pids: BTreeMap<usize, u32>,
    /// What each window calls itself, which can differ from its name in Folio.
    titles: BTreeMap<WindowId, String>,
    /// The programs that the user chose. All their windows are watched.
    chosen: BTreeSet<usize>,
    windows: BTreeMap<WindowId, Watched>,
    started: u64,
}
struct Watched {
    /// Tells its messages from those of an earlier watch on the same window.
    serial: u64,
    watch: Watch,
    seen: Option<Seen>,
}

impl Watching {
    pub fn watches(&self, id: WindowId) -> bool {
        self.chosen.contains(&id.client)
    }
    /// The latest reading, or nothing before the first one.
    pub fn seen(&self, id: WindowId) -> Option<&Seen> {
        self.windows.get(&id)?.seen.as_ref()
    }

    pub fn start(
        &mut self,
        client: usize,
        open: impl Iterator<Item = WindowId>,
        outbox: &Outbox,
    ) -> Result<()> {
        self.pids
            .get(&client)
            .context("Folio does not know which process this program is")?;
        self.chosen.insert(client);
        for id in open.filter(|id| id.client == client) {
            self.opened(id, outbox)?;
        }
        Ok(())
    }
    /// Forgets what was seen too.
    pub fn stop(&mut self, client: usize) {
        self.chosen.remove(&client);
        self.windows.retain(|id, _| id.client != client);
    }

    pub fn launched(&mut self, client: usize, pid: u32) {
        self.pids.insert(client, pid);
    }
    pub fn exited(&mut self, client: usize) {
        self.stop(client);
        self.pids.remove(&client);
    }
    /// A window of any program opened.
    pub fn opened(&mut self, id: WindowId, outbox: &Outbox) -> Result<()> {
        if !self.watches(id) || self.windows.contains_key(&id) {
            return Ok(());
        }
        let target = Target {
            pid: *self.pids.get(&id.client).context("Unknown process")?,
            title: self.titles.get(&id).cloned().unwrap_or_default(),
        };
        self.started += 1;
        let serial = self.started;
        let outbox = outbox.clone();
        let watch = Watch::start(target, move |seen| {
            outbox.send(Message::Seen(id, serial, seen));
        })?;
        let watched = Watched {
            serial,
            watch,
            seen: None,
        };
        self.windows.insert(id, watched);
        Ok(())
    }
    /// Do something in a watched window.
    pub fn act(&self, id: WindowId, number: u64, act: &Act, outbox: &Outbox) -> Result<()> {
        let window = self.windows.get(&id).context("Folio stopped watching")?;
        let outbox = outbox.clone();
        let (element, change) = (act.element.clone(), act.change.clone());
        window.watch.act(element, change, move |result| {
            outbox.send(Message::Acted(number, result));
        });
        Ok(())
    }
    pub fn closed(&mut self, id: WindowId) {
        self.windows.remove(&id);
        self.titles.remove(&id);
    }
    pub fn titled(&mut self, id: WindowId, title: &str) {
        self.titles.insert(id, title.to_owned());
        if let Some(window) = self.windows.get(&id) {
            window.watch.set_title(title);
        }
    }
    pub fn receive(&mut self, id: WindowId, serial: u64, seen: Seen) {
        if let Some(window) = self.windows.get_mut(&id)
            && window.serial == serial
        {
            window.seen = Some(seen);
        }
    }
}
