use super::*;
use folio_files::storage::Kind;
use folio_html::{Block, Feed};
fn rows(s: &Desktop, app: App, feed: Feed, limit: usize) -> (usize, Vec<(String, String, String)>) {
    let c = &s.calendar;
    match feed {
        Feed::Gaps => {
            let gaps = c.gaps();
            (
                gaps.len(),
                gaps.into_iter()
                    .take(limit)
                    .map(|g| {
                        (
                            format!("gap:{}", g.key()),
                            g.date.strftime("%a, %b %-d").to_string(),
                            g.label(),
                        )
                    })
                    .collect(),
            )
        }
        Feed::Events => {
            let dates = c.days();
            let mut entries = c
                .visible_events()
                .filter(|e| dates.contains(&e.slot.date) && c.matches(e))
                .collect::<Vec<_>>();
            entries.sort_by_key(|e| (e.slot.date, e.slot.hour));
            (
                entries.len(),
                entries
                    .into_iter()
                    .take(limit)
                    .map(|e| {
                        (
                            format!("event:{}", e.id.0),
                            e.title.clone(),
                            format!("{} · {}", e.slot.date.strftime("%a"), e.slot.label()),
                        )
                    })
                    .collect(),
            )
        }
        Feed::Files(feed) => {
            let data = s
                .browser(app)
                .files
                .feed(crate::state::file_feed(feed), limit);
            (
                data.count,
                data.ids
                    .iter()
                    .map(|&i| {
                        let entry = &s.browser(app).files.entries()[i];
                        (
                            files::cmd(s.browser(app).files.id(i)),
                            entry.name.clone(),
                            entry.size(),
                        )
                    })
                    .collect(),
            )
        }
    }
}

#[derive(PartialEq)]
pub struct PanelView {
    pub title: String,
    pub blocks: Vec<PanelBlock>,
}

/// Resolved data for the small, validated panel grammar. Escaping happens
/// when a new block actually needs HTML.
#[derive(PartialEq)]
pub enum PanelBlock {
    Heading(String),
    Paragraph(String),
    Count(usize, String),
    List(Vec<(String, String, String)>),
    Form {
        app: App,
        draft: bool,
        value: String,
        placeholder: String,
        submit: String,
    },
}

impl PanelBlock {
    pub fn html(&self) -> Markup {
        match self {
            Self::Heading(title) => html! {
                div.heading{strong{(title)} button data-action="dismiss" aria-label="Dismiss panel"{(dark("close"))}}
            },
            Self::Paragraph(text) => html! {p{(text)}},
            Self::Count(count, label) => html! {output{(count)"  "(label)}},
            Self::List(items) => html! {ol{
                @if items.is_empty(){li{"No results"}}
                @for (cmd,title,info) in items{
                    li{button data-action=(cmd){strong{(title)} small{(info)}}}
                }
            }},
            Self::Form {
                app,
                draft,
                value,
                placeholder,
                submit,
            } => {
                let (field, action, key) = if *draft {
                    ("calendar-title".into(), "review", "title")
                } else {
                    (format!("{}-query", app.key()), "filter", "query")
                };
                html! {form{
                    input value=(value) id=(field) name=(key) data-field=(field) data-enter=(action) required[*draft] aria-label=(placeholder) placeholder=(placeholder);
                    button.primary type="button" data-action=(action) data-field=(field){(submit)}
                }}
            }
        }
    }
}

impl PanelView {
    pub fn html(&self) -> Markup {
        html! {aside.panel aria-label=(self.title){
            @for block in &self.blocks { (block.html()) }
        }}
    }
}

pub(super) fn panel(s: &Desktop, app: App, layer: &crate::state::Layer) -> PanelView {
    let p = &layer.panel;
    let mut blocks = vec![PanelBlock::Heading(p.title.clone())];
    for block in &p.blocks {
        blocks.push(match block {
            Block::Paragraph(text) => PanelBlock::Paragraph(text.clone()),
            Block::Count(feed, label) => PanelBlock::Count(rows(s, app, *feed, 0).0, label.clone()),
            Block::List(feed, n) => PanelBlock::List(rows(s, app, *feed, *n).1),
            Block::Draft {
                placeholder,
                submit,
            }
            | Block::Filter {
                placeholder,
                submit,
            } => {
                let draft = matches!(block, Block::Draft { .. });
                let default = match (draft, app) {
                    (true, _) => "",
                    (_, App::Calendar) => &s.calendar.query,
                    (_, App::Files | App::FilesWindow(_)) => s.browser(app).files.query(),
                };
                PanelBlock::Form {
                    app,
                    draft,
                    value: layer.draft.as_deref().unwrap_or(default).to_owned(),
                    placeholder: placeholder.clone(),
                    submit: submit.clone(),
                }
            }
        });
    }
    PanelView {
        title: p.title.clone(),
        blocks,
    }
}

impl Scene {
    /// Blitz already applied this edit. Do not reparse the user's own input
    /// when the next model, frame or preview update arrives.
    pub fn record_edit(&mut self, app: App, text: &str) {
        for window in &mut self.windows {
            if let Surface::Builtin(owner, body) = &mut window.surface
                && *owner == app
                && let Some(panel) = &mut body.panel
            {
                for block in &mut panel.blocks {
                    if let PanelBlock::Form { value, .. } = block {
                        text.clone_into(value);
                        return;
                    }
                }
            }
        }
    }
}

fn editor(value: &str, placeholder: &str, cmd: &str, text: &str) -> Markup {
    html! {input id="editor" data-enter=(cmd) value=(value) aria-label=(placeholder) placeholder=(placeholder);
    button.primary data-action=(cmd){(text)}}
}
pub(super) fn dialog(s: &Desktop) -> Markup {
    let Some(dialog) = &s.dialog else {
        return html! {};
    };
    let cal = s.context == App::Calendar;
    html! {div.scrim{
        section.modal role="dialog" aria-modal="true"{
            div.heading{
                strong{
                    @match dialog{
                        Dialog::Ask=>{"Ask Folio"}
                        Dialog::Search=>{"Search " (if cal{"Calendar"}else{"Files"})}
                        Dialog::Draft(..)=>{"New event"}
                        Dialog::Event(_)=>{"Event details"}
                        Dialog::File(_)=>{"Quick look"}
                        Dialog::Review(_,_)=>{"Review suggestion"}
                    }
                }
                button data-action="cancel" aria-label="Cancel"{(dark("close"))}
            }
            @match dialog{
                Dialog::Ask=>{
                    p{"For " (if cal{"Calendar"}else{"Files"})}
                    div.actions{
                        @if cal{button data-action="focus"{"Focus time"} button data-action="agenda"{"Agenda"}}
                        @else{button data-action="images"{"Images"} button data-action="largest"{"Largest files"} button data-action="refine"{"Quick search"}}
                    }
                    @if s.pending.is_some(){p{"Waiting for local model…"}}
                    @else if s.model.is_some(){(editor("","Describe a panel…","generate","Generate"))}
                }
                Dialog::Search=>{(editor(if cal{&s.calendar.query}else{s.browser(s.context).files.query()},"Contains…","filter","Search"))}
                Dialog::Draft(slot,title)=>{
                    p{(slot.date.strftime("%A, %B %-d").to_string())" · "(slot.label())}
                    (editor(title,"Event title","save","Save event"))
                }
                Dialog::Event(id)=>@if let Some(e)=s.calendar.event(*id){
                    h2{(e.title)}
                    p{(e.slot.date.strftime("%A, %B %-d").to_string())" · "(e.slot.label())}
                    button.danger data-action="remove"{"Remove event"}
                }
                Dialog::File(id)=>@if let Some(e)=s.browser(s.context).files.entry(*id){
                    @let browser=s.browser(s.context);
                    h2{(e.name)}
                    p{(e.kind.label())" · "(e.size())" · "(e.date())}
                    @if e.kind==Kind::Image && let Some(src)=browser.previews.get(&e.path){img src=(src.as_ref()) alt=(e.name);}
                    @if let Some(body)=&browser.text{pre{(body)}}@else if e.kind==Kind::Text{p{(if browser.reads.busy(){"Loading…"}else{"Preview unavailable"})}}
                }
                Dialog::Review(source,panel)=>{
                    p{(if panel.is_some(){"Replace the current panel?"}else{"Dismiss the current panel?"})}
                    pre{(source)}
                    button.primary data-action="accept"{"Apply"}
                }
            }
        }
    }}
}
