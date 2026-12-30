use crate::{WindowId, Workspace};

/// The choice is tentative until commit. The live stack must stay in the
/// same order, even when the user steps through minimized windows.
pub struct Switcher {
    candidates: Vec<WindowId>,
    selected: usize,
}

impl Workspace {
    pub fn switcher(&mut self, reverse: bool) -> Option<Switcher> {
        let candidates: Vec<_> = self.recent().collect();
        if candidates.is_empty() || (candidates.len() == 1 && self.active().is_some()) {
            return None;
        }
        self.dismiss_startup_focus();
        let selected = candidates
            .iter()
            .position(|&id| Some(id) == self.active())
            .unwrap_or(0);
        let mut chooser = Switcher {
            candidates,
            selected,
        };
        if reverse || self.active().is_some() {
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

    pub fn valid(&self, ws: &Workspace) -> bool {
        ws.recent().eq(self.candidates.iter().copied())
    }

    pub fn commit(self, ws: &mut Workspace) {
        if self.valid(ws) {
            ws.activate(self.candidates[self.selected]);
        }
    }
}
