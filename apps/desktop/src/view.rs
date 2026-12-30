//! Standard HTML controls plus a handful of Folio shell elements. All styling
//! lives in CSS. Only the built-in stylesheet and host-rendered parts are raw.
mod calendar;
mod files;
mod panels;
use crate::{
    App,
    icons::{self, dark, icon},
    name,
    state::{Desktop, Dialog},
    windows::{Content, HANDLES, Rect},
};
use folio_calendar::{Group, View};
use folio_files::model::{Location, Place, View as FileView};
use folio_shell::{Layout, WindowId};
use maud::{DOCTYPE, Markup, PreEscaped, html};

pub type Parts = [(&'static str, String); 4];
pub fn page(s: &mut Desktop) -> String {
    // Static exports use the same CSS properties the host updates in place.
    let mut geometry = String::new();
    for &id in s.windows.shell.shown() {
        let window = s.windows.content(id);
        if let Some(frame) = s.windows.shell.frame(id) {
            geometry.push_str(&format!(
                "#{}{{{}}}",
                window.element(),
                frame_style(frame.bounds, frame.z)
            ));
        }
    }
    document(&parts(s), &geometry)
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

pub fn document(parts: &Parts, geometry: &str) -> String {
    html! {(DOCTYPE) html lang="en"{
        head{
            meta charset="utf-8";
            meta name="viewport" content="width=device-width,initial-scale=1";
            title{"Folio"}
            style{(PreEscaped(include_str!("../ui/desktop.css"))) (PreEscaped(geometry))}
        }
        body{
            @for (id,part) in parts{div id=(id){(PreEscaped(part))}}
            div id="snap-preview" aria-hidden="true"{}
            div id="switcher" aria-live="polite"{}
        }
    }}
    .into_string()
}
pub fn parts(s: &mut Desktop) -> Parts {
    files::prepare(s);
    let shown = s.windows.shell.shown().to_vec();
    let mode = s.windows.shell.layout();
    let layout = match (mode, shown.len()) {
        (Layout::Floating, _) => "floating paired",
        (Layout::Maximized, _) => "expanded",
        (_, 0 | 1) => "single",
        (_, 2) => "paired",
        _ => "paired grid",
    };
    let desktop = html! {
        main class=(layout) {
            @for key in shown{
                @let maximized = s.windows.shell.maximized(key);
                @match s.windows.content(key){
                    Content::Builtin(app)=>(window(s,app,maximized)),
                    Content::Native(id)=>(embedded(id,&s.windows.names[&id],s.windows.guest()==Some(id),maximized)),
                }
            }
        }
    };
    let error = html! {@if let Some(msg)=&s.error{div.toast role="alert"{(msg) button data-action="cancel" aria-label="Dismiss"{(dark("close"))}}}};
    [
        ("workspace", desktop.into_string()),
        ("dock", dock(s).into_string()),
        ("overlay", panels::dialog(s).into_string()),
        ("notice", error.into_string()),
    ]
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
pub fn switcher(
    workspace: &crate::windows::WindowBindings,
    windows: &[WindowId],
    selected: usize,
) -> String {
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
                        Content::Builtin(App::Calendar)=>("Calendar","calendar"),
                        Content::Builtin(App::Files)=>("Files","files"),
                        Content::Native(id)=>{let title=workspace.names[&id].as_str();(title,guest_icon(title))}
                    };
                    button.choice.selected[i==selected] role="option" aria-selected=((i==selected).to_string()) data-switch=(i) {
                        (dark(glyph)) span{
                            (label)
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

fn embedded(id: folio_wayland::WindowId, title: &str, active: bool, expanded: bool) -> Markup {
    html! {folio-window id=(Content::Native(id).element()) class=(if active{"guest active"}else{"guest inactive"}) aria-label=(title) data-action=(format!("guest-focus:{id}")){
        header{
            h1{(icon(guest_icon(title))) (title)}
            (tool(&format!("guest-hide:{id}"),"Minimize","minimize",false))
            (tool(&format!("guest-zoom:{id}"),"Maximize or restore","maximize",expanded))
            (tool(&format!("guest-close:{id}"),"Ask application to close","close",false))
        }
        (handles())
        folio-surface id=(format!("wayland-{id}")) tabindex="0" role="application" aria-label=(title){}
    }}
}
fn dock(s: &Desktop) -> Markup {
    let active = s.windows.active();
    let area = s.windows.shell.area();
    html! {nav style=(format!("height:{}px;margin-bottom:{}px",area.dock_height,area.dock_bottom)) .multiple[s.windows.names.len()>1].crowded[s.windows.names.len()>2] aria-label="Dock"{
        button.ask data-action="ask" {(icons::mark()) "Ask Folio" (dark("down"))}
        i.divider{}
        div.tasks.with-guest[!s.windows.names.is_empty()]{
            @for (cmd,label,glyph,selected) in [
                ("show:files","Files","files",active==Some(Content::Builtin(App::Files))),
                ("split","Tile windows","split",false),
                ("show:calendar","Calendar","calendar",active==Some(Content::Builtin(App::Calendar)))]{
                button.task.selected[selected] aria-label=(label) data-action=(cmd) {(dark(glyph))}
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
fn window(s: &mut Desktop, app: App, maximized: bool) -> Markup {
    let cal = app == App::Calendar;
    let c = &s.calendar;
    let f = &s.files;
    let query = if cal { &c.query } else { f.query() };
    let title = if cal { "Calendar" } else { "Files" };
    html! {folio-window id=(Content::Builtin(app).element()) class=(if s.windows.active()==Some(Content::Builtin(app)){"active"}else{"inactive"}) aria-label=(title) data-app=(name(app)){
        header{
            h1{(icon(name(app)))(title)}
            @if cal{
                (tool("prev","Previous","prev",false))
                strong.period{(c.date.strftime("%B %Y").to_string())}
                (tool("next","Next","next",false))
                button.today data-action="today"{"Today"}
                div.spacer{}
                button.add data-action="new" aria-label="New event"{"+" span{" Event"}}
            }@else{
                (tool("back","Back","prev",false))
                (tool("forward","Forward","next",false))
                @if let Some(parent)=f.location.parent(){
                    button.parent data-action="parent"{(parent.name())}
                    span.slash{"/"}
                }
                strong.path{(f.location.name())}
                div.spacer{}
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
        (handles())
        div.content{
            aside.rail{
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
            }
            folio-surface aria-label=(title){
                @if !query.is_empty(){button.query data-action="clear"{"Search · "(query)" ×"}}
                div.surface-body{
                    @if cal{(calendar::view(s))}@else{(files::view(s))}
                    @if let Some(layer)=s.layer(app){(panels::panel(s,app,&layer.panel))}
                }
            }
        }
    }}
}
