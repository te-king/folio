mod agent;
mod model;
mod sheet;
mod view;
use anyhow::{Context, Result, bail, ensure};
use chrono::Local;
use folio_ui::{App, Canvas, Command, Input, Key, NamedKey, Rect};
use model::{Calendar, Date, Event, Group, Slot, View};
use sheet::{BASE, COMPACT, FOCUS, Interface, RESTORE};
use std::{fs, path::PathBuf};

#[derive(Clone, Copy)]
enum Action {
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
    Drag,
    Minimize,
    Maximize,
    Close,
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
    model: Option<String>,
    pending: Option<u64>,
    assistant_source: String,
    data: Calendar,
    ui: Interface,
    overlay: Overlay,
    hits: Vec<(Rect, Action)>,
    desktop: bool,
    notice: String,
    page: usize,
}
impl CalendarApp {
    fn new(base: &str, today: Date, desktop: bool) -> Result<Self> {
        Ok(Self {
            model: None,
            pending: None,
            assistant_source: String::new(),
            data: Calendar::example(today),
            ui: Interface::new(base)?,
            overlay: Overlay::None,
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
    // Swap the visible panel atomically. Dropping a panel without also
    // dropping a dependent external layer must fail with the old UI intact.
    fn panel(&mut self, target: Option<(&str, &str)>) {
        let current = self.ui.layout.panel.as_ref().map(|p| p.owner.as_str());
        let mut steps = Vec::new();
        let drop;
        if let Some(owner) = current {
            if owner == "focus" && self.ui.has("compact") {
                steps.push(RESTORE)
            }
            drop = format!("@drop {owner};");
            steps.push(drop.as_str());
        }
        if let Some((name, patch)) = target
            && current != Some(name)
        {
            steps.push(patch)
        }
        if let Err(err) = self.ui.transaction(&steps) {
            self.notice = format!("{err:#}")
        }
        self.overlay = Overlay::None;
        self.page = 0;
    }
    fn perform(&mut self, a: Action) -> Command {
        self.notice.clear();
        match a {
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
                    let Some(model) = self.model.clone() else {
                        return Command::Redraw;
                    };
                    if self.pending.is_some() || prompt.trim().is_empty() {
                        return Command::Redraw;
                    }
                    if self
                        .ui
                        .layout
                        .panel
                        .as_ref()
                        .is_some_and(|p| p.owner != "assistant")
                    {
                        self.notice =
                            "Dismiss the current panel before asking for a new one".into();
                        return Command::Redraw;
                    }
                    let current = if self.ui.has("assistant") {
                        self.assistant_source.clone()
                    } else {
                        "none".to_string()
                    };
                    let message = prompt.clone();
                    self.overlay = Overlay::None;
                    self.pending = Some(self.ui.revision);
                    return Command::Task(Box::new(move || {
                        agent::generate(&model, &message, &current)
                    }));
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
            Action::Drag => return Command::Drag,
            Action::Close => return Command::Close,
            Action::Maximize => return Command::Maximize,
            Action::Minimize => return Command::Minimize,
            Action::Page(n) => {
                self.page = self.page.saturating_add_signed(n as isize);
                return Command::Redraw;
            }
        }
        self.page = 0;
        Command::Redraw
    }
    fn key(&mut self, k: Key) -> Command {
        use NamedKey::*;
        let field = match &mut self.overlay {
            Overlay::Prompt(t) => Some(t),
            Overlay::Editor(d) => Some(&mut d.title),
            Overlay::Search => Some(&mut self.data.query),
            _ => None,
        };
        if let Some(s) = field {
            match k {
                Key::Named(Enter) => return self.perform(Action::Save),
                Key::Named(Escape) => return self.perform(Action::Cancel),
                Key::Named(Backspace) => {
                    s.pop();
                }
                Key::Named(Space) => {
                    if s.chars().count() < 48 {
                        s.push(' ')
                    }
                }
                Key::Character(t) => s.extend(
                    t.chars()
                        .filter(|c| !c.is_control())
                        .take(48 - s.chars().count()),
                ),
                _ => {}
            }
            self.notice.clear();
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
            Input::Click(p) => {
                if let Some((_, a)) = self.hits.iter().rev().find(|(r, _)| r.contains(p)).copied() {
                    self.hits.clear();
                    return self.perform(a);
                }
            }
            Input::Key(k) => {
                self.hits.clear();
                return self.key(k);
            }
            Input::Reply(result) => {
                self.hits.clear();
                if self.pending.take() != Some(self.ui.revision) {
                    self.notice = "Calendar layers changed. Discarded the stale response.".into();
                } else {
                    match result.and_then(|s| {
                        agent::apply(&mut self.ui, &s)?;
                        Ok(s)
                    }) {
                        Ok(s) => {
                            self.assistant_source = s;
                            self.page = 0;
                            self.notice.clear();
                        }
                        Err(e) => self.notice = format!("{e:#}"),
                    }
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

fn main() -> Result<()> {
    let mut base = BASE.to_owned();
    let mut date = Local::now().date_naive();
    let mut patches = vec![];
    let (mut width, mut height) = (1280u32, 800u32);
    let mut snapshot = None;
    let mut model = None;
    let (mut stream, mut desktop, mut once) = (false, true, false);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || {
            args.next()
                .with_context(|| format!("missing value for {a}"))
        };
        match a.as_str() {
            "--ollama" => model = Some(value()?),
            "--date" => date = value()?.parse()?,
            "--size" => {
                let v = value()?;
                let (w, h) = v.split_once('x').context("use WIDTHxHEIGHT")?;
                width = w.parse()?;
                height = h.parse()?
            }
            "--base" => base = fs::read_to_string(value()?)?,
            "--patch" => patches.push(fs::read_to_string(value()?)?),
            "--focus" => patches.push(FOCUS.into()),
            "--agenda" => patches.push(sheet::AGENDA.into()),
            "--compact" => patches.push(COMPACT.into()),
            "--snapshot" => snapshot = Some(PathBuf::from(value()?)),
            "--stdin" => stream = true,
            "--window" => desktop = false,
            "--once" => once = true,
            "--help" | "-h" => {
                println!(
                    "folio-calendar [--window] [--date YYYY-MM-DD] [--size WIDTHxHEIGHT] [--base FILE] [--patch FILE ...] [--focus [--compact] | --agenda] [--stdin] [--ollama LOCAL_MODEL] [--snapshot FILE.png | --once]"
                );
                return Ok(());
            }
            _ => bail!("unknown option: {a}"),
        }
    }
    ensure!(
        (360..=4096).contains(&width) && (480..=4096).contains(&height),
        "size must be 360x480 through 4096x4096"
    );
    ensure!(
        (1..=9999).contains(&chrono::Datelike::year(&date)),
        "date out of range"
    );
    ensure!(!(snapshot.is_some() && once), "choose --snapshot or --once");
    let mut app = CalendarApp::new(&base, date, desktop)?;
    app.model = model;
    for patch in patches {
        app.patch(&patch)?
    }
    if stream && (snapshot.is_some() || once) {
        let mut failure = None;
        folio_fis::read_stream(std::io::stdin().lock(), |source| {
            failure = app.patch(&source).err();
            failure.is_none()
        })?;
        if let Some(err) = failure {
            return Err(err);
        }
    }
    if let Some(path) = snapshot {
        let mut c = Canvas::default();
        app.draw(&mut c, width as f64, height as f64);
        return folio_ui::snapshot(&c, width, height, &path);
    }
    let source: Option<folio_ui::Source> = if stream && !once {
        Some(Box::new(|send| {
            if let Err(err) = folio_fis::read_stream(std::io::stdin().lock(), send) {
                eprintln!("FIS input stopped: {err:#}")
            }
        }))
    } else {
        None
    };
    folio_ui::run(
        app,
        "Folio Calendar",
        (width, height),
        desktop,
        once,
        source,
    )
}

#[cfg(test)]
mod tests;
