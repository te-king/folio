//! Typed field values and action payloads, independent of the text editor.
use crate::widgets::*;
use std::collections::BTreeMap;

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
