//! Publish fully validated snapshots and reconcile presentation state together.
use crate::{FormState, Schema, chrome::PanelLayout};
use anyhow::Result;
use folio_runtime::{Runtime, Transition};

pub struct Interface<S: Schema> {
    pub(crate) runtime: Runtime<S>,
    pub(crate) offer: Option<folio_runtime::assistant::Proposal<S>>,
    pub forms: FormState,
    pub panel_layout: PanelLayout,
}
impl<S: Schema> std::ops::Deref for Interface<S> {
    type Target = Runtime<S>;
    fn deref(&self) -> &Runtime<S> {
        &self.runtime
    }
}
impl<S: Schema> Interface<S> {
    pub fn new(base: &str) -> Result<Self> {
        Ok(Self {
            runtime: Runtime::new(base)?,
            offer: None,
            forms: FormState::default(),
            panel_layout: PanelLayout::default(),
        })
    }
    pub fn render_parts(&mut self) -> (&Runtime<S>, &mut FormState, &mut PanelLayout) {
        (&self.runtime, &mut self.forms, &mut self.panel_layout)
    }
    pub fn apply(&mut self, patch: &str) -> Result<()> {
        self.transaction(&[patch])
    }
    pub fn transaction(&mut self, patches: &[&str]) -> Result<()> {
        if !patches.is_empty() {
            self.publish(self.runtime.with_patches(patches)?);
        }
        Ok(())
    }
    pub(crate) fn publish(&mut self, transition: Transition<S>) {
        let Transition { next, retained } = transition;
        let panel = next.layout.panel.as_ref();
        let previous = self.runtime.layout.panel.as_ref();
        if previous.and_then(|p| p.list()).map(|(_, feed)| feed)
            != panel.and_then(|p| p.list()).map(|(_, feed)| feed)
        {
            self.forms.first_page();
        }
        self.panel_layout.committed(previous, panel, &retained);
        self.forms.reconcile(panel, &retained);
        self.offer = None;
        self.runtime = next;
    }
    /// Swap a panel and its optional built-in modifier in one transaction.
    /// A user-created dependent layer prevents the swap until removed.
    pub fn panel(
        &mut self,
        target: Option<(&str, &str)>,
        modifier: Option<(&str, &str)>,
    ) -> Result<()> {
        let current = self.layout.panel.as_ref().map(|p| p.owner.as_str());
        let mut steps = Vec::new();
        let (undo, drop);
        if let Some(owner) = current {
            if let Some((parent, name)) = modifier
                && owner == parent
                && self.has(name)
            {
                undo = format!("@drop {name};");
                steps.push(undo.as_str());
            }
            drop = format!("@drop {owner};");
            steps.push(drop.as_str());
        }
        if let Some((name, patch)) = target
            && current != Some(name)
        {
            steps.push(patch);
        }
        self.transaction(&steps)
    }
}
