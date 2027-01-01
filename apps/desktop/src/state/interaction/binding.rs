//! Translate provider data into host-owned widgets. Numeric inputs still use
//! the panel expression engine. Other drafts stay local to this binding.
use super::*;
use crate::panels::visible;
use folio_interaction::{Kind, Value};
impl Desktop {
    pub(in crate::state) fn edit_property(
        &mut self,
        app: App,
        name: &str,
        edit: Edit,
    ) -> Result<()> {
        let layer = self.panels.get_mut(app).context("Missing panel")?;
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
        let layer = self.panels.get(app).context("Missing panel")?;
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
        let dialog = Dialog::Property {
            label: p.label.clone(),
            value: value.clone(),
            max_length,
            name,
        };
        self.open_dialog(app, dialog);
        Ok(())
    }
    pub(in crate::state) fn save_property(&mut self, app: App, text: &str) -> Result<()> {
        let Some(Modal {
            kind: Dialog::Property { name, .. },
            ..
        }) = &self.dialog
        else {
            bail!("No active field")
        };
        self.edit_property(app, &name.clone(), Edit::Text(text.into()))?;
        self.cancel();
        Ok(())
    }
    pub(super) fn show_binding(&mut self, app: App, binding: Binding, reuse: bool) -> Result<()> {
        let grants = binding.grants();
        let mut default = String::from("<aside aria-label=\"App controls\">");
        if grants.is_empty() {
            default.push_str("<p>Read-only view</p>");
        }
        for grant in &grants {
            default.push_str(&grant.markup());
        }
        default.push_str("</aside>");
        let source = if reuse {
            self.panels
                .get(app)
                .context("Missing panel")?
                .source
                .clone()
        } else {
            default.clone()
        };
        let mut panel = folio_html::parse_granted(&source, &grants)?.context("Missing panel")?;
        if source == default {
            panel.title.clone_from(&binding.snapshot.title);
            for metric in &binding.snapshot.metrics {
                panel.add_local_metric(&metric.expression, metric.label.clone())?;
            }
        }
        self.publish(app, source, Some(panel));
        let layer = self.panels.get_mut(app).unwrap();
        layer.values = folio_html::Values::new(&layer.panel, None);
        layer.binding = Some(binding);
        self.windows.activate(self.panels.target(app));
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
        let binding = self.panels.get_mut(app).and_then(|l| l.binding.take());
        self.publish(app, src, panel);
        if let Some(layer) = self.panels.get_mut(app)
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
