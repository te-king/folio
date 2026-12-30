mod model;
mod previews;
mod reads;
mod sheet;
mod storage;
mod view;

use anyhow::Result;
use folio_components::{
    AppId, Client, HitMap, InputScope, Launch, Preset, Route,
    agent::{Assistant, Reply},
    chrome::ClientArea,
    chrome::WindowAction,
    draw_window,
};
use folio_ui::{App, Canvas, Command, Edit, Input, Key, NamedKey, Rect, TextEditor};
use model::{Browser, EntryId, Location, Travel};
use previews::Previews;
use reads::{Data, Read, Reads};
use sheet::{Feed, Interface, Place, View};
use std::path::PathBuf;
use storage::{Kind, Source};

#[derive(Clone, Copy)]
enum Action {
    Form,
    Control(folio_components::Target),
    Window(WindowAction),
    Back,
    Forward,
    Up,
    Place(Place),
    Pin(usize),
    Refresh,
    View(View),
    Select(EntryId),
    Open(EntryId),
    ClearSelection,
    Zoom(usize),
    Scroll(isize),
    Ask,
    AcceptChange,
    Prompt,
    Search,
    ClearSearch,
    Submit,
    Cancel,
    Images,
    Largest,
    Compact,
    Dismiss,
    Page(i32),
}
enum Overlay {
    None,
    Assistant,
    Review,
    Prompt(String, TextEditor),
    Search(TextEditor),
    Inspect { id: EntryId, text: Option<String> },
}
struct Files {
    data: Browser,
    ui: Interface,
    hits: HitMap<Action>,
    previews: Previews,
    reads: Reads,
    assistant: Assistant,
    overlay: Overlay,
    notice: String,
    viewport: Viewport,
}
struct Viewport {
    first: usize,
    columns: usize,
    rows: usize,
    wheel: f64,
    follow: bool,
}
impl Default for Viewport {
    fn default() -> Self {
        Self {
            first: 0,
            columns: 1,
            rows: 1,
            wheel: 0.,
            follow: true,
        }
    }
}
impl Viewport {
    fn layout(&mut self, columns: usize, rows: usize, ids: &[usize], selected: Option<usize>) {
        if self.columns != columns || self.rows != rows {
            self.follow = true;
        }
        self.columns = columns;
        self.rows = rows;
        if self.follow
            && let Some(i) = ids.iter().position(|&id| Some(id) == selected)
        {
            let row = i / columns;
            self.first = self.first.clamp(row.saturating_sub(rows - 1), row);
        }
        self.follow = false;
        self.first = self
            .first
            .min(ids.len().div_ceil(columns).saturating_sub(rows));
    }
}
impl Files {
    fn new(base: &str, source: Source) -> Result<Self> {
        Self::with_browser(base, Browser::new(source)?)
    }
    fn with_browser(base: &str, data: Browser) -> Result<Self> {
        Ok(Self {
            ui: Interface::new(base)?,
            data,
            hits: HitMap::new(|action| match action {
                Action::Open(id) | Action::Select(id) => {
                    Some(folio_components::ItemId(id.snapshot, id.index as u64))
                }
                _ => None,
            }),
            previews: Previews::default(),
            reads: Reads::default(),
            assistant: Assistant::default(),
            overlay: Overlay::None,
            notice: String::new(),
            viewport: Viewport::default(),
        })
    }
    fn patch(&mut self, source: &str) -> Result<()> {
        self.ui.apply(source)?;
        if matches!(self.overlay, Overlay::Review) {
            self.overlay = Overlay::None;
        }
        eprintln!("Layers: {}", self.ui.layers());
        Ok(())
    }
    fn read(&mut self, read: Read) -> Result<()> {
        if let Some(data) = self.reads.submit(&self.data.source, read)? {
            self.publish(data)?;
        }
        Ok(())
    }
    fn navigate(&mut self, location: Location, travel: Travel) -> Result<()> {
        match location {
            Location::Dir(path) => self.read(Read::Folder(self.data.plan(path, travel)))?,
            Location::Recents => {
                self.reads.cancel();
                self.data.recents(travel);
                self.reset_view();
            }
        }
        Ok(())
    }
    fn publish(&mut self, data: Data) -> Result<()> {
        match data {
            Data::Folder(nav, result) => {
                if self.data.publish(nav, result?) {
                    self.reset_view();
                }
            }
            Data::Text(id, content) => {
                if let Overlay::Inspect { id: current, text } = &mut self.overlay
                    && id == *current
                    && self.data.entry(id).is_some()
                {
                    *text = content;
                }
            }
        }
        Ok(())
    }
    fn reset_view(&mut self) {
        self.viewport = Viewport::default();
        self.previews.invalidate();
        self.ui.forms.first_page();
    }
    fn invoke(&mut self, value: Option<folio_components::Invocation<sheet::Intent>>) {
        use sheet::Intent;
        let Some(value) = value else { return };
        match value.action {
            Intent::View(view) => {
                self.data.view = view;
                return;
            }
            Intent::Clear => self.data.set_query(String::new()),
            Intent::Filter => {
                self.data.set_query(value.text("query").to_owned());
                if let Some(view) = value.choice("view") {
                    self.data.view = if view == "list" {
                        View::List
                    } else {
                        View::Grid
                    }
                }
            }
        }
        self.data.selection = None;
        self.reset_view();
    }
    fn perform(&mut self, a: Action) -> Result<Command<Message>> {
        if let Action::Select(id) | Action::Open(id) = a
            && self.data.entry(id).is_none()
        {
            return Ok(Command::Ignore);
        }
        if matches!(a, Action::Ask) && self.ui.has_offer() {
            self.notice.clear();
            self.overlay = Overlay::Review;
            return Ok(Command::Redraw);
        }
        if matches!(a, Action::Cancel) && matches!(self.overlay, Overlay::Review) {
            self.ui.keep_draft();
            self.overlay = Overlay::None;
            return Ok(Command::Redraw);
        }
        // Ask Folio temporarily owns input. Resume the same editor on return.
        let assistant_input = matches!(a, Action::Ask | Action::Prompt)
            || matches!(a, Action::Submit | Action::Cancel)
                && matches!(self.overlay, Overlay::Prompt(..) | Overlay::Assistant);
        if !assistant_input
            && !matches!(
                a,
                Action::Control(_) | Action::Window(_) | Action::Scroll(_)
            )
        {
            self.ui.forms.blur()
        }
        match a {
            Action::Control(target) => {
                self.overlay = Overlay::None;
                let value = self.ui.activate(target)?;
                self.invoke(value);
            }
            Action::Window(w) => return Ok(w.command()),
            Action::Back | Action::Forward => {
                let (history, travel) = if matches!(a, Action::Back) {
                    (&self.data.back, Travel::Back)
                } else {
                    (&self.data.forward, Travel::Forward)
                };
                if let Some(target) = history.last() {
                    self.navigate(target.clone(), travel)?;
                }
            }
            Action::Up | Action::Pin(_) | Action::Place(_) | Action::Refresh => {
                let target = match a {
                    Action::Place(p) => self.data.place(p),
                    Action::Pin(i) => self.data.pins.get(i).cloned(),
                    Action::Refresh => Some(self.data.location.clone()),
                    _ => self.data.location.parent(),
                };
                if let Some(location) = target {
                    let travel = if matches!(a, Action::Refresh) {
                        Travel::Refresh
                    } else {
                        Travel::Visit
                    };
                    self.navigate(location, travel)?;
                }
            }
            Action::View(view) => self.data.view = view,
            Action::Zoom(n) => self.data.zoom = n.min(4),
            Action::Scroll(n) => self.viewport.first = self.viewport.first.saturating_add_signed(n),
            Action::Select(i) => {
                self.overlay = Overlay::None;
                self.data.selection = Some(i.index);
                self.viewport.follow = true;
            }
            Action::ClearSelection => {
                self.overlay = Overlay::None;
                self.data.selection = None
            }
            Action::Open(id) => {
                let entry = self.data.entry(id).expect("checked live target");
                if entry.kind == Kind::Folder {
                    self.navigate(Location::Dir(entry.path.clone()), Travel::Visit)?;
                } else {
                    self.reads.cancel();
                    let e = self.data.inspect(id)?;
                    self.overlay = Overlay::Inspect { id, text: None };
                    self.viewport.follow = true;
                    if e.kind == Kind::Text {
                        self.read(Read::Text(id, e.path))?;
                    }
                }
            }
            Action::Ask => self.overlay = Overlay::Assistant,
            Action::AcceptChange => {
                if matches!(self.overlay, Overlay::Review) {
                    self.ui.accept_change();
                    self.overlay = Overlay::None;
                }
            }
            Action::Prompt => self.overlay = Overlay::Prompt(String::new(), TextEditor::default()),
            Action::Search => self.overlay = Overlay::Search(TextEditor::default()),
            Action::ClearSearch => {
                self.data.set_query(String::new());
                self.overlay = Overlay::None;
                self.viewport.first = 0;
                self.ui.forms.first_page()
            }
            Action::Submit => {
                if let Overlay::Prompt(prompt, _) = &self.overlay {
                    let cmd = self.assistant.request(&self.ui, prompt)?;
                    self.overlay = Overlay::None;
                    return Ok(Command::Task(Box::new(move || Message::Model(cmd()))));
                }
                self.overlay = Overlay::None;
            }
            Action::Cancel => {
                if matches!(self.overlay, Overlay::Inspect { .. }) {
                    self.reads.cancel();
                }
                self.overlay = Overlay::None;
            }
            Action::Form | Action::Images | Action::Largest | Action::Dismiss => {
                let target = match a {
                    Action::Form => Some(("refine", sheet::FORM)),
                    Action::Images => Some(("images", sheet::IMAGES)),
                    Action::Largest => Some(("largest", sheet::LARGEST)),
                    _ => None,
                };
                self.ui.panel(target, Some(("images", "compact")))?;
                self.overlay = Overlay::None;
            }
            Action::Compact => {
                if self.ui.has("images") {
                    self.patch(if self.ui.has("compact") {
                        sheet::RESTORE
                    } else {
                        sheet::COMPACT
                    })?;
                }
                self.overlay = Overlay::None;
            }
            Action::Page(delta) => self.ui.forms.turn_page(delta),
        }
        Ok(Command::Redraw)
    }
    fn move_selection(&mut self, delta: isize) -> Option<Action> {
        let ids = self.data.visible();
        let last = ids.len().checked_sub(1)?;
        let index = ids
            .iter()
            .position(|i| Some(*i) == self.data.selection)
            .map_or(0, |i| i.saturating_add_signed(delta).min(last));
        Some(Action::Select(self.data.id(ids[index])))
    }
    fn edit(&mut self, edit: Edit) {
        match &mut self.overlay {
            Overlay::Prompt(text, editor) => {
                editor.apply(text, 120, edit);
            }
            Overlay::Search(editor) => {
                let mut query = self.data.query().to_owned();
                if editor.apply(&mut query, 120, edit) {
                    self.data.set_query(query);
                    self.data.selection = None;
                    self.viewport.first = 0;
                    self.ui.forms.first_page();
                }
            }
            _ => {}
        }
    }
    fn key(&mut self, k: Key) -> Option<Action> {
        use NamedKey::*;
        if matches!(
            self.overlay,
            Overlay::Inspect { .. } | Overlay::Assistant | Overlay::Review
        ) {
            return match k {
                Key::Named(Escape | Enter | Space) => Some(Action::Cancel),
                _ => None,
            };
        }
        if matches!(self.overlay, Overlay::Search(_) | Overlay::Prompt(..)) {
            return match k {
                Key::Named(Escape) if matches!(self.overlay, Overlay::Search(_)) => {
                    Some(Action::ClearSearch)
                }
                Key::Named(Escape) => Some(Action::Cancel),
                Key::Named(Enter) => Some(Action::Submit),
                _ => None,
            };
        }
        Some(match k {
            Key::Named(Space) => Action::Ask,
            Key::Named(Enter) => Action::Open(self.data.id(self.data.selection?)),
            Key::Named(ArrowLeft) => return self.move_selection(-1),
            Key::Named(ArrowRight) => return self.move_selection(1),
            Key::Named(ArrowUp) => return self.move_selection(-(self.viewport.columns as isize)),
            Key::Named(ArrowDown) => return self.move_selection(self.viewport.columns as isize),
            Key::Named(PageDown) => Action::Scroll(self.viewport.rows as isize),
            Key::Named(PageUp) => Action::Scroll(-(self.viewport.rows as isize)),
            Key::Named(Backspace) => Action::Up,
            Key::Named(F5) => Action::Refresh,
            Key::Named(Escape) if !self.data.query().is_empty() => Action::ClearSearch,
            Key::Named(Escape) if self.ui.layout.panel.is_some() => Action::Dismiss,
            Key::Named(Escape) => Action::ClearSelection,
            Key::Character(t) => match t.as_str() {
                "r" => Action::Form,
                "/" => Action::Search,
                "g" => Action::View(View::Grid),
                "l" => Action::View(View::List),
                "i" => Action::Images,
                "c" => Action::Compact,
                "b" => Action::Largest,
                "[" => Action::Back,
                "]" => Action::Forward,
                "+" | "=" => Action::Zoom(self.data.zoom + 1),
                "-" => Action::Zoom(self.data.zoom.saturating_sub(1)),
                _ => return None,
            },
            _ => return None,
        })
    }
    fn dispatch(&mut self, event: Input) -> Result<Command<Message>> {
        let scope = match &self.overlay {
            Overlay::None => InputScope::Workspace,
            Overlay::Search(editor) => InputScope::Inline(editor),
            Overlay::Prompt(_, editor) => InputScope::Modal(Some(editor)),
            Overlay::Assistant | Overlay::Review | Overlay::Inspect { .. } => {
                InputScope::Modal(None)
            }
        };
        let route = self.hits.route(&mut self.ui, scope, event);
        if !matches!(route, Route::Ignore | Route::Action(Action::Window(_))) {
            self.notice.clear();
        }
        let action = match route {
            Route::Action(a) => Some(a),
            Route::Form(result) => {
                self.overlay = Overlay::None;
                self.invoke(result?);
                None
            }
            Route::NativeEdit(edit) => {
                self.edit(edit);
                None
            }
            Route::Key(k) => self.key(k),
            Route::Scroll(delta) => {
                self.viewport.wheel += delta;
                let steps = self.viewport.wheel.trunc();
                self.viewport.wheel -= steps;
                Some(Action::Scroll(steps as isize))
            }
            Route::Patch(s) => {
                self.patch(&s)?;
                None
            }
            Route::Redraw => None,
            Route::Ignore => return Ok(Command::Ignore),
        };
        if let Some(a) = action {
            self.perform(a)
        } else {
            Ok(Command::Redraw)
        }
    }
}
enum Message {
    Disk(reads::Completion),
    Model(Reply),
}
/// An offline client with deterministic sample data for the desktop study.
pub fn demo() -> Result<impl Client> {
    Files::new(sheet::BASE, Source::Demo)
}

impl Client for Files {
    const ID: AppId = AppId::Files;
    fn paint_client(&mut self, c: &mut Canvas, area: ClientArea) {
        view::paint(self, c, area)
    }
    fn assistant_active(&self) -> bool {
        self.ui.layout.panel.is_some()
    }
    fn bind_ask(&mut self, id: folio_ui::accesskit::NodeId, bounds: folio_ui::Rect) {
        self.hits.bind(id, bounds, Action::Ask);
    }
}

impl App for Files {
    type Message = Message;
    fn connect(&mut self, send: Box<dyn Fn(Message) -> bool + Send>) {
        if matches!(self.data.source, Source::Disk(_)) {
            self.reads.start(self.data.source.clone(), send);
            if !self.data.loaded()
                && let Err(e) = self.navigate(Location::home(), Travel::Refresh)
            {
                self.notice = e.to_string();
            }
        }
    }
    fn message(&mut self, message: Message) -> Command<Message> {
        let reply = match message {
            Message::Model(reply) => reply,
            Message::Disk(result) => {
                let outcome = self.reads.complete(result);
                let result = match outcome {
                    Ok(None) => return Command::Ignore,
                    Ok(Some(data)) => self.publish(data),
                    Err(err) => Err(err),
                };
                if let Err(e) = result {
                    self.notice = format!("{e:#}");
                }
                return self.hits.finish(Command::Redraw);
            }
        };
        self.assistant
            .deliver(&mut self.ui, &mut self.hits, &mut self.notice, reply)
    }
    fn set_redraw(&mut self, redraw: Box<dyn Fn() + Send>) {
        self.previews.start(self.data.source.clone(), redraw)
    }
    fn draw(&mut self, c: &mut Canvas, w: f64, h: f64) {
        draw_window(self, c, w, h, folio_ui::Decorations::Client)
    }
    fn input(&mut self, event: Input) -> Command<Message> {
        let patch = matches!(event, Input::Patch(_)) && matches!(self.overlay, Overlay::None);
        let revision = self.ui.revision;
        let command = self.dispatch(event).unwrap_or_else(|e| {
            self.notice = format!("{e:#}");
            Command::Redraw
        });
        if patch && self.ui.kept_targets_since(revision) {
            command
        } else {
            self.hits.finish(command)
        }
    }
}

#[derive(clap::Parser)]
#[command(version, about = "Folio Files")]
struct Options {
    /// Browse a local folder in read-only mode.
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Start in list view.
    #[arg(long)]
    list: bool,
    /// Filter names in the current folder.
    #[arg(
        long,
        value_name = "TEXT",
        default_value = "",
        hide_default_value = true
    )]
    query: String,
}

const PRESETS: &[Preset] = &[
    Preset {
        flag: "form",
        help: "Open the file filter form",
        source: sheet::FORM,
    },
    Preset {
        flag: "images",
        help: "Highlight images in the current folder",
        source: sheet::IMAGES,
    },
    Preset {
        flag: "largest",
        help: "Show files sorted by size",
        source: sheet::LARGEST,
    },
    Preset {
        flag: "compact",
        help: "Shorten the image panel after --images",
        source: sheet::COMPACT,
    },
];

pub fn run() -> Result<()> {
    let (launch, options) = Launch::parse::<Options>(sheet::BASE, PRESETS)?;
    let source = if let Some(path) = options.root {
        Source::disk(&path)?
    } else {
        Source::Demo
    };
    let mut app = if launch.interactive() && matches!(source, Source::Disk(_)) {
        Files::with_browser(&launch.base, Browser::empty(source))?
    } else {
        Files::new(&launch.base, source)?
    };
    app.assistant.model = launch.model.clone();
    app.assistant.generation = launch.generation;
    if options.list {
        app.data.view = View::List;
    }
    if !options.query.is_empty() {
        app.data.selection = None;
        app.data.set_query(options.query);
    }
    launch.start(app, "Folio Files", Files::patch)
}

#[cfg(test)]
mod tests;
