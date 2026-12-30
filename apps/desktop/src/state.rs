use crate::{
    App, Mode,
    windows::{Content, WindowBindings},
};
use anyhow::{Context, Result, bail, ensure};
use folio_calendar::{Calendar, Date, Event, EventId, Group, Slot, View};
use folio_files::{
    model::{Browser, EntryId, Location, Place, Travel, View as FileView},
    previews::Previews,
    reads::{self, Data, Read, Reads},
    storage::{Kind, Source},
};
use folio_html::Panel;
use futures_util::task::AtomicWaker;
use std::sync::{Arc, mpsc};

pub const FOCUS: &str = include_str!("../../../examples/focus.html");
pub const AGENDA: &str = include_str!("../../../examples/agenda.html");
pub const IMAGES: &str = include_str!("../../../examples/images.html");
pub const LARGEST: &str = include_str!("../../../examples/largest.html");
pub const SEARCH: &str = include_str!("../../../examples/search.html");

pub struct Layer {
    pub panel: Panel,
    pub source: String,
    pub draft: Option<String>,
}
pub enum Dialog {
    Search,
    Ask,
    Draft(Slot, String),
    Event(EventId),
    File(EntryId, Option<String>),
    Review(String, Option<Panel>),
}
impl Dialog {
    fn allows(&self, command: &str) -> bool {
        command == "cancel"
            || match self {
                Self::Search => command == "filter",
                Self::Ask => matches!(
                    command,
                    "generate" | "focus" | "agenda" | "images" | "largest" | "refine"
                ),
                Self::Draft(..) => command == "save",
                Self::Event(_) => command == "remove",
                Self::File(..) => false,
                Self::Review(..) => command == "accept",
            }
    }
}
pub enum Message {
    Disk(reads::Completion),
    Thumbnail,
    Model(u64, App, Result<String>),
}
/// Only committed shell decisions need a persistence check.
pub enum LayoutEffect {
    Unchanged,
    Commit,
    Reset,
}

pub struct Desktop {
    pub windows: WindowBindings,
    pub calendar: Calendar,
    pub files: Browser,
    pub previews: Previews,
    pub reads: Reads,
    /// Built-in app supplying assistant context, independent of keyboard ownership.
    pub context: App,
    pub page: usize,
    layers: [Option<Layer>; 2],
    pub dialog: Option<Dialog>,
    pub error: Option<String>,
    pub model: Option<String>,
    pub pending: bool,
    revision: u64,
    pub wake: Arc<AtomicWaker>,
    tx: mpsc::Sender<Message>,
    rx: mpsc::Receiver<Message>,
}
impl Desktop {
    pub fn new(
        mode: Mode,
        date: Date,
        source: Source,
        model: Option<String>,
        live: bool,
    ) -> Result<Self> {
        let active = if mode == Mode::Files {
            App::Files
        } else {
            App::Calendar
        };
        let (tx, rx) = mpsc::channel();
        let wake = Arc::new(AtomicWaker::new());
        let mut reads = Reads::default();
        let mut previews = Previews::default();
        let disk = live && matches!(source, Source::Disk(_));
        let files = if disk {
            let (w, sender) = (wake.clone(), tx.clone());
            reads.start(
                source.clone(),
                Box::new(move |result| {
                    let sent = sender.send(Message::Disk(result)).is_ok();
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
        let mut state = Self {
            windows: WindowBindings::new(mode, active),
            calendar: Calendar::example(date),
            files,
            previews,
            reads,
            context: active,
            page: 0,
            layers: [None, None],
            dialog: None,
            error: None,
            model,
            pending: false,
            revision: 0,
            wake,
            tx,
            rx,
        };
        if disk {
            state.navigate(Location::home(), Travel::Refresh)?;
        }
        Ok(state)
    }
    pub fn layer(&self, app: App) -> Option<&Layer> {
        self.layers[app as usize].as_ref()
    }
    pub fn install(&mut self, app: App, source: String) -> Result<()> {
        let parsed = folio_html::parse(app, &source)?;
        self.publish(app, source, parsed);
        Ok(())
    }
    fn publish(&mut self, app: App, source: String, parsed: Option<Panel>) {
        let previous = self.layers[app as usize].take();
        self.layers[app as usize] = parsed.map(|panel| {
            let draft = previous
                .filter(|old| old.panel.field() == panel.field())
                .and_then(|old| old.draft);
            Layer {
                panel,
                source,
                draft,
            }
        });
        self.cancel();
    }
    pub fn edit(&mut self, app: App, value: String) {
        if let Some(layer) = &mut self.layers[app as usize] {
            layer.draft = Some(value)
        }
    }
    fn cancel(&mut self) {
        self.pending = false;
        self.revision += 1;
        self.dialog = None;
        self.error = None;
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            if let Err(e) = self.receive(msg) {
                self.error = Some(e.to_string())
            }
        }
        changed
    }
    fn receive(&mut self, msg: Message) -> Result<()> {
        match msg {
            Message::Disk(c) => {
                if let Some(data) = self.reads.complete(c)? {
                    self.apply_read(data)?
                }
            }
            Message::Model(id, app, result)
                if id == self.revision && self.pending && app == self.context =>
            {
                self.pending = false;
                let html = result?;
                ensure!(
                    html != "REFUSE",
                    "This request is outside the available controls"
                );
                let parsed = folio_html::parse(app, &html)?;
                self.dialog = Some(Dialog::Review(html, parsed));
            }
            _ => {}
        }
        Ok(())
    }
    fn request(&mut self, prompt: &str) -> Result<()> {
        ensure!(!self.pending, "Waiting for a response");
        ensure!(
            !prompt.trim().is_empty() && prompt.len() <= 1024,
            "Enter a short request"
        );
        let model = self
            .model
            .clone()
            .context("Use --model to enable local generation")?;
        let app = self.context;
        let current = self.layer(app).map(|l| l.source.clone());
        let (tx, wake, prompt, id) = (
            self.tx.clone(),
            self.wake.clone(),
            prompt.to_owned(),
            self.revision,
        );
        self.pending = true;
        std::thread::spawn(move || {
            let result =
                folio_ollama::generate(&model, &prompt, current.as_deref(), &app.instructions())
                    .map(|reply| reply.response);
            let _ = tx.send(Message::Model(id, app, result));
            wake.wake();
        });
        Ok(())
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
                if let Some(Dialog::File(current, body)) = &mut self.dialog
                    && *current == id
                {
                    *body = text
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
    pub fn prepare_previews(&mut self) {
        let mut paths = Vec::new();
        if self
            .windows
            .shell
            .shown()
            .iter()
            .any(|&id| self.windows.content(id) == Content::Builtin(App::Files))
        {
            paths.extend(
                self.visible_ids()
                    .iter()
                    .map(|&i| &self.files.entries()[i])
                    .filter(|e| e.kind == Kind::Image)
                    .map(|e| e.path.as_path()),
            );
        }
        if let Some(Dialog::File(id, _)) = self.dialog
            && let Some(e) = self.files.entry(id)
            && e.kind == Kind::Image
        {
            paths.push(&e.path);
        }
        self.previews.prepare(&self.files.source, &paths);
    }

    pub fn guest_exited(&mut self, id: folio_wayland::WindowId) {
        self.windows.closed(id, self.context);
    }
    pub fn command(&mut self, app: App, cmd: &str, value: &str) -> Result<LayoutEffect> {
        self.error = None;
        if let Some(dialog) = &self.dialog
            && (self.context != app || !dialog.allows(cmd))
        {
            return Ok(LayoutEffect::Unchanged);
        }
        let (op, arg) = cmd.split_once(':').unwrap_or((cmd, ""));
        if let Some(id) = self.windows.id(arg)
            && op.starts_with("guest-")
        {
            let target = Content::Native(id);
            match op {
                "guest-show" => self.windows.show(target),
                "guest-zoom" => self.windows.toggle_zoom(target),
                "guest-hide" => self.windows.hide(target),
                "guest-focus" => self.windows.activate(target),
                _ => bail!("Unknown window command"),
            }
            return Ok(LayoutEffect::Commit);
        }
        match op {
            "cancel" => {
                self.cancel();
                return Ok(LayoutEffect::Unchanged);
            }
            "show" => {
                self.context = if arg == "files" {
                    App::Files
                } else {
                    App::Calendar
                };
                self.windows.show(Content::Builtin(self.context));
            }
            "split" => {
                self.windows.tile(self.context);
                return Ok(LayoutEffect::Reset);
            }
            "maximize" => self.windows.toggle_zoom(Content::Builtin(app)),
            "minimize" | "close" => {
                if op == "close" {
                    self.layers[app as usize] = None;
                    self.windows.close(Content::Builtin(app));
                } else {
                    self.windows.hide(Content::Builtin(app));
                }
            }
            "ask" => {
                self.windows.shell.dismiss_startup_focus();
                self.dialog = Some(Dialog::Ask);
            }
            "generate" => {
                self.request(value)?;
                return Ok(LayoutEffect::Unchanged);
            }
            _ => {
                self.builtin_command(app, op, arg, value)?;
                self.context = app;
                let target = Content::Builtin(app);
                if self.windows.active() == Some(target)
                    && !self.windows.shell.awaiting_startup_focus()
                {
                    return Ok(LayoutEffect::Unchanged);
                }
                self.windows.activate(target);
            }
        }
        Ok(LayoutEffect::Commit)
    }

    /// Only actions on app content bring the built-in window forward.
    /// Opening, generating in or cancelling a shell dialog never does.
    fn builtin_command(&mut self, app: App, op: &str, arg: &str, value: &str) -> Result<()> {
        match op {
            "activate" => {}
            "accept" => {
                if let Some(Dialog::Review(src, panel)) = self.dialog.take() {
                    self.publish(app, src, panel)
                }
            }
            "focus" => self.install(app, FOCUS.into())?,
            "agenda" => self.install(app, AGENDA.into())?,
            "images" => self.install(app, IMAGES.into())?,
            "largest" => self.install(app, LARGEST.into())?,
            "refine" => self.install(app, SEARCH.into())?,
            "dismiss" => self.publish(app, String::new(), None),
            "search" => self.dialog = Some(Dialog::Search),
            "filter" | "clear" => {
                let q = if op == "clear" { "" } else { value.trim() };
                ensure!(q.len() <= 512, "Search is too long");
                if let Some(layer) = &mut self.layers[app as usize]
                    && layer.panel.field() == Some("query")
                {
                    layer.draft = None;
                }
                if app == App::Calendar {
                    self.calendar.query = q.to_owned()
                } else {
                    self.files.set_query(q.to_owned());
                    self.page = 0;
                }
                self.cancel();
            }
            _ if app == App::Calendar => self.calendar_action(op, arg, value)?,
            _ => self.files_action(op, arg)?,
        }
        Ok(())
    }
    fn calendar_action(&mut self, op: &str, arg: &str, value: &str) -> Result<()> {
        let c = &mut self.calendar;
        match op {
            "day" => c.view = View::Day,
            "week" => c.view = View::Week,
            "month" => c.view = View::Month,
            "prev" => c.navigate(-1),
            "next" => c.navigate(1),
            "today" => c.date = c.today,
            "group" => {
                let visible = c
                    .visible
                    .get_mut(arg.parse::<usize>()?)
                    .context("Unknown calendar")?;
                *visible = !*visible;
            }
            "date" => {
                c.date = *c.days().get(arg.parse::<usize>()?).context("Unknown day")?;
                c.view = View::Day;
            }
            "new" | "review" => {
                let title = if op == "review" {
                    ensure!(
                        !value.trim().is_empty() && value.len() <= 256,
                        "Enter a short event title"
                    );
                    value.trim().to_owned()
                } else {
                    String::new()
                };
                let slot = if arg.is_empty() {
                    c.next_free_hour().context("No available times")?
                } else {
                    let (d, h) = arg.split_once(':').context("Choose a time")?;
                    Slot {
                        date: *c.days().get(d.parse::<usize>()?).context("Unknown day")?,
                        hour: h.parse()?,
                        duration: 1,
                    }
                };
                self.dialog = Some(Dialog::Draft(slot, title));
            }
            "gap" => {
                let key = arg.parse::<u64>()?;
                let slot = c
                    .gaps()
                    .into_iter()
                    .find(|s| s.key() == key)
                    .context("That time is no longer free")?;
                self.dialog = Some(Dialog::Draft(slot, "Focus time".into()))
            }
            "event" => {
                let id = EventId(arg.parse()?);
                c.event(id).context("Unknown event")?;
                self.dialog = Some(Dialog::Event(id));
            }
            "save" => {
                if let Some(Dialog::Draft(s, _)) = self.dialog {
                    ensure!(value.len() <= 256, "Event title is too long");
                    c.add(Event::new(value.trim().into(), Group::Work, s))?;
                    if let Some(layer) = &mut self.layers[App::Calendar as usize]
                        && layer.panel.field() == Some("title")
                    {
                        layer.draft = None;
                    }
                    self.cancel();
                }
            }
            "remove" => {
                if let Some(Dialog::Event(id)) = self.dialog {
                    c.remove(id);
                    self.cancel();
                }
            }
            _ => bail!("Unknown Calendar control"),
        }

        Ok(())
    }
    fn files_action(&mut self, op: &str, arg: &str) -> Result<()> {
        match op {
            "back" => {
                if let Some(loc) = self.files.back.last() {
                    self.navigate(loc.clone(), Travel::Back)?
                }
            }
            "forward" => {
                if let Some(loc) = self.files.forward.last() {
                    self.navigate(loc.clone(), Travel::Forward)?
                }
            }
            "parent" => {
                if let Some(loc) = self.files.location.parent() {
                    self.navigate(loc, Travel::Visit)?
                }
            }
            "refresh" => self.navigate(self.files.location.clone(), Travel::Refresh)?,
            "place" => {
                let place = [
                    Place::Recents,
                    Place::Home,
                    Place::Documents,
                    Place::Downloads,
                ];
                if let Some(&p) = place.get(arg.parse::<usize>()?)
                    && let Some(loc) = self.files.place(p)
                {
                    self.navigate(loc, Travel::Visit)?
                }
            }
            "pin" => {
                if let Some(loc) = self.files.pins.get(arg.parse::<usize>()?) {
                    self.navigate(loc.clone(), Travel::Visit)?
                }
            }
            "grid" | "list" => {
                self.files.view = if op == "grid" {
                    FileView::Grid
                } else {
                    FileView::List
                };
                self.page = 0;
            }
            "smaller" | "larger" => {
                self.files.zoom = if op == "smaller" {
                    self.files.zoom.saturating_sub(1)
                } else {
                    (self.files.zoom + 1).min(4)
                };
                self.page = 0;
            }
            "before" => self.page = self.page.saturating_sub(1),
            "after" => {
                if (self.page + 1) * self.page_size() < self.files.visible().len() {
                    self.page += 1
                }
            }
            "entry" => {
                let (snapshot, i) = arg.split_once(':').context("Unknown file")?;
                let id = EntryId {
                    snapshot: snapshot.parse()?,
                    index: i.parse()?,
                };
                let e = self.files.entry(id).context("Stale file")?;
                if e.kind == Kind::Folder {
                    self.navigate(Location::Dir(e.path.clone()), Travel::Visit)?;
                } else {
                    let e = self.files.inspect(id)?;
                    self.dialog = Some(Dialog::File(id, None));
                    if e.kind == Kind::Text {
                        self.read(Read::Text(id, e.path))?;
                    }
                }
            }
            _ => bail!("Unknown Files control"),
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn demo() -> Desktop {
        Desktop::new(
            Mode::Calendar,
            "2026-05-13".parse().unwrap(),
            Source::Demo,
            None,
            false,
        )
        .unwrap()
    }
    #[test]
    fn preview_work_follows_presentation_and_quick_look() {
        let mut s = demo();
        let image = s
            .files
            .entries()
            .iter()
            .position(|e| e.kind == Kind::Image)
            .unwrap();
        let path = s.files.entries()[image].path.clone();
        s.prepare_previews();
        assert!(s.previews.get(&path).is_none());
        s.windows.activate(Content::Builtin(App::Files));
        let _ = crate::view::page(&s);
        assert!(s.previews.get(&path).is_none());
        s.prepare_previews();
        assert!(s.previews.get(&path).is_some());
        s.windows.hide(Content::Builtin(App::Files));
        s.dialog = Some(Dialog::File(s.files.id(image), None));
        s.prepare_previews();
        assert!(s.previews.get(&path).is_some());
        s.dialog = None;
        s.prepare_previews();
        assert!(s.previews.get(&path).is_none());
    }

    #[test]
    fn stale_and_invalid_proposals_never_replace_user_work() {
        let mut d = demo();
        d.pending = true;
        let request = d.revision;
        d.install(App::Calendar, FOCUS.into()).unwrap();
        d.receive(Message::Model(request, App::Calendar, Ok(AGENDA.into())))
            .unwrap();
        assert!(d.dialog.is_none());
        d.pending = true;
        assert!(
            d.receive(Message::Model(d.revision, App::Calendar, Ok(IMAGES.into())))
                .is_err()
        );
        assert_eq!(d.layer(App::Calendar).unwrap().source, FOCUS);
    }
    #[test]
    fn valid_proposals_are_reviewed_and_bound_to_one_app() {
        let mut d = demo();
        d.install(App::Files, IMAGES.into()).unwrap();
        d.pending = true;
        d.receive(Message::Model(d.revision, App::Calendar, Ok(FOCUS.into())))
            .unwrap();
        assert!(d.layer(App::Calendar).is_none());
        d.command(App::Calendar, "accept", "").unwrap();
        assert_eq!(d.layer(App::Calendar).unwrap().source, FOCUS);
        d.command(App::Calendar, "dismiss", "").unwrap();
        assert!(d.layer(App::Calendar).is_none());
        assert_eq!(d.layer(App::Files).unwrap().source, IMAGES);
    }
    #[test]
    fn stale_entry_commands_are_rejected_after_navigation() {
        let mut d = demo();
        let id = d.files.id(4);
        d.command(App::Files, "parent", "").unwrap();
        assert!(
            d.command(
                App::Files,
                &format!("entry:{}:{}", id.snapshot, id.index),
                ""
            )
            .is_err()
        );
        assert!(d.dialog.is_none());
    }
}
