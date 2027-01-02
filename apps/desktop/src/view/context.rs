//! Whether Folio watches a program, and exactly what it sees.
use crate::{
    state::actions::Action,
    widgets::{glyph, icon},
};
use folio_context::{Element, Seen};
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

pub fn dialog(program: &str, on: bool) -> Markup {
    html! {
        @if on{
            p{"This is all that Folio keeps of "(program)". It goes when you stop watching or close the program, and is not sent anywhere."}
            // The host fills this in, so a change keeps the scroll position.
            div id="seen" tabindex="0" aria-label="What Folio sees"{}
            button.primary data-action=(Action::Watch(false)){"Stop watching"}
        }@else{
            p{"Folio can read the text, fields and buttons in the windows of "(program)", and follow changes. It leaves out password fields, and never types or clicks."}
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
