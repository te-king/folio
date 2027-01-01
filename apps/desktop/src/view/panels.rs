mod interaction;
use super::*;
use crate::files::view::{Row, rows};
use crate::state::interaction::ChangeMode;
use folio_files::action::FilesAction;
use folio_html::Block;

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
                html! {input value=(value) id=(field) data-field=(field) data-enter=(FilesAction::ReviewNames) aria-label=(placeholder) placeholder=(placeholder);}
            }
            Self::Names { plan, submit } => html! {div.names{
                @match plan{
                  Err(reason)=>p{(reason)},
                  Ok(plan)=>{
                    p{(plan.changes())" of "(plan.total())" photos" @if plan.total()>plan.rows().len(){" · first "(plan.rows().len())" shown"}}
                    @for row in plan.rows(){
                        button.name-row data-action=(FilesAction::ToggleName(row.id)) aria-pressed=(row.to.is_some().to_string()){
                           span.tick aria-hidden="true"{@if row.to.is_some(){(dark("check"))}}
                           span.names-text{
                               small{(row.from)}
                               strong{(row.to.as_deref().unwrap_or("Excluded"))}
                           }
                        }
                    }
                    small{"Preview only"}
                    @if plan.changes()>0{button.primary data-action=(FilesAction::ReviewNames){(submit)}}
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
                    input value=(value) id=(field) name="query" data-field=(field) data-enter=(FilesAction::Filter) aria-label=(placeholder) placeholder=(placeholder);
                    button.primary type="button" data-action=(FilesAction::Filter) data-field=(field){(submit)}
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

pub(super) fn panel(s: &Desktop, app: App, layer: &crate::panels::Layer) -> PanelView {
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
    let count = |feed| rows(s.browser(app), feed, 0).0;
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
            Block::BoundList(feed, name) => PanelBlock::List(
                rows(
                    s.browser(app),
                    *feed,
                    layer.values.get(name).unwrap() as usize,
                )
                .1,
            ),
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
                PanelBlock::Names {
                    plan: s.browser(app).plan_names(layer).map_err(|e| e.to_string()),
                    submit: submit.clone(),
                }
            }
            Block::Paragraph(text) => PanelBlock::Paragraph(text.clone()),
            Block::Count(feed, label) => {
                PanelBlock::Count(rows(s.browser(app), *feed, 0).0, label.clone())
            }
            Block::List(feed, n) => PanelBlock::List(rows(s.browser(app), *feed, *n).1),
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
            available: s.plugins.connected(app),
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

pub fn editor(
    value: &str,
    placeholder: &str,
    action: impl std::fmt::Display,
    text: &str,
) -> Markup {
    html! {input id="editor" data-enter=(action.to_string()) value=(value) aria-label=(placeholder) placeholder=(placeholder);
    button.primary data-action=(action.to_string()){(text)}}
}
pub(super) fn dialog(s: &Desktop) -> Markup {
    let Some(Modal { owner, kind }) = s.dialog.as_ref().filter(|_| !s.quitting()) else {
        return html! {};
    };
    let owner = *owner;
    html! {div.scrim{
        section.modal role="dialog" aria-modal="true"{
            div.heading{
                strong{
                    @match kind{
                        Dialog::Waiting(..)=>{"App controls"}
                        Dialog::Proposal(p)=>{(match p.change.mode{ChangeMode::Undo=>"Review undo",ChangeMode::Action(_)=>"Review action",ChangeMode::Edit=>"Review changes"})}
                        Dialog::Property{label,..}=>{(label)}
                        Dialog::Closed=>{"Window closed"}
                        Dialog::OutcomeUnknown=>{"Change unconfirmed"}
                        Dialog::Ask{..}=>{"Ask Folio"}
                        Dialog::Files(dialog)=>{(dialog.title())}
                        Dialog::Programs(_)=>{"Programs"}
                        Dialog::Review(_,_)=>{"Review suggestion"}
                        Dialog::Quit(_)=>{}
                    }
                }
                @if !matches!(kind,Dialog::Waiting(_,crate::state::interaction::Job::Apply(_))){
                    button data-action=(Action::Cancel) aria-label="Cancel"{(dark("close"))}
                }
            }
            @match kind{
                Dialog::Waiting(_,job)=>p{(match job{
                    crate::state::interaction::Job::Inspect=>"Reading this window…",
                    crate::state::interaction::Job::Prepare(_)=>"Checking the selection…",
                    crate::state::interaction::Job::Apply(_)=>"Applying reviewed changes…",
                })},
                Dialog::Proposal(proposal)=>@if let Some(binding)=s.binding(owner){
                    @if let App::Guest(_) = owner {
                        small{"Application · "(s.windows.title(owner))}
                    }
                    (interaction::review(&binding.snapshot,proposal))
                }
                Dialog::Property{value,max_length,..}=>{
                    p{"Up to "(max_length)" characters. This changes the draft."}
                    (editor(value,"Enter text",Action::SaveProperty,"Update draft"))
                }
                Dialog::Closed=>{p{"This request ended when its window closed."}}
                Dialog::OutcomeUnknown=>{p{"The window closed before we could confirm the result. The change may have taken effect. Check the app before retrying."}}
                Dialog::Ask{pending}=>{
                    @if let App::Guest(_)=owner{
                        p{"For "(s.windows.title(owner)) (if s.plugins.connected(owner){" · integration enabled"}else{" · local controls only"})}
                    }@else if owner==App::Local{p{"Standalone · local controls only"}}@else{p{"For " (s.windows.title(owner))}}
                    div.actions{
                        @if s.plugins.connected(owner){button data-action=(Action::Inspect){"App controls"}}
                        @for preset in owner.presets(){button data-action=(Action::Preset(preset)){(preset.label)}}
                    }
                    @if pending.is_some(){p{"Waiting for local model…"}}
                    @else if s.assistant.model.is_some(){(editor("","Describe a panel…",Action::Generate,"Generate"))}
                }
                Dialog::Files(dialog)=>{(dialog.html(s.browser(owner)))}
                Dialog::Programs(_)=>{
                    input id="editor" data-field="editor" data-enter=(Action::Launch(None)) placeholder="Search programs" aria-label="Search programs" autocomplete="off";
                    // The host fills this in, so typing keeps the field.
                    div id="programs" role="listbox" aria-label="Programs"{}
                }
                Dialog::Quit(_)=>{}
                Dialog::Review(source,panel)=>{
                    p{(if panel.is_some(){"Replace the current panel?"}else{"Dismiss the current panel?"})}
                    pre{(source)}
                    button.primary data-action=(Action::Accept){"Apply"}
                }
            }
        }
    }}
}
