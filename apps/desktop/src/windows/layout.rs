//! Remember where each window goes. Launch options decide which windows open,
//! and a window that opens later finds its own record.
use super::{Content, WindowBindings};
use crate::App;
use crate::windows::store::{Entry, Key, Snapshot, State, Store, Writer};
use anyhow::Result;
use folio_shell::Saved;
use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsString,
    path::Path,
    path::PathBuf,
    sync::Arc,
};

/// Includes records for closed windows, so the file cannot grow forever.
const MAX_RECORDS: usize = 64;

pub struct LayoutSession {
    /// Program name and order among equals, by client.
    launches: BTreeMap<usize, (String, usize)>,
    saved: Arc<Snapshot>,
    writer: Option<Writer>,
}

fn launches(clients: &[&[OsString]]) -> BTreeMap<usize, (String, usize)> {
    let mut counts = HashMap::<String, usize>::new();
    clients
        .iter()
        .map(|args| {
            // The command line and window title may be private.
            let program = Path::new(&args[0])
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let next = counts.entry(program.clone()).or_default();
            *next += 1;
            (program, *next - 1)
        })
        .enumerate()
        .collect()
}

impl LayoutSession {
    pub fn default_path() -> Option<PathBuf> {
        let absolute = |name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let state = absolute("XDG_STATE_HOME")
            .or_else(|| absolute("HOME").map(|home| home.join(".local/state")))?;
        Some(state.join("folio/layout.json"))
    }

    /// A fresh session ignores earlier records and replaces them.
    pub fn open(
        path: PathBuf,
        clients: &[&[OsString]],
        writable: bool,
        fresh: bool,
    ) -> Result<Self> {
        let (saved, store) = Store::open(path, writable)?;
        let writer = store
            .map(|store| Writer::start(move |snapshot| store.write(snapshot)))
            .transpose()?;
        Ok(Self {
            launches: launches(clients),
            saved: Arc::new(if fresh { Snapshot::default() } else { saved }),
            writer,
        })
    }

    /// A program started later. It takes the place of an earlier one that has
    /// closed.
    pub fn launched(&mut self, client: usize, program: String, ws: &WindowBindings) {
        self.launches
            .retain(|client, _| ws.names.keys().any(|id| id.client == *client));
        let taken = |n| self.launches.values().any(|l| *l == (program.clone(), n));
        let instance = (0..).find(|&n| !taken(n)).expect("a free number");
        self.launches.insert(client, (program, instance));
    }

    fn key(&self, content: Content) -> Option<Key> {
        match content {
            Content::Window(App::Files(n)) => Some(Key::Files(n)),
            Content::Window(App::Guest(id)) => {
                let (program, instance) = self.launches.get(&id.client)?;
                Some(Key::Native {
                    program: program.clone(),
                    instance: *instance,
                    window: id.number,
                })
            }
            Content::Tool(_) | Content::Window(App::Desktop) => None,
        }
    }

    fn record(&self, content: Content) -> Option<&Entry> {
        let key = self.key(content)?;
        self.saved.windows.iter().find(|e| e.window == key)
    }

    /// Arrange the windows opened at startup. When Files is one of them, its
    /// other windows come back too.
    pub fn restore(&self, ws: &mut WindowBindings) {
        if ws.lookup(Content::Window(App::FILES)).is_some() {
            self.reopen_files(ws);
        }
        let mut saved: Vec<(usize, Saved)> = ws
            .shell
            .recent()
            .filter_map(|id| {
                let key = self.key(ws.content(id))?;
                let rank = self.saved.windows.iter().position(|e| e.window == key)?;
                let entry = &self.saved.windows[rank];
                let saved = Saved {
                    id,
                    minimized: entry.state == State::Minimized,
                    placement: entry.placement,
                    maximized: entry.maximized,
                };
                Some((rank, saved))
            })
            .collect();
        saved.sort_by_key(|(rank, _)| *rank);
        let saved: Vec<_> = saved.into_iter().map(|(_, s)| s).collect();
        ws.shell.restore(&saved, self.saved.floating);
    }

    fn reopen_files(&self, ws: &mut WindowBindings) {
        let open: Vec<_> = self
            .saved
            .windows
            .iter()
            .filter(|e| e.state != State::Closed)
            .filter_map(|e| match e.window {
                Key::Files(n) => Some(Content::Window(App::Files(n))),
                Key::Native { .. } => None,
            })
            .collect();
        for &window in &open {
            ws.register(window);
        }
        // Keep the first window closed only if another one stands in for it.
        let first = Content::Window(App::FILES);
        if !open.is_empty() && !open.contains(&first) {
            ws.close(first);
        }
    }

    /// Put a window that opened after startup back in its place.
    pub fn place(&self, ws: &mut WindowBindings, window: Content) {
        if let Some(entry) = self.record(window)
            && let Some(id) = ws.lookup(window)
        {
            ws.shell.place(id, entry.placement, entry.maximized);
        }
    }

    pub fn commit(&mut self, ws: &WindowBindings) {
        let Some(writer) = &self.writer else { return };
        let mut windows: Vec<_> = ws
            .shell
            .saved()
            .filter_map(|w| {
                Some(Entry {
                    window: self.key(ws.content(w.id))?,
                    state: if w.minimized {
                        State::Minimized
                    } else {
                        State::Open
                    },
                    placement: w.placement,
                    maximized: w.maximized,
                })
            })
            .collect();
        for entry in &self.saved.windows {
            if !windows.iter().any(|w| w.window == entry.window) {
                windows.push(Entry {
                    state: State::Closed,
                    ..entry.clone()
                });
            }
        }
        windows.truncate(MAX_RECORDS);
        let next = Snapshot {
            floating: ws.shell.floating(),
            windows,
        };
        if next != *self.saved {
            self.saved = Arc::new(next);
            writer.submit(self.saved.clone());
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
