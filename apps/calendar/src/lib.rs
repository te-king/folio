#[cfg(test)]
mod agent;
mod model;
mod sheet;
mod view;
use anyhow::Result;
use folio_components::{
    AppId, Client, HitMap, InputScope, Launch, Preset, Route,
    agent::{Assistant, Reply},
    chrome::ClientArea,
    draw_window,
};
use folio_ui::{App, Canvas, Command, Edit, Input, Key, NamedKey, TextEditor};
use jiff::ZonedDateTime;
use model::{Calendar, Date, Event, EventId, Group, Slot, View};
use sheet::{BASE, COMPACT, FOCUS, Interface, RESTORE};

#[derive(Clone, Copy)]
enum Action {
    Form,
    Control(folio_components::Target),
    Go(i32),
    Today,
    View(View),
    Day(Date),
    Filter(Group),
    Ask,
    AcceptChange,
    Prompt,
    Agenda,
    Dismiss,
    Focus,
    Compact,
    Search,
    New(Slot),
    Save,
    Cancel,
    Group(Group),
    Hour(i8),
    Window(folio_components::chrome::WindowAction),
    Page(i32),
    Inspect(EventId),
    Delete(EventId),
}
struct Draft {
    editor: TextEditor,
    // A form proposes a draft. It cannot approve it before the review frame is submitted.
    pending_review: Option<u64>,
    slot: Slot,
    title: String,
    group: Group,
}
enum Overlay {
    Assistant,
    Review,
    Prompt(String, TextEditor),
    None,
    Search(TextEditor),
    Editor(Draft),
    Inspect(EventId),
}
struct CalendarApp {
    next_review: u64,
    assistant: Assistant,
    data: Calendar,
    ui: Interface,
    overlay: Overlay,
    hits: HitMap<Action>,
    notice: String,
}
impl CalendarApp {
    fn new(base: &str, today: Date) -> Result<Self> {
        Ok(Self {
            next_review: 0,
            assistant: Assistant::default(),
            data: Calendar::example(today),
            ui: Interface::new(base)?,
            overlay: Overlay::None,
            hits: HitMap::new(|action| match action {
                Action::Inspect(id) => Some(folio_components::ItemId(0, id.0)),
                Action::New(slot) => Some(folio_components::ItemId(1, slot.key())),
                _ => None,
            }),
            notice: String::new(),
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
    fn try_patch(&mut self, source: &str) {
        if let Err(e) = self.patch(source) {
            self.notice = format!("{e:#}");
            eprintln!("{}", self.notice)
        }
    }
    fn panel(&mut self, target: Option<(&str, &str)>) {
        if let Err(err) = self.ui.panel(target, Some(("focus", "compact"))) {
            self.notice = format!("{err:#}")
        }
        self.overlay = Overlay::None;
    }
    fn invoke(&mut self, reply: Result<Option<folio_components::Invocation<sheet::Intent>>>) {
        use sheet::Intent;
        let value = match reply {
            Ok(Some(v)) => v,
            Ok(None) => return,
            Err(err) => {
                self.notice = err.to_string();
                return;
            }
        };
        match value.action {
            Intent::Filter => self.data.query = value.text("query").to_string(),
            Intent::Clear => self.data.query.clear(),
            Intent::Today => self.data.date = self.data.today,
            Intent::Draft => {
                let title = value.text("title");
                if title.is_empty() || folio_ui::character_count(title) > 48 {
                    self.notice = "Enter an event name of 1 to 48 characters".into();
                    return;
                }
                let group = match value.choice("group") {
                    Some("personal") => Group::Personal,
                    Some("studio") => Group::Studio,
                    _ => Group::Work,
                };
                let slot = Slot {
                    date: self.data.date,
                    hour: model::FIRST,
                    duration: if value.checked("long") { 2 } else { 1 },
                };
                self.next_review += 1;
                // User confirmation and conflict checks remain in the native editor.
                self.overlay = Overlay::Editor(Draft {
                    editor: TextEditor::default(),
                    pending_review: Some(self.next_review),
                    slot,
                    title: title.into(),
                    group,
                });
            }
        }
    }
    fn perform(&mut self, a: Action) -> Command<Message> {
        if let Action::Inspect(id) | Action::Delete(id) = a
            && self.data.event(id).is_none()
        {
            return Command::Ignore;
        }
        if let Action::Delete(id) = a
            && !matches!(self.overlay, Overlay::Inspect(current) if current == id)
        {
            return Command::Ignore;
        }
        if matches!(a, Action::Ask) && self.ui.has_offer() {
            self.notice.clear();
            self.overlay = Overlay::Review;
            return Command::Redraw;
        }
        if matches!(a, Action::Cancel) && matches!(self.overlay, Overlay::Review) {
            self.ui.keep_draft();
            self.overlay = Overlay::None;
            return Command::Redraw;
        }
        // Ask Folio temporarily owns input. Resume the same editor on return.
        let assistant_input = matches!(a, Action::Ask | Action::Prompt)
            || matches!(a, Action::Save | Action::Cancel)
                && matches!(self.overlay, Overlay::Prompt(..) | Overlay::Assistant);
        if !assistant_input && !matches!(a, Action::Control(_) | Action::Window(_)) {
            self.ui.forms.blur()
        }
        if !matches!(a, Action::Window(_)) {
            self.notice.clear();
        }
        match a {
            Action::Form => self.panel(Some(("plan", sheet::FORM))),
            Action::Control(target) => {
                let result = self.ui.activate(target);
                self.invoke(result);
            }
            Action::Go(d) => self.data.navigate(d),
            Action::Today => self.data.date = self.data.today,
            Action::View(v) => {
                self.data.view = v;
                self.overlay = Overlay::None
            }
            Action::Day(date) => {
                self.data.date = date;
                self.data.view = View::Day
            }
            Action::Filter(g) => self.data.visible[g as usize] ^= true,
            Action::Prompt => self.overlay = Overlay::Prompt(String::new(), TextEditor::default()),
            Action::Ask => self.overlay = Overlay::Assistant,
            Action::AcceptChange => {
                if matches!(self.overlay, Overlay::Review) {
                    self.ui.accept_change();
                    self.overlay = Overlay::None;
                }
            }
            Action::Focus => {
                self.overlay = Overlay::None;
                self.panel(Some(("focus", FOCUS)))
            }
            Action::Agenda => self.panel(Some(("agenda", sheet::AGENDA))),
            Action::Dismiss => self.panel(None),
            Action::Compact => {
                self.overlay = Overlay::None;
                if self.ui.has("focus") {
                    self.try_patch(if self.ui.has("compact") {
                        RESTORE
                    } else {
                        COMPACT
                    })
                }
            }
            Action::Search => self.overlay = Overlay::Search(TextEditor::default()),
            Action::New(slot) => {
                self.overlay = Overlay::Editor(Draft {
                    editor: TextEditor::default(),
                    pending_review: None,
                    slot,
                    title: if slot.duration == 2 {
                        "Focus time".into()
                    } else {
                        String::new()
                    },
                    group: Group::Work,
                })
            }
            Action::Inspect(i) => self.overlay = Overlay::Inspect(i),
            Action::Delete(i) => {
                self.data.remove(i);
                self.overlay = Overlay::None
            }
            Action::Group(g) => {
                if let Overlay::Editor(d) = &mut self.overlay {
                    d.group = g
                }
            }
            Action::Hour(delta) => {
                if let Overlay::Editor(d) = &mut self.overlay {
                    d.slot.hour = d
                        .slot
                        .hour
                        .saturating_add_signed(delta)
                        .clamp(model::FIRST, model::END - d.slot.duration)
                }
            }
            Action::Cancel => {
                if matches!(self.overlay, Overlay::Search(_)) {
                    self.data.query.clear()
                }
                self.overlay = Overlay::None
            }
            Action::Save => {
                if let Overlay::Prompt(prompt, _) = &self.overlay {
                    return match self.assistant.request(&self.ui, prompt) {
                        Ok(cmd) => {
                            self.overlay = Overlay::None;
                            Command::Task(cmd)
                        }
                        Err(e) => {
                            self.notice = e.to_string();
                            Command::Redraw
                        }
                    };
                }
                if let Overlay::Editor(draft) = &self.overlay {
                    if draft.pending_review.is_some() {
                        return Command::Redraw;
                    }
                    let event = Event::new(draft.title.trim().into(), draft.group, draft.slot);
                    if let Err(e) = self.data.add(event) {
                        self.notice = e.to_string();
                        return Command::Redraw;
                    }
                }
                self.overlay = Overlay::None
            }
            Action::Window(w) => return w.command(),
            Action::Page(n) => {
                self.ui.forms.turn_page(n);
                return Command::Redraw;
            }
        }
        if matches!(
            a,
            Action::Go(_)
                | Action::Today
                | Action::View(_)
                | Action::Day(_)
                | Action::Filter(_)
                | Action::Delete(_)
                | Action::Save
                | Action::Search
        ) {
            self.ui.forms.first_page();
        }
        Command::Redraw
    }
    fn edit(&mut self, edit: Edit) {
        let (editor, text) = match &mut self.overlay {
            Overlay::Prompt(t, editor) => (editor, t),
            Overlay::Editor(d) => (&mut d.editor, &mut d.title),
            Overlay::Search(editor) => (editor, &mut self.data.query),
            _ => return,
        };
        if editor.apply(text, 48, edit) {
            self.notice.clear();
        }
    }
    fn key(&mut self, k: Key) -> Command<Message> {
        use NamedKey::*;
        if matches!(
            self.overlay,
            Overlay::Editor(_) | Overlay::Prompt(..) | Overlay::Search(_)
        ) {
            return match k {
                Key::Named(Enter) => self.perform(Action::Save),
                Key::Named(Escape) => self.perform(Action::Cancel),
                Key::Named(ArrowUp) if matches!(self.overlay, Overlay::Editor(_)) => {
                    self.perform(Action::Hour(-1))
                }
                Key::Named(ArrowDown) if matches!(self.overlay, Overlay::Editor(_)) => {
                    self.perform(Action::Hour(1))
                }
                _ => Command::Ignore,
            };
        }
        if matches!(
            self.overlay,
            Overlay::Inspect(_) | Overlay::Assistant | Overlay::Review
        ) {
            return match k {
                Key::Named(Escape | Enter | Space) => self.perform(Action::Cancel),
                _ => Command::Ignore,
            };
        }
        let a = match k {
            Key::Named(Space) => Action::Ask,
            Key::Named(ArrowLeft) => Action::Go(-1),
            Key::Named(ArrowRight) => Action::Go(1),
            Key::Named(Escape) if !self.data.query.is_empty() => {
                self.data.query.clear();
                return Command::Redraw;
            }
            Key::Named(Escape) if self.ui.layout.panel.is_some() => Action::Dismiss,
            Key::Character(t) => match t.as_str() {
                "f" => Action::Focus,
                "a" => Action::Agenda,
                "c" => Action::Compact,
                "d" => Action::View(View::Day),
                "w" => Action::View(View::Week),
                "m" => Action::View(View::Month),
                "t" => Action::Today,
                "r" => Action::Form,
                "/" => Action::Search,
                "n" => Action::New(Slot {
                    date: self.data.date,
                    hour: 9,
                    duration: 1,
                }),
                _ => return Command::Redraw,
            },
            _ => return Command::Redraw,
        };
        self.perform(a)
    }
}
type Message = Reply;
/// An offline client with deterministic sample data for the desktop study.
pub fn demo() -> Result<impl Client> {
    CalendarApp::new(BASE, "2026-05-13".parse()?)
}

impl Client for CalendarApp {
    const ID: AppId = AppId::Calendar;
    fn paint_client(&mut self, c: &mut Canvas, area: ClientArea) {
        view::draw(self, c, area)
    }
    fn assistant_active(&self) -> bool {
        self.ui.has("focus")
    }
    fn bind_ask(&mut self, id: folio_ui::accesskit::NodeId, bounds: folio_ui::Rect) {
        self.hits.bind(id, bounds, Action::Ask);
    }
}

impl App for CalendarApp {
    type Message = Message;
    fn message(&mut self, reply: Message) -> Command<Message> {
        self.assistant
            .deliver(&mut self.ui, &mut self.hits, &mut self.notice, reply)
    }
    fn presentation_token(&self) -> Option<u64> {
        match &self.overlay {
            Overlay::Editor(draft) => draft.pending_review,
            _ => None,
        }
    }
    fn presented(&mut self, token: u64) {
        if let Overlay::Editor(draft) = &mut self.overlay
            && draft.pending_review == Some(token)
        {
            draft.pending_review = None;
        }
    }
    fn input(&mut self, event: Input) -> Command<Message> {
        let patch = matches!(event, Input::Patch(_)) && matches!(self.overlay, Overlay::None);
        let revision = self.ui.revision;
        let scope = match &self.overlay {
            Overlay::None => InputScope::Workspace,
            Overlay::Editor(d) => InputScope::Modal(Some(&d.editor)),
            Overlay::Prompt(_, editor) | Overlay::Search(editor) => InputScope::Modal(Some(editor)),
            Overlay::Assistant | Overlay::Review | Overlay::Inspect(_) => InputScope::Modal(None),
        };
        let command = match self.hits.route(&mut self.ui, scope, event) {
            Route::Action(a) => self.perform(a),
            Route::Form(result) => {
                self.notice.clear();
                self.invoke(result);
                Command::Redraw
            }
            Route::NativeEdit(edit) => {
                self.edit(edit);
                Command::Redraw
            }
            Route::Key(k) => self.key(k),
            Route::Patch(source) => {
                self.notice.clear();
                self.try_patch(&source);
                Command::Redraw
            }
            Route::Redraw => Command::Redraw,
            Route::Scroll(_) | Route::Ignore => Command::Ignore,
        };
        if patch && self.ui.kept_targets_since(revision) {
            command
        } else {
            self.hits.finish(command)
        }
    }
    fn draw(&mut self, canvas: &mut Canvas, w: f64, h: f64) {
        draw_window(self, canvas, w, h, folio_ui::Decorations::Client)
    }
}

#[derive(clap::Parser)]
#[command(version, about = "Folio Calendar")]
struct Options {
    /// Select the initial date (defaults to today).
    #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
    date: Option<Date>,
}

fn parse_date(value: &str) -> Result<Date, &'static str> {
    let date: Date = value
        .parse()
        .map_err(|_| "expected a valid date in YYYY-MM-DD format")?;
    if date.year() < 1 || value.len() != 10 {
        return Err("date out of range");
    }
    Ok(date)
}

const PRESETS: &[Preset] = &[
    Preset {
        flag: "form",
        help: "Open the event planner",
        source: sheet::FORM,
    },
    Preset {
        flag: "focus",
        help: "Highlight free two-hour blocks",
        source: FOCUS,
    },
    Preset {
        flag: "agenda",
        help: "Show the event list",
        source: sheet::AGENDA,
    },
    Preset {
        flag: "compact",
        help: "Shorten the focus panel after --focus",
        source: COMPACT,
    },
];

pub fn run() -> Result<()> {
    let (launch, options) = Launch::parse::<Options>(BASE, PRESETS)?;
    let date = options.date.unwrap_or_else(|| ZonedDateTime::now().date());
    let mut app = CalendarApp::new(&launch.base, date)?;
    app.assistant.model = launch.model.clone();
    app.assistant.generation = launch.generation;
    launch.start(app, "Folio Calendar", CalendarApp::patch)
}
#[cfg(test)]
mod tests;
