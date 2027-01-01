pub mod interaction;
use interaction::{ChangeMode, Job, Plugin, Proposal, Registrations};
mod presentation;
pub use crate::panels::{Anchor, Presentation};
pub(crate) mod actions;
#[cfg(test)]
pub use crate::app::{IMAGES, LARGEST, PRINT, RENAME, SEARCH, TICKETS};
use crate::{
    App,
    files::{FilesDialog, FilesWindow, FilesWindows, Response},
    panels::Layer,
    windows::{Content, WindowBindings},
};
use actions::Action;
use anyhow::{Context, Result, bail, ensure};
use folio_files::{reads, storage::Source};
use folio_html::Panel;
use futures_util::task::AtomicWaker;
use std::{
    collections::BTreeMap,
    sync::{Arc, mpsc},
};

pub enum Dialog {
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
    Ask,
    Files(FilesDialog),
    Review(String, Option<Panel>),
}
pub enum Message {
    Plugin(App, u64, Result<folio_interaction::Reply>),
    /// A Files window number, which opening of it, and the result.
    Disk(u8, u64, reads::Completion),
    Thumbnail,
    Minute,
    Model(u64, App, Result<String>),
}
/// Deliver results from background work and wake the event loop.
#[derive(Clone)]
pub struct Outbox {
    messages: mpsc::Sender<Message>,
    pub wake: Arc<AtomicWaker>,
}
impl Outbox {
    /// False once the desktop has gone.
    pub fn send(&self, message: Message) -> bool {
        let sent = self.messages.send(message).is_ok();
        self.wake.wake();
        sent
    }
}
/// What the host does after an action.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// The arrangement of windows was committed and may need saving.
    Commit,
    CloseClient(folio_wayland::WindowId),
}

pub struct Desktop {
    pub clock: String,
    pub registrations: Registrations,
    pub plugins: BTreeMap<App, Plugin>,
    pub default_presentation: Presentation,
    pub anchor: Anchor,
    pub popup_focus: Option<App>,
    pub windows: WindowBindings,
    pub files: FilesWindows,
    /// Target supplying assistant context, independent of keyboard ownership.
    pub context: App,
    layers: BTreeMap<App, Layer>,
    pub dialog: Option<Dialog>,
    pub error: Option<String>,
    pub model: Option<String>,
    generator: folio_assistant::Service,
    pub pending: Option<(App, u64)>,
    revision: u64,
    pub outbox: Outbox,
    pub(crate) rx: mpsc::Receiver<Message>,
}
impl Desktop {
    pub fn new(source: Source, model: Option<String>, live: bool) -> Result<Self> {
        let (messages, rx) = mpsc::channel();
        let outbox = Outbox {
            messages,
            wake: Arc::new(AtomicWaker::new()),
        };
        let mut files = FilesWindows::new(source, live, outbox.clone());
        files.open(1)?;
        if live {
            let outbox = outbox.clone();
            crate::clock::start(move || outbox.send(Message::Minute));
        }
        let state = Self {
            clock: crate::clock::label(&jiff::ZonedDateTime::now()),
            registrations: Default::default(),
            plugins: BTreeMap::new(),
            windows: WindowBindings::new(),
            default_presentation: Presentation::Inline,
            anchor: Anchor::default(),
            popup_focus: None,
            files,
            context: App::FILES,
            layers: BTreeMap::new(),
            dialog: None,
            error: None,
            model,
            generator: folio_assistant::Service::new(folio_assistant::Ollama),
            pending: None,
            revision: 0,
            outbox,
            rx,
        };
        Ok(state)
    }
    /// Start the Files windows that the saved layout brought back.
    pub fn open_restored(&mut self) -> Result<()> {
        for content in self.windows.recent() {
            if let Content::Window(App::Files(n)) = content {
                self.files.open(n)?;
            }
        }
        Ok(())
    }
    /// Panics unless this is an open Files window.
    pub fn browser(&self, app: App) -> &FilesWindow {
        let App::Files(n) = app else {
            panic!("{app:?} has no browser")
        };
        self.files.get(n).expect("open Files window")
    }
    pub fn layer(&self, app: App) -> Option<&Layer> {
        self.layers.get(&app)
    }
    pub fn install(&mut self, app: App, source: String) -> Result<()> {
        self.ensure_open(app)?;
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
    pub(crate) fn receive(&mut self, msg: Message) -> Result<()> {
        match msg {
            Message::Minute => self.clock = crate::clock::label(&jiff::ZonedDateTime::now()),
            Message::Plugin(app, id, result) => self.plugin_reply(app, id, result)?,
            Message::Disk(n, opened, read) => {
                self.files.complete(n, opened, read)?;
                if let Some(Dialog::Files(FilesDialog::File(id))) = self.dialog
                    && self.context == App::Files(n)
                    && self.browser(self.context).files.entry(id).is_none()
                {
                    self.dialog = None;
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
        let (outbox, id) = (self.outbox.clone(), self.revision);
        self.revision += 1;

        let guide = match self.binding(app) {
            Some(binding) => folio_html::Instructions::for_grants(&binding.grants()),
            _ => app.capabilities().instructions(),
        };
        self.generator.submit(
            folio_assistant::Request {
                model,
                prompt: folio_html::prompt(prompt, current.as_deref()),
                guide,
            },
            move |result| {
                outbox.send(Message::Model(id, app, result));
            },
        )?;
        self.pending = Some((app, id));
        Ok(())
    }

    pub fn prepare_previews(&mut self) {
        let shown = self.windows.shell.shown();
        let dialog = match &self.dialog {
            Some(Dialog::Files(dialog)) => Some(dialog),
            _ => None,
        };
        for (app, window) in self.files.iter_mut() {
            let visible = shown
                .iter()
                .any(|&id| self.windows.content(id) == Content::Window(app));
            window.prepare_previews(visible, dialog.filter(|_| app == self.context));
        }
    }
    fn ensure_open(&self, app: App) -> Result<()> {
        match app {
            App::Guest(id) => ensure!(
                self.windows.names.contains_key(&id),
                "The client has closed"
            ),
            // The dock can always open the first window.
            App::Files(n) => ensure!(
                n == 1 || self.files.get(n).is_some(),
                "This window is closed"
            ),
            App::Local => {}
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn browser_mut(&mut self, app: App) -> &mut FilesWindow {
        let App::Files(n) = app else {
            panic!("{app:?} has no browser")
        };
        self.files.get_mut(n).expect("open Files window")
    }
    #[cfg(test)]
    pub fn command(&mut self, app: App, cmd: &str, value: &str) -> Result<Effect> {
        let action = Action::decode(app, cmd)?;
        self.dispatch(app, action, value, false)
    }
    #[cfg(test)]
    pub fn panel_command(&mut self, app: App, cmd: &str, value: &str) -> Result<Effect> {
        let action = Action::decode(app, cmd)?;
        self.dispatch(app, action, value, true)
    }
    pub fn dispatch(
        &mut self,
        app: App,
        action: Action,
        value: &str,
        from_panel: bool,
    ) -> Result<Effect> {
        use Action as A;
        ensure!(
            !from_panel || self.layer(app).is_some(),
            "The panel has closed"
        );
        self.ensure_open(app)?;
        if let Some(dialog) = &self.dialog
            && (self.context != app || !dialog.allows(&action))
        {
            return Ok(Effect::None);
        }
        self.error = None;
        let target = if from_panel {
            self.panel_target(app)
        } else {
            app.owner()
        };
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
            A::Cancel => {
                self.cancel();
                return Ok(Effect::None);
            }
            A::Show(app) => {
                self.ensure_open(app)?;
                if let App::Files(n) = app {
                    self.files.open(n)?;
                }
                self.context = app;
                self.windows.show(if from_panel {
                    self.panel_target(app)
                } else {
                    app.owner()
                });
            }
            A::Tile => {
                self.windows.shell.tile_all();
            }
            A::Maximize => self.windows.toggle_zoom(target),
            A::Minimize => self.windows.hide(target),
            A::NewFiles => {
                let n = self.files.vacant().context("Close a Files window first")?;
                self.files.open(n)?;
                self.context = App::Files(n);
                self.windows.activate(self.context.owner());
            }
            A::Close => match app {
                App::Files(n) => {
                    self.files.close(n);
                    self.discard(app);
                    self.windows.close(app.owner());
                    if self.context == app {
                        self.cancel();
                        self.context = self.windows.target();
                    }
                }
                // The window goes away when the program agrees.
                App::Guest(id) => return Ok(Effect::CloseClient(id)),
                App::Local => bail!("Local tools close with their panel"),
            },
            A::Ask => {
                self.context = app;
                self.dialog = Some(Dialog::Ask);
            }
            A::Generate => {
                self.request(value)?;
                return Ok(Effect::None);
            }
            action => {
                let for_panel = from_panel || matches!(action, A::Preset(_) | A::Accept);
                match action {
                    A::Activate => {}
                    A::Adjust(name, up) => {
                        let layer = self.layers.get_mut(&app).context("Missing panel")?;
                        layer.values.adjust(&layer.panel, &name, up)?;
                    }
                    A::Accept => {
                        if let Some(Dialog::Review(src, panel)) = self.dialog.take() {
                            self.accept_proposal(app, src, panel)
                        }
                    }
                    A::Preset(preset) => self.install(app, preset.source.into())?,
                    A::Dismiss => self.publish(app, String::new(), None),
                    A::Files(action) => {
                        let App::Files(n) = app else {
                            bail!("This is not a Files window")
                        };
                        let window = self.files.get_mut(n).context("This window is closed")?;
                        match window.dispatch(action, value, self.layers.get_mut(&app))? {
                            Response::Done => {}
                            Response::Open(dialog) => self.dialog = Some(Dialog::Files(dialog)),
                            Response::Finish => self.cancel(),
                        }
                    }
                    _ => unreachable!("shell actions handled above"),
                }
                self.context = app;
                if app == App::Local && self.layer(app).is_none() {
                    return Ok(Effect::Commit);
                }
                let target = if for_panel {
                    self.panel_target(app)
                } else {
                    app.owner()
                };
                if for_panel && self.popup(app) {
                    self.popup_focus = Some(app);
                }
                if self.windows.active() == Some(target) {
                    return Ok(Effect::None);
                }
                self.windows.activate(target);
            }
        }
        Ok(Effect::Commit)
    }
}
/// The sample folder shared by tests and documentation.
#[cfg(test)]
pub fn sample() -> Source {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/launch");
    Source::open(std::path::Path::new(root)).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_files::storage::Kind;
    fn desktop() -> Desktop {
        Desktop::new(sample(), None, false).unwrap()
    }
    fn pair() -> Desktop {
        let mut d = desktop();
        d.command(App::FILES, "new-files", "").unwrap();
        d.command(App::FILES, "show:files", "").unwrap();
        d
    }
    #[test]
    fn preview_work_follows_presentation_and_quick_look() {
        let mut s = desktop();
        let image = s
            .browser(App::FILES)
            .files
            .entries()
            .iter()
            .position(|e| e.kind == Kind::Image)
            .unwrap();
        let path = s.browser(App::FILES).files.entries()[image].path.clone();
        s.windows.hide(Content::Window(App::FILES));
        s.prepare_previews();
        assert!(s.browser(App::FILES).previews.get(&path).is_none());
        s.windows.activate(Content::Window(App::FILES));
        let _ = crate::view::page(&s);
        assert!(s.browser(App::FILES).previews.get(&path).is_none());
        s.prepare_previews();
        assert!(s.browser(App::FILES).previews.get(&path).is_some());
        s.windows.hide(Content::Window(App::FILES));
        s.context = App::FILES;
        s.dialog = Some(Dialog::Files(FilesDialog::File(
            s.browser(App::FILES).files.id(image),
        )));
        s.prepare_previews();
        assert!(s.browser(App::FILES).previews.get(&path).is_some());
        s.dialog = None;
        s.prepare_previews();
        assert!(s.browser(App::FILES).previews.get(&path).is_none());
    }

    #[test]
    fn stale_and_invalid_proposals_never_replace_user_work() {
        let mut d = desktop();
        d.pending = Some((App::FILES, d.revision));
        let request = d.revision;
        d.install(App::FILES, IMAGES.into()).unwrap();
        d.receive(Message::Model(request, App::FILES, Ok(LARGEST.into())))
            .unwrap();
        assert!(d.dialog.is_none());
        d.pending = Some((App::FILES, d.revision));
        assert!(
            d.receive(Message::Model(
                d.revision,
                App::FILES,
                Ok(LARGEST.replace("largest", "events"))
            ))
            .is_err()
        );
        assert_eq!(d.layer(App::FILES).unwrap().source, IMAGES);
    }
    #[test]
    fn valid_proposals_are_reviewed_and_bound_to_one_app() {
        let mut d = pair();
        d.install(App::Files(2), IMAGES.into()).unwrap();
        d.pending = Some((App::FILES, d.revision));
        d.receive(Message::Model(d.revision, App::FILES, Ok(LARGEST.into())))
            .unwrap();
        assert!(d.layer(App::FILES).is_none());
        d.command(App::FILES, "accept", "").unwrap();
        assert_eq!(d.layer(App::FILES).unwrap().source, LARGEST);
        d.command(App::FILES, "dismiss", "").unwrap();
        assert!(d.layer(App::FILES).is_none());
        assert_eq!(d.layer(App::Files(2)).unwrap().source, IMAGES);
    }
    #[test]
    fn stale_entry_commands_are_rejected_after_navigation() {
        let mut d = desktop();
        let id = d.browser(App::FILES).files.id(4);
        d.command(App::FILES, "pin:0", "").unwrap();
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
    fn reused_window_slots_reject_old_work_and_unknown_actions() -> Result<()> {
        let mut d = desktop();
        d.command(App::FILES, "new-files", "")?;
        let other = d.context;
        assert!(d.command(other, "save", "").is_err());
        assert!(d.command(App::Local, "entry:0:1", "").is_err());
        assert!(
            d.install(other, LARGEST.replace("largest", "events"))
                .is_err()
        );
        d.command(other, "pin:0", "")?;
        assert_ne!(
            d.browser(other).files.location,
            d.browser(App::FILES).files.location
        );
        let instance = d.browser(other).opened();
        let id = d.revision;
        d.pending = Some((other, id));
        d.command(other, "close", "")?;
        assert!(d.command(other, "list", "").is_err());
        d.command(App::FILES, "new-files", "")?;
        assert_eq!(other, d.context);
        assert_ne!(d.browser(other).opened(), instance);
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
        let mut d = Desktop::new(Source::open(temp.path())?, None, true)?;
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
