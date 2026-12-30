//! Translate provider data into host-owned widgets. Numeric inputs still use
//! the panel expression engine. Other drafts stay local to this binding.
use super::*;
use folio_html::Grant;
use folio_interaction::{Kind, Value};

pub struct Binding {
    /// Host request that issued this snapshot, independent of provider revision text.
    pub(in crate::state) issued_by: u64,
    pub snapshot: Snapshot,
    pub undo: Option<Values>,
    pub draft: Values,
    pub stale: bool,
}
impl Binding {
    pub(super) fn new(issued_by: u64, snapshot: Snapshot, undo: Option<Values>) -> Self {
        let draft = snapshot.values();
        Self {
            issued_by,
            snapshot,
            undo,
            draft,
            stale: false,
        }
    }
    pub fn grants(&self) -> Vec<Grant> {
        Grant::from_snapshot(&self.snapshot)
    }
    pub fn proposed(&self, layer: &Layer) -> Values {
        let mut values = self.snapshot.values();
        for (name, value) in &mut values {
            if !layer.panel.has_binding(name) {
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
        let Some(Value::Text(value)) = b.draft.get(&name) else {
            bail!("Missing text")
        };
        self.dialog = Some(Dialog::Property {
            name,
            label: p.label.clone(),
            value: value.clone(),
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
        self.publish(
            app,
            inspection.source,
            Some(inspection.panel),
            PanelUpdate::Inspection,
        );
        self.layers.get_mut(&app).unwrap().binding = Some(binding);
        self.context = app;
        self.windows.activate(self.panel_target(app));
        Ok(())
    }
    /// Keep the validated layout, expressions and focus. A fresh revision
    /// replaces all drafts. Only integer defaults live inside the panel.
    pub(super) fn replace_binding(&mut self, app: App, binding: Binding) -> Result<()> {
        let layer = self.layers.get_mut(&app).context("Missing panel")?;
        let old = layer.binding.as_ref().context("Missing grant")?;
        ensure!(
            old.snapshot.same_schema(&binding.snapshot)
                && old.snapshot.revision != binding.snapshot.revision,
            "Target changed. Check the app and refresh"
        );
        for block in &mut layer.panel.blocks {
            if let folio_html::Block::Number(n) = block
                && let Some(Value::Integer(value)) = binding.draft.get(&n.name)
            {
                n.initial = *value;
            }
        }
        layer.values = folio_html::Values::new(&layer.panel, None);
        layer.binding = Some(binding);
        Ok(())
    }
    pub(in crate::state) fn parse_proposal(&self, app: App, html: &str) -> Result<Option<Panel>> {
        if let Some(binding) = self.binding(app) {
            folio_html::parse_granted(html, &binding.grants())
        } else {
            folio_html::parse(app.capabilities(), html)
        }
    }
    pub(in crate::state) fn accept_proposal(
        &mut self,
        app: App,
        src: String,
        panel: Option<Panel>,
    ) {
        let binding = self.layers.get_mut(&app).and_then(|l| l.binding.take());
        self.publish(app, src, panel, PanelUpdate::Edit);
        if let Some(layer) = self.layers.get_mut(&app)
            && let Some(mut binding) = binding
            && layer.panel.uses_grants(binding.snapshot.binding_names())
        {
            // A removed draft must never reappear as a hidden proposed edit.
            for (name, value) in binding.snapshot.values() {
                if !layer.panel.has_binding(&name) {
                    binding.draft.insert(name, value);
                }
            }
            layer.binding = Some(binding);
        }
    }
}
