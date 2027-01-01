//! Standard HTML controls plus a handful of Folio shell elements. All styling
//! lives in CSS. Only the built-in stylesheet is inserted as raw text.
use folio_calendar::ui as calendar;
use folio_files::ui as files;
mod panels;
use crate::{
    App,
    state::{Desktop, Dialog, Presentation, actions::Action},
    windows::{Content, HANDLES, Rect},
};

use folio_shell::{Frame, Layout, WindowId};
use folio_ui::{dark, icon, mark, tool};
use maud::{DOCTYPE, Markup, PreEscaped, html};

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
    Markup(Markup),
    Files(files::BrowserView),
}

impl Section {
    pub fn html(&self) -> Markup {
        match self {
            Section::Markup(calendar) => calendar.clone(),
            Section::Files(files) => files.html(),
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
        let app = match content {
            Content::Builtin(a) | Content::Tool(a) => a,
            Content::Native(id) => App::Guest(id),
        };
        let panel = s
            .layer(app)
            .filter(|_| s.panel_target(app) == content)
            .map(|layer| panels::panel(s, app, layer));
        match content {
            Content::Tool(app) => {
                let title = s.layer(app).expect("tool owner").panel.title.clone();
                let header = html! {
                    h1{(icon("spark"))(title)}
                    @if app!=App::Local{(tool(Action::Place(Presentation::Popup),"Return to owner","split",false))}
                    (tool(Action::ToolHide,"Minimize","minimize",false))
                    (tool(Action::ToolZoom,"Maximize or restore","maximize",expanded))
                    (tool(Action::Dismiss,"Close panel","close",false))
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
                let (desc, handler) = app.registration().expect("registered built-in");
                let body = (handler.view)(s, app);
                let title = desc.title;
                Self {
                    frame,
                    title: title.into(),
                    class: if active { "active" } else { "inactive" },
                    header: header(desc, &body, expanded),
                    panel,
                    surface: Surface::Builtin(app, Box::new(body.into())),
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

    pub fn html(&self) -> Markup {
        let style = frame_style(self.frame.bounds, self.frame.z);
        let title = &self.title;
        let (app, action) = match self.surface {
            Surface::Native(id) => (None, Some(Action::GuestFocus(id))),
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
                    @let (label,glyph)=match window {
                        Content::Tool(app)=>(state.layer(app).map_or("Folio panel",|l|l.panel.title.as_str()),"spark"),
                        Content::Builtin(app)=>{let (d,_)=app.registration().expect("registered built-in");(d.title,d.icon)}
                        Content::Native(id)=>{let title=workspace.names[&id].as_str();(title,guest_icon(title))}
                    };
                    button.choice.selected[i==selected] role="option" aria-selected=((i==selected).to_string()) data-switch=(i) {
                        (dark(glyph)) span{
                            (label)
                            @if let Content::Builtin(app)=window && let Some(n)=app.extra_slot() {" · "(n)}
                            @if let Content::Native(id)=window
                                && workspace.names.values().filter(|t|t.as_str()==label).count()>1 {
                                " · "(workspace.names.range(..=id).filter(|(_,t)|t.as_str()==label).count())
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

fn handles() -> Markup {
    html! {
        @for (edge,_) in HANDLES {
            i.grip data-edge=(edge) aria-hidden="true" {}
        }
    }
}

fn guest_header(id: folio_wayland::WindowId, title: &str, expanded: bool) -> Markup {
    html! {
        h1{(icon(guest_icon(title))) (title)}
        (tool(Action::GuestHide(id),"Minimize","minimize",false))
        (tool(Action::GuestZoom(id),"Maximize or restore","maximize",expanded))
        (tool(Action::GuestClose(id),"Ask application to close","close",false))
    }
}
fn dock(s: &Desktop) -> Markup {
    let active = s.windows.active();
    let area = s.windows.shell.area();
    let apps = crate::applications::APPS.iter().filter_map(|(desc, h)| {
        let app = App::Builtin(folio_app::InstanceId::primary(desc.id));
        (h.create.is_none() || s.sessions.contains_key(&app)).then_some((app, desc))
    });
    let additional = s
        .windows
        .recent()
        .filter(|w| !matches!(w, Content::Builtin(App::CALENDAR | App::FILES)))
        .count();
    html! {nav style=(format!("height:{}px;margin-bottom:{}px",area.dock_height,area.dock_bottom)) .multiple[additional>1].crowded[additional>2] aria-label="Dock"{
        button.ask data-action=(Action::Ask) {(mark()) "Ask Folio" (dark("down"))}
        i.divider{}
        div.tasks.with-guest[additional>0]{
            @for (index,(app,desc)) in apps.enumerate(){
                @if index==1{button.task aria-label="Tile windows" data-action=(Action::Tile){(dark("split"))}}
                button.task.selected[active==Some(Content::Builtin(app))] aria-label=(desc.title) data-action=(Action::Show(app)) {(dark(desc.icon))}
            }
            @for &app in s.browsers.keys().filter(|app|app.extra_slot().is_some()) {
                button.task.selected[active==Some(Content::Builtin(app))] data-action=(Action::Show(app)) aria-label=(app.key()) title=(app.key()){(dark("files"))}
            }
            @for app in s.windows.recent().filter_map(|w|if let Content::Tool(app)=w{Some(app)}else{None}) {
                @if let Some(layer)=s.layer(app) {
                    button.task.selected[active==Some(Content::Tool(app))] data-app=(app.key()) data-action=(Action::ToolShow) aria-label=(layer.panel.title) title=(layer.panel.title){(dark("spark"))}
                }
            }
            @for (&id,title) in &s.windows.names {
                button.task.selected[s.windows.guest()==Some(id)] data-action=(Action::GuestShow(id)) aria-label=(title) title=(title){(dark(guest_icon(title)))}
            }
        }
        i.divider{}
        div.status aria-label="System status" {(dark("wifi"))(dark("sound"))(dark("battery"))time{(s.calendar.today.strftime("%a").to_string())" 9:41"}}
    }}
}

pub struct Body {
    pub toolbar: Markup,
    pub search: Option<String>,
    pub rail: Markup,
    pub section: Section,
}
pub fn calendar(s: &Desktop, app: App) -> Body {
    let layer = s.layer(app);
    let c = &s.calendar;
    Body {
        toolbar: calendar::toolbar(c),
        search: Some(c.query.clone()),
        rail: calendar::rail(c, layer.is_some()),
        section: Section::Markup(calendar::view(
            c,
            layer.is_some_and(|l| l.panel.highlight == Some(folio_html::Feed::Gaps)),
        )),
    }
}
pub fn files(s: &Desktop, app: App) -> Body {
    let c = s.browser(app);
    let highlight = match s.layer(app).and_then(|l| l.panel.highlight) {
        Some(folio_html::Feed::Files(feed)) => Some(crate::state::file_feed(feed)),
        _ => None,
    };
    Body {
        toolbar: files::toolbar(&c.files, Action::NewFiles),
        search: Some(c.files.query().to_owned()),
        rail: files::rail(&c.files),
        section: Section::Files(files::view(files::Page {
            files: &c.files,
            previews: &c.previews,
            ids: c.visible_ids(),
            page: c.page,
            page_size: c.page_size(),
            busy: c.reads.busy(),
            highlight,
        })),
    }
}
fn header(desc: &folio_app::Descriptor, body: &Body, maximized: bool) -> Markup {
    html! {
    h1{(icon(desc.icon))(desc.title)}
    (body.toolbar)
    @if let Some(query)=&body.search{(tool(Action::Search,"Search","search",!query.is_empty()))}
    div.controls{
    (tool(Action::Minimize,"Minimize","minimize",false))
    (tool(Action::Maximize,"Maximize or restore","maximize",maximized))
    (tool(Action::Close,"Close","close",false))
    }
    }
}
impl From<Body> for AppView {
    fn from(body: Body) -> Self {
        AppView {
            rail: body.rail,
            section: body.section,
            query: body.search.filter(|q| !q.is_empty()).map(
                |query| html! {button.query data-action=(Action::Clear){"Search · "(query)" ×"}},
            ),
        }
    }
}
