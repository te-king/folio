use crate::{WindowId, Workspace};
use std::collections::BTreeMap;

/// The choice is tentative until commit. The live stack must stay in the
/// same order, even when the user steps through minimized windows.
pub struct Switcher {
    // Capture both the original order and each effective destination.
    // Losing a blocked owner can leave the visible list unchanged.
    order: Vec<(WindowId, WindowId)>,
    candidates: Vec<WindowId>,
    selected: usize,
}

impl Workspace {
    /// A client may direct several entries to the same live window.
    /// Present it once, at the most recent position in its group.
    pub fn switcher(
        &mut self,
        reverse: bool,
        target: impl Fn(WindowId) -> WindowId,
    ) -> Option<Switcher> {
        let order: Vec<_> = self.recent().map(|id| (id, target(id))).collect();
        let mut candidates = Vec::with_capacity(order.len());
        if order.iter().all(|(id, dest)| id == dest) {
            candidates.extend(order.iter().map(|&(id, _)| id));
        } else {
            // Only grouped choices need a membership index. Reject a
            // stale destination before a renderer sees the candidate.
            let mut listed: BTreeMap<_, _> = self.recent().map(|id| (id, false)).collect();
            for &(_, dest) in &order {
                let seen = listed.get_mut(&dest)?;
                if !*seen {
                    candidates.push(dest);
                    *seen = true;
                }
            }
        }
        if candidates.is_empty() || (candidates.len() == 1 && self.active() == Some(candidates[0]))
        {
            return None;
        }
        self.dismiss_startup_focus();
        let selected = candidates.iter().position(|&id| Some(id) == self.active());
        let mut chooser = Switcher {
            order,
            candidates,
            selected: selected.unwrap_or(0),
        };
        if reverse || selected.is_some() {
            chooser.step(reverse);
        }
        Some(chooser)
    }
}

impl Switcher {
    pub fn candidates(&self) -> &[WindowId] {
        &self.candidates
    }
    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn step(&mut self, reverse: bool) {
        let n = self.candidates.len();
        let delta = if reverse { n - 1 } else { 1 };
        self.selected = (self.selected + delta) % n;
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.candidates.len() {
            return false;
        }
        self.selected = index;
        true
    }

    pub fn valid(&self, ws: &Workspace, target: impl Fn(WindowId) -> WindowId) -> bool {
        ws.recent()
            .map(|id| (id, target(id)))
            .eq(self.order.iter().copied())
    }

    pub fn commit(self, ws: &mut Workspace, target: impl Fn(WindowId) -> WindowId) -> bool {
        if !self.valid(ws, target) {
            return false;
        }
        ws.activate(self.candidates[self.selected]);
        true
    }
}
