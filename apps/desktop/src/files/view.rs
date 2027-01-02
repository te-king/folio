//! Files windows and their dialogs.
use super::browser;
use super::{FilesDialog, FilesWindow};
use crate::widgets::{icon, tool};
use crate::{
    App,
    state::{Desktop, actions::Action},
    view::{AppView, context, controls, panels::editor},
};
use folio_files::{action::FilesAction as F, storage::Kind};
use maud::{Markup, html};

pub fn header(s: &Desktop, app: App, maximized: bool) -> Markup {
    let window = s.browser(app);
    html! {
        h1{(icon("files")) "Files"}
        (browser::toolbar(&window.files, Action::NewFiles))
        (context::suggestion(s, app))
        (tool(F::Search,"Search","search",!window.files.query().is_empty()))
        div.controls{(controls(maximized))}
    }
}

pub fn body(s: &Desktop, app: App) -> AppView {
    let w = s.browser(app);
    let query = w.files.query();
    AppView {
        rail: browser::rail(&w.files),
        query: (!query.is_empty())
            .then(|| html! {button.query data-action=(F::Clear){"Search · "(query)" ×"}}),
        section: browser::view(browser::Page {
            files: &w.files,
            previews: &w.previews,
            ids: w.visible_ids(),
            page: w.page,
            page_size: w.page_size(),
            busy: w.reads.busy(),
        }),
    }
}

impl FilesDialog {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Search => "Search Files",
            Self::File(_) => "Quick look",
        }
    }
    pub fn html(&self, window: &FilesWindow) -> Markup {
        html! {
            @match self{
                Self::Search=>{(editor(window.files.query(),"Contains…",F::Filter,"Search"))}
                Self::File(id)=>@if let Some(e)=window.files.entry(*id){
                    h2{(e.name)}
                    p{(e.kind.label())" · "(e.size())" · "(e.date())}
                    @if e.kind==Kind::Image && let Some(src)=window.previews.get(&e.path){img src=(src.as_ref()) alt=(e.name);}
                    @if let Some(body)=window.preview_text(*id){pre{(body)}}@else if e.kind==Kind::Text{p{(if window.reads.busy(){"Loading…"}else{"Preview unavailable"})}}
                }
            }
        }
    }
}
