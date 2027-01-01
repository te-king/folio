//! Files windows, their dialogs and the rows their panels list.
use super::browser;
use super::{FilesDialog, FilesWindow, feed};
use crate::widgets::{icon, tool};
use crate::{
    App,
    state::{Desktop, actions::Action},
    view::{AppView, controls, panels::editor},
};
use folio_files::{action::FilesAction as F, storage::Kind};
use folio_html::Feed;
use maud::{Markup, html};

/// The command that opens a row, its title and its detail.
pub type Row = (Action, String, String);

/// How many entries the feed has, and the first few.
pub fn rows(window: &FilesWindow, source: Feed, limit: usize) -> (usize, Vec<Row>) {
    let files = &window.files;
    let data = files.feed(feed(source), limit);
    let rows = data
        .ids
        .iter()
        .map(|&i| {
            let entry = &files.entries()[i];
            (
                Action::Files(F::Entry(files.id(i))),
                entry.name.clone(),
                entry.size(),
            )
        })
        .collect();
    (data.count, rows)
}

pub fn header(window: &FilesWindow, maximized: bool) -> Markup {
    html! {
        h1{(icon("files")) "Files"}
        (browser::toolbar(&window.files, Action::NewFiles))
        (tool(F::Search,"Search","search",!window.files.query().is_empty()))
        div.controls{(controls(maximized))}
    }
}

pub fn body(s: &Desktop, app: App) -> AppView {
    let w = s.browser(app);
    let highlight = s.panels.get(app).and_then(|l| l.panel.highlight).map(feed);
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
            highlight,
        }),
    }
}

impl FilesDialog {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Search => "Search Files",
            Self::File(_) => "Quick look",
            Self::Names(_) => "Review photo names",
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
                Self::Names(plan)=>{
                    @for row in plan.rows(){
                        @if let Some(to)=&row.to{p{(row.from)" → "strong{(to)}}}
                    }
                    p{"Folio cannot rename files yet. Nothing will change."}
                }
            }
        }
    }
}
