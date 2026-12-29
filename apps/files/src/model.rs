use crate::{
    sheet::{Feed, Place, View},
    storage::{Entry, Kind, Source, display},
};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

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

pub struct Browser {
    pub source: Source,
    pub location: Location,
    pub entries: Vec<Entry>,
    pub selection: Option<usize>,
    pub query: String,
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
            location,
            entries,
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
        self.entries = entries;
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
    pub fn open(&mut self, id: usize) -> Result<Option<Entry>> {
        let entry = self.entries.get(id).context("Selection changed")?.clone();
        if entry.kind == Kind::Folder {
            self.visit(Location::Dir(entry.path))?;
            return Ok(None);
        }
        self.selection = Some(id);
        self.recent.retain(|e| e.path != entry.path);
        self.recent.insert(0, entry.clone());
        self.recent.truncate(50);
        Ok(Some(entry))
    }
    pub fn feed(&self, feed: Feed) -> Vec<usize> {
        let query = self.query.to_lowercase();
        let mut ids: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                feed.accepts(entry)
                    && (query.is_empty() || entry.name.to_lowercase().contains(&query))
            })
            .map(|(id, _)| id)
            .collect();
        if feed == Feed::Largest {
            ids.sort_by_key(|&id| std::cmp::Reverse(self.entries[id].bytes))
        }
        ids
    }
}
impl Feed {
    pub fn accepts(self, e: &Entry) -> bool {
        match self {
            Self::Entries => true,
            Self::Largest => e.kind != Kind::Folder,
            Self::Images => e.kind == Kind::Image,
            Self::Folders => e.kind == Kind::Folder,
        }
    }
}
