//! Whether Folio watches a program, and exactly what it sees.
use crate::{
    App,
    state::{Desktop, actions::Action},
    widgets::{glyph, icon},
};
use folio_context::{Element, Seen};
use folio_wayland::WindowId;
use maud::{Markup, html};

/// In the title bar of each program. It stands out while Folio watches.
pub fn button(on: bool) -> Markup {
    let title = if on {
        "Folio is watching. Show what it sees"
    } else {
        "Let Folio watch"
    };
    html! {button.tool.watch.watching[on] aria-label=(title) title=(title) data-action=(Action::Context){
        @if on{(glyph("eye","#ffffff")) span{"Watching"}}@else{(icon("eye"))}
    }}
}

/// What the model is doing for this window, or has ready. It sits in the title
/// bar, so it never covers the program.
pub fn suggestion(s: &Desktop, app: App) -> Markup {
    html! {
        @if s.assistant.asking(app){
            button.chip title="Stop" aria-label="Thinking. Stop" data-action=(Action::StopAsking){(icon("spark")) span{"Thinking…"} (icon("close"))}
        }@else if let Some(suggestion)=s.assistant.suggestion(app){
            button.chip.ready title=(suggestion.title) aria-label=(format!("Open {}",suggestion.title)) data-action=(Action::OpenSuggestion){(glyph("spark","#5859a4")) span{(suggestion.title)}}
        }
    }
}

/// Where the model is, as the end of a sentence.
fn place(s: &Desktop) -> String {
    match s.assistant.host() {
        Some(host) => format!("to {host}, over the network"),
        None => "only to the model on this computer".into(),
    }
}
/// What a question takes with it.
pub fn sent(s: &Desktop, app: App) -> String {
    let watched = matches!(app, App::Guest(id) if s.watching.watches(id));
    let what = if watched {
        "Your request, this panel and what Folio sees in the window go"
    } else {
        "Your request and the panel that is open go"
    };
    format!("{what} {}.", place(s))
}

pub fn dialog(s: &Desktop, id: WindowId) -> Markup {
    let program = s.windows.title(App::Guest(id));
    let model = s.assistant.model();
    html! {
        @if s.watching.watches(id){
            p{
                "This is all that Folio keeps of "(program)". It goes when you stop watching or close the program."
                @if model.is_some(){" Changes are sent "(place(s))", to find helpful panels."}
                @else{" It is not sent anywhere."}
            }
            @if let Some(problem)=s.assistant.problem(App::Guest(id)){p.problem{"No suggestion the last time. "(problem)}}
            // The host fills this in, so a change keeps the scroll position.
            div id="seen" tabindex="0" aria-label="What Folio sees"{}
            button.primary data-action=(Action::Watch(false)){"Stop watching"}
        }@else{
            p{"Folio can read the text, fields and buttons in the windows of "(program)", and follow changes. It leaves out password fields, and never types or clicks."}
            p{
                @if let Some(model)=model{"What it reads is sent "(place(s))", and "(model)" may suggest a panel in the title bar."}
                @else{"Nothing is sent anywhere. With a model in the settings, Folio could also suggest panels."}
            }
            button.primary data-action=(Action::Watch(true)){"Start watching"}
        }
    }
}

pub fn list(seen: Option<&Seen>) -> Markup {
    let note = |text: &str| html! {p{(text)}};
    match seen {
        None => note("Looking…"),
        Some(Seen::Nothing) => note("This program does not describe its window to other programs."),
        Some(Seen::Unclear) => note(
            "This program has several windows with the same title. Folio cannot tell which is which.",
        ),
        Some(Seen::Unavailable(reason)) => note(&format!("Folio cannot look. {reason}")),
        Some(Seen::Window(window)) if window.elements.is_empty() => note(
            "This program shares the title of its window, but nothing in it. Browsers and programs built on them may need the option --force-renderer-accessibility.",
        ),
        Some(Seen::Window(window)) => html! {
            @for element in &window.elements {(row(element))}
            @if window.partial{p{"The window holds more than this."}}
        },
    }
}
fn row(element: &Element) -> Markup {
    let states: Vec<_> = element.states.iter().map(|s| s.name()).collect();
    html! {
        div.seen-row style=(format!("padding-left:{}px",element.depth.min(8)*14)){
            small{(element.kind.name())}
            div{
                @if !element.label.is_empty(){strong{(element.label)}}
                @if let Some(value)=&element.value{span{(value)}}
                @if !states.is_empty(){small{(states.join(" · "))}}
            }
        }
    }
}
