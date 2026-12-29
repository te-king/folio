mod model;
mod previews;
mod sheet;
mod storage;
mod view;

use anyhow::Result;
use folio_components::{Launch, Preset, agent::Assistant, chrome::WindowAction};
use folio_ui::{App, Canvas, Command, Edit, Input, Key, NamedKey, Rect, TextEditor};
use model::{Browser, Location};
use previews::Previews;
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
    Select(usize),
    Open(usize),
    ClearSelection,
    Zoom(usize),
    Scroll(isize),
    Ask,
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
    Prompt(String),
    Inspect { index: usize, text: Option<String> },
}
struct Files {
    data: Browser,
    ui: Interface,
    hits: Vec<(Rect, Action)>,
    desktop: bool,
    previews: Previews,
    assistant: Assistant,
    overlay: Overlay,
    editor: TextEditor,
    notice: String,
    searching: bool,
    panel_page: usize,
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
    fn new(base: &str, source: Source, desktop: bool) -> Result<Self> {
        Ok(Self {
            ui: Interface::new(base)?,
            data: Browser::new(source)?,
            desktop,
            hits: vec![],
            previews: Previews::default(),
            assistant: Assistant::default(),
            overlay: Overlay::None,
            editor: TextEditor::default(),
            notice: String::new(),
            searching: false,
            panel_page: 0,
            viewport: Viewport::default(),
        })
    }
    fn patch(&mut self, source: &str) -> Result<()> {
        self.ui.apply(source)?;
        self.panel_page = 0;
        eprintln!("Layers: {}", self.ui.layers());
        Ok(())
    }
    fn reset_view(&mut self) {
        self.viewport = Viewport::default();
        self.previews.invalidate();
        self.panel_page = 0;
        self.searching = false;
        self.overlay = Overlay::None;
    }
    fn invoke(&mut self, value: Option<folio_components::Invocation<sheet::Intent>>) {
        use sheet::Intent;
        let Some(value) = value else { return };
        match value.action {
            Intent::View(view) => {
                self.data.view = view;
                return;
            }
            Intent::Clear => self.data.query.clear(),
            Intent::Filter => {
                self.data.query = value.text("query").to_owned();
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
    fn perform(&mut self, a: Action) -> Result<Command> {
        if !matches!(a, Action::Control(_) | Action::Scroll(_)) {
            self.ui.forms.blur()
        }
        if matches!(
            a,
            Action::Prompt | Action::Search | Action::ClearSearch | Action::Cancel
        ) {
            self.editor.blur();
        }
        match a {
            Action::Control(target) => {
                self.searching = false;
                let value = self.ui.activate(target)?;
                self.invoke(value);
            }
            Action::Window(w) => return Ok(w.command()),
            Action::Back | Action::Forward => {
                self.data.history(matches!(a, Action::Back))?;
                self.reset_view();
            }
            Action::Up | Action::Pin(_) | Action::Place(_) | Action::Refresh => {
                let target = match a {
                    Action::Place(p) => self.data.place(p),
                    Action::Pin(i) => self.data.pins.get(i).cloned(),
                    Action::Refresh => Some(self.data.location.clone()),
                    _ => self.data.location.parent(),
                };
                if let Some(location) = target {
                    self.data.visit(location)?;
                    self.reset_view();
                }
            }
            Action::View(view) => self.data.view = view,
            Action::Zoom(n) => self.data.zoom = n.min(4),
            Action::Scroll(n) => self.viewport.first = self.viewport.first.saturating_add_signed(n),
            Action::Select(i) => {
                self.searching = false;
                self.data.selection = Some(i);
                self.viewport.follow = true;
            }
            Action::ClearSelection => {
                self.searching = false;
                self.data.selection = None
            }
            Action::Open(index) => {
                if let Some(e) = self.data.open(index)? {
                    let text = if e.kind == Kind::Text {
                        self.data
                            .source
                            .read(&e.path, 256 * 1024)
                            .ok()
                            .and_then(|b| String::from_utf8(b).ok())
                    } else {
                        None
                    };
                    self.overlay = Overlay::Inspect { index, text };
                    self.searching = false;
                    self.viewport.follow = true;
                } else {
                    self.reset_view()
                }
            }
            Action::Ask => {
                self.searching = false;
                self.overlay = Overlay::Assistant
            }
            Action::Prompt => self.overlay = Overlay::Prompt(String::new()),
            Action::Search => {
                self.overlay = Overlay::None;
                self.searching = true
            }
            Action::ClearSearch => {
                self.data.query.clear();
                self.searching = false;
                self.viewport.first = 0;
                self.panel_page = 0
            }
            Action::Submit => {
                if let Overlay::Prompt(prompt) = &self.overlay {
                    let cmd = self.assistant.request(&self.ui, sheet::GUIDE, prompt)?;
                    self.overlay = Overlay::None;
                    return Ok(cmd);
                }
                self.searching = false;
                self.overlay = Overlay::None;
            }
            Action::Cancel => self.overlay = Overlay::None,
            Action::Form | Action::Images | Action::Largest | Action::Dismiss => {
                let target = match a {
                    Action::Form => Some(("refine", sheet::FORM)),
                    Action::Images => Some(("images", sheet::IMAGES)),
                    Action::Largest => Some(("largest", sheet::LARGEST)),
                    _ => None,
                };
                self.ui.panel(target, Some(("images", "compact")))?;
                self.panel_page = 0;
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
            Action::Page(delta) => {
                self.panel_page = self.panel_page.saturating_add_signed(delta as isize)
            }
        }
        Ok(Command::Redraw)
    }
    fn move_selection(&mut self, delta: isize) -> Option<Action> {
        let ids = self.data.feed(Feed::Entries);
        let last = ids.len().checked_sub(1)?;
        let index = ids
            .iter()
            .position(|i| Some(*i) == self.data.selection)
            .map_or(0, |i| i.saturating_add_signed(delta).min(last));
        Some(Action::Select(ids[index]))
    }
    fn edit(&mut self, edit: Edit) {
        let text = match &mut self.overlay {
            Overlay::Prompt(t) => t,
            Overlay::None if self.searching => &mut self.data.query,
            Overlay::None => return self.ui.form_edit(edit),
            _ => return,
        };
        if self.editor.apply(text, 120, edit) && self.searching {
            self.data.selection = None;
            self.viewport.first = 0;
            self.panel_page = 0;
        }
    }
    fn key(&mut self, k: Key) -> Option<Action> {
        use NamedKey::*;
        if matches!(self.overlay, Overlay::Inspect { .. } | Overlay::Assistant) {
            return match k {
                Key::Named(Escape | Enter | Space) => Some(Action::Cancel),
                _ => None,
            };
        }
        if self.searching || matches!(self.overlay, Overlay::Prompt(_)) {
            if self.editor.composing() {
                if matches!(k, Key::Named(Escape)) {
                    self.edit(Edit::Preedit(String::new(), None));
                }
                return None;
            }
            match k {
                Key::Named(Escape) => {
                    return Some(if self.searching {
                        Action::ClearSearch
                    } else {
                        Action::Cancel
                    });
                }
                Key::Named(Enter) => return Some(Action::Submit),
                _ => {
                    if let Some(edit) = Edit::key(&k) {
                        self.edit(edit);
                    }
                }
            }
            return None;
        }
        Some(match k {
            Key::Named(Space) => Action::Ask,
            Key::Named(Enter) => Action::Open(self.data.selection?),
            Key::Named(ArrowLeft) => return self.move_selection(-1),
            Key::Named(ArrowRight) => return self.move_selection(1),
            Key::Named(ArrowUp) => return self.move_selection(-(self.viewport.columns as isize)),
            Key::Named(ArrowDown) => return self.move_selection(self.viewport.columns as isize),
            Key::Named(PageDown) => Action::Scroll(self.viewport.rows as isize),
            Key::Named(PageUp) => Action::Scroll(-(self.viewport.rows as isize)),
            Key::Named(Backspace) => Action::Up,
            Key::Named(F5) => Action::Refresh,
            Key::Named(Escape) if !self.data.query.is_empty() => Action::ClearSearch,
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
    fn dispatch(&mut self, event: Input) -> Result<Command> {
        let action = match event {
            Input::Activate(area) => self.hits.iter().find(|(r, _)| *r == area).map(|(_, a)| *a),
            Input::Click(p) => {
                self.ui.forms.blur();
                self.hits
                    .iter()
                    .rev()
                    .find(|(r, _)| r.contains(p))
                    .map(|(_, a)| *a)
            }
            Input::Key(k)
                if matches!(self.overlay, Overlay::None)
                    && !self.searching
                    && self.ui.takes_key(&k) =>
            {
                let result = self.ui.form_key(&k)?;
                self.invoke(result);
                None
            }
            Input::Access(request) => {
                if matches!(self.overlay, Overlay::None)
                    && self.ui.is_form_target(request.target_node)
                {
                    self.searching = false;
                    self.editor.blur();
                    let result = self.ui.form_access(&request)?;
                    self.invoke(result);
                } else if let Some(edit) = self.editor.access_edit(&request) {
                    self.edit(edit)
                }
                None
            }
            Input::Edit(edit) => {
                self.edit(edit);
                None
            }
            Input::Key(k) => self.key(k),
            Input::Scroll(pos, delta) if matches!(self.overlay, Overlay::None) => {
                if self.ui.forms.scroll_at(pos, delta) {
                    return Ok(Command::Redraw);
                }
                self.viewport.wheel += delta;
                let steps = self.viewport.wheel.trunc();
                self.viewport.wheel -= steps;
                Some(Action::Scroll(steps as isize))
            }
            Input::Scroll(..) => None,
            Input::Patch(s) => {
                self.patch(&s)?;
                None
            }
            Input::Reply(reply) => {
                self.assistant.receive(&mut self.ui, reply)?;
                self.panel_page = 0;
                None
            }
        };
        if let Some(a) = action {
            self.perform(a)
        } else {
            Ok(Command::Redraw)
        }
    }
}
impl App for Files {
    fn set_redraw(&mut self, redraw: Box<dyn Fn() + Send>) {
        self.previews.start(self.data.source.clone(), redraw)
    }
    fn draw(&mut self, c: &mut Canvas, w: f64, h: f64) {
        view::paint(self, c, w, h)
    }
    fn input(&mut self, event: Input) -> Command {
        self.notice.clear();
        let result = self.dispatch(event);
        self.hits.clear();
        result.unwrap_or_else(|e| {
            self.notice = format!("{e:#}");
            Command::Redraw
        })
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

fn main() -> Result<()> {
    let (launch, options) = Launch::parse::<Options>(sheet::BASE, PRESETS)?;
    let source = if let Some(path) = options.root {
        Source::disk(&path)?
    } else {
        Source::Demo
    };
    let mut app = Files::new(&launch.base, source, launch.desktop)?;
    app.assistant.model = launch.model.clone();
    if options.list {
        app.data.view = View::List;
    }
    if !options.query.is_empty() {
        app.data.selection = None;
        app.data.query = options.query;
    }
    launch.start(app, "Folio Files", Files::patch)
}

#[cfg(test)]
mod tests;
