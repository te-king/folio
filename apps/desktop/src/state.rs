pub mod interaction;
use interaction::{ChangeMode, Job, Plugins, Proposal};
mod presentation;
pub use crate::panels::{Anchor, Presentation};
pub mod actions;
mod dispatch;
mod quit;
use crate::{
    App,
    assistant::{self, Assistant, Suggestion, Ticket},
    context::Watching,
    files::{FilesDialog, FilesWindow, FilesWindows, Response},
    panels::{Act, Layer, Panels, purpose, purposes},
    programs::{Catalog, Launcher, Program},
    windows::{Content, WindowBindings},
};
use actions::Action;
use anyhow::{Context, Result, bail, ensure};
use folio_assistant::Model;
use folio_context::{Seen, Snapshot};
use folio_files::{reads, storage::Source};
use folio_html::Panel;
use futures_util::task::AtomicWaker;
pub use quit::Quit;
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
    /// Something to do in a watched window.
    Act(Act),
    /// It is being done. The number tells which one it is.
    Acting(u64, Act),
    Closed,
    OutcomeUnknown,
    Ask,
    Files(FilesDialog),
    Programs(Launcher),
    /// What Folio sees of a program, and whether it may look.
    Context,
    Quit(Quit),
}
/// Only one dialog is open at a time. It accepts commands from its owner only.
pub struct Modal {
    pub owner: App,
    pub kind: Dialog,
}
pub enum Message {
    Plugin(App, u64, Result<folio_interaction::Reply>),
    /// A Files window number, which opening of it, and the result.
    Disk(u8, u64, reads::Completion),
    Thumbnail,
    Minute,
    /// What the model wrote.
    Model(Ticket, Result<String>),
    /// Which action, and whether it was done.
    Acted(u64, Result<()>),
    /// A window, which watch on it, and the reading.
    Seen(folio_wayland::WindowId, u64, Seen),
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
    Launch(Program),
    Quit,
}

pub struct Desktop {
    pub clock: String,
    pub windows: WindowBindings,
    pub files: FilesWindows,
    pub panels: Panels,
    pub plugins: Plugins,
    pub watching: Watching,
    pub programs: Catalog,
    /// For native programs.
    pub keyboard: folio_wayland::Keyboard,
    /// Whether glass blurs what is behind it.
    pub blur: bool,
    /// Whether the user's language writes decimals after a comma.
    pub comma: bool,
    pub assistant: Assistant,
    pub dialog: Option<Modal>,
    pub error: Option<String>,
    /// Numbers the requests sent to plugins.
    requests: u64,
    pub outbox: Outbox,
    pub(crate) rx: mpsc::Receiver<Message>,
}
impl Desktop {
    pub fn new(source: Source, model: Option<Model>, live: bool) -> Result<Self> {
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
        Ok(Self {
            clock: crate::clock::label(&jiff::ZonedDateTime::now()),
            windows: WindowBindings::new(),
            files,
            panels: Panels::default(),
            plugins: Plugins::default(),
            watching: Watching::default(),
            programs: Catalog::from_env(),
            keyboard: Default::default(),
            blur: true,
            comma: false,
            assistant: model.map(Assistant::new).unwrap_or_default(),
            dialog: None,
            error: None,
            requests: 0,
            outbox,
            rx,
        })
    }
    /// The app that commands without a window of their own act on.
    pub fn target(&self) -> App {
        self.dialog
            .as_ref()
            .map_or_else(|| self.windows.target(), |d| d.owner)
    }
    fn open_dialog(&mut self, owner: App, kind: Dialog) {
        self.dialog = Some(Modal { owner, kind });
    }
    /// The open list of programs.
    pub fn launcher(&self) -> Option<&Launcher> {
        match &self.dialog.as_ref()?.kind {
            Dialog::Programs(launcher) => Some(launcher),
            _ => None,
        }
    }
    pub fn launcher_mut(&mut self) -> Option<&mut Launcher> {
        match &mut self.dialog.as_mut()?.kind {
            Dialog::Programs(launcher) => Some(launcher),
            _ => None,
        }
    }
    /// Start or stop watching the program of this window.
    fn watch(&mut self, app: App, on: bool) -> Result<()> {
        let App::Guest(id) = app else {
            bail!("Folio can only watch other programs")
        };
        if on {
            let open = self.windows.names.keys().copied();
            self.watching.start(id.client, open, &self.outbox)?;
        } else {
            self.watching.stop(id.client);
            for window in self.windows.names.keys().copied().collect::<Vec<_>>() {
                if window.client == id.client {
                    self.assistant.forget(App::Guest(window));
                    self.refresh(App::Guest(window));
                }
            }
        }
        Ok(())
    }
    fn take_dialog(&mut self) -> Option<Dialog> {
        self.dialog.take().map(|d| d.kind)
    }
    fn next_request(&mut self) -> u64 {
        self.requests += 1;
        self.requests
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
    pub fn install(&mut self, app: App, source: String) -> Result<()> {
        self.ensure_open(app)?;
        ensure!(app != App::Desktop, "Open a window first");
        let parsed = folio_html::parse(&source, &[])?;
        self.publish(app, source, parsed);
        Ok(())
    }
    fn publish(&mut self, app: App, source: String, parsed: Option<Panel>) {
        match parsed {
            Some(panel) => {
                if self.panels.insert(app, source, panel) == Presentation::Window {
                    self.windows.activate(Content::Tool(app));
                }
            }
            None => self.discard_panel(app),
        }
        self.cancel();
    }
    pub fn edit(&mut self, app: App, field: &str, value: String) {
        if let Some(layer) = self.panels.get_mut(app) {
            layer.values.set_text(field, value);
        }
    }
    fn cancel(&mut self) {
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
                if let Some(Modal {
                    owner,
                    kind: Dialog::Files(FilesDialog::File(id)),
                }) = self.dialog
                    && owner == App::Files(n)
                    && self.browser(owner).files.entry(id).is_none()
                {
                    self.dialog = None;
                }
            }
            Message::Model(ticket, result) => self.answered(ticket, result)?,
            Message::Seen(id, serial, seen) => {
                self.watching.receive(id, serial, seen);
                self.consider(id)?;
            }
            Message::Acted(id, result) => {
                // The window may have closed.
                if matches!(&self.dialog, Some(Modal { kind: Dialog::Acting(n, _), .. }) if *n == id)
                {
                    self.dialog = None;
                    result?;
                }
            }
            Message::Thumbnail => {}
        }
        Ok(())
    }
    fn request(&mut self, app: App, prompt: &str) -> Result<()> {
        ensure!(
            !prompt.trim().is_empty() && prompt.len() <= 1024,
            "Enter a short request"
        );
        let window = self.seen(app).cloned();
        let request = self.describe(app, prompt);
        self.assistant.ask(app, request, window, &self.outbox)?;
        self.dialog = None;
        Ok(())
    }
    /// Look for a suggestion if a watched window has changed.
    fn consider(&mut self, id: folio_wayland::WindowId) -> Result<()> {
        let app = App::Guest(id);
        self.refresh(app);
        let shown = self.panels.get(app).map(Layer::elements);
        if let Some(window) = self.seen(app).cloned()
            && self
                .assistant
                .consider(app, &window, &shown.unwrap_or_default())
        {
            let request = self.describe(app, folio_html::SUGGEST);
            self.assistant.suggest(app, request, &self.outbox)?;
        }
        Ok(())
    }
    /// What a watched window shows.
    fn seen(&self, app: App) -> Option<&Arc<Snapshot>> {
        match self.watching.seen(app.guest()?)? {
            Seen::Window(window) => Some(window),
            _ => None,
        }
    }
    /// Bring the panel up to date with its window.
    fn refresh(&mut self, app: App) {
        let window = self.seen(app).cloned();
        if let Some(layer) = self.panels.get_mut(app) {
            layer.refresh(window.as_deref(), self.comma);
        }
    }
    /// Ask the user about what a button in the panel would do.
    fn review_act(&mut self, app: App, block: usize) -> Result<()> {
        let layer = self.panels.get(app).context("The panel has closed")?;
        let act = layer.act(block, self.seen(app).map(|w| &**w), self.comma)?;
        self.open_dialog(app, Dialog::Act(act));
        Ok(())
    }
    /// Do what the user has just reviewed.
    fn confirm(&mut self, app: App) -> Result<()> {
        if !matches!(
            &self.dialog,
            Some(Modal {
                kind: Dialog::Act(_),
                ..
            })
        ) {
            return self.apply_change(app);
        }
        let Some(Dialog::Act(act)) = self.take_dialog() else {
            unreachable!("checked above")
        };
        let id = self.next_request();
        let window = app.guest().context("Not a program")?;
        self.watching.act(window, id, &act, &self.outbox)?;
        self.open_dialog(app, Dialog::Acting(id, act));
        Ok(())
    }
    fn describe(&self, app: App, prompt: &str) -> folio_assistant::Request {
        let panel = self.panels.get(app).map(|l| l.source.as_str());
        let seen = self.seen(app).map(|w| &**w);
        assistant::request(prompt, &self.grants(app), panel, seen)
    }
    fn answered(&mut self, ticket: Ticket, result: Result<String>) -> Result<()> {
        if !self.assistant.receive(ticket) {
            return Ok(());
        }
        let Ticket { app, asked, .. } = ticket;
        let answer = result.and_then(|source| {
            let refused = source == "REFUSE";
            ensure!(!refused || !asked, "The model cannot do this with a panel");
            if refused {
                return Ok(None);
            }
            // The window may have changed since the model was asked.
            let windows = [self.assistant.sent(app), self.seen(app).map(|w| &**w)];
            let windows = || windows.iter().flatten();
            // The latest state of an element counts.
            let elements = windows()
                .flat_map(|w| &w.elements)
                .map(|e| (e.id, purpose(e.ability())))
                .collect();
            let panel = folio_html::parse_live(&source, &self.grants(app), &elements)
                .context("The model did not write a usable panel")?;
            let mark = |id| windows().rev().find_map(|w| w.mark(id));
            Ok(panel.map(|panel| Suggestion {
                marks: panel.links().into_iter().filter_map(mark).collect(),
                title: panel.title,
                source,
                asked,
            }))
        });
        if !asked {
            let current = self.panels.get(app).map(|l| &l.source);
            let answer = answer.map(|s| s.filter(|s| current != Some(&s.source)));
            self.assistant.offer(app, answer);
            return Ok(());
        }
        // The user asked to remove the panel.
        let suggestion = answer?;
        if suggestion.is_none() {
            self.discard_panel(app);
        }
        self.assistant.offer(app, Ok(suggestion));
        Ok(())
    }
    /// The app may have changed its controls since the model wrote the panel.
    fn open_suggestion(&mut self, app: App) -> Result<()> {
        let suggestion = self.assistant.take_suggestion(app);
        let Suggestion { source, marks, .. } = suggestion.context("This suggestion is gone")?;
        let elements = purposes(&marks);
        let panel = folio_html::parse_live(&source, &self.grants(app), &elements)?;
        self.replace_panel(app, source, panel.context("Missing panel")?);
        if let Some(layer) = self.panels.get_mut(app) {
            layer.marks = marks;
        }
        self.refresh(app);
        Ok(())
    }

    pub fn prepare_previews(&mut self) {
        let shown = self.windows.shell.shown();
        let dialog = match &self.dialog {
            Some(Modal {
                owner,
                kind: Dialog::Files(dialog),
            }) => Some((*owner, dialog)),
            _ => None,
        };
        for (app, window) in self.files.iter_mut() {
            let visible = shown
                .iter()
                .any(|&id| self.windows.content(id) == Content::Window(app));
            window.prepare_previews(
                visible,
                dialog.filter(|(owner, _)| *owner == app).map(|(_, d)| d),
            );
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
            App::Desktop => {}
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
    #[cfg(test)]
    pub fn open(&self) -> Option<&Dialog> {
        self.dialog.as_ref().map(|d| &d.kind)
    }
    /// Pretend that the user asked and the model wrote this.
    #[cfg(test)]
    pub fn answer(&mut self, app: App, source: &str) -> Result<()> {
        let ticket = self.assistant.expect(app);
        self.receive(Message::Model(ticket, Ok(source.into())))
    }
}
/// A panel with every kind of local element, and a small one.
#[cfg(test)]
pub const PANEL: &str = include_str!("../../../examples/panel.html");
#[cfg(test)]
pub const NOTE: &str = r#"<aside aria-label="Reminder"><p>Back up first</p></aside>"#;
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
        let id = s.browser(App::FILES).files.id(image);
        s.open_dialog(App::FILES, Dialog::Files(FilesDialog::File(id)));
        s.prepare_previews();
        assert!(s.browser(App::FILES).previews.get(&path).is_some());
        s.dialog = None;
        s.prepare_previews();
        assert!(s.browser(App::FILES).previews.get(&path).is_none());
    }

    #[test]
    fn an_empty_desktop_has_no_window_to_act_on() {
        let mut d = desktop();
        d.command(App::FILES, "close", "").unwrap();
        assert_eq!(d.target(), App::Desktop);
        for command in ["ask", "maximize", "minimize", "close", "show:desktop"] {
            assert!(d.command(d.target(), command, "").is_err(), "{command}");
        }
        assert!(d.install(App::Desktop, NOTE.into()).is_err());
        assert!(d.dialog.is_none() && d.windows.active().is_none());
        // Other windows cannot act until the list of programs closes.
        d.command(d.target(), "programs", "").unwrap();
        d.command(App::FILES, "show:files", "").unwrap();
        assert!(d.windows.active().is_none());
        d.command(d.target(), "cancel", "").unwrap();
        d.command(d.target(), "show:files", "").unwrap();
        assert_eq!(d.target(), App::FILES);
    }

    #[test]
    fn answers_wait_for_the_user_and_belong_to_one_window() {
        let mut d = pair();
        for app in [App::FILES, App::Files(2)] {
            d.install(app, PANEL.into()).unwrap();
        }
        let stale = d.assistant.expect(App::FILES);
        d.assistant.forget(App::FILES);
        d.receive(Message::Model(stale, Ok(NOTE.into()))).unwrap();
        assert!(d.assistant.suggestion(App::FILES).is_none());
        for bad in ["REFUSE", "<aside><script></script></aside>"] {
            assert!(d.answer(App::FILES, bad).is_err());
            assert!(!d.assistant.asking(App::FILES));
        }
        assert!(d.command(App::FILES, "open-suggestion", "").is_err());

        d.answer(App::FILES, NOTE).unwrap();
        let waiting = d.assistant.suggestion(App::FILES).unwrap();
        assert_eq!(waiting.title, "Reminder");
        assert_eq!(d.panels.get(App::FILES).unwrap().source, PANEL);
        d.command(App::FILES, "open-suggestion", "").unwrap();
        assert!(d.assistant.suggestion(App::FILES).is_none());
        assert_eq!(d.panels.get(App::FILES).unwrap().source, NOTE);

        d.answer(App::FILES, "<aside hidden></aside>").unwrap();
        assert!(d.panels.get(App::FILES).is_none());
        assert_eq!(d.panels.get(App::Files(2)).unwrap().source, PANEL);
    }

    #[test]
    fn suggestions_never_replace_what_the_user_asked_for() {
        let mut d = desktop();
        let asked = d.assistant.expect(App::FILES);
        let suggested = Ticket {
            asked: false,
            ..asked
        };
        let suggest = |d: &mut Desktop, source: Result<&str>| {
            let source = source.map(Into::into);
            d.receive(Message::Model(suggested, source)).unwrap();
            let waiting = d.assistant.suggestion(App::FILES);
            waiting.map(|s| s.title.clone())
        };
        assert_eq!(suggest(&mut d, Ok(NOTE)), None);
        d.receive(Message::Model(asked, Ok(PANEL.into()))).unwrap();
        let title = d.assistant.suggestion(App::FILES).unwrap().title.clone();
        assert_eq!(suggest(&mut d, Ok(NOTE)), Some(title));
        d.command(App::FILES, "open-suggestion", "").unwrap();
        // Nothing new, nothing useful, or a problem: the user is not disturbed.
        assert_eq!(suggest(&mut d, Ok(PANEL)), None);
        assert_eq!(suggest(&mut d, Ok(NOTE)), Some("Reminder".into()));
        assert!(suggest(&mut d, Ok("<p>")).is_some());
        assert!(suggest(&mut d, Err(anyhow::anyhow!("Busy"))).is_some());
        assert_eq!(d.assistant.problem(App::FILES), Some("Busy"));
        assert_eq!(suggest(&mut d, Ok("<aside hidden></aside>")), None);
        assert_eq!(d.assistant.problem(App::FILES), None);
        assert!(d.error.is_none());
        assert_eq!(d.panels.get(App::FILES).unwrap().source, PANEL);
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
        let other = d.target();
        assert!(d.command(other, "save", "").is_err());
        assert!(d.command(App::Desktop, "entry:0:1", "").is_err());
        assert!(
            d.install(other, NOTE.replace("<p>", "<p onclick=x>"))
                .is_err()
        );
        d.command(other, "pin:0", "")?;
        assert_ne!(
            d.browser(other).files.location,
            d.browser(App::FILES).files.location
        );
        let instance = d.browser(other).opened();
        let ticket = d.assistant.expect(other);
        d.command(other, "close", "")?;
        assert!(d.command(other, "list", "").is_err());
        d.command(App::FILES, "new-files", "")?;
        assert_eq!(other, d.target());
        assert_ne!(d.browser(other).opened(), instance);
        d.receive(Message::Model(ticket, Ok(PANEL.into())))?;
        assert!(d.assistant.suggestion(other).is_none());
        assert!(d.panels.get(other).is_none());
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
