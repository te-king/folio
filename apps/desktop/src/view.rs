//! Standard HTML controls plus a handful of Folio shell elements. All styling
//! lives in CSS. Only the built-in stylesheet is inserted as raw text.
mod calendar;
mod files;
mod panels;
use crate::{
    App,
    icons::{self, dark, icon},
    name,
    state::{Desktop, Dialog, Presentation},
    windows::{Content, HANDLES, Rect},
};
use folio_calendar::{Group, View};
use folio_files::model::{Location, Place, View as FileView};
use folio_shell::{Frame, Layout, WindowId};
use maud::{DOCTYPE, Markup, PreEscaped, Render, html};
use std::borrow::Cow;

/// The live host retains this description between updates. Exports serialize
/// exactly the same window templates, including their initial geometry.
pub struct Scene {
    pub layout: &'static str,
    pub windows: Vec<Window>,
    pub regions: [(&'static str, Markup); 3],
}

pub struct Window {
    pub frame: Frame,
    pub title: String,
    pub class: &'static str,
    pub header: Markup,
    pub surface: Surface,
    pub panel: Option<panels::PanelView>,
}

pub enum Surface {
    Builtin(App, Box<AppView>),
    Native(folio_wayland::WindowId),
    Tool(App),
}

pub struct AppView {
    pub rail: Markup,
    pub query: Option<Markup>,
    pub section: Section,
}

pub enum Section {
    Calendar(Markup),
    Files(files::BrowserView),
}

impl Render for Section {
    fn render_to(&self, buffer: &mut String) {
        match self {
            Section::Calendar(calendar) => calendar.render_to(buffer),
            Section::Files(files) => files.render_to(buffer),
        }
    }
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
            body{
                div id="workspace" {
                    main id="windows" class=(self.layout) {
                        @for window in &self.windows { (window) }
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
    let shell = &s.windows.shell;
    // Keep the shell's focus history, placement and minimized state intact.
    // Only this native surface may receive input while it negotiates close.
    if let Some((key, id)) = s.quit_window() {
        let title = &s.windows.names[&id];
        let window = Window {
            frame: Frame {
                id: key,
                bounds: crate::windows::Target::Maximize.preview(shell.area()),
                z: 1,
            },
            title: title.clone(),
            class: "guest active",
            header: guest_title(title),
            surface: Surface::Native(id),
            panel: None,
        };
        let dock = html! {
            nav.closing style=(dock_style(s)) aria-label="Quit Folio" {
                span role="status" {"Waiting for " (title)}
                button data-action="cancel" {"Cancel quit"}
            }
        };
        return Scene {
            layout: "expanded",
            windows: vec![window],
            regions: [("dock", dock), ("overlay", html! {}), ("notice", html! {})],
        };
    }
    let shown = shell.shown();
    let layout = match (shell.layout(), shown.len()) {
        (Layout::Floating, _) => "floating paired",
        (Layout::Maximized, _) => "expanded",
        (_, 0 | 1) => "single",
        (_, 2) => "paired",
        _ => "paired grid",
    };
    let windows = shown.iter().map(|&key| Window::new(s, key)).collect();
    let error = html! {@if let Some(msg)=&s.error{div.toast role="alert"{(msg) button data-action="dismiss-error" aria-label="Dismiss"{(dark("close"))}}}};
    Scene {
        layout,
        windows,
        regions: [
            ("dock", dock(s)),
            ("overlay", panels::dialog(s)),
            ("notice", error),
        ],
    }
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
            .layer(app)
            .filter(|_| s.panel_target(app) == content)
            .map(|layer| panels::panel(s, app, layer));
        match content {
            Content::Tool(app) => {
                let title = s.layer(app).expect("tool owner").panel.title.clone();
                let header = html! {
                    h1{(icon("spark"))(title)}
                    @if app!=App::Local{(tool("popup","Return to owner","split",false))}
                    (tool("tool-hide","Minimize","minimize",false))
                    (tool("tool-zoom","Maximize or restore","maximize",expanded))
                    (tool("tool-close","Close panel","close",false))
                };
                Self {
                    frame,
                    title,
                    header,
                    class: if active {
                        "generated active"
                    } else {
                        "generated inactive"
                    },
                    surface: Surface::Tool(app),
                    panel,
                }
            }
            Content::Builtin(app) => {
                let title = builtin_title(app);
                Self {
                    frame,
                    title: title.into(),
                    class: if active { "active" } else { "inactive" },
                    header: header(s, app, title, expanded),
                    panel,
                    surface: Surface::Builtin(app, Box::new(app_view(s, app))),
                }
            }
            Content::Native(id) => {
                let title = &s.windows.names[&id];
                Self {
                    frame,
                    title: title.clone(),
                    class: if active {
                        "guest active"
                    } else {
                        "guest inactive"
                    },
                    header: guest_header(id, title, expanded),
                    panel,
                    surface: Surface::Native(id),
                }
            }
        }
    }

    pub fn element(&self) -> String {
        match self.surface {
            Surface::Native(id) => Content::Native(id),
            Surface::Tool(app) => Content::Tool(app),
            Surface::Builtin(app, _) => Content::Builtin(app),
        }
        .element()
    }
}

impl Render for Window {
    fn render(&self) -> Markup {
        let style = frame_style(self.frame.bounds, self.frame.z);
        let title = &self.title;
        let (app, action) = match self.surface {
            Surface::Native(id) => (None, Some(format!("guest-focus:{id}"))),
            Surface::Builtin(app, _) | Surface::Tool(app) => (Some(app.key()), None),
        };
        html! {
            folio-window id=(self.element()) class=(self.class) style=(style) aria-label=(title) data-action=[action] data-app=[app] data-panel=[matches!(self.surface,Surface::Tool(_)).then_some("true")] {
                header{(self.header)}
                (handles())
                @match &self.surface {
                    Surface::Tool(_)=>{},
                    Surface::Native(id) => folio-surface id=(format!("wayland-{id}")) tabindex="0" role="application" aria-label=(title){},
                    Surface::Builtin(_,body) => div.content{
                        aside.rail{(body.rail)}
                        folio-surface aria-label=(title){
                            @if let Some(query)=&body.query{(query)}
                            div.surface-body{
                                (body.section)
                                @if let Some(panel)=&self.panel && panel.presentation==Presentation::Inline{(panel)}
                            }
                        }
                    }
                }
                @if let Some(panel)=&self.panel && panel.presentation!=Presentation::Inline{(panel)}
            }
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
fn builtin_title(app: App) -> &'static str {
    match app {
        App::Calendar => "Calendar",
        App::Files | App::FilesWindow(_) => "Files",
        App::Guest(_) | App::Local => unreachable!("not built in"),
    }
}

fn builtin_label(app: App) -> Cow<'static, str> {
    let title = builtin_title(app);
    match app {
        App::FilesWindow(n) => format!("{title} · {n}").into(),
        _ => title.into(),
    }
}

fn window_label(state: &Desktop, window: Content) -> (Cow<'_, str>, &'static str) {
    match window {
        Content::Tool(app) => (
            state
                .layer(app)
                .map_or("Folio panel", |l| l.panel.title.as_str())
                .into(),
            "spark",
        ),
        Content::Builtin(app) => (builtin_label(app), name(app)),
        Content::Native(id) => {
            let names = &state.windows.names;
            let title = &names[&id];
            let glyph = guest_icon(title);
            if names.values().filter(|t| *t == title).nth(1).is_some() {
                let rank = names.range(..=id).filter(|(_, t)| *t == title).count();
                (format!("{title} · {rank}").into(), glyph)
            } else {
                (title.as_str().into(), glyph)
            }
        }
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
                    @let (label,glyph) = window_label(state,workspace.content(key));
                    button.choice.selected[i==selected] role="option" aria-selected=((i==selected).to_string()) data-switch=(i) {
                        (dark(glyph)) span{(label.as_ref())}
                        @if workspace.shell.minimized(key){ small{"Minimized"} }
                        @if i==selected { i{} }
                    }
                }
            }
        }
    }.into_string()
}

fn handles() -> Markup {
    html! {
        @for (edge,_) in HANDLES {
            i.grip data-edge=(edge) aria-hidden="true" {}
        }
    }
}

fn guest_title(title: &str) -> Markup {
    html! {h1{(icon(guest_icon(title))) (title)}}
}

fn guest_header(id: folio_wayland::WindowId, title: &str, expanded: bool) -> Markup {
    html! {
        (guest_title(title))
        (tool(&format!("guest-hide:{id}"),"Minimize","minimize",false))
        (tool(&format!("guest-zoom:{id}"),"Maximize or restore","maximize",expanded))
        (tool(&format!("guest-close:{id}"),"Ask application to close","close",false))
    }
}
fn dock_style(s: &Desktop) -> String {
    let area = s.windows.shell.area();
    format!(
        "height:{}px;margin-bottom:{}px",
        area.dock_height, area.dock_bottom
    )
}

fn dock(s: &Desktop) -> Markup {
    let active = s.windows.active();
    let compact = s.windows.shell.layout() == Layout::Compact;
    let additional = s
        .windows
        .recent()
        .filter(|w| !matches!(w, Content::Builtin(app) if app.has_launcher()))
        .count();
    html! {nav style=(dock_style(s)) .multiple[additional>1].crowded[additional>2] aria-label="Dock"{
        button.ask data-action="ask" {(icons::mark()) "Ask Folio" (dark("down"))}
        i.divider{}
        @if compact {
            button.window-list data-action="windows" aria-label="Windows" aria-haspopup="dialog" title="Windows"{(dark("windows"))}
        }
        div.tasks.with-guest[additional>0]{
            @for (cmd,label,glyph,selected) in [
                Some(("show:files","Files","files",active==Some(Content::Builtin(App::Files)))),
                (!compact).then_some(("split","Tile windows","split",false)),
                Some(("show:calendar","Calendar","calendar",active==Some(Content::Builtin(App::Calendar))))].into_iter().flatten(){
                button.task.selected[selected] aria-label=(label) data-action=(cmd) {(dark(glyph))}
            }
            @for &app in s.browsers.keys().filter(|app|matches!(app,App::FilesWindow(_))) {
                button.task.selected[active==Some(Content::Builtin(app))] data-action=(format!("show:{}",app.key())) aria-label=(app.key()) title=(app.key()){(dark("files"))}
            }
            @for app in s.windows.recent().filter_map(|w|if let Content::Tool(app)=w{Some(app)}else{None}) {
                @if let Some(layer)=s.layer(app) {
                    button.task.selected[active==Some(Content::Tool(app))] data-app=(app.key()) data-action="tool-show" aria-label=(layer.panel.title) title=(layer.panel.title){(dark("spark"))}
                }
            }
            @for (&id,title) in &s.windows.names {
                button.task.selected[s.windows.guest()==Some(id)] data-action=(format!("guest-show:{id}")) aria-label=(title) title=(title){(dark(guest_icon(title)))}
            }
        }
        i.divider{}
        div.status aria-label="System status" {(dark("wifi"))(dark("sound"))(dark("battery"))time{(s.calendar.today.strftime("%a").to_string())" 9:41"}}
    }}
}
fn tool(cmd: &str, title: &str, glyph: &str, active: bool) -> Markup {
    html! {button.tool.selected[active] aria-label=(title) title=(title) data-action=(cmd){(icon(glyph))}}
}
fn nav(cmd: &str, title: &str, glyph: &str, active: bool) -> Markup {
    html! {button.nav.selected[active] aria-pressed=(active.to_string()) data-action=(cmd){(icon(glyph)) span{(title)}}}
}
fn header(s: &Desktop, app: App, title: &str, maximized: bool) -> Markup {
    let cal = app == App::Calendar;
    let c = &s.calendar;
    let query = if cal {
        &c.query
    } else {
        s.browser(app).files.query()
    };
    html! {
        h1{(icon(name(app)))(title)}
        @if cal{
            (tool("prev","Previous","prev",false))
            strong.period{(c.date.strftime("%B %Y").to_string())}
            (tool("next","Next","next",false))
            button.today data-action="today"{"Today"}
            div.spacer{}
            button.add data-action="new" aria-label="New event"{"+" span{" Event"}}
        }@else{
            @let f=&s.browser(app).files;
            (tool("back","Back","prev",false))
            (tool("forward","Forward","next",false))
            @if let Some(parent)=f.location.parent(){
                button.parent data-action="parent"{(parent.name())}
                span.slash{"/"}
            }
            strong.path{(f.location.name())}
            div.spacer{}
            (tool("new-files","New Files window","plus",false))
            (tool("grid","Grid","grid",f.view==FileView::Grid))
            (tool("list","List","list",f.view==FileView::List))
        }
        (tool("search","Search","search",!query.is_empty()))
        div.controls{
            (tool("minimize","Minimize","minimize",false))
            (tool("maximize","Maximize or restore","maximize",maximized))
            (tool("close","Close","close",false))
        }
    }
}

fn app_view(s: &Desktop, app: App) -> AppView {
    let cal = app == App::Calendar;
    let c = &s.calendar;
    let query = if cal {
        &c.query
    } else {
        s.browser(app).files.query()
    };
    let rail = html! {
        @if cal{
            (nav("day","Day","calendar",c.view==View::Day))
            (nav("week","Week","week",c.view==View::Week))
            (nav("month","Month","month",c.view==View::Month))
            h3{"Calendars"}
            @for (i,g) in Group::ALL.iter().enumerate(){
                button.group aria-label=(g.name()) aria-pressed=(c.visible[i].to_string()) data-action=(format!("group:{i}")){
                    i class=(format!("check group-{i}")){@if c.visible[i]{(icon("check"))}}
                    span{(g.name())}
                }
            }
        }@else{
            @let f=&s.browser(app).files;
            @for (i,(place,glyph)) in [(Place::Recents,"recent"),(Place::Home,"home"),(Place::Documents,"paper"),(Place::Downloads,"download")].iter().enumerate(){
                @if let Some(loc)=f.place(*place){(nav(&format!("place:{i}"),&loc.name(),glyph,f.location==loc))}
            }
            @if !f.pins.is_empty(){h3{"Pinned"}}
            @for (i,loc) in f.pins.iter().enumerate(){
                @let selected=matches!((loc,&f.location),(Location::Dir(p),Location::Dir(d)) if d.starts_with(p));
                @let glyph=match loc.name().as_str(){"Pictures"=>"pictures","Archive"=>"archive",_=>"files"};
                (nav(&format!("pin:{i}"),&loc.name(),glyph,selected))
            }
        }
        div.spacer{}
        @if cal{(nav("focus","Focus time","spark",s.layer(app).is_some()))}
        @else{(nav("ask","Ask Folio","spark",false))}
    };
    AppView {
        rail,
        query: (!query.is_empty())
            .then(|| html! {button.query data-action="clear"{"Search · "(query)" ×"}}),
        section: if cal {
            Section::Calendar(calendar::view(s))
        } else {
            Section::Files(files::view(s, app))
        },
    }
}
