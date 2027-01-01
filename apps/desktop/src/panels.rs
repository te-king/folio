//! Host-owned panel drafts, typed grants and review state.
use crate::{App, windows::Content};
use anyhow::{Context, Result, bail, ensure};
use clap::ValueEnum;
use folio_files::model::EntryId;
use folio_html::{Grant, Number, Panel};
use folio_interaction::{Kind, Request, SelectionMode, Snapshot, Value, Values};
use std::collections::BTreeMap;

#[derive(Default, ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    #[default]
    Inline,
    Popup,
    Window,
}
#[derive(Default, ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    TopRight,
    BottomRight,
    BottomLeft,
    TopLeft,
}
impl Anchor {
    pub fn class(self) -> &'static str {
        match self {
            Self::TopRight => "top-right",
            Self::TopLeft => "top-left",
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::TopRight => Self::BottomRight,
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopLeft,
            Self::TopLeft => Self::TopRight,
        }
    }
}
/// Every open panel, by the app it belongs to.
#[derive(Default)]
pub struct Panels {
    layers: BTreeMap<App, Layer>,
    /// Where new panels open.
    pub placement: Presentation,
    pub anchor: Anchor,
    /// The popup that has the keyboard instead of the window below it.
    pub focused: Option<App>,
}
impl Panels {
    pub fn get(&self, app: App) -> Option<&Layer> {
        self.layers.get(&app)
    }
    pub fn get_mut(&mut self, app: App) -> Option<&mut Layer> {
        self.layers.get_mut(&app)
    }
    /// Replace the app's panel. Values, place and a matching draft carry over.
    pub fn insert(&mut self, app: App, source: String, panel: Panel) -> Presentation {
        let previous = self.layers.remove(&app);
        let presentation = previous.as_ref().map_or(self.placement, |l| l.presentation);
        let presentation = match (app, presentation) {
            (App::Local, _) => Presentation::Window,
            (App::Guest(_), Presentation::Inline) => Presentation::Popup,
            _ => presentation,
        };
        let layer = Layer {
            binding: None,
            presentation,
            anchor: previous.as_ref().map_or(self.anchor, |l| l.anchor),
            values: folio_html::Values::new(&panel, previous.as_ref().map(|l| &l.values)),
            draft: previous
                .filter(|old| old.panel.field() == panel.field())
                .and_then(|old| old.draft),
            panel,
            source,
            excluded: vec![],
        };
        self.layers.insert(app, layer);
        if presentation == Presentation::Popup {
            self.focused = Some(app);
        }
        presentation
    }
    pub fn remove(&mut self, app: App) {
        self.layers.remove(&app);
        if self.focused == Some(app) {
            self.focused = None;
        }
    }
    /// The window that shows the app's panel.
    pub fn target(&self, app: App) -> Content {
        if self
            .get(app)
            .is_some_and(|l| l.presentation == Presentation::Window)
        {
            Content::Tool(app)
        } else {
            app.owner()
        }
    }
    pub fn popup(&self, app: App) -> bool {
        self.get(app)
            .is_some_and(|l| l.presentation == Presentation::Popup)
    }
}
pub struct Layer {
    pub binding: Option<Binding>,
    pub presentation: Presentation,
    pub anchor: Anchor,
    pub panel: Panel,
    pub source: String,
    pub draft: Option<String>,
    pub values: folio_html::Values,
    /// Photos left out of the numbering preview.
    pub excluded: Vec<EntryId>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeMode {
    Edit,
    Undo,
    Action(String),
}
pub struct Change {
    pub mode: ChangeMode,
    pub values: Values,
}
pub enum Job {
    Inspect,
    Prepare(Change),
    Apply(Change),
}
pub struct Proposal {
    pub revision: String,
    pub token: String,
    pub note: String,
    pub change: Change,
}

pub struct Binding {
    pub snapshot: Snapshot,
    pub undo: Option<Values>,
    pub draft: Values,
}
impl Binding {
    pub fn new(snapshot: Snapshot, undo: Option<Values>) -> Self {
        let draft = snapshot.values();
        Self {
            snapshot,
            undo,
            draft,
        }
    }
    pub fn grants(&self) -> Vec<Grant> {
        let mut grants = Vec::new();
        for p in &self.snapshot.properties {
            let name = p.name.clone();
            let kind = match &p.kind {
                _ if p.readonly => "read-only",
                Kind::Integer {
                    min,
                    max,
                    step,
                    value,
                } => {
                    grants.push(Grant::Number(Number {
                        name,
                        label: p.label.clone(),
                        min: *min,
                        max: *max,
                        step: *step,
                        initial: *value,
                    }));
                    continue;
                }
                Kind::Boolean { .. } => "boolean",
                Kind::Choice { .. } => "choice",
                Kind::Text { .. } => "text",
            };
            grants.push(Grant::Property { name, kind });
        }
        for c in &self.snapshot.collections {
            let mode = match c.selection.as_ref().map(|s| s.mode) {
                None => "read-only",
                Some(SelectionMode::Single) => "single selection",
                Some(SelectionMode::Multiple) => "multiple selection",
            };
            grants.push(Grant::Collection {
                name: c.name.clone(),
                mode,
            });
        }
        for a in &self.snapshot.actions {
            grants.push(Grant::Action {
                name: a.name.clone(),
                inputs: a.inputs.clone(),
            });
        }
        grants
    }
    pub fn proposed(&self, layer: &Layer) -> Values {
        let mut values = self.snapshot.values();
        for (name, value) in &mut values {
            if !visible(&layer.panel, name) {
                continue;
            }
            if let Some(v) = layer.values.get(name) {
                *value = Value::Integer(v);
            } else if let Some(v) = self.draft.get(name) {
                value.clone_from(v);
            }
        }
        values
    }
    pub fn prepare(&self, layer: &Layer, mode: ChangeMode) -> Result<(Change, Request)> {
        let (values, request) = match &mode {
            ChangeMode::Action(name) => {
                ensure!(
                    visible(&layer.panel, name),
                    "Action is absent from this layout"
                );
                let action = self.snapshot.action(name)?;
                let mut values = self.proposed(layer);
                values.retain(|k, _| action.inputs.contains(k));
                let request = self.snapshot.prepare_action(name, &values)?;
                (values, request)
            }
            ChangeMode::Edit | ChangeMode::Undo => {
                let values = if mode == ChangeMode::Undo {
                    self.undo.clone().context("No undo available")?
                } else {
                    self.proposed(layer)
                };
                let request = self.snapshot.prepare(&values)?;
                (values, request)
            }
        };
        Ok((Change { values, mode }, request))
    }
    pub fn edit(&mut self, name: &str, edit: Edit) -> Result<()> {
        let old = self.draft.get(name).context("Read-only or unknown field")?;
        let next = if let Some(p) = self.snapshot.properties.iter().find(|p| p.name == name) {
            let v = match (&p.kind, edit, old) {
                (Kind::Boolean { .. }, Edit::Toggle, Value::Boolean(b)) => Value::Boolean(!b),
                (Kind::Choice { options, .. }, Edit::Pick(index), _) => {
                    Value::Text(options.get(index).context("Unknown option")?.id.clone())
                }
                (Kind::Text { .. }, Edit::Text(value), _) => Value::Text(value),
                _ => bail!("Wrong property operation"),
            };
            ensure!(p.kind.accepts(&v), "Invalid property value");
            v
        } else {
            let c = self
                .snapshot
                .collections
                .iter()
                .find(|c| c.name == name)
                .context("Unknown collection")?;
            let Edit::Pick(index) = edit else {
                bail!("Choose a collection item")
            };
            c.pick(old, index)?
        };
        self.draft.insert(name.to_string(), next);
        Ok(())
    }
}
pub fn visible(panel: &Panel, key: &str) -> bool {
    panel.blocks.iter().any(|b| b.binding_name() == Some(key))
}

#[derive(Debug)]
pub enum Edit {
    Toggle,
    Pick(usize),
    Text(String),
}
