mod interaction;
use super::*;
use crate::state::RenamePreview;
use crate::state::actions::FilesAction;
use crate::state::interaction::ChangeMode;
use crate::state::{PRINT_PRESET, TICKET_PRESET};
use folio_files::storage::Kind;
use folio_html::{Block, Feed};
/// The command that opens a row, its title and its detail.
type Row = (Action, String, String);
fn rows(s: &Desktop, app: App, feed: Feed, limit: usize) -> (usize, Vec<Row>) {
    let browser = &s.browser(app).files;
    let data = browser.feed(crate::state::file_feed(feed), limit);
    let rows = data
        .ids
        .iter()
        .map(|&i| {
            let entry = &browser.entries()[i];
            (
                Action::Files(FilesAction::Entry(browser.id(i))),
                entry.name.clone(),
                entry.size(),
            )
        })
        .collect();
    (data.count, rows)
}

#[derive(PartialEq)]
pub struct PanelView {
    pub app: App,
    pub presentation: Presentation,
    pub anchor: crate::state::Anchor,
    pub title: String,
    pub blocks: Vec<PanelBlock>,
}

/// Resolved data for the small, validated panel grammar. Escaping happens
/// when a new block actually needs HTML.
#[derive(PartialEq)]
pub enum PanelBlock {
    Heading(String, Presentation, bool),
    Widget(interaction::Widget),
    Context(String, Vec<String>),
    Interaction {
        changed: bool,
        undo: bool,
        available: bool,
    },
    Number {
        label: String,
        name: String,
        value: i64,
    },
    Calculated(Option<i64>, String),
    Prefix {
        app: App,
        value: String,
        placeholder: String,
    },
    Names {
        plan: Result<folio_files::rename::RenamePlan, String>,
        submit: String,
    },
    Paragraph(String),
    Count(usize, String),
    List(Vec<Row>),
    Form {
        app: App,
        value: String,
        placeholder: String,
        submit: String,
    },
}

impl PanelBlock {
    pub fn html(&self) -> Markup {
        match self {
            Self::Widget(widget) => widget.html(),
            Self::Context(context, facts) => html! {div.provider{
                strong{(context)}
                @for fact in facts{small{(fact)}}
            }},
            Self::Interaction {
                changed,
                undo,
                available,
            } => html! {div.actions.provider-actions{
                @if *available {
                    @if *changed{button.primary data-action=(Action::Preview(ChangeMode::Edit)){"Review changes"}}
                    @if *undo{button data-action=(Action::Preview(ChangeMode::Undo)){"Review undo"}}
                    button data-action=(Action::Inspect){"Refresh"}
                }@else{small{"Provider disconnected"}}
            }},
            Self::Heading(title, mode, native) => html! {
                div.heading{
                    strong title=(title){(title)}
                    @if *mode==Presentation::Inline{
                        button data-action=(Action::Place(Presentation::Popup)) title="Float over window" aria-label="Float over window"{(dark("maximize"))}
                    }@else{
                        @if !native{button data-action=(Action::Place(Presentation::Inline)) title="Return inline" aria-label="Return inline"{(dark("split"))}}
                        button data-action=(Action::CycleAnchor) title="Move to next corner" aria-label="Move to next corner"{(dark("next"))}
                    }
                    button data-action=(Action::Place(Presentation::Window)) title="Open in separate window" aria-label="Open in separate window"{(dark("application"))}
                    button data-action=(Action::Dismiss) aria-label="Dismiss panel"{(dark("close"))}
                }
            },
            Self::Number { label, name, value } => html! {
                div.number{
                    span{(label)}
                    div.stepper{
                        button data-action=(Action::Adjust(name.clone(),false)) aria-label=(format!("Decrease {label}")){"−"}
                        strong aria-live="polite"{(value)}
                        button data-action=(Action::Adjust(name.clone(),true)) aria-label=(format!("Increase {label}")){"+"}
                    }
                }
            },
            Self::Calculated(value, label) => {
                html! {output aria-live="polite"{(value.map_or_else(||"—".into(),|v|v.to_string()))"  "(label)}}
            }
            Self::Prefix {
                app,
                value,
                placeholder,
            } => {
                let field = format!("{}-prefix", app.key());
                html! {input value=(value) id=(field) data-field=(field) data-enter=(Action::ReviewNames) aria-label=(placeholder) placeholder=(placeholder);}
            }
            Self::Names { plan, submit } => html! {div.names{
                @match plan{
                  Err(reason)=>p{(reason)},
                  Ok(plan)=>{
                    p{(plan.changes())" of "(plan.total())" photos" @if plan.total()>plan.rows().len(){" · first "(plan.rows().len())" shown"}}
                    @for row in plan.rows(){
                        button.name-row data-action=(Action::ToggleName(row.id)) aria-pressed=(row.to.is_some().to_string()){
                           span.tick aria-hidden="true"{@if row.to.is_some(){(dark("check"))}}
                           span.names-text{
                               small{(row.from)}
                               strong{(row.to.as_deref().unwrap_or("Excluded"))}
                           }
                        }
                    }
                    small{"Preview only"}
                    @if plan.changes()>0{button.primary data-action=(Action::ReviewNames){(submit)}}
                  }
                }
            }},
            Self::Paragraph(text) => html! {p{(text)}},
            Self::Count(count, label) => html! {output{(count)"  "(label)}},
            Self::List(items) => html! {ol{
                @if items.is_empty(){li{"No results"}}
                @for (action,title,info) in items{
                    li{button data-action=(action){strong{(title)} small{(info)}}}
                }
            }},
            Self::Form {
                app,
                value,
                placeholder,
                submit,
            } => {
                let field = format!("{}-query", app.key());
                html! {form{
                    input value=(value) id=(field) name="query" data-field=(field) data-enter=(Action::Filter) aria-label=(placeholder) placeholder=(placeholder);
                    button.primary type="button" data-action=(Action::Filter) data-field=(field){(submit)}
                }}
            }
        }
    }
}

impl PanelView {
    pub fn class(&self) -> String {
        match self.presentation {
            Presentation::Inline => "panel".into(),
            Presentation::Popup => format!("panel popup {}", self.anchor.class()),
            Presentation::Window => "panel standalone".into(),
        }
    }
    pub fn html(&self) -> Markup {
        let class = self.class();
        html! {aside class=(class) data-panel="true" id=(format!("panel-{}",self.app.key())) data-app=(self.app.key()) data-action=(Action::Activate) aria-label=(self.title){
            @for block in &self.blocks { (block.html()) }
        }}
    }
}

pub(super) fn panel(s: &Desktop, app: App, layer: &crate::state::Layer) -> PanelView {
    let p = &layer.panel;
    let mut blocks = Vec::new();
    if layer.presentation != Presentation::Window {
        blocks.push(PanelBlock::Heading(
            p.title.clone(),
            layer.presentation,
            matches!(app, App::Guest(_)),
        ));
    }
    if let Some(binding) = &layer.binding {
        let snapshot = &binding.snapshot;
        blocks.push(PanelBlock::Context(
            snapshot.context.clone(),
            snapshot.facts.clone(),
        ));
    }
    let count = |feed| rows(s, app, feed, 0).0;
    for block in &p.blocks {
        let rendered = match block {
            Block::Property(key) | Block::Collection(key) | Block::Invoke(key) => {
                let Some(widget) = layer
                    .binding
                    .as_ref()
                    .and_then(|b| interaction::Widget::resolve(b, key))
                else {
                    continue;
                };
                PanelBlock::Widget(widget)
            }
            Block::Number(n) => PanelBlock::Number {
                label: n.label.clone(),
                name: n.name.clone(),
                value: layer.values.get(&n.name).unwrap(),
            },
            Block::Calculation(expr, label) => {
                PanelBlock::Calculated(expr.evaluate(&layer.values, &count), label.clone())
            }
            Block::Conditional(expr, text) => {
                if expr.evaluate(&layer.values, &count).is_none_or(|v| v == 0) {
                    continue;
                }
                PanelBlock::Paragraph(text.clone())
            }
            Block::BoundList(feed, name) => {
                PanelBlock::List(rows(s, app, *feed, layer.values.get(name).unwrap() as usize).1)
            }
            Block::Rename {
                initial,
                placeholder,
                submit,
                ..
            } => {
                blocks.push(PanelBlock::Prefix {
                    app,
                    value: layer.draft.as_ref().unwrap_or(initial).clone(),
                    placeholder: placeholder.clone(),
                });
                let files = &s.browser(app).files;
                PanelBlock::Names {
                    plan: layer.plan_names(files).map_err(|e| e.to_string()),
                    submit: submit.clone(),
                }
            }
            Block::Paragraph(text) => PanelBlock::Paragraph(text.clone()),
            Block::Count(feed, label) => PanelBlock::Count(rows(s, app, *feed, 0).0, label.clone()),
            Block::List(feed, n) => PanelBlock::List(rows(s, app, *feed, *n).1),
            Block::Filter {
                placeholder,
                submit,
            } => {
                // The validator only accepts this form for a Files window.
                let query = s.browser(app).files.query();
                PanelBlock::Form {
                    app,
                    value: layer.draft.as_deref().unwrap_or(query).to_owned(),
                    placeholder: placeholder.clone(),
                    submit: submit.clone(),
                }
            }
        };
        blocks.push(rendered);
    }
    if let Some(binding) = &layer.binding {
        blocks.push(PanelBlock::Interaction {
            changed: binding.proposed(layer) != binding.snapshot.values(),
            undo: binding.undo.is_some(),
            available: s.plugins.contains_key(&app),
        });
    }
    PanelView {
        app,
        presentation: layer.presentation,
        anchor: layer.anchor,
        title: p.title.clone(),
        blocks,
    }
}

impl Scene {
    /// Blitz already applied this edit. Do not reparse the user's own input
    /// when the next model, frame or preview update arrives.
    pub fn record_edit(&mut self, app: App, text: &str) {
        for window in &mut self.windows {
            if let Some(panel) = &mut window.panel
                && panel.app == app
            {
                for block in &mut panel.blocks {
                    if let PanelBlock::Form { value, .. } | PanelBlock::Prefix { value, .. } = block
                    {
                        text.clone_into(value);
                        return;
                    }
                }
            }
        }
    }
}

fn editor(value: &str, placeholder: &str, action: Action, text: &str) -> Markup {
    html! {input id="editor" data-enter=(action) value=(value) aria-label=(placeholder) placeholder=(placeholder);
    button.primary data-action=(action){(text)}}
}
pub(super) fn dialog(s: &Desktop) -> Markup {
    let Some(dialog) = &s.dialog else {
        return html! {};
    };
    html! {div.scrim{
        section.modal role="dialog" aria-modal="true"{
            div.heading{
                strong{
                    @match dialog{
                        Dialog::Waiting(..)=>{"App controls"}
                        Dialog::Proposal(p)=>{(match p.change.mode{ChangeMode::Undo=>"Review undo",ChangeMode::Action(_)=>"Review action",ChangeMode::Edit=>"Review changes"})}
                        Dialog::Property{label,..}=>{(label)}
                        Dialog::Closed=>{"Window closed"}
                        Dialog::OutcomeUnknown=>{"Change unconfirmed"}
                        Dialog::Ask=>{"Ask Folio"}
                        Dialog::Search=>{"Search Files"}
                        Dialog::File(_)=>{"Quick look"}
                        Dialog::Names(_)=>{"Review photo names"}
                        Dialog::Review(_,_)=>{"Review suggestion"}
                    }
                }
                @if !matches!(dialog,Dialog::Waiting(_,crate::state::interaction::Job::Apply(_))){
                    button data-action=(Action::Cancel) aria-label="Cancel"{(dark("close"))}
                }
            }
            @match dialog{
                Dialog::Waiting(_,job)=>p{(match job{
                    crate::state::interaction::Job::Inspect=>"Reading this window…",
                    crate::state::interaction::Job::Prepare(_)=>"Checking the selection…",
                    crate::state::interaction::Job::Apply(_)=>"Applying reviewed changes…",
                })},
                Dialog::Proposal(proposal)=>@if let Some(binding)=s.binding(s.context){
                    @if let App::Guest(id) = s.context {
                        small{"Application · "(s.windows.names[&id])}
                    }
                    (interaction::review(&binding.snapshot,proposal))
                }
                Dialog::Property{value,max_length,..}=>{
                    p{"Up to "(max_length)" characters. This changes the draft."}
                    (editor(value,"Enter text",Action::SaveProperty,"Update draft"))
                }
                Dialog::Closed=>{p{"This request ended when its window closed."}}
                Dialog::OutcomeUnknown=>{p{"The window closed before we could confirm the result. The change may have taken effect. Check the app before retrying."}}
                Dialog::Ask=>{
                    @if let App::Guest(id)=s.context{
                        p{"For "(s.windows.names[&id]) (if s.plugins.contains_key(&s.context){" · integration enabled"}else{" · local controls only"})}
                    }@else if s.context==App::Local{p{"Standalone · local controls only"}}@else{p{"For " (s.context.registration().unwrap().0.title)}}
                    div.actions{
                        @if s.plugins.contains_key(&s.context){button data-action=(Action::Inspect){"App controls"}}
                        @if let Some((descriptor,_))=s.context.registration(){
                            @for preset in descriptor.presets{button data-action=(Action::Preset(preset)){(preset.label)}}
                        }
                        button data-action=(Action::Preset(&TICKET_PRESET)){(TICKET_PRESET.label)}
                        @if s.context.capabilities()==folio_html::Capabilities::Local{button data-action=(Action::Preset(&PRINT_PRESET)){(PRINT_PRESET.label)}}
                    }
                    @if s.pending.is_some(){p{"Waiting for local model…"}}
                    @else if s.model.is_some(){(editor("","Describe a panel…",Action::Generate,"Generate"))}
                }
                Dialog::Search=>{(editor(s.browser(s.context).files.query(),"Contains…",Action::Filter,"Search"))}
                Dialog::File(id)=>@if let Some(e)=s.browser(s.context).files.entry(*id){
                    @let browser=s.browser(s.context);
                    h2{(e.name)}
                    p{(e.kind.label())" · "(e.size())" · "(e.date())}
                    @if e.kind==Kind::Image && let Some(src)=browser.previews.get(&e.path){img src=(src.as_ref()) alt=(e.name);}
                    @if let Some(body)=browser.preview_text(*id){pre{(body)}}@else if e.kind==Kind::Text{p{(if browser.reads.busy(){"Loading…"}else{"Preview unavailable"})}}
                }
                Dialog::Names(plan)=>{
                    @for row in plan.rows(){
                        @if let Some(to)=&row.to{p{(row.from)" → "strong{(to)}}}
                    }
                    p{"Folio cannot rename files yet. Nothing will change."}
                }
                Dialog::Review(source,panel)=>{
                    p{(if panel.is_some(){"Replace the current panel?"}else{"Dismiss the current panel?"})}
                    pre{(source)}
                    button.primary data-action=(Action::Accept){"Apply"}
                }
            }
        }
    }}
}
