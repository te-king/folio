//! Typed field values and action payloads, independent of the text editor.
use crate::widgets::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Text(String),
    Choice(String),
    Toggle(bool),
}
pub type Values = BTreeMap<String, Answer>;
#[derive(Debug, PartialEq)]
pub struct Invocation<I> {
    pub action: I,
    pub values: Values,
}
impl<I> Invocation<I> {
    pub fn text(&self, name: &str) -> &str {
        match self.values.get(name) {
            Some(Answer::Text(s)) => s.trim(),
            _ => "",
        }
    }
    pub fn choice(&self, name: &str) -> Option<&str> {
        match self.values.get(name) {
            Some(Answer::Choice(s)) => Some(s),
            _ => None,
        }
    }
    pub fn checked(&self, name: &str) -> bool {
        matches!(self.values.get(name), Some(Answer::Toggle(true)))
    }
}

impl<I> Control<I> {
    pub fn options(&self) -> Option<&[String]> {
        match &self.kind {
            Kind::Field {
                field: Field::Choice(values),
                ..
            } => Some(values),
            _ => None,
        }
    }

    pub fn accepts(&self, value: &Answer) -> bool {
        let Kind::Field { field, .. } = &self.kind else {
            return false;
        };
        match (field, value) {
            (Field::Choice(opts), Answer::Choice(v)) => opts.contains(v),
            (Field::Input { .. }, Answer::Text(_)) | (Field::Toggle(_), Answer::Toggle(_)) => true,
            _ => false,
        }
    }
}

/// A masked control can return on a later transaction. Keep its original
/// binding with the local value so a reused ID cannot inherit another task.
#[derive(PartialEq, Eq)]
struct Binding {
    form: Identity,
    submit: String,
    field: String,
}

#[derive(Default)]
pub struct Drafts {
    fields: BTreeMap<Identity, (Binding, Option<Answer>)>,
    edits: u64,
}

impl Drafts {
    pub fn reconcile<F, I>(
        &mut self,
        panel: Option<&Panel<F, I>>,
        retained: &BTreeSet<String>,
    ) -> BTreeSet<Identity> {
        self.fields.retain(|key, _| retained.contains(&key.owner));
        let mut rebound = BTreeSet::new();
        if let Some(panel) = panel {
            for c in &panel.controls {
                let Kind::Field { name, .. } = &c.kind else {
                    continue;
                };
                let form = &panel.forms[c.form.expect("validated field belongs to a form")];
                let binding = Binding {
                    form: form.key.clone(),
                    submit: form.name.clone(),
                    field: name.clone(),
                };
                if let Some((previous, value)) = self.fields.get_mut(&c.key) {
                    if *previous != binding {
                        rebound.insert(c.key.clone());
                        *previous = binding;
                        *value = None;
                    } else if value.as_ref().is_some_and(|answer| !c.accepts(answer)) {
                        *value = None;
                    }
                } else {
                    self.fields.insert(c.key.clone(), (binding, None));
                }
            }
        }
        rebound
    }

    pub fn value<I>(&self, c: &Control<I>) -> Option<Answer> {
        if let Some((_, Some(v))) = self.fields.get(&c.key) {
            return Some(v.clone());
        }
        let Kind::Field { field, .. } = &c.kind else {
            return None;
        };
        Some(match field {
            Field::Input { .. } => Answer::Text(String::new()),
            Field::Choice(opts) => Answer::Choice(opts[0].clone()),
            Field::Toggle(checked) => Answer::Toggle(*checked),
        })
    }

    pub fn set<I>(&mut self, control: &Control<I>, answer: Answer) {
        if control.accepts(&answer)
            && let Some((_, slot)) = self.fields.get_mut(&control.key)
        {
            *slot = Some(answer);
            self.edits += 1;
        }
    }

    pub fn reset<F, I>(&mut self, panel: &Panel<F, I>, form: usize) {
        for c in panel.controls.iter().filter(|c| c.form == Some(form)) {
            if let Some((_, value)) = self.fields.get_mut(&c.key) {
                *value = None;
            }
        }
        self.edits += 1;
    }

    pub fn stamp(&self, active: bool) -> DraftStamp {
        DraftStamp {
            edits: self.edits,
            occupied: active || self.fields.values().any(|(_, v)| v.is_some()),
        }
    }
}

/// An opaque local comparison token. It contains no user-entered text.
#[derive(Clone, Copy)]
pub struct DraftStamp {
    pub(crate) edits: u64,
    pub(crate) occupied: bool,
}
