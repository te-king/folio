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
};
use folio_calendar::{Group, View};
use folio_files::model::{Location, Place, View as FileView};
use maud::{DOCTYPE, Markup, PreEscaped, html};

pub type Parts = [(&'static str, String); 4];
pub fn page(s: &mut Desktop) -> String {
    document(&parts(s))
}
pub fn document(parts: &Parts) -> String {
    html! {(DOCTYPE) html lang="en"{
        head{
            meta charset="utf-8";
            meta name="viewport" content="width=device-width,initial-scale=1";
            title{"Folio"}
            style{(PreEscaped(include_str!("../ui/desktop.css")))}
        }
        body{@for (id,part) in parts{div id=(id){(PreEscaped(part))}}}
    }}
    .into_string()
}
pub fn parts(s: &mut Desktop) -> Parts {
    files::prepare(s);
    let desktop = html! {
        main class=(format!("{} {}",if s.split{"paired"}else{"single"},if s.expanded{"expanded"}else{""})) {
            @if !s.minimized{
                @if s.guest.as_ref().is_some_and(|g|g.visible){
                    @if s.split{(window(s,s.active))}
                    @if let Some(guest)=&s.guest{(embedded(&guest.title,guest.active,s.expanded))}
                }@else{
                    @for app in [App::Calendar,App::Files] {
                        @if s.split || app==s.active{(window(s,app))}
                    }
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
fn embedded(title: &str, active: bool, expanded: bool) -> Markup {
    html! {folio-window class=(if active{"guest active"}else{"guest inactive"}) aria-label=(title){
        header {
            h1{(icon("application")) (title)}
            (tool("guest-hide","Minimize","minimize",false))
            (tool("guest-zoom","Maximize or restore","maximize",expanded))
            (tool("guest-close","Ask application to close","close",false))
        }
        folio-surface id="wayland" tabindex="0" role="application" aria-label=(title){}
    }}
}
fn dock(s: &Desktop) -> Markup {
    html! {nav aria-label="Dock"{
        button.ask data-action="ask" {(icons::mark()) "Ask Folio" (dark("down"))}
        i.divider{}
        div.tasks class=[s.guest.as_ref().map(|_|"with-guest")]{
            @for (cmd,label,glyph,active) in [
                ("show:files","Files","files",s.active==App::Files),
                ("split","Both windows","split",false),
                ("show:calendar","Calendar","calendar",s.active==App::Calendar)]{
                button.task.selected[active && !s.minimized && !s.guest_active()] aria-label=(label) data-action=(cmd) {(dark(glyph))}
            }
            @if let Some(guest)=&s.guest {
                button.task.selected[s.guest_active()] data-action="guest-show" aria-label=(guest.title) title=(guest.title){(dark("application"))}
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
fn window(s: &mut Desktop, app: App) -> Markup {
    let cal = app == App::Calendar;
    let c = &s.calendar;
    let f = &s.files;
    let query = if cal { &c.query } else { f.query() };
    let title = if cal { "Calendar" } else { "Files" };
    html! {folio-window class=(if s.active==app && !s.guest_active(){"active"}else{"inactive"}) aria-label=(title) data-app=(name(app)){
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
                (tool("maximize","Maximize or restore","maximize",s.expanded))
                (tool("close","Close","close",false))
            }
        }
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
