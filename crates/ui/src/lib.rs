//! Trusted shared controls and SVG glyphs.
use maud::{Markup, html};
use std::fmt::Display;

pub const BIRD: &str = "M1 3 L10 5 L14 10 L18 7 L24 9 L19 11 L13 18 L6 22 L9 15 Z";
pub fn mark() -> Markup {
    html! {folio-mark id="bird" aria-hidden="true" {svg width="24" height="24" viewBox="0 0 24 24"{path fill="#ff6f5b" d=(BIRD){}}}}
}
pub fn icon(name: &str) -> Markup {
    glyph(name, "#ffffff")
}
pub fn dark(name: &str) -> Markup {
    glyph(name, "#262d50")
}
pub fn glyph(name: &str, color: &str) -> Markup {
    let path = match name {
        "calendar" => "M5 4h14q3 0 3 3v12q0 2-3 2H5q-3 0-3-3V7q0-3 3-3zM2 9h20M7 2v5M17 2v5",
        "week" => "M4 4h16v16H4zM9.3 4v16M14.7 4v16",
        "month" => "M4 5h16v14H4zM4 10h16M4 14h16M9 10v9M15 10v9",
        "files" => "M2 5h8l3 3h9v12H2zM2 11h20",
        "search" => "M18 11a7.5 7.5 0 1 0-15 0a7.5 7.5 0 1 0 15 0M16 16l5 5",
        "prev" => "M15 6l-6 6 6 6",
        "next" => "M9 6l6 6-6 6",
        "down" => "M6 9l6 6 6-6",
        "spark" => "M12 2C13 9 16 11 22 12C16 13 13 15 12 22C11 15 8 13 2 12C8 11 11 9 12 2Z",
        "close" => "M6 6l12 12M6 18L18 6",
        "minimize" => "M5 12h14",
        "maximize" => "M5 5h14v14H5z",
        "grid" => "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z",
        "list" => "M4 5h1M4 12h1M4 19h1M9 5h11M9 12h11M9 19h11",
        "home" => "M2 12L12 3l10 9M5 10v10h5v-6h4v6h5V10",
        "recent" => "M22 12a10 10 0 1 0-20 0a10 10 0 1 0 20 0M12 6v6l4 2",
        "paper" => "M5 2h10l5 5v15H5ZM14 2v6h6",
        "download" => "M12 2v13M6 9l6 6 6-6M3 15v5h18v-5",
        "pictures" => "M3 4h18v16H3zM3 17l6-7 6 7 3-3 3 3M17 8a1 1 0 1 0-2 0a1 1 0 1 0 2 0",
        "archive" => "M2 4h20v5H2zM4 9v11h16V9M9 13h6",
        "check" => "M5 12l5 5L20 6",
        "wifi" => "M2 8Q12 0 22 8M5 12q7-6 14 0M8 16q4-4 8 0M12 20h.1",
        "sound" => "M3 9h4l5-4v14l-5-4H3zM16 8q4 4 0 8M19 5q7 7 0 14",
        "battery" => "M2 6h17v12H2zM22 10v4M5 9h10v6H5zM6 12h8",
        "terminal" => "M3 4h18v16H3zM7 9l3 3-3 3M13 15h4",
        "application" => "M3 4h18v16H3zM3 9h18M6 6.5h1",
        "split" => "M2 5h8v14H2zM14 5h8v14h-8z",
        "plus" => "M4 12h16M12 4v16",
        _ => "",
    };
    html! {svg width="20" height="20" viewBox="0 0 24 24" aria-hidden="true" { path d=(path) stroke=(color) fill="none" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.7" {} }}
}
pub fn tool(cmd: impl Display, title: &str, glyph: &str, active: bool) -> Markup {
    html! {button.tool.selected[active] aria-label=(title) title=(title) data-action=(cmd.to_string()){(icon(glyph))}}
}
pub fn nav(cmd: impl Display, title: &str, glyph: &str, active: bool) -> Markup {
    html! {button.nav.selected[active] aria-pressed=(active.to_string()) data-action=(cmd.to_string()){(icon(glyph)) span{(title)}}}
}

/// The host command that opens the assistant for the current window.
pub const ASK: &str = "ask";
pub fn ask() -> Markup {
    nav(ASK, "Ask Folio", "spark", false)
}

/// Address a command to the session app that rendered the control.
pub fn session_command(command: impl Display) -> String {
    format!("app:{command}")
}

/// Trusted, single-instance apps with session-local state. The host owns
/// window controls, modal input, focus and the lifetime of the instance.
pub trait SessionApp {
    fn view(&self) -> SessionView;
    fn command(&mut self, command: &str) -> anyhow::Result<Option<Editor>>;
    fn submit(&mut self, command: &str, value: &str) -> anyhow::Result<()>;
}
pub struct SessionView {
    pub toolbar: Markup,
    pub rail: Markup,
    /// One section element for the retained DOM.
    pub section: Markup,
}
pub struct Editor {
    pub title: &'static str,
    pub placeholder: &'static str,
    pub initial: String,
    pub submit: &'static str,
}
