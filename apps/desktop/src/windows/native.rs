//! Focus relationships for native toplevels. The compositor owns xdg
//! semantics. These links never grant inspection or action permission.
use super::{Content, Surface, WindowBindings};
use folio_wayland::ParentChange;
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

    // A batch can include a dialog that appears and disappears before
    // the host ever sees it. Follow its final link without registering it
    // or inserting departed surfaces into the live hierarchy.
    fn return_target(
        &self,
        child: Surface,
        changes: &BTreeMap<Surface, ParentChange>,
        eligible: impl Fn(Surface) -> bool,
    ) -> Option<Surface> {
        let mut id = child;
        for _ in 0..self.parents.len() + changes.len() {
            id = match changes.get(&id) {
                Some(ParentChange::Unmapped(parent)) => *parent,
                _ => *self.parents.get(&id)?,
            };
            if id.client != child.client || id == child {
                return None;
            }
            if eligible(id) {
                return Some(id);
            }
        }
        None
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
    pub fn set_parent(&mut self, child: Surface, parent: Option<Surface>) {
        if self.names.contains_key(&child) {
            self.native
                .reparent(child, parent.filter(|id| self.names.contains_key(id)));
        }
    }

    fn available(&self, id: Surface) -> bool {
        self.lookup(Content::Native(id))
            .is_some_and(|key| !self.shell.minimized(key))
    }

    /// Resolve before shell teardown, after all buffers and minimizations.
    /// Include final links of departing windows for this walk only. Both
    /// parent and child may vanish together in either ID order.
    pub fn update_parents(
        &mut self,
        changes: BTreeMap<Surface, ParentChange>,
        foreground: Option<Surface>,
        mapped: impl Fn(Surface) -> bool,
    ) -> bool {
        for (&child, &change) in &changes {
            let parent = match change {
                ParentChange::Set(parent) => parent,
                ParentChange::Unmapped(_) => None,
            };
            self.set_parent(child, parent);
        }
        let Some(child) = foreground.filter(|id| {
            matches!(changes.get(id), Some(ParentChange::Unmapped(_)))
                && self.guest() == foreground
                && !mapped(*id)
        }) else {
            return false;
        };
        let Some(parent) = self
            .native
            .return_target(child, &changes, |id| mapped(id) && self.available(id))
        else {
            return false;
        };
        self.activate(Content::Native(parent));
        true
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
        let Some(id) = self
            .native
            .preferred(owner, arrivals, |id| self.available(id))
        else {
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

    const EDITOR: Surface = Surface::first(0);
    const SAVE: Surface = Surface {
        client: 0,
        number: 1,
    };
    const FOLDER: Surface = Surface {
        client: 0,
        number: 2,
    };

    fn dialogs() -> WindowBindings {
        let mut windows = WindowBindings::new(Mode::Files, App::Files);
        windows.launch(["Editor".into()], true);
        windows.open(SAVE, "Save".into(), false);
        windows.open(FOLDER, "Folder".into(), false);
        windows.set_parent(SAVE, Some(EDITOR));
        windows.set_parent(FOLDER, Some(SAVE));
        windows.activate(Content::Builtin(App::Files));
        windows.activate(Content::Native(FOLDER));
        windows
    }

    #[test]
    fn return_stops_at_the_nearest_mapped_ancestor_and_clears_the_link() {
        let mut windows = dialogs();
        let change = [(FOLDER, ParentChange::Unmapped(SAVE))].into();
        assert!(windows.update_parents(change, Some(FOLDER), |id| id != FOLDER));
        assert_eq!(windows.guest(), Some(SAVE));
        assert_eq!(windows.native.depth(EDITOR, FOLDER), None);
        assert_eq!(windows.native.depth(EDITOR, SAVE), Some(1));
        windows.closed(FOLDER, App::Files);
        assert_eq!(windows.guest(), Some(SAVE));
    }

    #[test]
    fn coalesced_closes_follow_the_final_chain_in_either_order() {
        for (parent, child) in [(SAVE, FOLDER), (FOLDER, SAVE)] {
            let mut windows = dialogs();
            windows.activate(Content::Native(child));
            // Both links may have changed since the previous dispatch.
            let changes = [
                (child, ParentChange::Unmapped(parent)),
                (parent, ParentChange::Unmapped(EDITOR)),
            ];
            assert!(windows.update_parents(changes.into(), Some(child), |id| id == EDITOR));
            for id in [SAVE, FOLDER] {
                windows.closed(id, App::Files);
            }
            assert_eq!(windows.guest(), Some(EDITOR));
            assert!(windows.native.parents.is_empty());
        }
    }

    #[test]
    fn a_short_lived_intermediate_never_needs_a_shell_window() {
        let mut windows = dialogs();
        let transient = Surface {
            client: 0,
            number: 3,
        };
        let changes = [
            (FOLDER, ParentChange::Unmapped(transient)),
            (transient, ParentChange::Unmapped(EDITOR)),
        ];
        assert!(windows.update_parents(changes.into(), Some(FOLDER), |id| id == EDITOR));
        assert_eq!(windows.guest(), Some(EDITOR));
        assert!(!windows.names.contains_key(&transient));
        assert_eq!(windows.native.depth(EDITOR, transient), None);
    }

    #[test]
    fn ineligible_returns_leave_the_normal_fallback_intact() {
        for (change, foreground, remapped) in [
            (ParentChange::Set(None), Some(FOLDER), false),
            (ParentChange::Unmapped(SAVE), None, false),
            (ParentChange::Unmapped(SAVE), Some(FOLDER), true),
            (
                ParentChange::Unmapped(Surface::first(1)),
                Some(FOLDER),
                false,
            ),
        ] {
            let mut windows = dialogs();
            windows.open(Surface::first(1), "Other".into(), false);
            assert!(
                !windows.update_parents([(FOLDER, change)].into(), foreground, |id| {
                    id != FOLDER || remapped
                })
            );
            assert_eq!(windows.guest(), Some(FOLDER));
            assert_eq!(windows.native.depth(EDITOR, FOLDER), None);
            windows.closed(FOLDER, App::Files);
            assert_eq!(windows.active(), Some(Content::Builtin(App::Files)));
        }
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
        windows.set_parent(child, Some(owner));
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
        windows.set_parent(child, Some(owner));
        assert_eq!(windows.native.depth(owner, child), None);
        assert!(!windows.activate_arrival(original, &candidates));
    }
}
