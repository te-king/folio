use crate::storage::{Entry, Kind, Source, display};
use anyhow::{Context, Result};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Grid,
    List,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Recents,
    Home,
    Documents,
    Downloads,
}
use std::{
    cell::OnceCell,
    path::{Path, PathBuf},
};

#[derive(PartialEq, Eq, Clone, Debug)]
pub enum Location {
    Recents,
    Dir(PathBuf),
}
impl Location {
    pub fn home() -> Self {
        Self::Dir(PathBuf::new())
    }
    pub fn name(&self) -> String {
        match self {
            Self::Recents => "Recents".into(),
            Self::Dir(path) => path
                .file_name()
                .map(display)
                .unwrap_or_else(|| "Home".into()),
        }
    }
    pub fn parent(&self) -> Option<Self> {
        match self {
            Self::Dir(p) => p.parent().map(|p| Self::Dir(p.to_owned())),
            Self::Recents => Some(Self::home()),
        }
    }
}

/// Valid only for the immutable listing that minted it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryId {
    pub snapshot: u64,
    pub index: usize,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Travel {
    Visit,
    Back,
    Forward,
    Refresh,
}

/// Navigation intent is tentative until its listing succeeds.
pub struct Navigation {
    pub path: PathBuf,
    travel: Travel,
    snapshot: u64,
    query_revision: u64,
}

pub struct Browser {
    query_revision: u64,
    snapshot: u64,
    pub source: Source,
    pub location: Location,
    entries: Vec<Entry>,
    /// Entries that match the search, filled in when first needed.
    matches: OnceCell<Vec<usize>>,
    pub selection: Option<usize>,
    query: String,
    pub view: View,
    pub zoom: usize,
    pub pins: Vec<Location>,
    pub back: Vec<Location>,
    pub forward: Vec<Location>,
    recent: Vec<Entry>,
    places: Vec<Place>,
}
impl Browser {
    pub fn empty(source: Source) -> Self {
        Self {
            source,
            snapshot: 0,
            query_revision: 0,
            location: Location::home(),
            entries: vec![],
            matches: OnceCell::new(),
            back: vec![],
            pins: vec![],
            places: vec![Place::Home, Place::Recents],
            forward: vec![],
            recent: vec![],
            selection: None,
            query: String::new(),
            view: View::Grid,
            zoom: 2,
        }
    }
    pub fn new(source: Source) -> Result<Self> {
        let mut app = Self::empty(source);
        let root = app.source.entries(Path::new(""))?;
        app.install(Location::home(), Travel::Refresh, root);
        Ok(app)
    }
    pub fn loaded(&self) -> bool {
        self.snapshot != 0
    }
    fn update_places(&mut self, entries: &[Entry]) {
        self.places = vec![Place::Home, Place::Recents];
        self.pins.clear();
        for e in entries.iter().filter(|e| e.kind == Kind::Folder) {
            match e.name.as_str() {
                "Documents" => self.places.push(Place::Documents),
                "Downloads" => self.places.push(Place::Downloads),
                _ if self.pins.len() < 3 => self.pins.push(Location::Dir(e.path.clone())),
                _ => {}
            }
        }
    }
    pub fn place(&self, place: Place) -> Option<Location> {
        self.places.contains(&place).then(|| match place {
            Place::Home => Location::home(),
            Place::Recents => Location::Recents,
            Place::Documents => Location::Dir("Documents".into()),
            Place::Downloads => Location::Dir("Downloads".into()),
        })
    }
    pub fn plan(&self, path: PathBuf, travel: Travel) -> Navigation {
        Navigation {
            path,
            travel,
            snapshot: self.snapshot,
            query_revision: self.query_revision,
        }
    }
    pub fn publish(&mut self, nav: Navigation, entries: Vec<Entry>) -> bool {
        if nav.snapshot != self.snapshot {
            return false;
        }
        // A query edited while waiting belongs to the user. Do not clear it
        // on completion. Initial loading also preserves the CLI query.
        if nav.travel != Travel::Refresh && nav.query_revision == self.query_revision {
            self.set_query(String::new());
        }
        self.install(Location::Dir(nav.path), nav.travel, entries);
        true
    }
    pub fn recents(&mut self, travel: Travel) {
        if travel != Travel::Refresh {
            self.set_query(String::new());
        }
        self.install(Location::Recents, travel, self.recent.clone());
    }
    fn install(&mut self, target: Location, travel: Travel, entries: Vec<Entry>) {
        if target == Location::home() {
            self.update_places(&entries);
        }
        self.matches.take();
        self.entries = entries;
        self.snapshot += 1;
        self.selection = None;
        let previous = std::mem::replace(&mut self.location, target);
        match travel {
            Travel::Back => {
                self.back.pop();
                self.forward.push(previous);
            }
            Travel::Forward => {
                self.forward.pop();
                self.back.push(previous);
            }
            Travel::Visit if previous != self.location => {
                self.back.push(previous);
                self.forward.clear();
            }
            _ => {}
        }
    }
    pub fn id(&self, index: usize) -> EntryId {
        EntryId {
            snapshot: self.snapshot,
            index,
        }
    }
    pub fn entry(&self, id: EntryId) -> Option<&Entry> {
        if id.snapshot != self.snapshot {
            return None;
        }
        self.entries.get(id.index)
    }
    pub fn inspect(&mut self, id: EntryId) -> Result<Entry> {
        let entry = self.entry(id).context("Selection changed")?.clone();
        self.selection = Some(id.index);
        self.recent.retain(|e| e.path != entry.path);
        self.recent.insert(0, entry.clone());
        self.recent.truncate(50);
        Ok(entry)
    }
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn set_query(&mut self, value: String) {
        if self.query != value {
            self.query_revision += 1;
            self.query = value;
            self.matches.take();
        }
    }
    /// The entries that match the search, in listing order.
    pub fn visible(&self) -> &[usize] {
        self.matches.get_or_init(|| {
            let query = self.query.to_lowercase();
            let found = |e: &Entry| query.is_empty() || e.name.to_lowercase().contains(&query);
            (0..self.entries.len())
                .filter(|&i| found(&self.entries[i]))
                .collect()
        })
    }
}

#[cfg(test)]
mod tests;
