use crate::storage::{Entry, Kind, Source, display};
use anyhow::{Context, Result};
use folio_files_profile::{Feed, Place, View};
use std::{
    cell::OnceCell,
    cmp::Reverse,
    collections::BinaryHeap,
    path::{Path, PathBuf},
};

const MAX_ROWS: usize = folio_components::MAX_LIST_ROWS as usize;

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
pub struct Browser {
    snapshot: u64,
    pub source: Source,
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
    pub fn new(source: Source) -> Result<Self> {
        let root = source.entries(Path::new(""))?;
        let mut places = vec![Place::Home, Place::Recents];
        let mut pins = vec![];
        for e in root.iter().filter(|e| e.kind == Kind::Folder) {
            match e.name.as_str() {
                "Documents" => places.push(Place::Documents),
                "Downloads" => places.push(Place::Downloads),
                _ if pins.len() < 3 => pins.push(Location::Dir(e.path.clone())),
                _ => {}
            }
        }
        let demo = matches!(source, Source::Demo);
        let (location, entries, back) = if demo {
            let path = PathBuf::from("Studio/Spring launch");
            let entries = source.entries(&path)?;
            (
                Location::Dir(path),
                entries,
                vec![Location::home(), Location::Dir("Studio".into())],
            )
        } else {
            (Location::home(), root, vec![])
        };
        Ok(Self {
            source,
            snapshot: 1,
            location,
            entries,
            matches: OnceCell::new(),
            back,
            pins,
            places,
            forward: vec![],
            recent: vec![],
            selection: demo.then_some(4),
            query: String::new(),
            view: View::Grid,
            zoom: 2,
        })
    }
    pub fn place(&self, place: Place) -> Option<Location> {
        self.places.contains(&place).then(|| match place {
            Place::Home => Location::home(),
            Place::Recents => Location::Recents,
            Place::Documents => Location::Dir("Documents".into()),
            Place::Downloads => Location::Dir("Downloads".into()),
        })
    }
    fn load(&mut self, target: Location) -> Result<Location> {
        let entries = match &target {
            Location::Recents => self.recent.clone(),
            Location::Dir(p) => self.source.entries(p)?,
        };
        self.matches.take();
        self.entries = entries;
        self.snapshot += 1;
        self.query.clear();
        self.selection = None;
        Ok(std::mem::replace(&mut self.location, target))
    }
    pub fn visit(&mut self, target: Location) -> Result<()> {
        let previous = self.load(target)?;
        if self.location != previous {
            self.back.push(previous);
            self.forward.clear();
        }
        Ok(())
    }
    pub fn history(&mut self, back: bool) -> Result<()> {
        let stack = if back { &self.back } else { &self.forward };
        if let Some(target) = stack.last() {
            let previous = self.load(target.clone())?;
            let (from, to) = if back {
                (&mut self.back, &mut self.forward)
            } else {
                (&mut self.forward, &mut self.back)
            };
            from.pop();
            to.push(previous);
        }
        Ok(())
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
    pub fn open(&mut self, id: EntryId) -> Result<Option<Entry>> {
        let entry = self.entry(id).context("Selection changed")?.clone();
        if entry.kind == Kind::Folder {
            self.visit(Location::Dir(entry.path))?;
            return Ok(None);
        }
        self.selection = Some(id.index);
        self.recent.retain(|e| e.path != entry.path);
        self.recent.insert(0, entry.clone());
        self.recent.truncate(50);
        Ok(Some(entry))
    }
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn set_query(&mut self, value: String) {
        if self.query != value {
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
