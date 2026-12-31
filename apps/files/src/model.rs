pub mod rename;
use crate::storage::{Entry, Kind, Source, display};
use anyhow::{Context, Result};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    Images,
    Folders,
    Entries,
    Largest,
}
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
    cmp::Reverse,
    collections::BinaryHeap,
    path::{Path, PathBuf},
};

pub const MAX_ROWS: usize = 10;

/// A panel needs a count and a bounded prefix. Only the main collection
/// needs random access to the entire filtered set.
pub struct FeedRows<'a> {
    pub count: usize,
    pub ids: &'a [usize],
}

#[derive(Default)]
struct Prefix {
    count: usize,
    ids: Vec<usize>,
}
impl Prefix {
    fn push(&mut self, id: usize) {
        self.count += 1;
        if self.ids.len() < MAX_ROWS {
            self.ids.push(id);
        }
    }
}

#[derive(Default)]
struct Matches {
    ids: Vec<usize>,
    images: Prefix,
    folders: Prefix,
    largest: OnceCell<Vec<usize>>,
}
impl Matches {
    fn collect(entries: &[Entry], query: &str) -> Self {
        let query = query.to_lowercase();
        let mut out = Self::default();
        for (id, entry) in entries.iter().enumerate() {
            if !query.is_empty() && !entry.name.to_lowercase().contains(&query) {
                continue;
            }
            out.ids.push(id);
            match entry.kind {
                Kind::Folder => out.folders.push(id),
                Kind::Image => out.images.push(id),
                _ => {}
            }
        }
        out
    }

    fn largest(&self, entries: &[Entry]) -> &[usize] {
        self.largest.get_or_init(|| {
            // The worst retained row is at the root. Directory order
            // breaks equal-size ties exactly as the original stable sort did.
            let mut best = BinaryHeap::with_capacity(MAX_ROWS);
            for &id in &self.ids {
                let entry = &entries[id];
                if entry.kind == Kind::Folder {
                    continue;
                }
                let key = (Reverse(entry.bytes), id);
                if best.len() < MAX_ROWS {
                    best.push(key);
                } else if let Some(mut worst) = best.peek_mut()
                    && key < *worst
                {
                    *worst = key;
                }
            }
            best.into_sorted_vec()
                .into_iter()
                .map(|(_, id)| id)
                .collect()
        })
    }
}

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
    demo_names: crate::rename::DemoNames,
    query_revision: u64,
    snapshot: u64,
    source: Source,
    pub location: Location,
    entries: Vec<Entry>,
    matches: OnceCell<Matches>,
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
            demo_names: Default::default(),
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
        if app.demo() {
            let path = PathBuf::from("Studio/Spring launch");
            let entries = app.source.entries(&path)?;
            app.install(Location::Dir(path), Travel::Visit, entries);
            app.back.push(Location::Dir("Studio".into()));
            app.selection = Some(4);
        }
        Ok(app)
    }
    pub fn demo(&self) -> bool {
        matches!(self.source, Source::Demo)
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
    fn install(&mut self, target: Location, travel: Travel, mut entries: Vec<Entry>) {
        if self.demo() {
            self.restore_names(&mut entries);
        }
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
    fn matches(&self) -> &Matches {
        self.matches
            .get_or_init(|| Matches::collect(&self.entries, &self.query))
    }
    pub fn visible(&self) -> &[usize] {
        &self.matches().ids
    }
    pub fn feed(&self, feed: Feed, limit: usize) -> FeedRows<'_> {
        let m = self.matches();
        let (count, ids): (_, &[usize]) = match feed {
            Feed::Entries => (m.ids.len(), &m.ids),
            Feed::Images => (m.images.count, &m.images.ids),
            Feed::Folders => (m.folders.count, &m.folders.ids),
            Feed::Largest => {
                let count = m.ids.len() - m.folders.count;
                let ids = if limit == 0 {
                    &[][..]
                } else {
                    m.largest(&self.entries)
                };
                (count, ids)
            }
        };
        FeedRows {
            count,
            ids: &ids[..limit.min(ids.len())],
        }
    }
}
impl Entry {
    pub fn matches_feed(&self, feed: Feed) -> bool {
        match feed {
            Feed::Entries => true,
            Feed::Largest => self.kind != Kind::Folder,
            Feed::Images => self.kind == Kind::Image,
            Feed::Folders => self.kind == Kind::Folder,
        }
    }
}

#[cfg(test)]
mod tests;
