//! Data a provider grants to one window. The wire format contains no HTML.
use crate::{Request, text};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub type Values = BTreeMap<String, Value>;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Integer(i64),
    Boolean(bool),
    Text(String),
    Selection(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub title: String,
    pub context: String,
    pub revision: String,
    /// Arm one revision-only invalidation for this snapshot.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub live: bool,
    #[serde(default, alias = "controls", deserialize_with = "properties")]
    pub properties: Vec<Property>,
    #[serde(default)]
    pub collections: Vec<Collection>,
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default)]
    pub facts: Vec<String>,
    #[serde(default)]
    pub reversible: bool,
    #[serde(default)]
    pub metrics: Vec<Metric>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metric {
    pub label: String,
    pub expression: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Property {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub readonly: bool,
    #[serde(flatten)]
    pub kind: Kind,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Kind {
    Integer {
        min: i64,
        max: i64,
        step: i64,
        value: i64,
    },
    Boolean {
        value: bool,
    },
    Text {
        max_length: usize,
        value: String,
    },
    Choice {
        options: Vec<Item>,
        value: String,
    },
}

// Normalize the original integer-only format at the wire boundary.
fn properties<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Property>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire {
        Typed(Property),
        Legacy(Legacy),
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Legacy {
        name: String,
        label: String,
        min: i64,
        max: i64,
        step: i64,
        value: i64,
    }
    Ok(Vec::<Wire>::deserialize(deserializer)?
        .into_iter()
        .map(|p| match p {
            Wire::Typed(p) => p,
            Wire::Legacy(Legacy {
                name,
                label,
                min,
                max,
                step,
                value,
            }) => Property {
                name,
                label,
                readonly: false,
                kind: Kind::Integer {
                    min,
                    max,
                    step,
                    value,
                },
            },
        })
        .collect())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub detail: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    pub name: String,
    pub label: String,
    pub items: Vec<Item>,
    #[serde(default)]
    pub selection: Option<Selection>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub mode: SelectionMode,
    pub selected: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionMode {
    Single,
    Multiple,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub name: String,
    pub label: String,
    pub inputs: Vec<String>,
}

fn key(s: &str) -> bool {
    (1..=24).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !matches!(s, "query" | "prefix" | "title")
}
fn valid_items(items: &[Item]) -> bool {
    let mut ids = HashSet::new();
    let mut labels = HashSet::new();
    items.iter().all(|i| {
        text(&i.id, 64)
            && ids.insert(&i.id)
            && text(&i.label, 60)
            && labels.insert(i.label.trim())
            && i.detail.as_ref().is_none_or(|s| text(s, 100))
    })
}
impl Kind {
    pub fn value(&self) -> Value {
        match self {
            Self::Integer { value, .. } => Value::Integer(*value),
            Self::Boolean { value } => Value::Boolean(*value),
            Self::Text { value, .. } | Self::Choice { value, .. } => Value::Text(value.clone()),
        }
    }
    pub fn accepts(&self, input: &Value) -> bool {
        match (self, input) {
            (Self::Integer { min, max, step, .. }, Value::Integer(v)) => {
                *min >= -1_000_000
                    && *max <= 1_000_000
                    && min < max
                    && *step > 0
                    && (min..=max).contains(&v)
                    && (max - min) % step == 0
                    && (v - min) % step == 0
            }
            (Self::Boolean { .. }, Value::Boolean(_)) => true,
            (Self::Text { max_length, .. }, Value::Text(v)) => {
                (1..=160).contains(max_length) && (v.is_empty() || text(v, *max_length))
            }
            (Self::Choice { options, .. }, Value::Text(v)) => {
                (1..=8).contains(&options.len())
                    && valid_items(options)
                    && options.iter().any(|i| i.id == *v)
            }
            _ => false,
        }
    }
    fn same_schema(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Integer { min, max, step, .. },
                Self::Integer {
                    min: a,
                    max: b,
                    step: c,
                    ..
                },
            ) => (min, max, step) == (a, b, c),
            (Self::Boolean { .. }, Self::Boolean { .. }) => true,
            (Self::Text { max_length: a, .. }, Self::Text { max_length: b, .. }) => a == b,
            (Self::Choice { options: a, .. }, Self::Choice { options: b, .. }) => a == b,
            _ => false,
        }
    }
}
/// A local edit gesture, never a provider request. Numeric drafts live in
/// the panel expression engine and are validated again at preparation.
#[derive(Debug)]
pub enum Edit {
    Toggle,
    Pick(usize),
    Text(String),
}

trait EditableInput {
    fn initial(&self) -> Value;
    fn accepts(&self, value: &Value) -> bool;
    fn apply(&self, current: &Value, edit: Edit) -> Result<Value>;
}

impl EditableInput for Property {
    fn initial(&self) -> Value {
        self.kind.value()
    }

    fn accepts(&self, value: &Value) -> bool {
        self.kind.accepts(value)
    }

    fn apply(&self, current: &Value, edit: Edit) -> Result<Value> {
        ensure!(self.accepts(current), "Invalid property draft");
        let next = match (&self.kind, edit, current) {
            (Kind::Boolean { .. }, Edit::Toggle, Value::Boolean(b)) => Value::Boolean(!b),
            (Kind::Choice { options, .. }, Edit::Pick(index), _) => {
                Value::Text(options.get(index).context("Unknown option")?.id.clone())
            }
            (Kind::Text { .. }, Edit::Text(value), _) => Value::Text(value),
            _ => bail!("Wrong property operation"),
        };
        ensure!(self.accepts(&next), "Invalid property value");
        Ok(next)
    }
}

impl EditableInput for Collection {
    fn initial(&self) -> Value {
        let selection = self.selection.as_ref().expect("selectable input");
        Value::Selection(selection.selected.clone())
    }

    fn apply(&self, current: &Value, edit: Edit) -> Result<Value> {
        let Edit::Pick(index) = edit else {
            bail!("Choose a collection item")
        };
        self.pick(current, index)
    }

    fn accepts(&self, value: &Value) -> bool {
        let (Some(s), Value::Selection(ids)) = (&self.selection, value) else {
            return false;
        };
        // A canonical subsequence rules out duplicates, reordering and unknown IDs.
        (s.mode != SelectionMode::Single || ids.len() == 1)
            && ids.len() <= self.items.len()
            && self
                .items
                .iter()
                .map(|i| &i.id)
                .filter(|id| ids.contains(id))
                .eq(ids)
    }
}
impl Collection {
    pub fn pick(&self, current: &Value, index: usize) -> Result<Value> {
        ensure!(self.accepts(current), "Invalid selection");
        let Value::Selection(ids) = current else {
            unreachable!()
        };
        let target = &self.items.get(index).context("Unknown row")?.id;
        let selected = match self.selection.as_ref().unwrap().mode {
            SelectionMode::Single => vec![target.clone()],
            SelectionMode::Multiple => self
                .items
                .iter()
                .filter(|item| ids.contains(&item.id) ^ (&item.id == target))
                .map(|item| item.id.clone())
                .collect(),
        };
        Ok(Value::Selection(selected))
    }
}

impl Snapshot {
    fn bindings(&self) -> impl Iterator<Item = (&String, &String)> {
        self.properties
            .iter()
            .map(|p| (&p.name, &p.label))
            .chain(self.collections.iter().map(|c| (&c.name, &c.label)))
            .chain(self.actions.iter().map(|a| (&a.name, &a.label)))
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            text(&self.title, 48) && text(&self.context, 128) && text(&self.revision, 128),
            "Invalid interaction target"
        );
        ensure!(
            self.properties.len() <= 8
                && self.collections.len() <= 4
                && self.actions.len() <= 4
                && self.properties.len()
                    + self.collections.len()
                    + self.actions.len()
                    + self.metrics.len()
                    <= 16
                && self.metrics.len() <= 4
                && self
                    .metrics
                    .iter()
                    .all(|m| text(&m.label, 40) && text(&m.expression, 96))
                && self.facts.len() <= 8
                && self.facts.iter().all(|f| text(f, 120)),
            "Invalid interaction size"
        );
        let mut names = HashSet::new();
        let mut labels = HashSet::new();
        for (name, label) in self.bindings() {
            ensure!(
                key(name) && names.insert(name) && text(label, 40) && labels.insert(label.trim()),
                "Invalid or duplicate binding or label"
            );
        }
        for p in &self.properties {
            ensure!(p.kind.accepts(&p.kind.value()), "Invalid property");
        }
        for c in &self.collections {
            ensure!(
                c.items.len() <= 32 && valid_items(&c.items),
                "Invalid collection"
            );
            if let Some(s) = &c.selection {
                ensure!(
                    c.accepts(&Value::Selection(s.selected.clone())),
                    "Invalid selection"
                );
            }
        }
        for a in &self.actions {
            let mut inputs = HashSet::new();
            ensure!(
                a.inputs
                    .iter()
                    .all(|key| self.input(key).is_some() && inputs.insert(key)),
                "Invalid action input"
            );
        }
        Ok(())
    }
    // Only these bindings can contribute drafts, settings or action arguments.
    fn inputs(&self) -> impl Iterator<Item = (&str, &dyn EditableInput)> {
        let properties = self
            .properties
            .iter()
            .filter(|p| !p.readonly)
            .map(|p| (p.name.as_str(), p as &dyn EditableInput));
        let selections = self
            .collections
            .iter()
            .filter(|c| c.selection.is_some())
            .map(|c| (c.name.as_str(), c as &dyn EditableInput));
        properties.chain(selections)
    }

    fn input(&self, key: &str) -> Option<&dyn EditableInput> {
        self.inputs()
            .find_map(|(name, input)| (name == key).then_some(input))
    }

    pub fn values(&self) -> Values {
        self.inputs()
            .map(|(name, input)| (name.to_owned(), input.initial()))
            .collect()
    }

    fn accepts(&self, key: &str, value: &Value) -> bool {
        self.input(key).is_some_and(|input| input.accepts(value))
    }

    /// Edit a draft against an inspected, validated snapshot. Returning to
    /// the initial value clears the draft. This does not authorize a write.
    pub fn edit(&self, key: &str, draft: Option<&Value>, edit: Edit) -> Result<Option<Value>> {
        let input = self.input(key).context("Unknown or read-only input")?;
        let initial = input.initial();
        let next = input.apply(draft.unwrap_or(&initial), edit)?;
        Ok((next != initial).then_some(next))
    }

    pub fn prepare(&self, values: &Values) -> Result<Request> {
        self.validate()?;
        let current = self.values();
        ensure!(
            current.keys().eq(values.keys()) && values.iter().all(|(k, v)| self.accepts(k, v)),
            "Values outside interaction grant"
        );
        ensure!(current != *values, "Change at least one value");
        Ok(Request::Prepare {
            revision: self.revision.clone(),
            values: values.clone(),
        })
    }
    pub fn action(&self, name: &str) -> Result<&Action> {
        self.actions
            .iter()
            .find(|a| a.name == name)
            .context("Unknown action")
    }
    pub fn prepare_action(&self, name: &str, arguments: &Values) -> Result<Request> {
        self.validate()?;
        let action = self.action(name)?;
        ensure!(
            arguments.len() == action.inputs.len()
                && action
                    .inputs
                    .iter()
                    .all(|key| arguments.get(key).is_some_and(|v| self.accepts(key, v))),
            "Invalid action arguments"
        );
        Ok(Request::PrepareAction {
            revision: self.revision.clone(),
            action: name.into(),
            arguments: arguments.clone(),
        })
    }
    /// A settings write must preserve the rows that identify its selections.
    pub fn same_target(&self, next: &Self) -> bool {
        self.same_schema(next)
            && self
                .collections
                .iter()
                .zip(&next.collections)
                .all(|(a, b)| a.selection.is_none() || a.items == b.items)
    }
    /// Named actions can change the members of a collection. The target,
    /// allowed operations and their input types must stay the same.
    pub fn same_schema(&self, next: &Self) -> bool {
        self.live == next.live
            && self.title == next.title
            && self.context == next.context
            && self.metrics == next.metrics
            && self.actions == next.actions
            && self.properties.len() == next.properties.len()
            && self.properties.iter().zip(&next.properties).all(|(a, b)| {
                a.name == b.name
                    && a.label == b.label
                    && a.readonly == b.readonly
                    && a.kind.same_schema(&b.kind)
            })
            && self.collections.len() == next.collections.len()
            && self
                .collections
                .iter()
                .zip(&next.collections)
                .all(|(a, b)| {
                    a.name == b.name
                        && a.label == b.label
                        && a.selection.as_ref().map(|s| s.mode)
                            == b.selection.as_ref().map(|s| s.mode)
                })
    }
}
