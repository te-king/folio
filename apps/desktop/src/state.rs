pub mod interaction;
use interaction::{ChangeMode, Job, Plugin, Proposal, Registrations};
mod presentation;
pub use crate::panels::{Anchor, Presentation};
pub(crate) mod actions;
mod calendar;
mod files;
use crate::{
    App, Mode,
    windows::{Content, WindowBindings},
};
use actions::Action;
use anyhow::{Context, Result, bail, ensure};
pub use files::FilesController;
use folio_app::Preset;
use folio_calendar::{Calendar, Date, EventId, Slot};
use folio_files::{model::EntryId, reads, storage::Source};
use std::collections::BTreeMap;

pub fn file_feed(feed: folio_html::FileFeed) -> folio_files::model::Feed {
    use folio_files::model::Feed;
    use folio_html::FileFeed as F;
    const { assert!(folio_html::MAX_ROWS <= folio_files::model::MAX_ROWS) }
    match feed {
        F::Images => Feed::Images,
        F::Folders => Feed::Folders,
        F::Entries => Feed::Entries,
        F::Largest => Feed::Largest,
    }
}
use folio_html::Panel;
use futures_util::task::AtomicWaker;
use std::sync::{Arc, mpsc};

pub const PRINT: &str = include_str!("../../../examples/print.html");
pub const TICKETS: &str = include_str!("../../../examples/tickets.html");
pub static PRINT_PRESET: Preset = Preset {
    command: "print-estimate",
    label: "Print estimate",
    source: PRINT,
};
pub static TICKET_PRESET: Preset = Preset {
    command: "tickets",
    label: "Ticket forecast",
    source: TICKETS,
};
#[cfg(test)]
pub use folio_calendar::application::{AGENDA, FOCUS};
#[cfg(test)]
pub use folio_files::application::{IMAGES, RENAME, SEARCH};

pub type Layer = crate::panels::Layer<EntryId>;
pub trait RenamePreview {
    fn plan_names(
        &self,
        files: &folio_files::model::Browser,
    ) -> Result<folio_files::rename::RenamePlan>;
}
impl RenamePreview for Layer {
    fn plan_names(
        &self,
        files: &folio_files::model::Browser,
    ) -> Result<folio_files::rename::RenamePlan> {
        let (start, initial) = self
            .panel
            .blocks
            .iter()
            .find_map(|b| match b {
                folio_html::Block::Rename { start, initial, .. } => Some((start, initial)),
                _ => None,
            })
            .context("No rename control")?;
        files.plan_names(
            self.draft.as_ref().unwrap_or(initial),
            self.values.get(start).context("Unknown starting number")?,
            &self.excluded,
        )
    }
}
pub enum Dialog {
    Session(String, folio_ui::Editor),
    Property {
        name: String,
        label: String,
        value: String,
        max_length: usize,
    },
    Waiting(u64, Job),
    Proposal(Proposal),
    Closed,
    OutcomeUnknown,
    Search,
    Ask,
    Draft(Slot, String),
    Event(EventId),
    File(EntryId),
    Names(folio_files::rename::RenamePlan),
    Review(String, Option<Panel>),
}
pub enum Message {
    Plugin(App, u64, Result<folio_interaction::Reply>),
    Disk(App, u64, reads::Completion),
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
    pub sessions: BTreeMap<App, Box<dyn folio_ui::SessionApp>>,
    pub registrations: Registrations,
    pub plugins: BTreeMap<App, Plugin>,
    pub default_presentation: Presentation,
    pub anchor: Anchor,
    pub popup_focus: Option<App>,
    pub windows: WindowBindings,
    pub calendar: Calendar,
    pub browsers: BTreeMap<App, FilesController>,
    live: bool,
    incarnation: u64,
    /// Target supplying assistant context, independent of keyboard ownership.
    pub context: App,
    layers: BTreeMap<App, Layer>,
    pub dialog: Option<Dialog>,
    pub error: Option<String>,
    pub model: Option<String>,
    generator: folio_assistant::Service,
    pub pending: Option<(App, u64)>,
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
        let mut sessions = BTreeMap::new();
        let active = match mode {
            Mode::Files => App::FILES,
            Mode::Session(id) => {
                let app = App::Builtin(folio_app::InstanceId::primary(id));
                let create = app
                    .registration()
                    .and_then(|(_, h)| h.create)
                    .context("Unknown session app")?;
                sessions.insert(app, create());
                app
            }
            _ => App::CALENDAR,
        };
        let (tx, rx) = mpsc::channel();
        let wake = Arc::new(AtomicWaker::new());
        let files = FilesController::new(source, live, App::FILES, 0, &tx, &wake)?;
        let state = Self {
            sessions,
            registrations: Default::default(),
            plugins: BTreeMap::new(),
            windows: WindowBindings::new(mode, active),
            default_presentation: Presentation::Inline,
            anchor: Anchor::default(),
            popup_focus: None,
            calendar: Calendar::example(date),
            browsers: BTreeMap::from([(App::FILES, files)]),
            live,
            incarnation: 0,
            context: active,
            layers: BTreeMap::new(),
            dialog: None,
            error: None,
            model,
            generator: folio_assistant::Service::new(folio_assistant::Ollama),
            pending: None,
            revision: 0,
            wake,
            tx,
            rx,
        };
        Ok(state)
    }
    pub fn restore_instances(&mut self) -> Result<()> {
        for app in self
            .windows
            .recent()
            .filter_map(|c| match c {
                Content::Builtin(a) if a.extra_slot().is_some() => Some(a),
                _ => None,
            })
            .collect::<Vec<_>>()
        {
            self.open_browser(app)?;
        }
        Ok(())
    }
    fn open_browser(&mut self, app: App) -> Result<()> {
        let source = self.browsers[&App::FILES].files.source.clone();
        self.incarnation += 1;
        let controller = FilesController::new(
            source,
            self.live,
            app,
            self.incarnation,
            &self.tx,
            &self.wake,
        )?;
        self.browsers.insert(app, controller);
        Ok(())
    }
    pub fn browser(&self, app: App) -> &FilesController {
        &self.browsers[&app]
    }
    pub fn layer(&self, app: App) -> Option<&Layer> {
        self.layers.get(&app)
    }
    pub fn install(&mut self, app: App, source: String) -> Result<()> {
        self.ensure_instance(app)?;
        let parsed = folio_html::parse(app.capabilities(), &source)?;
        self.publish(app, source, parsed);
        Ok(())
    }
    fn publish(&mut self, app: App, source: String, parsed: Option<Panel>) {
        let previous = self.layers.remove(&app);
        if let Some(panel) = parsed {
            let mut presentation = previous
                .as_ref()
                .map_or(self.default_presentation, |l| l.presentation);
            if app == App::Local {
                presentation = Presentation::Window;
            }
            if matches!(app, App::Guest(_)) && presentation == Presentation::Inline {
                presentation = Presentation::Popup;
            }
            let anchor = previous.as_ref().map_or(self.anchor, |l| l.anchor);
            let values = folio_html::Values::new(&panel, previous.as_ref().map(|l| &l.values));
            let draft = previous
                .filter(|old| old.panel.field() == panel.field())
                .and_then(|old| old.draft);
            self.layers.insert(
                app,
                Layer {
                    binding: None,
                    panel,
                    source,
                    draft,
                    values,
                    excluded: vec![],
                    presentation,
                    anchor,
                },
            );
            if presentation == Presentation::Window {
                self.windows.activate(Content::Tool(app));
            }
            if presentation == Presentation::Popup {
                self.popup_focus = Some(app);
            }
        } else {
            self.discard(app);
        }
        self.cancel();
    }
    pub fn edit(&mut self, app: App, value: String) {
        if let Some(layer) = self.layers.get_mut(&app) {
            layer.draft = Some(value)
        }
    }
    fn cancel(&mut self) {
        self.generator.cancel();
        self.pending = None;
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
            Message::Plugin(app, id, result) => self.plugin_reply(app, id, result)?,
            Message::Disk(app, incarnation, c) => {
                if let Some(browser) = self.browsers.get_mut(&app)
                    && browser.incarnation == incarnation
                    && let Some(data) = browser.reads.complete(c)?
                {
                    browser.apply_read(data)?;
                    if self.context == app
                        && let Some(Dialog::File(id)) = self.dialog
                        && browser.files.entry(id).is_none()
                    {
                        self.dialog = None;
                    }
                }
            }
            Message::Model(id, app, result)
                if self.pending == Some((app, id)) && app == self.context =>
            {
                self.pending = None;
                let html = result?;
                ensure!(
                    html != "REFUSE",
                    "This request is outside the available controls"
                );
                let parsed = self.parse_proposal(app, &html)?;
                self.dialog = Some(Dialog::Review(html, parsed));
            }
            _ => {}
        }
        Ok(())
    }
    fn request(&mut self, prompt: &str) -> Result<()> {
        ensure!(self.pending.is_none(), "Waiting for a response");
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
        self.revision += 1;

        let guide = match self.binding(app) {
            Some(binding) => folio_html::Instructions::for_grants(&binding.grants()),
            _ => app.capabilities().instructions(),
        };
        self.generator.submit(
            folio_assistant::Request {
                model,
                prompt: folio_html::prompt(&prompt, current.as_deref()),
                guide,
            },
            move |result| {
                let _ = tx.send(Message::Model(id, app, result));
                wake.wake();
            },
        )?;
        self.pending = Some((app, id));
        Ok(())
    }

    pub fn prepare_previews(&mut self) {
        let shown = self.windows.shell.shown();
        for (&app, c) in &mut self.browsers {
            let visible = shown
                .iter()
                .any(|&id| self.windows.content(id) == Content::Builtin(app));
            c.prepare_previews(
                visible,
                self.dialog.as_ref().filter(|_| app == self.context),
            );
        }
    }
    fn ensure_instance(&self, app: App) -> Result<()> {
        if app.registration().is_some_and(|(_, h)| h.create.is_some()) {
            ensure!(
                self.sessions.contains_key(&app),
                "Session app is not running"
            );
        }
        if let App::Guest(id) = app {
            ensure!(
                self.windows.names.contains_key(&id),
                "The client has closed"
            );
        }
        ensure!(
            app.extra_slot().is_none() || self.browsers.contains_key(&app),
            "This window is closed"
        );
        Ok(())
    }
    #[cfg(test)]
    pub fn command(&mut self, app: App, cmd: &str, value: &str) -> Result<LayoutEffect> {
        let action = Action::decode(app, cmd, &self.windows)?;
        self.dispatch(app, action, value, false)
    }
    #[cfg(test)]
    pub fn panel_command(&mut self, app: App, cmd: &str, value: &str) -> Result<LayoutEffect> {
        let action = Action::decode(app, cmd, &self.windows)?;
        self.dispatch(app, action, value, true)
    }
    pub fn dispatch(
        &mut self,
        app: App,
        action: Action,
        value: &str,
        from_panel: bool,
    ) -> Result<LayoutEffect> {
        use Action as A;
        ensure!(
            !from_panel || self.layer(app).is_some(),
            "The panel has closed"
        );
        self.ensure_instance(app)?;
        if let Some(dialog) = &self.dialog
            && (self.context != app || !dialog.allows(&action))
        {
            return Ok(LayoutEffect::Unchanged);
        }
        self.error = None;
        let target = app.owner();
        match action {
            A::Inspect => self.inspect(app)?,
            A::Preview(mode) => self.prepare_change(app, mode)?,
            A::Toggle(name) => self.edit_property(app, &name, interaction::Edit::Toggle)?,
            A::Pick(name, index) => {
                self.edit_property(app, &name, interaction::Edit::Pick(index))?
            }
            A::OpenProperty(name) => self.open_property(app, name)?,
            A::SaveProperty => self.save_property(app, value)?,

            A::Confirm => self.apply_change(app)?,
            A::Place(mode) => self.place_panel(app, mode)?,
            A::CycleAnchor => {
                let layer = self.layers.get_mut(&app).context("No panel")?;
                layer.anchor = layer.anchor.next();
                self.place_panel(app, Presentation::Popup)?;
            }
            A::ToolShow | A::ToolHide | A::ToolZoom => {
                let tool = Content::Tool(app);
                ensure!(self.windows.lookup(tool).is_some(), "Closed panel window");
                match action {
                    A::ToolShow => self.windows.show(tool),
                    A::ToolHide => self.windows.hide(tool),
                    _ => self.windows.toggle_zoom(tool),
                }
            }
            A::GuestShow(id) => self.windows.show(Content::Native(id)),
            A::GuestZoom(id) => self.windows.toggle_zoom(Content::Native(id)),
            A::GuestFocus(id) => self.windows.activate(Content::Native(id)),
            A::GuestHide(id) => self.windows.hide(Content::Native(id)),
            A::GuestClose(_) => bail!("Close native clients through their application"),
            A::Cancel => {
                self.cancel();
                return Ok(LayoutEffect::Unchanged);
            }
            A::Show(slot) => {
                self.ensure_instance(slot)?;
                self.context = slot;
                self.windows.show(slot.owner());
            }
            A::Tile => {
                self.windows.tile(self.context);
                return Ok(LayoutEffect::Reset);
            }
            A::Maximize => self.windows.toggle_zoom(target),
            A::Minimize => self.windows.hide(target),
            A::NewFiles => {
                let next = crate::applications::APPS
                    .vacant(folio_files::application::ID, |i| {
                        self.browsers.contains_key(&App::Builtin(i))
                    })
                    .map(App::Builtin)
                    .context("Close a Files window first")?;
                self.open_browser(next)?;
                self.windows.activate(Content::Builtin(next));
                self.context = next;
            }
            A::Close => {
                match app {
                    App::Builtin(_) if app.extra_slot().is_some() => {
                        self.browsers.remove(&app);
                    }
                    App::FILES => self.open_browser(app)?,
                    App::Builtin(_) => {}
                    App::Guest(_) | App::Local => {
                        bail!("Close native clients through their application")
                    }
                }
                self.discard(app);
                self.windows.close(target);
                if self.context == app {
                    self.cancel();
                    self.context = self
                        .windows
                        .recent()
                        .find_map(|w| match w {
                            Content::Builtin(a) => Some(a),
                            _ => None,
                        })
                        .unwrap_or(App::CALENDAR);
                }
            }
            A::Ask => {
                self.context = app;
                self.windows.shell.dismiss_startup_focus();
                self.dialog = Some(Dialog::Ask);
            }
            A::Generate => {
                self.request(value)?;
                return Ok(LayoutEffect::Unchanged);
            }
            action => {
                let for_panel = from_panel
                    || matches!(
                        action,
                        A::Preset(_) | A::Accept | A::ApplyNames | A::UndoNames
                    );
                match action {
                    A::Activate => {}
                    A::Adjust(name, up) => {
                        let layer = self.layers.get_mut(&app).context("Missing panel")?;
                        layer.values.adjust(&layer.panel, &name, up)?;
                    }
                    A::ToggleName(id) => {
                        let browser = &self.browsers.get(&app).context("Missing browser")?.files;
                        let layer = self.layers.get_mut(&app).context("Missing panel")?;
                        ensure!(
                            layer.plan_names(browser)?.rows().iter().any(|r| r.id == id),
                            "Stale image"
                        );
                        layer.excluded.retain(|e| e.snapshot == id.snapshot);
                        if let Some(i) = layer.excluded.iter().position(|e| *e == id) {
                            layer.excluded.remove(i);
                        } else {
                            layer.excluded.push(id);
                        }
                    }
                    A::ReviewNames => {
                        let browser = &self.browsers.get(&app).context("Missing browser")?.files;
                        let plan = self
                            .layer(app)
                            .context("Missing panel")?
                            .plan_names(browser)?;
                        ensure!(plan.changes() > 0, "Choose a photo");
                        self.dialog = Some(Dialog::Names(plan));
                    }
                    A::ApplyNames | A::UndoNames => {
                        let c = self.browsers.get_mut(&app).context("Missing browser")?;
                        if matches!(action, A::UndoNames) {
                            c.files.undo_names()?;
                        } else {
                            let Some(Dialog::Names(plan)) = &self.dialog else {
                                bail!("Review the names first")
                            };
                            c.files.apply_names(plan)?;
                        }
                        c.page = 0;
                        self.cancel();
                    }
                    A::Accept => {
                        if let Some(Dialog::Review(src, panel)) = self.dialog.take() {
                            self.accept_proposal(app, src, panel)
                        }
                    }
                    A::Preset(preset) => self.install(app, preset.source.into())?,
                    A::Dismiss => self.publish(app, String::new(), None),
                    A::Search => self.dialog = Some(Dialog::Search),
                    A::Filter | A::Clear => {
                        let q = if matches!(action, A::Clear) {
                            ""
                        } else {
                            value.trim()
                        };
                        ensure!(q.len() <= 512, "Search is too long");
                        if let Some(layer) = self.layers.get_mut(&app)
                            && layer.panel.field() == Some("query")
                        {
                            layer.draft = None;
                        }
                        if app == App::CALENDAR {
                            self.calendar.query = q.into()
                        } else {
                            self.browsers
                                .get_mut(&app)
                                .context("Unknown Files window")?
                                .filter(q);
                        }
                        self.cancel();
                    }
                    A::Session(command) => {
                        ensure!(!from_panel, "Session commands require the app window");
                        let instance = self.sessions.get_mut(&app).context("Unknown session")?;
                        self.dialog = instance
                            .command(&command)?
                            .map(|editor| Dialog::Session(command, editor));
                    }
                    A::SubmitSession => {
                        let Some(Dialog::Session(command, _)) = &self.dialog else {
                            bail!("No active editor")
                        };
                        ensure!(!from_panel, "Session commands require the app window");
                        self.sessions
                            .get_mut(&app)
                            .context("Unknown session")?
                            .submit(command, value)?;
                        self.cancel();
                    }
                    A::Calendar(a) => calendar::dispatch(
                        &mut self.calendar,
                        a,
                        value,
                        &mut self.dialog,
                        self.layers.get_mut(&app),
                    )?,
                    A::Files(a) => self
                        .browsers
                        .get_mut(&app)
                        .context("Unknown Files window")?
                        .dispatch(a, &mut self.dialog)?,
                    _ => unreachable!("shell actions handled above"),
                }
                self.context = app;
                if app == App::Local && self.layer(app).is_none() {
                    return Ok(LayoutEffect::Commit);
                }
                let target = if for_panel {
                    self.panel_target(app)
                } else {
                    target
                };
                if for_panel && self.popup(app) {
                    self.popup_focus = Some(app);
                }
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
}
#[cfg(test)]
mod tests {
    use super::*;
    use folio_files::storage::Kind;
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
            .browser(App::FILES)
            .files
            .entries()
            .iter()
            .position(|e| e.kind == Kind::Image)
            .unwrap();
        let path = s.browser(App::FILES).files.entries()[image].path.clone();
        s.prepare_previews();
        assert!(s.browser(App::FILES).previews.get(&path).is_none());
        s.windows.activate(Content::Builtin(App::FILES));
        let _ = crate::view::page(&s);
        assert!(s.browser(App::FILES).previews.get(&path).is_none());
        s.prepare_previews();
        assert!(s.browser(App::FILES).previews.get(&path).is_some());
        s.windows.hide(Content::Builtin(App::FILES));
        s.context = App::FILES;
        s.dialog = Some(Dialog::File(s.browser(App::FILES).files.id(image)));
        s.prepare_previews();
        assert!(s.browser(App::FILES).previews.get(&path).is_some());
        s.dialog = None;
        s.prepare_previews();
        assert!(s.browser(App::FILES).previews.get(&path).is_none());
    }

    #[test]
    fn stale_and_invalid_proposals_never_replace_user_work() {
        let mut d = demo();
        d.pending = Some((App::CALENDAR, d.revision));
        let request = d.revision;
        d.install(App::CALENDAR, FOCUS.into()).unwrap();
        d.receive(Message::Model(request, App::CALENDAR, Ok(AGENDA.into())))
            .unwrap();
        assert!(d.dialog.is_none());
        d.pending = Some((App::CALENDAR, d.revision));
        assert!(
            d.receive(Message::Model(d.revision, App::CALENDAR, Ok(IMAGES.into())))
                .is_err()
        );
        assert_eq!(d.layer(App::CALENDAR).unwrap().source, FOCUS);
    }
    #[test]
    fn valid_proposals_are_reviewed_and_bound_to_one_app() {
        let mut d = demo();
        d.install(App::FILES, IMAGES.into()).unwrap();
        d.pending = Some((App::CALENDAR, d.revision));
        d.receive(Message::Model(d.revision, App::CALENDAR, Ok(FOCUS.into())))
            .unwrap();
        assert!(d.layer(App::CALENDAR).is_none());
        d.command(App::CALENDAR, "accept", "").unwrap();
        assert_eq!(d.layer(App::CALENDAR).unwrap().source, FOCUS);
        d.command(App::CALENDAR, "dismiss", "").unwrap();
        assert!(d.layer(App::CALENDAR).is_none());
        assert_eq!(d.layer(App::FILES).unwrap().source, IMAGES);
    }
    #[test]
    fn stale_entry_commands_are_rejected_after_navigation() {
        let mut d = demo();
        let id = d.browser(App::FILES).files.id(4);
        d.command(App::FILES, "parent", "").unwrap();
        assert!(
            d.command(
                App::FILES,
                &Action::Files(actions::FilesAction::Entry(id)).to_string(),
                ""
            )
            .is_err()
        );
        assert!(d.dialog.is_none());
    }

    #[test]
    fn reused_window_slots_reject_old_work_and_cross_app_actions() -> Result<()> {
        let mut d = demo();
        d.command(App::CALENDAR, "show:files", "")?;
        d.command(App::FILES, "new-files", "")?;
        let other = d.context;
        assert!(d.command(other, "save", "").is_err());
        assert!(d.command(App::CALENDAR, "entry:0:1", "").is_err());
        assert!(d.install(other, AGENDA.into()).is_err());
        d.command(other, "parent", "")?;
        assert_ne!(
            d.browser(other).files.location,
            d.browser(App::FILES).files.location
        );
        let instance = d.browser(other).incarnation;
        let id = d.revision;
        d.pending = Some((other, id));
        d.command(other, "close", "")?;
        assert!(d.command(other, "list", "").is_err());
        d.command(App::FILES, "new-files", "")?;
        assert_eq!(other, d.context);
        assert_ne!(d.browser(other).incarnation, instance);
        d.receive(Message::Model(id, other, Ok(IMAGES.into())))?;
        assert!(d.dialog.is_none());
        assert!(d.layer(other).is_none());
        Ok(())
    }
}

#[cfg(test)]
mod quick_look_tests {
    use super::*;
    use std::time::Duration;
    fn next(d: &mut Desktop) -> Result<()> {
        let m = d.rx.recv_timeout(Duration::from_secs(3))?;
        d.receive(m)
    }
    fn setup() -> Result<(tempfile::TempDir, Desktop)> {
        let temp = tempfile::tempdir()?;
        std::fs::write(temp.path().join("a.txt"), "UNRELATED TEXT")?;
        std::fs::write(temp.path().join("b.pdf"), "")?;
        let mut d = Desktop::new(
            Mode::Files,
            "2026-05-13".parse()?,
            Source::disk(temp.path())?,
            None,
            true,
        )?;
        next(&mut d)?;
        Ok((temp, d))
    }
    fn open(d: &mut Desktop, name: &str) -> Result<()> {
        let files = &d.browser(App::FILES).files;
        let id = files.id(files.entries().iter().position(|e| e.name == name).unwrap());
        d.command(
            App::FILES,
            &Action::Files(actions::FilesAction::Entry(id)).to_string(),
            "",
        )?;
        Ok(())
    }
    #[test]
    fn text_cannot_follow_selection() -> Result<()> {
        let (_dir, mut d) = setup()?;
        open(&mut d, "a.txt")?;
        d.command(App::FILES, "cancel", "")?;
        open(&mut d, "b.pdf")?;
        next(&mut d)?;
        let page = crate::view::page(&d);
        assert!(page.contains("<h2>b.pdf</h2>"));
        assert!(
            !page.contains("UNRELATED TEXT"),
            "b.pdf modal rendered a.txt contents"
        );
        d.command(App::FILES, "cancel", "")?;
        open(&mut d, "a.txt")?;
        next(&mut d)?;
        assert!(crate::view::page(&d).contains("UNRELATED TEXT"));
        Ok(())
    }
    #[test]
    fn refresh_closes_invalid_preview() -> Result<()> {
        let (_dir, mut d) = setup()?;
        d.command(App::FILES, "refresh", "")?;
        open(&mut d, "b.pdf")?;
        next(&mut d)?;
        assert!(d.dialog.is_none());
        Ok(())
    }
}
