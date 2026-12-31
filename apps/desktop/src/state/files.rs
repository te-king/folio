use super::{App, Desktop, Dialog, Message, actions::FilesAction as F};
use anyhow::{Context, Result};
use folio_files::{
    model::{Browser, Location, Place, Travel, View as FileView},
    previews::Previews,
    reads::{Data, Read, Reads},
    storage::{Kind, Source},
};
use folio_shell::WindowId;
use futures_util::task::AtomicWaker;
use std::sync::{Arc, mpsc};

pub enum Update {
    Disk(folio_files::reads::Completion),
    Thumbnail,
}

impl Desktop {
    /// All Files windows share only the configured source. A slot owns
    /// workers and a listing for the lifetime of its shell window.
    pub(super) fn attach_browsers(&mut self) -> Result<()> {
        let missing = self
            .windows
            .shell
            .recent()
            .filter_map(|id| {
                let app = self.windows.builtin(id)?;
                (matches!(app, App::Files | App::FilesWindow(_))
                    && !self.browsers.contains_key(&app))
                .then_some((app, id))
            })
            .collect::<Vec<_>>();
        for (app, id) in missing {
            match FilesController::new(
                self.files_source.clone(),
                self.live,
                id,
                &self.tx,
                &self.wake,
            ) {
                Ok(controller) => {
                    self.browsers.insert(app, controller);
                }
                Err(error) => {
                    self.windows.close(app.owner());
                    return Err(error);
                }
            }
        }
        Ok(())
    }
}

pub struct FilesController {
    pub files: Browser,
    pub previews: Previews,
    pub reads: Reads,
    pub page: usize,
    pub text: Option<String>,
}
impl FilesController {
    fn new(
        source: Source,
        live: bool,
        window: WindowId,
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
                    let sent = sender
                        .send(Message::Files(window, Update::Disk(result)))
                        .is_ok();
                    w.wake();
                    sent
                }),
            );
            let w = wake.clone();
            let sender = tx.clone();
            previews.start(
                source.clone(),
                Box::new(move || {
                    let _ = sender.send(Message::Files(window, Update::Thumbnail));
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
    pub(super) fn receive(&mut self, update: Update) -> Result<bool> {
        if let Update::Disk(completion) = update {
            let Some(data) = self.reads.complete(completion)? else {
                return Ok(false);
            };
            self.apply_read(data)?;
        }
        Ok(true)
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
                    self.text = text;
                }
            }
        }
        Ok(())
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
    use crate::Mode;
    #[test]
    fn only_open_files_windows_own_browsers() -> Result<()> {
        let date = "2026-05-13".parse()?;
        let mut d = Desktop::new(Mode::Calendar, date, Source::Demo, None, false)?;
        assert!(d.browsers.is_empty());
        d.command(App::Calendar, "split", "")?;
        assert!(d.browsers.contains_key(&App::Files));
        d.command(App::Files, "new-files", "")?;
        let second = App::FilesWindow(2);
        d.command(second, "parent", "")?;
        let location = d.browser(second).files.location.clone();
        d.command(App::Files, "close", "")?;
        assert_eq!(d.browsers.keys().copied().collect::<Vec<_>>(), [second]);
        assert!(d.command(App::Files, "list", "").is_err());
        d.command(second, "new-files", "")?;
        assert!(d.browsers.contains_key(&App::FilesWindow(3)));
        d.command(second, "show:files", "")?;
        assert_eq!(d.browser(second).files.location, location);
        d.command(second, "close", "")?;
        assert!(d.command(App::Files, "show:files-2", "").is_err());
        assert!(d.windows.lookup(second.owner()).is_none());
        Ok(())
    }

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
        let old = desktop.windows.lookup(App::Files.owner()).unwrap();
        desktop.command(App::Files, "close", "")?;
        assert!(desktop.browsers.is_empty());
        assert!(!desktop.receive(Message::Files(old, Update::Thumbnail))?);
        std::fs::write(root.path().join("since-close.txt"), "newer")?;
        desktop.command(App::Calendar, "show:files", "")?;
        assert!(!desktop.receive(stale)?);
        assert!(!desktop.receive(Message::Files(old, Update::Thumbnail))?);
        assert!(desktop.browser(App::Files).reads.busy());
        assert!(!desktop.browser(App::Files).files.loaded());
        let fresh = desktop.rx.recv_timeout(std::time::Duration::from_secs(5))?;
        assert!(desktop.receive(fresh)?);
        assert_eq!(desktop.browser(App::Files).files.entries().len(), 2);
        assert_eq!(
            desktop.browser(App::Files).files.entries()[0].name,
            "new.txt"
        );
        Ok(())
    }
}
