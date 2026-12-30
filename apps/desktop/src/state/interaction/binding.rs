//! Translate provider data into host-owned widgets. Numeric inputs still use
//! the panel expression engine. Other drafts stay local to this binding.
use super::*;
use folio_html::{Grant, Number};
use folio_interaction::{Kind, SelectionMode, Value};

pub struct Binding {
    pub snapshot: Snapshot,
    pub undo: Option<Values>,
    pub draft: Values,
    pub stale: bool,
}
impl Binding {
    pub fn new(snapshot: Snapshot, undo: Option<Values>) -> Self {
        let draft = snapshot.values();
        Self {
            snapshot,
            undo,
            draft,
            stale: false,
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
fn visible(panel: &Panel, key: &str) -> bool {
    panel.blocks.iter().any(|b| b.binding_name() == Some(key))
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
            visible(&layer.panel, name),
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
            visible(&layer.panel, &name),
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
        let grants = binding.grants();
        let mut source = String::from("<aside aria-label=\"App controls\">");
        if grants.is_empty() {
            source.push_str("<p>Read-only view</p>");
        }
        for grant in &grants {
            source.push_str(&grant.markup());
        }
        source.push_str("</aside>");
        let mut panel = folio_html::parse_granted(&source, &grants)?.context("Missing panel")?;
        panel.title.clone_from(&binding.snapshot.title);
        for metric in &binding.snapshot.metrics {
            panel.add_local_metric(&metric.expression, metric.label.clone())?;
        }
        self.publish(app, source, Some(panel));
        let layer = self.layers.get_mut(&app).unwrap();
        layer.values = folio_html::Values::new(&layer.panel, None);
        layer.binding = Some(binding);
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
        self.publish(app, src, panel);
        if let Some(layer) = self.layers.get_mut(&app)
            && let Some(mut binding) = binding
            && binding
                .grants()
                .iter()
                .any(|g| visible(&layer.panel, g.name()))
        {
            // A removed draft must never reappear as a hidden proposed edit.
            for (name, value) in binding.snapshot.values() {
                if !visible(&layer.panel, &name) {
                    binding.draft.insert(name, value);
                }
            }
            layer.binding = Some(binding);
        }
    }
}
