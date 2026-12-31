//! Plan a panel replacement without touching the installed layer. The dialog
//! sees public field keys. Approval consumes the same migration decisions.
use super::*;
use folio_html::{Block, Values};

/// Pin any review to its owner and the host request that granted the controls.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ReviewTarget {
    pub(super) owner: App,
    // A Files slot may be reused. Approval belongs to the original window.
    window: Option<folio_shell::WindowId>,
    pub(super) inspection: Option<u64>,
}

impl ReviewTarget {
    pub(super) fn capture(desktop: &Desktop, owner: App) -> Result<Self> {
        Self::at(desktop, owner, desktop.windows.lookup(owner.owner()))
    }

    pub(super) fn at(
        desktop: &Desktop,
        owner: App,
        window: Option<folio_shell::WindowId>,
    ) -> Result<Self> {
        Ok(Self {
            owner,
            window,
            inspection: desktop.current_inspection(owner)?,
        })
    }

    pub(super) fn check(self, desktop: &Desktop, app: App) -> Result<()> {
        ensure!(
            self.owner == app && desktop.context == app && self == Self::capture(desktop, app)?,
            "The app changed. Try again"
        );
        Ok(())
    }
}

pub struct Replacement {
    pub source: String,
    pub panel: Option<Panel>,
    pub drafts: DraftChanges,
    numbers: Values,
}

/// Host commands only need consent for a loss. A model suggestion always
/// gets the full layout review, even when it preserves every edit.
pub enum PanelChange {
    Inspect(DraftChanges),
    Dismiss(DraftChanges),
    CloseWindow(DraftChanges),
    Preset(Replacement),
}

impl PanelChange {
    pub fn drafts(&self) -> &DraftChanges {
        match self {
            Self::Inspect(drafts) | Self::Dismiss(drafts) | Self::CloseWindow(drafts) => drafts,
            Self::Preset(change) => &change.drafts,
        }
    }
}

/// A user command may need to focus the published panel. Startup and
/// background installs leave that decision to their caller.
pub(crate) enum PanelOutcome {
    Pending,
    Updated,
    WindowClosed,
    CloseRequested(folio_wayland::WindowId),
}

pub struct PanelReview {
    target: ReviewTarget,
    pub change: PanelChange,
}

impl PanelReview {
    pub(super) fn needs_provider(&self) -> bool {
        self.target.inspection.is_some() || matches!(self.change, PanelChange::Inspect(_))
    }

    pub fn requests_native_close(&self) -> bool {
        matches!(self.change, PanelChange::CloseWindow(_))
            && matches!(self.target.owner, App::Guest(_))
    }

    pub fn releases_access(&self) -> bool {
        self.target.inspection.is_some()
            && !matches!(self.change, PanelChange::Inspect(_))
            && !self.requests_native_close()
    }
}

#[derive(Default, PartialEq, Eq)]
pub struct DraftChanges {
    pub kept: Vec<String>,
    pub discarded: Vec<String>,
    pub reset: Vec<String>,
    pub clears_exclusions: bool,
    pub clears_undo: bool,
}

impl DraftChanges {
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty() && !self.has_loss()
    }

    fn has_loss(&self) -> bool {
        !self.discarded.is_empty()
            || !self.reset.is_empty()
            || self.clears_exclusions
            || self.clears_undo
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
    /// Only a layout edit within the same authority can keep drafts.
    /// Dismissal and new inspections have no migration destination.
    pub(super) fn draft_changes(&self, destination: Option<(&Panel, &Values)>) -> DraftChanges {
        let next = destination.map(|(panel, _)| panel);
        let mut drafts = DraftChanges::default();
        // Compare the actual result of numeric migration. The HTML crate
        // owns the range and step rules.
        for (key, current) in self.number_edits() {
            match destination.and_then(|(_, values)| values.get(key)) {
                Some(value) if current != value => drafts.reset.push(key.to_owned()),
                value => drafts.record(key, value.is_some()),
            }
        }
        if self.draft.is_some()
            && let Some(key) = self.panel.field()
        {
            drafts.record(key, next.and_then(Panel::field) == Some(key));
        }
        if let Some(binding) = &self.binding {
            for key in binding.edited_fields() {
                drafts.record(key, next.is_some_and(|p| p.has_binding(key)));
            }
            drafts.clears_undo = binding.undo.is_some() && !next.is_some_and(Panel::uses_grants);
        }
        drafts
    }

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

    pub(super) fn from_inspection(inspection: folio_html::Inspection) -> Self {
        Self {
            source: inspection.source,
            numbers: Values::new(&inspection.panel, None),
            panel: Some(inspection.panel),
            drafts: DraftChanges::default(),
        }
    }
}

impl Desktop {
    pub(super) fn draft_changes(
        &self,
        app: App,
        destination: Option<(&Panel, &Values)>,
    ) -> DraftChanges {
        let Some(old) = self.layer(app) else {
            return DraftChanges::default();
        };
        let mut drafts = old.draft_changes(destination);
        // Exclusions belong to one listing. Navigation may already have
        // retired some or all of the IDs.
        if let Some(browser) = self.browsers.get(&app) {
            drafts.clears_exclusions = old
                .excluded
                .iter()
                .any(|&id| browser.files.entry(id).is_some());
        }
        drafts
    }

    /// Always account for the installed layer, even when none of its
    /// values may cross into the destination.
    fn plan_replacement(
        &self,
        app: App,
        source: String,
        panel: Option<Panel>,
        migration: Option<&Layer>,
    ) -> Replacement {
        let numbers = panel
            .as_ref()
            .map(|p| Values::new(p, migration.map(|old| &old.values)))
            .unwrap_or_default();
        let destination = migration.and(panel.as_ref()).map(|p| (p, &numbers));
        let drafts = self.draft_changes(app, destination);
        Replacement {
            source,
            panel,
            numbers,
            drafts,
        }
    }

    pub(super) fn plan_edit(&self, app: App, source: String, panel: Option<Panel>) -> Replacement {
        self.plan_replacement(app, source, panel, self.layer(app))
    }

    pub fn install(&mut self, app: App, source: String) -> Result<PanelOutcome> {
        self.ensure_instance(app)?;
        let Some(panel) = folio_html::parse(app.capabilities(), &source)? else {
            return self.dismiss(app);
        };
        // A local preset cannot read a private value through a matching key.
        let migration = self.layer(app).filter(|old| old.binding.is_none());
        let change = self.plan_replacement(app, source, Some(panel), migration);
        self.request_panel_change(app, PanelChange::Preset(change))
    }

    pub(super) fn dismiss(&mut self, app: App) -> Result<PanelOutcome> {
        let drafts = self.draft_changes(app, None);
        self.request_panel_change(app, PanelChange::Dismiss(drafts))
    }

    pub(super) fn request_panel_change(
        &mut self,
        app: App,
        change: PanelChange,
    ) -> Result<PanelOutcome> {
        if !change.drafts().has_loss() {
            return self.apply_panel_change(app, change);
        }
        let target = ReviewTarget::capture(self, app)?;
        // A preset supersedes a running Ask turn even while consent is pending.
        self.cancel_generation();
        self.context = app;
        self.dialog = Some(Dialog::PanelReview(PanelReview { target, change }));
        Ok(PanelOutcome::Pending)
    }

    pub(super) fn confirm_panel(&mut self, app: App) -> Result<PanelOutcome> {
        let Some(Dialog::PanelReview(review)) = self.dialog.take() else {
            bail!("Review the panel change first")
        };
        review.target.check(self, app)?;
        self.apply_panel_change(app, review.change)
    }

    fn apply_panel_change(&mut self, app: App, change: PanelChange) -> Result<PanelOutcome> {
        match change {
            PanelChange::Inspect(_) => {
                self.send_inspection(app)?;
                return Ok(PanelOutcome::Pending);
            }
            PanelChange::CloseWindow(_) => return Ok(self.apply_window_close(app)),
            PanelChange::Dismiss(_) => {
                let target = self.panel_target(app);
                let background =
                    matches!(target, Content::Tool(_)) && self.windows.active() != Some(target);
                self.dismiss_panel(app);
                // Return from the foreground tool to its owner. Closing a
                // background tool must not raise (or unminimize) its owner.
                if background {
                    return Ok(PanelOutcome::WindowClosed);
                }
            }
            PanelChange::Preset(change) => self.publish(app, change, None),
        }
        Ok(PanelOutcome::Updated)
    }

    fn dismiss_panel(&mut self, app: App) {
        self.discard(app);
        self.cancel();
    }

    pub(super) fn publish(&mut self, app: App, change: Replacement, inspection: Option<Binding>) {
        let keeps_access = change.keeps_access();
        let Some(panel) = change.panel else {
            return self.dismiss_panel(app);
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
                current.adopt_layout(&change.drafts.kept);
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
