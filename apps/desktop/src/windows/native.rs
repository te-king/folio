//! Focus relationships for native toplevels. The compositor owns xdg
//! semantics. These links never grant inspection or action permission.
use super::{Content, Surface, WindowBindings};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct NativeFocus {
    parents: BTreeMap<Surface, Surface>,
    // An xdg-toplevel may announce its parent after creation but before
    // attaching a buffer. Only the original foreground window can yield
    // focus on first map. A restored window already has a placement.
    awaiting_map: BTreeMap<Surface, Surface>,
}

impl NativeFocus {
    fn reparent(&mut self, child: Surface, parent: Option<Surface>) {
        if let Some(parent) = parent.filter(|p| p.client == child.client && *p != child) {
            self.parents.insert(child, parent);
        } else {
            self.parents.remove(&child);
        }
    }

    pub(super) fn closed(&mut self, id: Surface) {
        self.parents.remove(&id);
        self.parents.retain(|_, parent| *parent != id);
        self.awaiting_map.remove(&id);
        self.awaiting_map.retain(|_, owner| *owner != id);
    }

    pub fn arriving(&mut self, id: Surface, owner: Surface) {
        if id.client == owner.client {
            self.awaiting_map.insert(id, owner);
        }
    }

    pub fn first_map(&mut self, id: Surface) -> Option<Surface> {
        self.awaiting_map.remove(&id)
    }

    // Return the top of the path (stopping at the requested owner) and
    // distance. Bound the walk even if the client provides a cycle.
    fn path(&self, owner: Surface, mut id: Surface) -> Option<(Surface, usize)> {
        if owner.client != id.client {
            return None;
        }
        for depth in 0..=self.parents.len() {
            if id == owner {
                return Some((owner, depth));
            }
            let Some(parent) = self.parents.get(&id) else {
                return Some((id, depth));
            };
            id = *parent;
        }
        None
    }

    /// A reviewed dialog may block its parent. Close it first, retaining
    /// review order for independent documents.
    pub fn depth(&self, owner: Surface, id: Surface) -> Option<usize> {
        let (root, depth) = self.path(owner, id)?;
        (root == owner).then_some(depth)
    }

    /// Prefer the deepest explicit descendant. Unparented arrivals are a
    /// fallback for clients that omit set_parent. A different document's
    /// child can never take focus by arriving later on the same connection.
    pub fn preferred(
        &self,
        owner: Surface,
        arrivals: &BTreeSet<Surface>,
        eligible: impl Fn(Surface) -> bool,
    ) -> Option<Surface> {
        arrivals
            .iter()
            .copied()
            .filter(|&id| id != owner && eligible(id))
            .filter_map(|id| {
                let (root, depth) = self.path(owner, id)?;
                (root == owner || arrivals.contains(&root)).then_some((root == owner, depth, id))
            })
            .max()
            .map(|(_, _, id)| id)
    }
}

impl WindowBindings {
    pub fn update_parents(&mut self, changes: BTreeMap<Surface, Option<Surface>>) {
        // Changes can cover a surface created and destroyed within a single dispatch.
        for (child, parent) in changes {
            if self.names.contains_key(&child) {
                self.native
                    .reparent(child, parent.filter(|id| self.names.contains_key(id)));
            }
        }
    }

    pub fn activate_arrival(
        &mut self,
        foreground: Option<Surface>,
        arrivals: &BTreeSet<Surface>,
    ) -> bool {
        let Some(owner) = foreground.filter(|_| !arrivals.is_empty() && self.guest() == foreground)
        else {
            return false;
        };
        let Some(id) = self.native.preferred(owner, arrivals, |id| {
            self.lookup(Content::Native(id))
                .is_some_and(|key| !self.shell.minimized(key))
        }) else {
            return false;
        };
        self.activate(Content::Native(id));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, Mode};

    #[test]
    fn related_dialog_precedes_a_newer_unparented_window_until_detached() {
        let mut focus = NativeFocus::default();
        let owner = Surface::first(0);
        let child = Surface {
            client: 0,
            number: 1,
        };
        let peer = Surface {
            client: 0,
            number: 2,
        };
        let other = Surface::first(1);
        let candidates = BTreeSet::from([peer, child, other]);
        focus.reparent(child, Some(owner));
        assert_eq!(focus.preferred(owner, &candidates, |_| true), Some(child));
        focus.reparent(child, None);
        assert_eq!(focus.preferred(owner, &candidates, |_| true), Some(peer));
        assert_eq!(focus.preferred(owner, &candidates, |id| id == other), None);
    }

    #[test]
    fn delayed_first_frame_respects_switching_minimization_and_exit() {
        let mut windows = WindowBindings::new(Mode::Files, App::Files);
        windows.launch(["Editor".into()], true);
        let owner = Surface::first(0);
        let child = Surface {
            client: 0,
            number: 1,
        };
        windows.open(child, "Dialog".into(), false);
        windows.native.arriving(child, owner);
        windows.update_parents([(child, Some(owner))].into());
        windows.activate(Content::Builtin(App::Files));
        let candidates = BTreeSet::from([child]);
        let original = windows.native.first_map(child);
        assert_eq!(original, Some(owner));
        assert!(!windows.activate_arrival(original, &candidates));
        assert_eq!(windows.native.first_map(child), None);
        windows.activate(Content::Native(owner));
        windows.hide(Content::Native(child));
        assert!(!windows.activate_arrival(original, &candidates));
        windows.closed(child, App::Files);
        windows.update_parents([(child, Some(owner))].into());
        assert_eq!(windows.native.depth(owner, child), None);
        assert!(!windows.activate_arrival(original, &candidates));
    }
}
