mod agent;
mod model;
mod sheet;
mod view;
use anyhow::Result;
use folio_components::{Launch, Preset, agent::Assistant};
use folio_ui::{App, Canvas, Command, Edit, Input, Key, NamedKey, Rect, TextEditor};
use jiff::ZonedDateTime;
use model::{Calendar, Date, Event, Group, Slot, View};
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
    Inspect(usize),
    Delete(usize),
}
struct Draft {
    slot: Slot,
    title: String,
    group: Group,
}
enum Overlay {
    Assistant,
    Prompt(String),
    None,
    Search,
    Editor(Draft),
    Inspect(usize),
}
struct CalendarApp {
    assistant: Assistant,
    data: Calendar,
    ui: Interface,
    overlay: Overlay,
    editor: TextEditor,
    hits: Vec<(Rect, Action)>,
    desktop: bool,
    notice: String,
    page: usize,
}
impl CalendarApp {
    fn new(base: &str, today: Date, desktop: bool) -> Result<Self> {
        Ok(Self {
            assistant: Assistant::default(),
            data: Calendar::example(today),
            ui: Interface::new(base)?,
            overlay: Overlay::None,
            editor: TextEditor::default(),
            hits: vec![],
            desktop,
            notice: String::new(),
            page: 0,
        })
    }
    fn patch(&mut self, source: &str) -> Result<()> {
        self.ui.apply(source)?;
        self.page = 0;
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
        self.page = 0;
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
                // User confirmation and conflict checks remain in the native editor.
                self.editor.blur();
                self.overlay = Overlay::Editor(Draft {
                    slot,
                    title: title.into(),
                    group,
                });
            }
        }
    }
    fn perform(&mut self, a: Action) -> Command {
        self.notice.clear();
        if !matches!(a, Action::Control(_)) {
            self.ui.forms.blur()
        }
        if matches!(a, Action::Prompt | Action::Search | Action::Cancel) {
            self.editor.blur();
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
            Action::Prompt => self.overlay = Overlay::Prompt(String::new()),
            Action::Ask => self.overlay = Overlay::Assistant,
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
            Action::Search => self.overlay = Overlay::Search,
            Action::New(slot) => {
                self.editor.blur();
                self.overlay = Overlay::Editor(Draft {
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
                self.data.events.remove(i);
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
                if matches!(self.overlay, Overlay::Search) {
                    self.data.query.clear()
                }
                self.overlay = Overlay::None
            }
            Action::Save => {
                if let Overlay::Prompt(prompt) = &self.overlay {
                    return match self.assistant.request(&self.ui, agent::GUIDE, prompt) {
                        Ok(cmd) => {
                            self.overlay = Overlay::None;
                            cmd
                        }
                        Err(e) => {
                            self.notice = e.to_string();
                            Command::Redraw
                        }
                    };
                }
                if let Overlay::Editor(draft) = &self.overlay {
                    let event = Event {
                        title: draft.title.trim().into(),
                        group: draft.group,
                        slot: draft.slot,
                    };
                    if let Err(e) = self.data.add(event) {
                        self.notice = e.to_string();
                        return Command::Redraw;
                    }
                }
                self.overlay = Overlay::None
            }
            Action::Window(w) => return w.command(),
            Action::Page(n) => {
                self.page = self.page.saturating_add_signed(n as isize);
                return Command::Redraw;
            }
        }
        self.page = 0;
        Command::Redraw
    }
    fn edit(&mut self, edit: Edit) {
        let text = match &mut self.overlay {
            Overlay::Prompt(t) => t,
            Overlay::Editor(d) => &mut d.title,
            Overlay::Search => &mut self.data.query,
            Overlay::None => return self.ui.form_edit(edit),
            _ => return,
        };
        if self.editor.apply(text, 48, edit) {
            self.notice.clear();
        }
    }
    fn key(&mut self, k: Key) -> Command {
        use NamedKey::*;
        if matches!(self.overlay, Overlay::None) && self.ui.takes_key(&k) {
            self.notice.clear();
            let result = self.ui.form_key(&k);
            self.invoke(result);
            return Command::Redraw;
        }
        if matches!(
            self.overlay,
            Overlay::Editor(_) | Overlay::Prompt(_) | Overlay::Search
        ) {
            if self.editor.composing() {
                if matches!(k, Key::Named(Escape)) {
                    self.edit(Edit::Preedit(String::new(), None));
                }
                return Command::Redraw;
            }
            match k {
                Key::Named(Enter) => return self.perform(Action::Save),
                Key::Named(Escape) => return self.perform(Action::Cancel),
                Key::Named(ArrowUp) if matches!(self.overlay, Overlay::Editor(_)) => {
                    return self.perform(Action::Hour(-1));
                }
                Key::Named(ArrowDown) if matches!(self.overlay, Overlay::Editor(_)) => {
                    return self.perform(Action::Hour(1));
                }
                _ => {
                    if let Some(edit) = Edit::key(&k) {
                        self.edit(edit)
                    }
                }
            }
            return Command::Redraw;
        }
        if matches!(self.overlay, Overlay::Inspect(_)) {
            return self.perform(Action::Cancel);
        }
        let a = match k {
            Key::Named(Space) => Action::Ask,
            Key::Named(ArrowLeft) => Action::Go(-1),
            Key::Named(ArrowRight) => Action::Go(1),
            Key::Named(Escape) if matches!(self.overlay, Overlay::Assistant) => Action::Cancel,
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
impl App for CalendarApp {
    fn input(&mut self, event: Input) -> Command {
        match event {
            Input::Scroll(pos, delta) => {
                if matches!(self.overlay, Overlay::None) && self.ui.forms.scroll_at(pos, delta) {
                    self.hits.clear();
                }
            }
            Input::Activate(area) => {
                if let Some((_, action)) = self.hits.iter().find(|(r, _)| *r == area).copied() {
                    self.hits.clear();
                    return self.perform(action);
                }
            }
            Input::Click(p) => {
                if let Some((_, a)) = self.hits.iter().rev().find(|(r, _)| r.contains(p)).copied() {
                    self.hits.clear();
                    return self.perform(a);
                }
                self.ui.forms.blur();
            }
            Input::Access(request) => {
                self.hits.clear();
                self.notice.clear();
                if matches!(self.overlay, Overlay::None) {
                    let result = self.ui.form_access(&request);
                    self.invoke(result);
                } else if let Some(edit) = self.editor.access_edit(&request) {
                    self.edit(edit)
                }
            }
            Input::Edit(edit) => self.edit(edit),
            Input::Key(k) => {
                self.hits.clear();
                return self.key(k);
            }
            Input::Reply(result) => {
                self.hits.clear();

                match self.assistant.receive(&mut self.ui, result) {
                    Ok(()) => {
                        self.page = 0;
                        self.notice.clear();
                    }
                    Err(e) => self.notice = format!("{e:#}"),
                }
            }
            Input::Patch(source) => {
                self.hits.clear();
                self.notice.clear();
                self.try_patch(&source)
            }
        }
        Command::Redraw
    }
    fn draw(&mut self, canvas: &mut Canvas, w: f64, h: f64) {
        view::draw(self, canvas, w, h)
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

fn main() -> Result<()> {
    let (launch, options) = Launch::parse::<Options>(BASE, PRESETS)?;
    let date = options.date.unwrap_or_else(|| ZonedDateTime::now().date());
    let mut app = CalendarApp::new(&launch.base, date, launch.desktop)?;
    app.assistant.model = launch.model.clone();
    launch.start(app, "Folio Calendar", CalendarApp::patch)
}
#[cfg(test)]
mod tests;
