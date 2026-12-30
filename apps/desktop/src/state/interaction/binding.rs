//! Translate provider data into host-owned widgets. Numeric inputs still use
//! the panel expression engine. Other drafts stay local to this binding.
use super::*;
use folio_interaction::{Collection, Kind, Property, Value};

/// A notification can race a confirmed write. Only the verified reply
/// determines whether this is a background reset or a write receipt.
pub(super) enum RevisionSource {
    Refresh,
    Receipt(Option<Values>),
}

/// Public field keys only. Never retain old values or selected rows.
#[derive(PartialEq)]
pub struct RefreshNotice {
    pub discarded: Vec<String>,
    pub undo_lost: bool,
}

pub struct Binding {
    /// Host request that issued this snapshot, independent of provider revision text.
    pub(in crate::state) issued_by: u64,
    pub snapshot: Snapshot,
    pub undo: Option<Values>,
    pub notice: Option<Arc<RefreshNotice>>,
    // Only changed non-numeric inputs. The snapshot owns defaults, and
    // Layer::values owns all writable integers used by expressions.
    edits: Values,
    pub stale: bool,
}
impl Binding {
    pub(super) fn new(issued_by: u64, snapshot: Snapshot) -> Self {
        Self {
            issued_by,
            snapshot,
            undo: None,
            notice: None,
            edits: Values::new(),
            stale: false,
        }
    }
    pub(in crate::state) fn edited_fields(&self) -> impl Iterator<Item = &str> {
        self.edits.keys().map(String::as_str)
    }

    pub(in crate::state) fn adopt_layout(&mut self, keys: &[String]) {
        self.edits.retain(|key, _| keys.contains(key));
        self.notice = None;
    }

    fn refresh_notice(&self, layer: &Layer, next: &Snapshot) -> Option<Arc<RefreshNotice>> {
        let mut numbers = layer.number_edits().peekable();
        let mut discarded = Vec::new();
        // Don't assemble a private value map on clean updates. Local numbers
        // have no app entry and always return to their layout defaults.
        if !self.edits.is_empty() || numbers.peek().is_some() {
            let incoming = next.values();
            for (key, n) in numbers {
                if incoming.get(key) != Some(&Value::Integer(n)) {
                    discarded.push(key.to_owned());
                }
            }
            for (key, value) in &self.edits {
                if incoming.get(key) != Some(value) {
                    discarded.push(key.clone());
                }
            }
        }
        let undo_lost = self.undo.is_some();
        if discarded.is_empty() && !undo_lost {
            // Another tick may arrive before the user returns to this panel.
            self.notice.clone()
        } else {
            Some(Arc::new(RefreshNotice {
                discarded,
                undo_lost,
            }))
        }
    }

    pub fn property(&self, p: &Property) -> Value {
        self.edits
            .get(&p.name)
            .cloned()
            .unwrap_or_else(|| p.kind.value())
    }

    pub fn selection<'a>(&'a self, c: &'a Collection) -> &'a [String] {
        match self.edits.get(&c.name) {
            Some(Value::Selection(ids)) => ids,
            _ => c.selection.as_ref().map_or(&[], |s| s.selected.as_slice()),
        }
    }

    /// Rendering only needs to know if a settings review is available.
    /// Materialize complete, private arguments only for an actual request.
    pub fn has_changes(&self, layer: &Layer) -> bool {
        !self.edits.is_empty()
            || layer
                .number_edits()
                .any(|(key, _)| layer.panel.has_binding(key))
    }

    pub fn proposed(&self, layer: &Layer) -> Values {
        let mut values = self.snapshot.values();
        for (name, value) in &mut values {
            if !layer.panel.has_binding(name) {
                continue;
            }
            if let Some(v) = layer.values.get(name) {
                *value = Value::Integer(v);
            } else if let Some(v) = self.edits.get(name) {
                value.clone_from(v);
            }
        }
        values
    }
    pub fn prepare(&self, layer: &Layer, mode: ChangeMode) -> Result<(Change, Request)> {
        let (values, request) = match &mode {
            ChangeMode::Action(name) => {
                ensure!(
                    layer.panel.has_binding(name),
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
    fn edit(&mut self, name: &str, edit: Edit) -> Result<()> {
        let (initial, next) =
            if let Some(p) = self.snapshot.properties.iter().find(|p| p.name == name) {
                ensure!(!p.readonly, "Read-only field");
                let initial = p.kind.value();
                let old = self.edits.get(name).unwrap_or(&initial);
                let v = match (&p.kind, edit, old) {
                    (Kind::Boolean { .. }, Edit::Toggle, Value::Boolean(b)) => Value::Boolean(!b),
                    (Kind::Choice { options, .. }, Edit::Pick(index), _) => {
                        Value::Text(options.get(index).context("Unknown option")?.id.clone())
                    }
                    (Kind::Text { .. }, Edit::Text(value), _) => Value::Text(value),
                    _ => bail!("Wrong property operation"),
                };
                ensure!(p.kind.accepts(&v), "Invalid property value");
                (initial, v)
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
                let selection = c.selection.as_ref().context("Read-only collection")?;
                let initial = Value::Selection(selection.selected.clone());
                let v = c.pick(self.edits.get(name).unwrap_or(&initial), index)?;
                (initial, v)
            };
        if next == initial {
            self.edits.remove(name);
        } else {
            self.edits.insert(name.to_owned(), next);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum Edit {
    Toggle,
    Pick(usize),
    Text(String),
}
impl Desktop {
    pub(in crate::state) fn edit_property(
        &mut self,
        app: App,
        name: &str,
        edit: Edit,
    ) -> Result<()> {
        let layer = self.layers.get_mut(&app).context("Missing panel")?;
        ensure!(
            layer.panel.has_binding(name),
            "Field is absent from this layout"
        );
        layer
            .binding
            .as_mut()
            .context("Missing grant")?
            .edit(name, edit)
    }
    pub(in crate::state) fn open_property(&mut self, app: App, name: String) -> Result<()> {
        let layer = self.layer(app).context("Missing panel")?;
        ensure!(
            layer.panel.has_binding(&name),
            "Field is absent from this layout"
        );
        let b = layer.binding.as_ref().context("Missing grant")?;
        let p = b
            .snapshot
            .properties
            .iter()
            .find(|p| p.name == name && !p.readonly)
            .context("Unknown field")?;
        let Kind::Text { max_length, .. } = p.kind else {
            bail!("Expected text")
        };
        let Value::Text(value) = b.property(p) else {
            bail!("Missing text")
        };
        self.dialog = Some(Dialog::Property {
            name,
            label: p.label.clone(),
            value,
            max_length,
        });
        self.context = app;
        Ok(())
    }
    pub(in crate::state) fn save_property(&mut self, app: App, text: &str) -> Result<()> {
        let Some(Dialog::Property { name, .. }) = &self.dialog else {
            bail!("No active field")
        };
        self.edit_property(app, &name.clone(), Edit::Text(text.into()))?;
        self.cancel();
        Ok(())
    }
    pub(super) fn show_binding(&mut self, app: App, binding: Binding) -> Result<()> {
        let inspection = folio_html::Inspection::new(&binding.snapshot)?;
        let change = Replacement::new(inspection.source, Some(inspection.panel), None);
        self.publish(app, change, Some(binding));
        self.context = app;
        self.windows.activate(self.panel_target(app));
        Ok(())
    }
    /// Keep the validated layout, expressions and focus. A fresh revision
    /// replaces all drafts. Only integer defaults live inside the panel.
    pub(super) fn replace_binding(
        &mut self,
        app: App,
        id: u64,
        snapshot: Snapshot,
        source: RevisionSource,
    ) -> Result<()> {
        let layer = self.layers.get_mut(&app).context("Missing panel")?;
        let old = layer.binding.as_ref().context("Missing grant")?;
        ensure!(
            old.snapshot.same_schema(&snapshot) && old.snapshot.revision != snapshot.revision,
            "Target changed. Check the app and refresh"
        );
        let mut binding = Binding::new(id, snapshot);
        match source {
            RevisionSource::Refresh => {
                binding.notice = old.refresh_notice(layer, &binding.snapshot)
            }
            RevisionSource::Receipt(undo) => binding.undo = undo,
        }
        for block in &mut layer.panel.blocks {
            if let folio_html::Block::BoundNumber(n) = block {
                let property = binding
                    .snapshot
                    .properties
                    .iter()
                    .find(|p| p.name == n.name)
                    .context("Missing number")?;
                let Kind::Integer { value, .. } = property.kind else {
                    bail!("Expected a number")
                };
                n.initial = value;
            }
        }
        layer.values = folio_html::Values::new(&layer.panel, None);
        layer.binding = Some(binding);
        Ok(())
    }
}
