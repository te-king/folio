//! Standard HTML controls plus a handful of Folio shell elements. All styling
//! lives in CSS. Only the built-in stylesheet is inserted as raw text.
pub mod context;
pub mod panels;
use crate::{
    App, files,
    programs::Launcher,
    state::{Desktop, Dialog, Modal, Presentation, actions::Action},
    windows::{Content, HANDLES, Rect},
};

use crate::widgets::{dark, icon, mark, tool};
use folio_shell::{Frame, Layout, WindowId};
use maud::{DOCTYPE, Markup, PreEscaped, html};

/// The live host retains this description between updates. Exports serialize
/// exactly the same window templates, including their initial geometry.
pub struct Scene {
    pub blur: bool,
    pub layout: &'static str,
    pub windows: Vec<Window>,
    pub regions: [(&'static str, Markup); 3],
    /// The contents of a list in the open dialog, and the ID of its element.
    /// The host fills it in, so that a change keeps the rest of the dialog.
    pub list: Option<(&'static str, Markup)>,
}

pub struct Window {
    pub frame: Frame,
    pub title: String,
    pub class: &'static str,
    pub header: Markup,
    pub content: Content,
    /// What Folio draws inside a window of its own.
    pub view: Option<AppView>,
    pub panel: Option<panels::PanelView>,
}

pub struct AppView {
    pub rail: Markup,
    pub query: Option<Markup>,
    pub section: crate::files::browser::BrowserView,
}

pub fn page(s: &Desktop) -> String {
    scene(s).document()
}

pub fn frame_style(r: Rect, z: usize) -> String {
    format!(
        "--x:{}px;--y:{}px;--w:{}px;--h:{}px;--z:{};--optional:{}",
        r.x,
        r.y,
        r.width,
        r.height,
        z,
        if r.width < 670 { "none" } else { "flex" }
    )
}

impl Scene {
    pub fn document(&self) -> String {
        html! {(DOCTYPE) html lang="en"{
            head{
                meta charset="utf-8";
                meta name="viewport" content="width=device-width,initial-scale=1";
                title{"Folio"}
                style{(PreEscaped(include_str!("../ui/desktop.css")))}
            }
            body.no-blur[!self.blur]{
                div id="workspace" {
                    main id="windows" class=(self.layout) {
                        @for window in &self.windows { (window.html()) }
                    }
                }
                @for (id,part) in &self.regions {div id=(id){(part)}}
                div id="snap-preview" aria-hidden="true"{}
                div id="switcher" aria-live="polite"{}
            }
        }}
        .into_string()
    }
}

pub fn scene(s: &Desktop) -> Scene {
    if let Some(id) = s.quit_window() {
        return closing(s, id);
    }
    let shell = &s.windows.shell;
    let shown = shell.shown();
    let layout = match (shell.layout(), shown.len()) {
        (Layout::Floating, _) => "floating paired",
        (Layout::Maximized, _) => "expanded",
        (_, 0 | 1) => "single",
        (_, 2) => "paired",
        _ => "paired grid",
    };
    let windows = shown.iter().map(|&key| Window::new(s, key)).collect();
    let error = html! {@if let Some(msg)=&s.error{div.toast role="alert"{(msg) button data-action=(Action::Cancel) aria-label="Dismiss"{(dark("close"))}}}};
    Scene {
        blur: s.blur,
        layout,
        windows,
        regions: [
            ("dock", dock(s)),
            ("overlay", panels::dialog(s)),
            ("notice", error),
        ],
        list: match s.dialog.as_ref().map(|d| (d.owner, &d.kind)) {
            Some((_, Dialog::Programs(launcher))) => Some(("programs", programs(launcher))),
            Some((App::Guest(id), Dialog::Context)) if s.watching.watches(id) => {
                Some(("seen", context::list(s.watching.seen(id))))
            }
            _ => None,
        },
    }
}

/// Show one native window until it closes. The arrangement behind it stays as it
/// was, in case the user cancels.
fn closing(s: &Desktop, id: folio_wayland::WindowId) -> Scene {
    let content = Content::Window(App::Guest(id));
    let shell = &s.windows.shell;
    let title = &s.windows.names[&id];
    let window = Window {
        frame: Frame {
            id: s.windows.lookup(content).expect("open window"),
            bounds: folio_shell::Target::Maximize.preview(shell.area()),
            z: 1,
        },
        title: title.clone(),
        class: "guest active",
        header: html! {h1{(icon(guest_icon(title))) (title)}},
        content,
        view: None,
        panel: None,
    };
    let dock = html! {
        nav.closing style=(dock_style(s)) aria-label="Close Folio" {
            span role="status" {"Waiting for " (title) " to close"}
            button data-action=(Action::Cancel) {"Keep working"}
            button data-action=(Action::QuitNow) {"Quit now"}
        }
    };
    Scene {
        blur: s.blur,
        layout: "expanded",
        windows: vec![window],
        regions: [("dock", dock), ("overlay", html! {}), ("notice", html! {})],
        list: None,
    }
}
fn dock_style(s: &Desktop) -> String {
    let area = s.windows.shell.area();
    format!(
        "height:{}px;margin-bottom:{}px",
        area.dock_height, area.dock_bottom
    )
}

impl Window {
    fn new(s: &Desktop, key: WindowId) -> Self {
        let shell = &s.windows.shell;
        let frame = shell.frame(key).expect("presented window has bounds");
        let active = shell.active() == Some(key);
        let expanded = shell.maximized(key);
        let content = s.windows.content(key);
        let app = content.app();
        let panel = s
            .panels
            .get(app)
            .filter(|_| s.panels.target(app) == content)
            .map(|layer| panels::panel(s, app, layer));
        let (title, _) = label(s, content);
        let title = title.to_owned();
        let (header, view) = match content {
            Content::Window(App::Files(_)) => (
                files::view::header(s, app, expanded),
                Some(files::view::body(s, app)),
            ),
            Content::Window(App::Guest(id)) => (
                html! {h1{(icon(guest_icon(&title))) (title)} (context::suggestion(s,app)) (context::button(s.watching.watches(id))) (controls(expanded))},
                None,
            ),
            Content::Window(App::Desktop) => unreachable!("the desktop has no window"),
            Content::Tool(_) => (
                html! {
                    h1{(icon("spark"))(title)}
                    (tool(Action::Place(Presentation::Popup),"Return to owner","split",false))
                    (tool(Action::Minimize,"Minimize","minimize",false))
                    (tool(Action::Maximize,"Maximize or restore","maximize",expanded))
                    (tool(Action::Dismiss,"Close panel","close",false))
                },
                None,
            ),
        };
        let class = match (content, active) {
            (Content::Tool(_), true) => "generated active",
            (Content::Tool(_), false) => "generated inactive",
            (Content::Window(App::Guest(_)), true) => "guest active",
            (Content::Window(App::Guest(_)), false) => "guest inactive",
            (Content::Window(_), true) => "active",
            (Content::Window(_), false) => "inactive",
        };
        Self {
            frame,
            title,
            class,
            header,
            content,
            view,
            panel,
        }
    }

    pub fn element(&self) -> String {
        self.content.element()
    }

    pub fn html(&self) -> Markup {
        let style = frame_style(self.frame.bounds, self.frame.z);
        let title = &self.title;
        let tool = matches!(self.content, Content::Tool(_)).then_some("true");
        html! {
            folio-window id=(self.element()) class=(self.class) style=(style) aria-label=(title) data-app=(self.content.app().key()) data-panel=[tool] {
                header{(self.header)}
                (handles())
                @if let Content::Window(App::Guest(id))=self.content {
                    folio-surface id=(format!("wayland-{id}")) tabindex="0" role="application" aria-label=(title){}
                }
                @if let Some(body)=&self.view {
                    div.content{
                        aside.rail{(body.rail)}
                        folio-surface aria-label=(title){
                            @if let Some(query)=&body.query{(query)}
                            div.surface-body{
                                (body.section.html())
                                @if let Some(panel)=&self.panel && panel.presentation==Presentation::Inline{(panel.html())}
                            }
                        }
                    }
                }
                @if let Some(panel)=&self.panel && panel.presentation!=Presentation::Inline{(panel.html())}
            }
        }
    }
}

/// The name and icon of a window wherever it is listed.
fn label(s: &Desktop, content: Content) -> (&str, &'static str) {
    match content {
        Content::Tool(app) => (
            s.panels
                .get(app)
                .map_or("Folio panel", |l| l.panel.title.as_str()),
            "spark",
        ),
        Content::Window(app) => {
            let title = s.windows.title(app);
            let icon = match app {
                App::Guest(_) => guest_icon(title),
                _ => "files",
            };
            (title, icon)
        }
    }
}
fn guest_icon(title: &str) -> &'static str {
    match title
        .split(" · ")
        .next()
        .unwrap_or(title)
        .split_whitespace()
        .last()
    {
        Some("Terminal" | "Foot" | "Kitty") => "terminal",
        Some("Image" | "Loupe") => "pictures",
        Some("Mousepad" | "Editor" | "Gedit") => "paper",
        _ => "application",
    }
}
pub fn switcher(state: &Desktop, windows: &[WindowId], selected: usize) -> String {
    let workspace = &state.windows;
    let start = selected
        .saturating_sub(2)
        .min(windows.len().saturating_sub(5));
    html! {
        div.switch-shade {
            div.chooser role="listbox" aria-label="Switch windows" {
                div.switch-heading { "Switch windows" span{(selected+1)" / "(windows.len())} }
                @for (i,&key) in windows.iter().enumerate().skip(start).take(5) {
                    @let window = workspace.content(key);
                    @let (title,glyph)=label(state,window);
                    button.choice.selected[i==selected] role="option" aria-selected=((i==selected).to_string()) data-switch=(i) {
                        (dark(glyph)) span{
                            (title)
                            @if let Content::Window(App::Files(n))=window && n>1 {" · "(n)}
                            @if let Content::Window(App::Guest(id))=window
                                && workspace.names.values().filter(|t|t.as_str()==title).count()>1 {
                                " · "(workspace.names.range(..=id).filter(|(_,t)|t.as_str()==title).count())
                            }
                        }
                        @if workspace.shell.minimized(key){ small{"Minimized"} }
                        @if i==selected { i{} }
                    }
                }
            }
        }
    }.into_string()
}

/// Every row has this height, so the host can scroll to the selected one.
pub const PROGRAM_ROW: usize = 48;
fn programs(launcher: &Launcher) -> Markup {
    html! {
        @for (i,(index,entry)) in launcher.matches().enumerate() {
            button.choice.selected[i==launcher.selected()] role="option" aria-selected=((i==launcher.selected()).to_string())
                style={"height:" (PROGRAM_ROW) "px"} data-action=(Action::Launch(Some(index))) title=(entry.comment) {
                (dark(guest_icon(&entry.name))) span{(entry.name)}
            }
        }
        @if launcher.matches().next().is_none() {
            p{(if launcher.is_empty(){"No programs found"}else{"No matches"})}
        }
    }
}

fn handles() -> Markup {
    html! {
        @for (edge,_) in HANDLES {
            i.grip data-edge=(edge) aria-hidden="true" {}
        }
    }
}

/// The buttons every window has. `close` asks a native program to close.
pub fn controls(maximized: bool) -> Markup {
    html! {
        (tool(Action::Minimize,"Minimize","minimize",false))
        (tool(Action::Maximize,"Maximize or restore","maximize",maximized))
        (tool(Action::Close,"Close","close",false))
    }
}
fn dock(s: &Desktop) -> Markup {
    let additional = s
        .windows
        .recent()
        .filter(|w| !matches!(w, Content::Window(App::FILES)))
        .count();
    html! {nav style=(dock_style(s)) .multiple[additional>1].crowded[additional>2] aria-label="Dock"{
        button.ask data-action=(Action::Ask) {(mark()) "Ask Folio" (dark("down"))}
        i.divider{}
        div.tasks.with-guest[additional>0]{
            button.task aria-label="Programs" title="Programs" data-action=(Action::Programs){(dark("grid"))}
            (task(s,Content::Window(App::FILES),"Files"))
            button.task aria-label="Tile windows" data-action=(Action::Tile){(dark("split"))}
            @for app in s.files.others() {(task(s,Content::Window(app),&app.key()))}
            @for content in s.windows.recent().filter(|w|matches!(w,Content::Tool(_))) {
                (task(s,content,label(s,content).0))
            }
            @for (&id,title) in &s.windows.names {(task(s,Content::Window(App::Guest(id)),title))}
        }
        i.divider{}
        div.status{time{(s.clock)}}
    }}
}
/// Detached panels need `data-panel` so the command reaches them, not their owner.
fn task(s: &Desktop, content: Content, title: &str) -> Markup {
    let app = content.app();
    let tool = matches!(content, Content::Tool(_));
    let (_, glyph) = label(s, content);
    html! {
        button.task.selected[s.windows.active()==Some(content)] data-app=[tool.then(||app.key())] data-panel=[tool.then_some("true")] data-action=(Action::Show(app)) aria-label=(title) title=(title){(dark(glyph))}
    }
}
