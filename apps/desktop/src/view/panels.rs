mod interaction;
use super::*;
use crate::state::interaction::ChangeMode;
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
    Text {
        app: App,
        name: String,
        label: String,
        value: String,
    },
    Paragraph(String),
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
            Self::Text {
                app,
                name,
                label,
                value,
            } => {
                let field = format!("{}-{name}", app.key());
                html! {label.field{
                    span{(label)}
                    input value=(value) id=(field) name=(name) data-field=(field) aria-label=(label);
                }}
            }
            Self::Paragraph(text) => html! {p{(text)}},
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
            Block::Text(t) => PanelBlock::Text {
                app,
                name: t.name.clone(),
                label: t.label.clone(),
                value: layer.values.text(&t.name).unwrap_or_default().to_owned(),
            },
            Block::Number(n) => PanelBlock::Number {
                label: n.label.clone(),
                name: n.name.clone(),
                value: layer.values.get(&n.name).unwrap(),
            },
            Block::Calculation(expr, label) => {
                PanelBlock::Calculated(expr.evaluate(&layer.values), label.clone())
            }
            Block::Conditional(expr, text) => {
                if expr.evaluate(&layer.values).is_none_or(|v| v == 0) {
                    continue;
                }
                PanelBlock::Paragraph(text.clone())
            }
            Block::Paragraph(text) => PanelBlock::Paragraph(text.clone()),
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
    pub fn record_edit(&mut self, app: App, field: &str, text: &str) {
        for window in &mut self.windows {
            if let Some(panel) = &mut window.panel
                && panel.app == app
            {
                for block in &mut panel.blocks {
                    if let PanelBlock::Text { name, value, .. } = block
                        && name == field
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
                        Dialog::Context=>{"What Folio sees"}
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
                    }@else{p{"For " (s.windows.title(owner))}}
                    div.actions{
                        @if s.plugins.connected(owner){button data-action=(Action::Inspect){"App controls"}}
                    }
                    @if pending.is_some(){p{"Waiting for local model…"}}
                    @else if s.assistant.model.is_some(){(editor("","Describe a panel…",Action::Generate,"Generate"))}
                    @else{p{"Choose a local model with "code{"--model"}" or in the settings file to make panels."}}
                }
                Dialog::Files(dialog)=>{(dialog.html(s.browser(owner)))}
                Dialog::Programs(_)=>{
                    input id="editor" data-field="editor" data-enter=(Action::Launch(None)) placeholder="Search programs" aria-label="Search programs" autocomplete="off";
                    // The host fills this in, so typing keeps the field.
                    div id="programs" role="listbox" aria-label="Programs"{}
                }
                Dialog::Context=>@if let App::Guest(id)=owner{(context::dialog(s.windows.title(owner),s.watching.watches(id)))}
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
