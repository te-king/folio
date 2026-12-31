//! Reconcile a durable order (including missing windows) with the live shell.
//! A record is pending only until claimed, explicitly closed or reset.
use super::{Ambiguous, Content, Entry, Key, Launches, Layout, Snapshot, WindowBindings};
use folio_shell::{Saved, WindowId};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) struct Plan {
    pub previous: Arc<Snapshot>,
    pending: HashSet<Key>,
}

impl Plan {
    pub fn new(previous: Snapshot) -> Self {
        Self {
            previous: Arc::new(previous),
            pending: HashSet::new(),
        }
    }

    pub fn restore(&mut self, ws: &mut WindowBindings, launches: &Launches) {
        for key in &self.previous.closed {
            match key {
                Key::Calendar => ws.close(Content::Builtin(crate::App::Calendar)),
                Key::Files => ws.close(Content::Builtin(crate::App::Files)),
                Key::FilesWindow(_) | Key::Native { .. } => unreachable!("validated built-in key"),
            }
        }
        let entries = &self.previous.windows;
        let ambiguous = launches.ambiguous(entries.iter().map(|e| e.window.clone()));
        let mut records = HashMap::new();
        for (rank, entry) in entries.iter().enumerate() {
            if !entry.window.ambiguous(&ambiguous) {
                records.insert(&entry.window, (rank, entry));
            }
        }
        let matches = ws
            .recent()
            .filter_map(|w| launches.key(w))
            .any(|k| records.contains_key(&k));
        if matches || ws.recent().next().is_none() {
            for entry in entries {
                if let Key::FilesWindow(n) = entry.window {
                    ws.register(Content::Builtin(crate::App::FilesWindow(n)));
                }
            }
            for app in [crate::App::Calendar, crate::App::Files] {
                let builtin = Content::Builtin(app);
                if launches
                    .key(builtin)
                    .is_some_and(|k| records.contains_key(&k))
                {
                    ws.register(builtin);
                }
            }
        }
        let saved: Vec<_> = ws
            .shell
            .recent()
            .filter_map(|id| {
                let (rank, entry) = records.remove(&launches.key(ws.content(id))?)?;
                Some(entry.bind(id, rank))
            })
            .collect();
        self.pending = records
            .into_keys()
            .filter(|key| matches!(key, Key::Native { .. }))
            .cloned()
            .collect();
        if !saved.is_empty() || !self.pending.is_empty() {
            let layout = self.previous.layout;
            ws.shell
                .restore(&saved, layout == Layout::Floating, layout == Layout::Solo);
        }
    }

    pub fn forget(&mut self, key: &Key) {
        self.pending.remove(key);
    }
    pub fn reset(&mut self) {
        self.pending.clear();
    }

    pub fn claim(&mut self, key: &Key, id: WindowId) -> Option<(Saved, bool)> {
        if !self.pending.remove(key) {
            return None;
        }
        let all = &self.previous.windows;
        let rank = all.iter().position(|entry| &entry.window == key)?;
        let mut saved = all[rank].bind(id, rank);
        // Earlier siblings may still be absent. Translate both orders into
        // current live indices, keeping the original front flag separate.
        if rank > 0 {
            saved.rank = all[..rank]
                .iter()
                .filter(|e| !self.pending.contains(&e.window))
                .count();
        }
        if let Some(slot) = saved.slot {
            saved.slot = Some(
                all.iter()
                    .filter(|e| {
                        e.slot.is_some_and(|s| s < slot) && !self.pending.contains(&e.window)
                    })
                    .count(),
            );
        }
        Some((saved, rank == 0))
    }

    pub fn snapshot(&self, ws: &WindowBindings, launches: &Launches) -> Snapshot {
        let shell = &ws.shell;
        let layout = if shell.floating() {
            Layout::Floating
        } else if shell.solo() {
            Layout::Solo
        } else {
            Layout::Tiled
        };
        let mut windows: Vec<_> = shell
            .saved()
            .filter_map(|w| {
                Some(Entry {
                    window: launches.key(ws.content(w.id))?,
                    slot: w.slot,
                    placement: w.placement,
                    maximized: w.maximized,
                })
            })
            .collect();
        // Generated windows are session-only. Compact the remaining tile
        // positions before merging any late arrivals from the durable layout.
        let mut slots = windows
            .iter_mut()
            .filter_map(|w| w.slot.as_mut())
            .collect::<Vec<_>>();
        slots.sort_unstable();
        for (i, slot) in slots.into_iter().enumerate() {
            *slot = i;
        }
        if !self.pending.is_empty() {
            // Merge each order independently. Indices are relative to the
            // complete file, so insert in ascending order and clamp after closes.
            let mut slots: Vec<_> = windows
                .iter()
                .filter_map(|w| w.slot.map(|s| (s, w.window.clone())))
                .collect();
            slots.sort_unstable_by_key(|(slot, _)| *slot);
            let mut missing = vec![];
            for (rank, entry) in self.previous.windows.iter().enumerate() {
                if self.pending.contains(&entry.window) {
                    windows.insert(rank.min(windows.len()), entry.clone());
                    if let Some(slot) = entry.slot {
                        missing.push((slot, entry.window.clone()));
                    }
                }
            }
            missing.sort_unstable_by_key(|(slot, _)| *slot);
            for (slot, key) in missing {
                slots.insert(slot.min(slots.len()), (slot, key));
            }
            let slots: HashMap<_, _> = slots
                .into_iter()
                .enumerate()
                .map(|(i, (_, k))| (k, i))
                .collect();
            for w in &mut windows {
                w.slot = slots.get(&w.window).copied();
            }
            if !shell.awaiting_startup_focus()
                && let Some(key) = ws.active().and_then(|w| launches.key(w))
                && let Some(index) = windows.iter().position(|w| w.window == key)
            {
                windows[..=index].rotate_right(1);
            }
        }
        let closed = ws
            .closed_builtins
            .iter()
            .filter_map(|&app| launches.key(Content::Builtin(app)))
            .collect();
        Snapshot {
            layout,
            windows,
            closed,
        }
    }
}

trait Bind {
    fn bind(&self, id: WindowId, rank: usize) -> Saved;
}
impl Bind for Entry {
    fn bind(&self, id: WindowId, rank: usize) -> Saved {
        Saved {
            id,
            rank,
            slot: self.slot,
            placement: self.placement,
            maximized: self.maximized,
        }
    }
}
