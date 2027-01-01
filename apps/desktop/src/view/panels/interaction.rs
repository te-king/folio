use super::*;
use crate::state::interaction::{Binding, ChangeMode, Proposal};
use folio_interaction::{Collection, Kind as Field, Property, Snapshot, Value};

#[derive(PartialEq)]
pub enum Widget {
    Property(Property, Value),
    Collection(Collection, Vec<String>),
    Invoke(String, String),
}

impl Widget {
    pub fn resolve(binding: &Binding, key: &str) -> Option<Self> {
        let s = &binding.snapshot;
        if let Some(p) = s.properties.iter().find(|p| p.name == key) {
            let current = binding
                .draft
                .get(key)
                .cloned()
                .unwrap_or_else(|| p.kind.value());
            return Some(Self::Property(p.clone(), current));
        }
        if let Some(c) = s.collections.iter().find(|c| c.name == key) {
            let ids = match binding.draft.get(key) {
                Some(Value::Selection(ids)) => ids.clone(),
                _ => vec![],
            };
            return Some(Self::Collection(c.clone(), ids));
        }
        let a = s.action(key).ok()?;
        Some(Self::Invoke(a.name.clone(), a.label.clone()))
    }
    pub fn html(&self) -> Markup {
        match self {
            Self::Invoke(key, label) => html! {
                button.invoke data-action=(Action::Preview(ChangeMode::Action(key.clone()))){(label) (dark("next"))}
            },
            Self::Property(p, value) => html! {
                div.property {
                    span{(p.label)}
                    @if p.readonly{strong{(property_text(p,value))}}
                    @else{
                        @match (&p.kind,value) {
                            (Field::Boolean{..},Value::Boolean(on))=>button.switch aria-label=(p.label) aria-pressed=(on) data-action=(Action::Toggle(p.name.clone())){(if *on{"On"}else{"Off"})},
                            (Field::Choice{options,..},Value::Text(id))=>div.options{
                                @for (i,item) in options.iter().enumerate(){
                                    button aria-pressed=(item.id==*id) data-action=(Action::Pick(p.name.clone(),i)){(item.label)}
                                }
                            },
                            (Field::Text{..},Value::Text(text))=>button.editable data-action=(Action::OpenProperty(p.name.clone())){
                                (if text.is_empty(){"Add text"}else{text.as_str()})
                            },
                            _=>{}
                        }
                    }
                }
            },
            Self::Collection(c, ids) => html! {
                div.collection{
                    div.collection-label{(c.label)
                        @if c.selection.is_some(){small{(ids.len())" selected"}}
                    }
                    @if c.items.is_empty(){small{"No items"}}
                    @for (i,item) in c.items.iter().enumerate(){
                        @if c.selection.is_some(){
                            @let selected=ids.contains(&item.id);
                            button.name-row aria-pressed=(selected) data-action=(Action::Pick(c.name.clone(),i)){
                                span.tick{@if selected{(dark("check"))}}
                                span.names-text{strong{(item.label)} @if let Some(d)=&item.detail{small{(d)}}}
                            }
                        }@else{
                            div.name-row{span.names-text{strong{(item.label)}@if let Some(d)=&item.detail{small{(d)}}}}
                        }
                    }
                }
            },
        }
    }
}

fn property_text(p: &Property, value: &Value) -> String {
    match (&p.kind, value) {
        (Field::Choice { options, .. }, Value::Text(id)) => options
            .iter()
            .find(|o| o.id == *id)
            .map(|o| o.label.clone())
            .unwrap_or_default(),
        (_, Value::Boolean(on)) => if *on { "On" } else { "Off" }.into(),
        (_, Value::Integer(n)) => n.to_string(),
        (_, Value::Text(t)) => format!("“{t}”"),
        (_, Value::Selection(_)) => unreachable!("validated property"),
    }
}
fn selection_text(c: &Collection, ids: &[String]) -> String {
    if ids.is_empty() {
        return "None".into();
    }
    c.items
        .iter()
        .filter(|i| ids.contains(&i.id))
        .map(|i| format!("“{}”", i.label))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Use trusted grant labels and actual arguments, even for a model layout.
pub(super) fn review(snapshot: &Snapshot, p: &Proposal) -> Markup {
    let invocation = match &p.change.mode {
        ChangeMode::Action(name) => snapshot.action(name).ok(),
        _ => None,
    };
    let confirm = match &p.change.mode {
        ChangeMode::Edit => "Apply in app",
        ChangeMode::Undo => "Undo in app",
        ChangeMode::Action(_) => "Run in app",
    };
    html! {
        strong{(snapshot.title)" · "(snapshot.context)}
        @if let Some(action)=invocation {
            p{ "Action · " strong{(action.label)} }
        }
        @for prop in &snapshot.properties{
            @if let Some(v)=p.change.values.get(&prop.name) && (invocation.is_some() || *v!=prop.kind.value()){
                p{(prop.label)"  "
                    @if invocation.is_none(){(property_text(prop,&prop.kind.value()))" → "}
                    strong{(property_text(prop,v))}
                }
            }
        }
        @for c in &snapshot.collections{
            @if let Some(s)=&c.selection && let Some(Value::Selection(ids))=p.change.values.get(&c.name) && (invocation.is_some() || *ids!=s.selected){
                p{(c.label)"  "
                    @if invocation.is_none(){(selection_text(c,&s.selected))" → "}
                    strong{(selection_text(c,ids))}
                }
            }
        }
        p{(p.note)}
        button.primary data-action=(Action::Confirm){(confirm)}
    }
}
