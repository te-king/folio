//! Plan a panel replacement without touching the installed layer. The dialog
//! sees public field keys. Approval consumes the same migration decisions.
use super::*;
use folio_html::{Block, Values};

pub struct Replacement {
    pub source: String,
    pub panel: Option<Panel>,
    pub drafts: DraftChanges,
    numbers: Values,
}

#[derive(Default)]
pub struct DraftChanges {
    pub kept: Vec<String>,
    pub discarded: Vec<String>,
    pub reset: Vec<String>,
    pub clears_exclusions: bool,
}

impl DraftChanges {
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
            && self.discarded.is_empty()
            && self.reset.is_empty()
            && !self.clears_exclusions
    }

    fn record(&mut self, key: &str, keep: bool) {
        let group = if keep {
            &mut self.kept
        } else {
            &mut self.discarded
        };
        group.push(key.to_owned());
    }
}

impl Layer {
    /// Local and app integers share the expression engine. Compare with the
    /// defaults of this layer, which are refreshed on a new app revision.
    pub(super) fn number_edits(&self) -> impl Iterator<Item = (&str, i64)> {
        self.panel.blocks.iter().filter_map(|block| {
            let (Block::Number(n) | Block::BoundNumber(n)) = block else {
                return None;
            };
            let current = self.values.get(&n.name)?;
            (current != n.initial).then_some((n.name.as_str(), current))
        })
    }
}

impl Replacement {
    pub fn keeps_access(&self) -> bool {
        self.panel.as_ref().is_some_and(Panel::uses_grants)
    }

    /// Only pass a previous layer from the same window and authority.
    pub(super) fn new(source: String, panel: Option<Panel>, previous: Option<&Layer>) -> Self {
        let next = panel.as_ref();
        let numbers = next
            .map(|p| Values::new(p, previous.map(|old| &old.values)))
            .unwrap_or_default();
        let mut drafts = DraftChanges::default();
        if let Some(old) = previous {
            // Compare the actual result of numeric migration. The HTML crate
            // alone decides whether the new range and step accept a value.
            for (key, current) in old.number_edits() {
                match numbers.get(key) {
                    Some(value) if current != value => drafts.reset.push(key.to_owned()),
                    value => drafts.record(key, value.is_some()),
                }
            }
            if old.draft.is_some()
                && let Some(key) = old.panel.field()
            {
                drafts.record(key, next.and_then(Panel::field) == Some(key));
            }
            if let Some(binding) = &old.binding {
                for key in binding.edited_fields() {
                    drafts.record(key, next.is_some_and(|p| p.has_binding(key)));
                }
            }
        }
        Self {
            source,
            panel,
            drafts,
            numbers,
        }
    }
}

impl Desktop {
    pub(super) fn plan_edit(&self, app: App, source: String, panel: Option<Panel>) -> Replacement {
        let old = self.layer(app);
        let mut change = Replacement::new(source, panel, old);
        // Excluded photos are specific to one listing. Navigation may
        // already have retired those IDs before the suggestion arrived.
        if let Some((layer, browser)) = old.zip(self.browsers.get(&app)) {
            change.drafts.clears_exclusions = layer
                .excluded
                .iter()
                .any(|&id| browser.files.entry(id).is_some());
        }
        change
    }

    pub fn install(&mut self, app: App, source: String) -> Result<()> {
        self.ensure_instance(app)?;
        let panel = folio_html::parse(app.capabilities(), &source)?;
        // Local presets cannot inherit private app values by matching names.
        let previous = self.layer(app).filter(|layer| layer.binding.is_none());
        let change = Replacement::new(source, panel, previous);
        self.publish(app, change, None);
        Ok(())
    }

    pub(super) fn publish(&mut self, app: App, change: Replacement, inspection: Option<Binding>) {
        let keeps_access = change.keeps_access();
        let Some(panel) = change.panel else {
            self.discard(app);
            self.cancel();
            return;
        };
        let previous = self.layers.remove(&app);
        let mut presentation = previous
            .as_ref()
            .map_or(self.default_presentation, |l| l.presentation);
        if app == App::Local {
            presentation = Presentation::Window;
        }
        if matches!(app, App::Guest(_)) && presentation == Presentation::Inline {
            presentation = Presentation::Popup;
        }
        let anchor = previous.as_ref().map_or(self.anchor, |l| l.anchor);
        let mut binding = inspection;
        let mut draft = None;
        if let Some(old) = previous {
            if let Some(key) = old.panel.field()
                && change.drafts.kept.iter().any(|k| k == key)
            {
                draft = old.draft;
            }
            if binding.is_none()
                && keeps_access
                && let Some(mut current) = old.binding
            {
                current.retain_edits(&change.drafts.kept);
                binding = Some(current);
            }
        }
        self.layers.insert(
            app,
            Layer {
                binding,
                panel,
                source: change.source,
                draft,
                values: change.numbers,
                excluded: vec![],
                presentation,
                anchor,
            },
        );
        if presentation == Presentation::Window {
            self.windows.activate(Content::Tool(app));
        }
        if presentation == Presentation::Popup {
            self.popup_focus = Some(app);
        }
        self.cancel();
    }
}
