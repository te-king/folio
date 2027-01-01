use super::{App, Dialog, Message, actions::FilesAction as F};
use anyhow::{Context, Result};
use folio_files::{
    model::{Browser, EntryId, Location, Place, Travel, View as FileView},
    previews::Previews,
    reads::{Data, Read, Reads},
    storage::{Kind, Source},
};
use futures_util::task::AtomicWaker;
use std::sync::{Arc, mpsc};

pub struct FilesController {
    pub files: Browser,
    pub previews: Previews,
    pub reads: Reads,
    pub page: usize,
    pub(super) incarnation: u64,
    text: Option<(EntryId, String)>,
}
impl FilesController {
    pub(super) fn new(
        source: Source,
        live: bool,
        app: App,
        incarnation: u64,
        tx: &mpsc::Sender<Message>,
        wake: &Arc<AtomicWaker>,
    ) -> Result<Self> {
        let mut reads = Reads::default();
        let mut previews = Previews::default();
        let disk = live && matches!(source, Source::Disk(_));
        let files = if disk {
            let (w, sender) = (wake.clone(), tx.clone());
            reads.start(
                source.clone(),
                Box::new(move |result| {
                    let sent = sender.send(Message::Disk(app, incarnation, result)).is_ok();
                    w.wake();
                    sent
                }),
            );
            let w = wake.clone();
            let sender = tx.clone();
            previews.start(
                source.clone(),
                Box::new(move || {
                    let _ = sender.send(Message::Thumbnail);
                    w.wake()
                }),
            );
            Browser::empty(source)
        } else {
            Browser::new(source)?
        };

        let mut c = Self {
            files,
            previews,
            reads,
            page: 0,
            incarnation,
            text: None,
        };
        if disk {
            c.navigate(Location::home(), Travel::Refresh)?;
        }
        Ok(c)
    }
    pub(super) fn filter(&mut self, query: &str) {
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
    pub(super) fn apply_read(&mut self, data: Data) -> Result<()> {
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
    /// Drain completed jobs and request only images the next presentation needs.
    /// The templates themselves only read the resulting cache.
    pub fn prepare_previews(&mut self, shown: bool, dialog: Option<&Dialog>) {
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
        if let Some(&Dialog::File(id)) = dialog
            && let Some(e) = self.files.entry(id)
            && e.kind == Kind::Image
        {
            paths.push(&e.path);
        }
        self.previews.prepare(&self.files.source, &paths);
    }

    pub(super) fn dispatch(&mut self, action: F, dialog: &mut Option<Dialog>) -> Result<()> {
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
                    *dialog = Some(Dialog::File(id));
                    if e.kind == Kind::Text {
                        self.read(Read::Text(id, e.path))?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, state::Desktop};
    #[test]
    fn reopened_slot_ignores_the_previous_read() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut desktop = Desktop::new(
            Mode::Files,
            "2026-05-13".parse()?,
            Source::disk(root.path())?,
            None,
            true,
        )?;
        let stale = desktop.rx.recv_timeout(std::time::Duration::from_secs(5))?;
        std::fs::write(root.path().join("new.txt"), "new")?;
        desktop.command(App::FILES, "close", "")?;
        desktop.command(App::CALENDAR, "show:files", "")?;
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
