//! Navigation can redirect a window to its blocking prompt. Literal
//! activation (for example a pointer press) still addresses the window.
use crate::{WindowId, Workspace};
use std::collections::BTreeMap;

/// Temporary navigation constraints for live windows. Ordinary windows
/// need no entry. Waiting windows retain their layout and launchers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Navigation {
    Waiting,
    Modal(WindowId),
}

impl Workspace {
    /// Replace the current constraints without changing focus. The host
    /// resolves any explicit handoff before asking for a fallback.
    pub fn set_navigation(&mut self, rules: impl IntoIterator<Item = (WindowId, Navigation)>) {
        self.navigation = rules.into_iter().collect();
    }

    pub(super) fn waiting(&self, id: WindowId) -> bool {
        self.navigation.get(&id) == Some(&Navigation::Waiting)
    }

    /// Follow the same route as the switcher, preserving the layout.
    /// A stale owner cannot select a surviving child.
    pub fn navigate(&mut self, id: WindowId) -> bool {
        if !self.recent().any(|key| key == id) {
            return false;
        }
        let target = self.navigation_targets()(id);
        self.activate(target);
        true
    }

    // Only uninterrupted modal chains redirect navigation. A palette
    // with a modal child stays independent of its document. Fold from
    // leaves once per decision. A cycle never finishes, so no member
    // can redirect a selection.
    pub(super) fn navigation_targets(&self) -> impl Fn(WindowId) -> WindowId + use<> {
        #[derive(Default)]
        struct Branch {
            parent: Option<WindowId>,
            remaining: usize,
            best: Option<(usize, WindowId)>,
        }
        let mut branches = BTreeMap::<WindowId, Branch>::new();
        if !self.navigation.is_empty() {
            for &child in &self.tiles {
                if let Some(&Navigation::Modal(parent)) = self.navigation.get(&child) {
                    branches.entry(child).or_default().parent = Some(parent);
                    branches.entry(parent).or_default().remaining += 1;
                }
            }
        }
        let mut ready: Vec<_> = branches
            .iter()
            .filter_map(|(&id, branch)| (branch.remaining == 0).then_some(id))
            .collect();
        while let Some(id) = ready.pop() {
            let branch = &branches[&id];
            let Some(parent) = branch.parent else {
                continue;
            };
            // Break equal-depth ties by creation order, never by
            // recency. Selecting a prompt cannot change the winner.
            let (depth, prompt) = branch.best.unwrap_or((0, id));
            let owner = branches.get_mut(&parent).unwrap();
            owner.best = owner.best.max(Some((depth + 1, prompt)));
            owner.remaining -= 1;
            if owner.remaining == 0 {
                ready.push(parent);
            }
        }
        move |id| {
            branches
                .get(&id)
                .filter(|branch| branch.remaining == 0)
                .and_then(|branch| branch.best)
                .map_or(id, |(_, prompt)| prompt)
        }
    }
}
