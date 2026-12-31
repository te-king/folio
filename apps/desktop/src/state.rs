pub mod interaction;
use interaction::{Binding, ChangeMode, Job, Plugin, Proposal, Registrations};
mod presentation;
pub use presentation::{Anchor, Presentation};
mod actions;
mod quit;
mod window;
pub use window::WindowMenu;
mod calendar;
mod files;
mod generation;
#[cfg(test)]
pub(crate) mod model_server;
#[cfg(test)]
use crate::Mode;
use crate::{
    App,
    windows::{Content, WindowBindings},
};
use actions::Action;
use anyhow::{Context, Result, bail, ensure};
pub use files::FilesController;
use folio_calendar::{Calendar, Date, EventId, Slot};
use folio_files::{model::EntryId, storage::Source};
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
pub const RENAME: &str = include_str!("../../../examples/rename.html");
pub const FOCUS: &str = include_str!("../../../examples/focus.html");
pub const AGENDA: &str = include_str!("../../../examples/agenda.html");
pub const IMAGES: &str = include_str!("../../../examples/images.html");
pub const LARGEST: &str = include_str!("../../../examples/largest.html");
pub const SEARCH: &str = include_str!("../../../examples/search.html");

mod replacement;
pub use replacement::{DraftChanges, PanelChange};
use replacement::{PanelOutcome, Replacement, ReviewTarget};

pub struct Layer {
    pub binding: Option<Binding>,
    pub presentation: Presentation,
    pub anchor: Anchor,
    pub panel: Panel,
    pub source: String,
    pub draft: Option<String>,
    pub values: folio_html::Values,
    pub excluded: Vec<EntryId>,
}
impl Layer {
    pub fn plan_names(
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
    Windows(WindowMenu),
    Quit(quit::QuitReview),
    Property {
        name: String,
        label: String,
        value: String,
        max_length: usize,
    },
    PanelReview(replacement::PanelReview),
    Waiting(u64, Job),
    Proposal(Proposal),
    Closed,
    Search,
    Ask,
    Draft(Slot, String),
    Event(EventId),
    File(EntryId),
    Names(folio_files::rename::RenamePlan),
    Review(generation::Review),
}
pub enum Message {
    Plugin(App, u64, Result<folio_interaction::Reply>),
    Files(folio_shell::WindowId, files::Update),
    Model(u64, App, Result<String>),
}

/// Enqueue before waking the event loop. Workers that depend on delivery
/// can stop as soon as the desktop receiver goes away.
#[derive(Clone)]
struct DesktopSender {
    tx: mpsc::Sender<Message>,
    wake: Arc<AtomicWaker>,
}

impl DesktopSender {
    fn channel() -> (Self, mpsc::Receiver<Message>) {
        let (tx, rx) = mpsc::channel();
        (
            Self {
                tx,
                wake: Arc::new(AtomicWaker::new()),
            },
            rx,
        )
    }

    fn send(&self, message: Message) -> bool {
        if self.tx.send(message).is_err() {
            return false;
        }
        self.wake.wake();
        true
    }
}

/// Host work after dispatch. Only committed shell decisions need persistence.
pub enum CommandEffect {
    Unchanged,
    Commit,
    Reset,
    CloseGuest(folio_wayland::WindowId),
    Quit,
}

pub struct Desktop {
    pub registrations: Registrations,
    pub plugins: BTreeMap<App, Plugin>,
    pub default_presentation: Presentation,
    pub anchor: Anchor,
    pub popup_focus: Option<App>,
    pub windows: WindowBindings,
    pub calendar: Calendar,
    pub browsers: BTreeMap<App, FilesController>,
    live: bool,
    files_source: Source,
    /// Target supplying assistant context, independent of keyboard ownership.
    pub context: App,
    layers: BTreeMap<App, Layer>,
    pub dialog: Option<Dialog>,
    pub error: Option<String>,
    model: Option<generation::Worker>,
    pending: Option<generation::Pending>,
    revision: u64,
    sender: DesktopSender,
    rx: mpsc::Receiver<Message>,
}
impl Desktop {
    #[cfg(test)]
    pub fn new(
        mode: Mode,
        date: Date,
        source: Source,
        model: Option<String>,
        live: bool,
    ) -> Result<Self> {
        let app = mode.initial_app();
        Self::from_windows(
            WindowBindings::new(mode, app),
            app,
            date,
            source,
            model,
            live,
        )
    }

    pub fn from_windows(
        windows: WindowBindings,
        context: App,
        date: Date,
        files_source: Source,
        model: Option<String>,
        live: bool,
    ) -> Result<Self> {
        let (sender, rx) = DesktopSender::channel();
        let mut state = Self {
            registrations: Default::default(),
            plugins: BTreeMap::new(),
            windows,
            default_presentation: Presentation::Inline,
            anchor: Anchor::default(),
            popup_focus: None,
            calendar: Calendar::example(date),
            browsers: BTreeMap::new(),
            files_source,
            live,
            context,
            layers: BTreeMap::new(),
            dialog: None,
            error: None,
            model: model.map(generation::Worker::start).transpose()?,
            pending: None,
            revision: 0,
            sender,
            rx,
        };
        state.attach_browsers()?;
        Ok(state)
    }
    pub fn waker(&self) -> &Arc<AtomicWaker> {
        &self.sender.wake
    }

    pub fn browser(&self, app: App) -> &FilesController {
        &self.browsers[&app]
    }
    pub fn layer(&self, app: App) -> Option<&Layer> {
        self.layers.get(&app)
    }
    /// An unedited form follows its app. Reverting text to that default
    /// removes the draft, including after typing into a populated filter.
    fn form_default<'a>(&'a self, app: App, block: &'a folio_html::Block) -> Option<&'a str> {
        use folio_html::Block;
        match block {
            Block::Draft { .. } => Some(""),
            Block::Rename { initial, .. } => Some(initial),
            Block::Filter { .. } if app == App::Calendar => Some(&self.calendar.query),
            Block::Filter { .. } => Some(self.browsers.get(&app)?.files.query()),
            _ => None,
        }
    }

    pub fn form_value<'a>(
        &'a self,
        app: App,
        layer: &'a Layer,
        block: &'a folio_html::Block,
    ) -> &'a str {
        layer
            .draft
            .as_deref()
            .or_else(|| self.form_default(app, block))
            .expect("validated form")
    }

    pub fn edit(&mut self, app: App, value: String) {
        let Some(layer) = self.layer(app) else { return };
        if let Some(default) = layer
            .panel
            .blocks
            .iter()
            .find_map(|b| self.form_default(app, b))
        {
            let draft = (default != value).then_some(value);
            self.layers.get_mut(&app).unwrap().draft = draft;
        }
    }
    fn cancel(&mut self) {
        self.cancel_generation();
        self.revision += 1;
        self.dialog = None;
        self.error = None;
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            match self.receive(msg) {
                Ok(dirty) => changed |= dirty,
                Err(e) => {
                    self.error = Some(e.to_string());
                    changed = true;
                }
            }
        }
        changed
    }
    fn receive(&mut self, msg: Message) -> Result<bool> {
        let result = match msg {
            Message::Plugin(app, id, result) => self.plugin_reply(app, id, result).map(|()| true),
            Message::Files(window, update) => {
                let Some(app) = self.windows.builtin(window) else {
                    return Ok(false);
                };
                let browser = self.browsers.get_mut(&app).context("Missing browser")?;
                match update {
                    files::Update::Disk(completion) => browser.receive(completion),
                    files::Update::Thumbnail => return Ok(true),
                }
            }
            Message::Model(id, app, result) => return self.receive_model(id, app, result),
        };
        // A new listing can retire exclusions. A provider can revoke
        // controls even when its reply reports an error.
        if !matches!(result, Ok(false)) {
            self.recheck_quit();
        }
        result
    }

    pub fn prepare_previews(&mut self) {
        let workspace_visible = !self.closing_clients();
        let shown = self.windows.shell.shown();
        for (&app, c) in &mut self.browsers {
            let visible = workspace_visible
                && shown
                    .iter()
                    .any(|&id| self.windows.content(id) == Content::Builtin(app));
            c.prepare_previews(
                visible,
                self.dialog.as_ref().filter(|_| app == self.context),
            );
        }
    }
    fn ensure_instance(&self, app: App) -> Result<()> {
        if let App::Guest(id) = app {
            ensure!(
                self.windows.names.contains_key(&id),
                "The client has closed"
            );
        }
        ensure!(
            !matches!(app, App::Files | App::FilesWindow(_))
                || self.windows.lookup(app.owner()).is_some(),
            "This window is closed"
        );
        Ok(())
    }
    pub fn command(&mut self, app: App, cmd: &str, value: &str) -> Result<CommandEffect> {
        let action = Action::decode(app, cmd, &self.windows)?;
        self.dispatch(app, action, value, false)
    }
    pub fn panel_command(&mut self, app: App, cmd: &str, value: &str) -> Result<CommandEffect> {
        ensure!(self.layer(app).is_some(), "The panel has closed");
        let action = Action::decode(app, cmd, &self.windows)?;
        self.dispatch(app, action, value, true)
    }
    fn dispatch(
        &mut self,
        app: App,
        action: Action,
        value: &str,
        from_panel: bool,
    ) -> Result<CommandEffect> {
        use Action as A;
        // Notices are independent of the dialog underneath. Dismissing
        // one cannot cancel an editor, subscription or pending request.
        if matches!(action, A::DismissError) {
            self.error = None;
            return Ok(CommandEffect::Unchanged);
        }
        self.ensure_instance(app)?;
        match &self.dialog {
            Some(dialog) if self.context != app || !dialog.allows(&action) => {
                return Ok(CommandEffect::Unchanged);
            }
            // A delayed submit cannot start a turn after its editor closes.
            None if matches!(action, A::Generate) => bail!("Open Ask Folio first"),
            _ => {}
        }
        if matches!(
            action,
            A::Adjust(..)
                | A::OpenProperty(_)
                | A::EditProperty(..)
                | A::SaveProperty
                | A::Preview(_)
                | A::Confirm
        ) {
            self.current_inspection(app)?;
        }
        if matches!(action, A::DismissUpdate) {
            ensure!(from_panel, "Dismiss the update from its panel");
            if let Some(binding) = self.layers.get_mut(&app).and_then(|l| l.binding.as_mut()) {
                binding.notice = None;
            }
            return Ok(CommandEffect::Unchanged);
        }
        self.error = None;
        let outcome = match action {
            A::Inspect => self.inspect(app)?,
            A::Preset(src) => self.install(app, src.into())?,
            A::Dismiss => self.dismiss(app)?,
            A::Window(target, action) => return self.window_command(target, action),
            A::Windows => {
                self.context = app;
                self.windows.shell.dismiss_startup_focus();
                self.dialog = Some(Dialog::Windows(WindowMenu::new(&self.windows)));
                return Ok(CommandEffect::Unchanged);
            }
            A::WindowPage(forward) => {
                let Some(Dialog::Windows(menu)) = &mut self.dialog else {
                    bail!("Open Windows first");
                };
                menu.step(forward)?;
                return Ok(CommandEffect::Unchanged);
            }
            A::ChooseWindow(action, index) => {
                let Some(Dialog::Windows(menu)) = &self.dialog else {
                    bail!("Open Windows first");
                };
                let target = menu.target(&self.windows, index)?;
                self.dialog = None;
                return self.window_command(target, action);
            }
            A::ConfirmPanel => self.confirm_panel(app)?,
            A::ConfirmQuit => return self.advance_quit(),
            other => return self.dispatch_command(app, other, value, from_panel),
        };
        Ok(self.panel_effect(app, outcome))
    }

    fn panel_effect(&mut self, app: App, outcome: PanelOutcome) -> CommandEffect {
        match outcome {
            PanelOutcome::Pending => CommandEffect::Unchanged,
            PanelOutcome::Updated => self.activate_panel(app),
            PanelOutcome::WindowClosed => CommandEffect::Commit,
            PanelOutcome::CloseRequested(id) => CommandEffect::CloseGuest(id),
        }
    }

    fn dispatch_command(
        &mut self,
        app: App,
        action: Action,
        value: &str,
        from_panel: bool,
    ) -> Result<CommandEffect> {
        use Action as A;
        match action {
            A::Preview(mode) => self.prepare_change(app, mode)?,
            A::EditProperty(name, edit) => self.edit_property(app, &name, edit)?,
            A::OpenProperty(name) => self.open_property(app, name)?,
            A::SaveProperty => self.save_property(app, value)?,

            A::Confirm => self.apply_change(app)?,
            A::Place(mode) => self.place_panel(app, mode)?,
            A::CycleAnchor => {
                let layer = self.layers.get_mut(&app).context("No panel")?;
                layer.anchor = layer.anchor.next();
                self.place_panel(app, Presentation::Popup)?;
            }
            A::GuestFocus(id) => return Ok(self.activate_owner(App::Guest(id))),
            A::Cancel => {
                // Inspection can issue a fresh revision even if the UI stops
                // waiting. Never leave the superseded panel actionable.
                if matches!(self.dialog, Some(Dialog::Waiting(_, Job::Inspect)))
                    && self.binding(app).is_some()
                {
                    self.discard(app);
                }
                self.cancel();
                return Ok(CommandEffect::Unchanged);
            }
            A::Tile => {
                self.dialog = None;
                self.popup_focus = None;
                self.windows.tile(self.context);
                self.attach_browsers()?;
                return Ok(CommandEffect::Reset);
            }
            A::NewFiles => {
                let next = (2..=crate::MAX_FILES_WINDOWS)
                    .map(App::FilesWindow)
                    .find(|slot| self.windows.lookup(slot.owner()).is_none())
                    .context("Close a Files window first")?;
                self.activate_owner(next);
                self.attach_browsers()?;
            }
            A::Ask => {
                self.context = app;
                self.windows.shell.dismiss_startup_focus();
                self.dialog = Some(Dialog::Ask);
            }
            A::ShowReview(page) => {
                self.show_review(app, page)?;
                return Ok(CommandEffect::Unchanged);
            }
            A::Generate => {
                self.request(value)?;
                return Ok(CommandEffect::Unchanged);
            }
            action => {
                let for_panel =
                    from_panel || matches!(action, A::Accept | A::ApplyNames | A::UndoNames);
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
                    A::Accept => self.accept_model(app)?,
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
                        if app == App::Calendar {
                            self.calendar.query = q.into()
                        } else {
                            self.browsers
                                .get_mut(&app)
                                .context("Unknown Files window")?
                                .filter(q);
                        }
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
                return Ok(if for_panel {
                    self.activate_panel(app)
                } else {
                    self.activate_owner(app)
                });
            }
        }
        Ok(CommandEffect::Commit)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use folio_files::storage::Kind;
    fn demo() -> Desktop {
        Desktop::new(
            Mode::Both,
            "2026-05-13".parse().unwrap(),
            Source::Demo,
            None,
            false,
        )
        .unwrap()
    }
    #[test]
    fn desktop_sender_wakes_only_for_delivered_messages() {
        use std::{
            sync::atomic::{AtomicUsize, Ordering},
            task::{Wake, Waker},
        };
        #[derive(Default)]
        struct Counter(AtomicUsize);
        impl Wake for Counter {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        let count = Arc::new(Counter::default());
        let waker = Waker::from(count.clone());
        let (sender, rx) = DesktopSender::channel();
        sender.wake.register(&waker);
        let message = || Message::Model(1, App::Calendar, Ok(String::new()));
        assert!(sender.clone().send(message()));
        assert_eq!(count.0.load(Ordering::Relaxed), 1);
        assert!(matches!(
            rx.try_recv(),
            Ok(Message::Model(1, App::Calendar, _))
        ));
        drop(rx);
        sender.wake.register(&waker);
        assert!(!sender.send(message()));
        assert_eq!(count.0.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn preview_work_follows_presentation_and_quick_look() {
        let mut s = demo();
        s.windows.hide(App::Files.owner());
        let image = s
            .browser(App::Files)
            .files
            .entries()
            .iter()
            .position(|e| e.kind == Kind::Image)
            .unwrap();
        let path = s.browser(App::Files).files.entries()[image].path.clone();
        s.prepare_previews();
        assert!(s.browser(App::Files).previews.get(&path).is_none());
        s.windows.activate(Content::Builtin(App::Files));
        let _ = crate::view::page(&s);
        assert!(s.browser(App::Files).previews.get(&path).is_none());
        s.prepare_previews();
        assert!(s.browser(App::Files).previews.get(&path).is_some());
        s.windows.hide(Content::Builtin(App::Files));
        s.context = App::Files;
        s.dialog = Some(Dialog::File(s.browser(App::Files).files.id(image)));
        s.prepare_previews();
        assert!(s.browser(App::Files).previews.get(&path).is_some());
        s.dialog = None;
        s.prepare_previews();
        assert!(s.browser(App::Files).previews.get(&path).is_none());
    }

    #[test]
    fn stale_and_invalid_proposals_never_replace_user_work() {
        let mut d = demo();
        let request = d.begin_generation("Agenda").unwrap().id;
        d.install(App::Calendar, FOCUS.into()).unwrap();
        assert!(
            !d.receive(Message::Model(request, App::Calendar, Ok(AGENDA.into())))
                .unwrap()
        );
        assert!(d.dialog.is_none());
        let id = d.begin_generation("Focus").unwrap().id;
        assert!(
            d.receive(Message::Model(id, App::Calendar, Ok(IMAGES.into())))
                .is_err()
        );
        assert_eq!(d.layer(App::Calendar).unwrap().source, FOCUS);
    }
    #[test]
    fn valid_proposals_are_reviewed_and_bound_to_one_app() {
        let mut d = demo();
        d.install(App::Files, IMAGES.into()).unwrap();
        let id = d.begin_generation("Focus").unwrap().id;
        d.receive(Message::Model(id, App::Calendar, Ok(FOCUS.into())))
            .unwrap();
        assert!(d.layer(App::Calendar).is_none());
        d.command(App::Calendar, "accept", "").unwrap();
        assert_eq!(d.layer(App::Calendar).unwrap().source, FOCUS);
        d.command(App::Calendar, "dismiss", "").unwrap();
        assert!(d.layer(App::Calendar).is_none());
        assert_eq!(d.layer(App::Files).unwrap().source, IMAGES);
    }
    #[test]
    fn dismissing_a_draft_requires_consent_but_reverting_it_does_not() -> Result<()> {
        let mut d = demo();
        let app = App::Files;
        d.install(app, SEARCH.into())?;
        d.edit(app, "Private draft".into());
        d.panel_command(app, "dismiss", "")?;
        d.command(App::Calendar, "confirm-panel", "")?;
        let Some(Dialog::PanelReview(review)) = &d.dialog else {
            bail!("Only the owner can confirm dismissal")
        };
        assert_eq!(review.change.drafts().discarded, ["query"]);
        d.command(app, "cancel", "")?;
        assert!(d.command(app, "confirm-panel", "").is_err());
        assert_eq!(
            d.layer(app).unwrap().draft.as_deref(),
            Some("Private draft")
        );
        d.edit(app, String::new());
        d.panel_command(app, "dismiss", "")?;
        assert!(d.dialog.is_none() && d.layer(app).is_none());
        Ok(())
    }

    #[test]
    fn preset_review_uses_the_actual_migrated_numbers() -> Result<()> {
        let mut d = demo();
        let app = App::Local;
        d.install(app, TICKETS.into())?;
        d.panel_command(app, "increase:price", "")?;
        d.command(app, "tickets", "")?;
        assert!(d.dialog.is_none());
        assert_eq!(d.layer(app).unwrap().values.get("price"), Some(60));
        d.panel_command(app, "increase:guests", "")?;
        d.command(app, "ask", "")?;
        d.command(app, "print-estimate", "")?;
        assert_eq!(d.layer(app).unwrap().source, TICKETS);
        let Some(Dialog::PanelReview(review)) = &d.dialog else {
            bail!("Missing preset review")
        };
        assert_eq!(review.change.drafts().kept, ["price"]);
        assert_eq!(review.change.drafts().discarded, ["guests"]);
        d.command(app, "confirm-panel", "")?;
        assert_eq!(d.layer(app).unwrap().source, PRINT);
        assert_eq!(d.layer(app).unwrap().values.get("price"), Some(60));
        assert_eq!(d.layer(app).unwrap().values.get("guests"), None);
        // 59 is off the ticket price step. The preview must explain the reset.
        d.panel_command(app, "decrease:price", "")?;
        d.command(app, "tickets", "")?;
        let Some(Dialog::PanelReview(review)) = &d.dialog else {
            bail!("Missing reset review")
        };
        assert_eq!(review.change.drafts().reset, ["price"]);
        d.command(app, "confirm-panel", "")?;
        assert_eq!(d.layer(app).unwrap().values.get("price"), Some(55));
        Ok(())
    }

    #[test]
    fn draft_review_uses_the_applied_number_rules_and_is_cancelable() -> Result<()> {
        let mut d = demo();
        let app = App::Calendar;
        d.install(app, TICKETS.into())?;
        d.panel_command(app, "increase:guests", "")?;
        d.panel_command(app, "increase:price", "")?;
        let next = TICKETS
            .replace("step=\"10\"", "step=\"20\"")
            .replace("value=\"55\"", "value=\"10\"");
        for action in ["cancel", "accept"] {
            d.command(app, "ask", "")?;
            d.begin_generation("Change steps and defaults")?
                .complete(Ok(next.clone()));
            assert!(d.poll());
            for page in ["view-source", "view-layout"] {
                let Some(Dialog::Review(review)) = &d.dialog else {
                    bail!("Expected review")
                };
                assert_eq!(review.replacement.drafts.kept, ["price"]);
                assert_eq!(review.replacement.drafts.reset, ["guests"]);
                d.command(app, page, "")?;
            }
            assert_eq!(d.layer(app).unwrap().values.get("guests"), Some(390));
            d.command(app, action, "")?;
        }
        let layer = d.layer(app).unwrap();
        assert_eq!(layer.values.get("guests"), Some(380));
        assert_eq!(layer.values.get("price"), Some(60));
        Ok(())
    }

    #[test]
    fn draft_review_covers_text_dismissal_and_rename_exclusions() -> Result<()> {
        let mut d = demo();
        let app = App::Files;
        d.install(app, RENAME.into())?;
        let id = d
            .layer(app)
            .unwrap()
            .plan_names(&d.browser(app).files)?
            .rows()[0]
            .id;
        d.panel_command(
            app,
            &format!("toggle-name:{}:{}", id.snapshot, id.index),
            "",
        )?;
        d.command(app, "rename", "")?;
        let Some(Dialog::PanelReview(review)) = &d.dialog else {
            bail!("Exclusions alone need review")
        };
        assert!(review.change.drafts().clears_exclusions);
        d.command(app, "cancel", "")?;
        assert_eq!(d.layer(app).unwrap().excluded, [id]);
        d.edit(app, "Personal".into());
        d.command(app, "ask", "")?;
        d.begin_generation("Edit the labels")?
            .complete(Ok(RENAME.into()));
        assert!(d.poll());
        let Some(Dialog::Review(review)) = &d.dialog else {
            bail!("Expected review")
        };
        assert_eq!(review.replacement.drafts.kept, ["prefix"]);
        assert!(review.replacement.drafts.clears_exclusions);
        d.command(app, "accept", "")?;
        assert!(d.layer(app).unwrap().excluded.is_empty());
        assert_eq!(d.layer(app).unwrap().draft.as_deref(), Some("Personal"));
        d.command(app, "ask", "")?;
        d.begin_generation("Dismiss")?
            .complete(Ok("<aside hidden></aside>".into()));
        assert!(d.poll());
        let Some(Dialog::Review(review)) = &d.dialog else {
            bail!("Expected review")
        };
        assert_eq!(review.replacement.drafts.discarded, ["prefix"]);
        d.command(app, "accept", "")?;
        assert!(d.layer(app).is_none());
        Ok(())
    }

    #[test]
    fn draft_review_skips_reverted_text_and_retired_photo_ids() -> Result<()> {
        let mut d = demo();
        let app = App::Files;
        d.install(app, SEARCH.into())?;
        d.command(app, "filter", "Coast")?;
        d.edit(app, "Local draft".into());
        assert_eq!(
            d.plan_edit(app, String::new(), None).drafts.discarded,
            ["query"]
        );
        d.edit(app, "Coast".into());
        assert!(d.plan_edit(app, String::new(), None).drafts.is_empty());
        d.command(app, "clear", "")?;
        d.install(app, RENAME.into())?;
        let id = d
            .layer(app)
            .unwrap()
            .plan_names(&d.browser(app).files)?
            .rows()[0]
            .id;
        d.panel_command(
            app,
            &format!("toggle-name:{}:{}", id.snapshot, id.index),
            "",
        )?;
        assert!(
            d.plan_edit(app, String::new(), None)
                .drafts
                .clears_exclusions
        );
        d.command(app, "parent", "")?;
        assert!(d.plan_edit(app, String::new(), None).drafts.is_empty());
        Ok(())
    }

    #[test]
    fn stale_entry_commands_are_rejected_after_navigation() {
        let mut d = demo();
        let id = d.browser(App::Files).files.id(4);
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

    #[test]
    fn reused_window_slots_reject_old_work_and_cross_app_actions() -> Result<()> {
        let mut d = demo();
        d.command(App::Calendar, "show:files", "")?;
        d.command(App::Files, "new-files", "")?;
        let other = d.context;
        assert!(d.command(other, "save", "").is_err());
        assert!(d.command(App::Calendar, "entry:0:1", "").is_err());
        assert!(d.install(other, AGENDA.into()).is_err());
        d.command(other, "parent", "")?;
        assert_ne!(
            d.browser(other).files.location,
            d.browser(App::Files).files.location
        );
        let instance = d.windows.lookup(other.owner()).unwrap();
        let id = d.begin_generation("Images")?.id;
        d.command(other, "close", "")?;
        assert!(d.command(other, "list", "").is_err());
        d.command(App::Files, "new-files", "")?;
        assert_eq!(other, d.context);
        assert_ne!(d.windows.lookup(other.owner()).unwrap(), instance);
        d.receive(Message::Model(id, other, Ok(IMAGES.into())))?;
        assert!(d.dialog.is_none());
        assert!(d.layer(other).is_none());
        Ok(())
    }
}
