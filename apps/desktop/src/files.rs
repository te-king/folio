//! Files windows. Each one owns its browser, background work and the contents
//! of its dialogs. The desktop only routes actions here.
pub mod browser;
pub mod view;
use crate::windows::store::MAX_FILES_WINDOWS;
use crate::{
    App,
    panels::Layer,
    state::{Message, Outbox},
};
use anyhow::{Context, Result, ensure};
use folio_files::{
    action::FilesAction as F,
    model::{self, Browser, EntryId, Location, Place, Travel, View as FileView},
    previews::Previews,
    reads::{Data, Read, Reads},
    rename::RenamePlan,
    storage::{Kind, Source},
};
use folio_html::Block;
use std::collections::BTreeMap;

pub enum FilesDialog {
    Search,
    File(EntryId),
    Names(RenamePlan),
}

/// What the desktop does after a Files action.
pub enum Response {
    Done,
    Open(FilesDialog),
    /// Close the dialog the action came from.
    Finish,
}

pub fn feed(feed: folio_html::Feed) -> model::Feed {
    use folio_html::Feed as F;
    const { assert!(folio_html::MAX_ROWS <= model::MAX_ROWS) }
    match feed {
        F::Images => model::Feed::Images,
        F::Folders => model::Feed::Folders,
        F::Entries => model::Feed::Entries,
        F::Largest => model::Feed::Largest,
    }
}

/// The open Files windows, by number.
pub struct FilesWindows {
    windows: BTreeMap<u8, FilesWindow>,
    source: Source,
    outbox: Outbox,
    live: bool,
    opened: u64,
}
impl FilesWindows {
    pub fn new(source: Source, live: bool, outbox: Outbox) -> Self {
        Self {
            windows: BTreeMap::new(),
            source,
            outbox,
            live,
            opened: 0,
        }
    }
    /// Start a window at the root folder, unless it is open already.
    pub fn open(&mut self, n: u8) -> Result<()> {
        if !self.windows.contains_key(&n) {
            self.opened += 1;
            let window =
                FilesWindow::new(self.source.clone(), self.live, n, self.opened, &self.outbox)?;
            self.windows.insert(n, window);
        }
        Ok(())
    }
    pub fn close(&mut self, n: u8) {
        self.windows.remove(&n);
    }
    pub fn vacant(&self) -> Option<u8> {
        (2..=MAX_FILES_WINDOWS).find(|n| !self.windows.contains_key(n))
    }
    pub fn get(&self, n: u8) -> Option<&FilesWindow> {
        self.windows.get(&n)
    }
    pub fn get_mut(&mut self, n: u8) -> Option<&mut FilesWindow> {
        self.windows.get_mut(&n)
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (App, &mut FilesWindow)> {
        self.windows.iter_mut().map(|(&n, w)| (App::Files(n), w))
    }
    /// Windows other than the one the dock always shows.
    pub fn others(&self) -> impl Iterator<Item = App> + '_ {
        self.windows
            .keys()
            .skip_while(|n| **n == 1)
            .map(|&n| App::Files(n))
    }
    /// Ignore reads that an earlier window with the same number started.
    pub fn complete(
        &mut self,
        n: u8,
        opened: u64,
        read: folio_files::reads::Completion,
    ) -> Result<()> {
        if let Some(window) = self.windows.get_mut(&n)
            && window.opened == opened
            && let Some(data) = window.reads.complete(read)?
        {
            window.apply_read(data)?;
        }
        Ok(())
    }
}

pub struct FilesWindow {
    pub files: Browser,
    pub previews: Previews,
    pub reads: Reads,
    pub page: usize,
    opened: u64,
    text: Option<(EntryId, String)>,
}
impl FilesWindow {
    fn new(source: Source, live: bool, n: u8, opened: u64, outbox: &Outbox) -> Result<Self> {
        let mut reads = Reads::default();
        let mut previews = Previews::default();
        let files = if live {
            let out = outbox.clone();
            reads.start(
                source.clone(),
                Box::new(move |read| out.send(Message::Disk(n, opened, read))),
            );
            let out = outbox.clone();
            previews.start(
                source.clone(),
                Box::new(move || {
                    out.send(Message::Thumbnail);
                }),
            );
            Browser::empty(source)
        } else {
            Browser::new(source)?
        };
        let mut window = Self {
            files,
            previews,
            reads,
            page: 0,
            opened,
            text: None,
        };
        if live {
            window.navigate(Location::home(), Travel::Refresh)?;
        }
        Ok(window)
    }
    fn filter(&mut self, query: &str) {
        self.files.set_query(query.to_owned());
        self.page = 0;
    }
    fn navigate(&mut self, target: Location, travel: Travel) -> Result<()> {
        match target {
            Location::Recents => {
                self.reads.cancel();
                self.files.recents(travel);
                self.page = 0;
                self.previews.invalidate();
            }
            Location::Dir(path) => self.read(Read::Folder(self.files.plan(path, travel)))?,
        }
        Ok(())
    }
    fn read(&mut self, read: Read) -> Result<()> {
        if let Some(data) = self.reads.submit(&self.files.source, read)? {
            self.apply_read(data)?;
        }
        Ok(())
    }
    fn apply_read(&mut self, data: Data) -> Result<()> {
        match data {
            Data::Folder(nav, entries) => {
                if self.files.publish(nav, entries?) {
                    self.page = 0;
                    self.previews.invalidate();
                }
            }
            Data::Text(id, text) => {
                if self.files.entry(id).is_some() {
                    self.text = text.map(|body| (id, body));
                }
            }
        }
        Ok(())
    }
    pub fn preview_text(&self, id: EntryId) -> Option<&str> {
        let (entry, body) = self.text.as_ref()?;
        (*entry == id).then_some(body)
    }
    pub fn page_size(&self) -> usize {
        if self.files.view == FileView::Grid {
            [18, 15, 12, 9, 6][self.files.zoom]
        } else {
            16
        }
    }
    pub fn visible_ids(&self) -> &[usize] {
        let ids = self.files.visible();
        let start = (self.page * self.page_size()).min(ids.len());
        &ids[start..(start + self.page_size()).min(ids.len())]
    }
    #[cfg(test)]
    pub fn opened(&self) -> u64 {
        self.opened
    }
    /// The first images in the listing with the names this panel would give.
    pub fn plan_names(&self, panel: &Layer) -> Result<RenamePlan> {
        let (start, initial) = panel
            .panel
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Rename { start, initial, .. } => Some((start, initial)),
                _ => None,
            })
            .context("No rename control")?;
        self.files.plan_names(
            panel.draft.as_ref().unwrap_or(initial),
            panel.values.get(start).context("Unknown starting number")?,
            &panel.excluded,
        )
    }
    /// Drain completed jobs and request only images the next presentation needs.
    /// The templates themselves only read the resulting cache.
    pub fn prepare_previews(&mut self, shown: bool, dialog: Option<&FilesDialog>) {
        let mut paths = Vec::new();
        if shown {
            paths.extend(
                self.visible_ids()
                    .iter()
                    .map(|&i| &self.files.entries()[i])
                    .filter(|e| e.kind == Kind::Image)
                    .map(|e| e.path.as_path()),
            );
        }
        if let Some(&FilesDialog::File(id)) = dialog
            && let Some(e) = self.files.entry(id)
            && e.kind == Kind::Image
        {
            paths.push(&e.path);
        }
        self.previews.prepare(&self.files.source, &paths);
    }

    /// `text` is the field the action was submitted from, if any.
    pub fn dispatch(
        &mut self,
        action: F,
        text: &str,
        panel: Option<&mut Layer>,
    ) -> Result<Response> {
        match action {
            F::Back => {
                if let Some(loc) = self.files.back.last() {
                    self.navigate(loc.clone(), Travel::Back)?
                }
            }
            F::Forward => {
                if let Some(loc) = self.files.forward.last() {
                    self.navigate(loc.clone(), Travel::Forward)?
                }
            }
            F::Parent => {
                if let Some(loc) = self.files.location.parent() {
                    self.navigate(loc, Travel::Visit)?
                }
            }
            F::Refresh => self.navigate(self.files.location.clone(), Travel::Refresh)?,
            F::Place(index) => {
                let place = [
                    Place::Recents,
                    Place::Home,
                    Place::Documents,
                    Place::Downloads,
                ];
                if let Some(&p) = place.get(index)
                    && let Some(loc) = self.files.place(p)
                {
                    self.navigate(loc, Travel::Visit)?
                }
            }
            F::Pin(index) => {
                if let Some(loc) = self.files.pins.get(index) {
                    self.navigate(loc.clone(), Travel::Visit)?
                }
            }
            F::SetView(view) => {
                self.files.view = view;
                self.page = 0;
            }
            F::Zoom(larger) => {
                self.files.zoom = if !larger {
                    self.files.zoom.saturating_sub(1)
                } else {
                    (self.files.zoom + 1).min(4)
                };
                self.page = 0;
            }
            F::Before => self.page = self.page.saturating_sub(1),
            F::After => {
                if (self.page + 1) * self.page_size() < self.files.visible().len() {
                    self.page += 1
                }
            }
            F::Entry(id) => {
                let e = self.files.entry(id).context("Stale file")?;
                if e.kind == Kind::Folder {
                    self.navigate(Location::Dir(e.path.clone()), Travel::Visit)?;
                } else {
                    let e = self.files.inspect(id)?;
                    self.text = None;
                    if e.kind == Kind::Text {
                        self.read(Read::Text(id, e.path))?;
                    }
                    return Ok(Response::Open(FilesDialog::File(id)));
                }
            }
            F::Search => return Ok(Response::Open(FilesDialog::Search)),
            F::Filter | F::Clear => {
                let query = if action == F::Clear { "" } else { text.trim() };
                ensure!(query.len() <= 512, "Search is too long");
                if let Some(panel) = panel
                    && panel.panel.field() == Some("query")
                {
                    panel.draft = None;
                }
                self.filter(query);
                return Ok(Response::Finish);
            }
            F::ToggleName(id) => {
                let panel = panel.context("Missing panel")?;
                let plan = self.plan_names(panel)?;
                ensure!(plan.rows().iter().any(|r| r.id == id), "Stale image");
                panel.excluded.retain(|e| e.snapshot == id.snapshot);
                if let Some(i) = panel.excluded.iter().position(|e| *e == id) {
                    panel.excluded.remove(i);
                } else {
                    panel.excluded.push(id);
                }
            }
            F::ReviewNames => {
                let plan = self.plan_names(panel.context("Missing panel")?)?;
                ensure!(plan.changes() > 0, "Choose a photo");
                return Ok(Response::Open(FilesDialog::Names(plan)));
            }
        }
        Ok(Response::Done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Desktop;
    #[test]
    fn reopened_slot_ignores_the_previous_read() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut desktop = Desktop::new(Source::open(root.path())?, None, true)?;
        let stale = desktop.rx.recv_timeout(std::time::Duration::from_secs(5))?;
        std::fs::write(root.path().join("new.txt"), "new")?;
        desktop.command(App::FILES, "close", "")?;
        desktop.command(App::Local, "show:files", "")?;
        desktop.receive(stale)?;
        assert!(desktop.browser(App::FILES).reads.busy());
        assert!(!desktop.browser(App::FILES).files.loaded());
        let fresh = desktop.rx.recv_timeout(std::time::Duration::from_secs(5))?;
        desktop.receive(fresh)?;
        assert_eq!(
            desktop.browser(App::FILES).files.entries()[0].name,
            "new.txt"
        );
        Ok(())
    }
}
