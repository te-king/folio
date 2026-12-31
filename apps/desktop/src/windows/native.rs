//! Focus relationships for native toplevels. The compositor owns xdg
//! semantics. These links never grant inspection or action permission.
use super::{Content, Surface, WindowBindings, WindowId};
use folio_wayland::ParentChange;
use std::collections::{BTreeMap, BTreeSet};

// A newly announced window can follow a disappearing dialog back to
// its parent. Only explicit descendants can claim that handoff.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrival {
    Foreground(Surface),
    Replacement(Surface),
}

impl Arrival {
    fn owner(self) -> Surface {
        match self {
            Self::Foreground(id) | Self::Replacement(id) => id,
        }
    }
}

// Compare branches by the number of explicitly modal links first. A
// nested prompt inherits the priority of each dialog it blocks. Depth
// still orders a branch from child to parent and breaks non-modal ties.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct DialogPriority {
    modal_links: usize,
    depth: usize,
}

#[derive(Default)]
pub struct NativeFocus {
    modal: BTreeSet<Surface>,
    parents: BTreeMap<Surface, Surface>,
    // An xdg-toplevel may announce its parent after creation but before
    // attaching a buffer. A restored window already has a placement.
    awaiting_map: BTreeMap<Surface, Arrival>,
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
        self.modal.remove(&id);
        self.parents.remove(&id);
        self.parents.retain(|_, parent| *parent != id);
        self.awaiting_map.remove(&id);
        self.awaiting_map.retain(|_, arrival| arrival.owner() != id);
    }

    pub fn arriving(&mut self, id: Surface, owner: Surface) {
        if id.client == owner.client {
            self.awaiting_map.insert(id, Arrival::Foreground(owner));
        }
    }

    // First frames consume their chance to activate even under a modal or
    // after a switch. Carry only the departing dialog's remaining requests
    // forward, and require proof of ancestry when they eventually paint.
    fn finish_batch(&mut self, frames: BTreeSet<Surface>, handoff: Option<(Surface, Surface)>) {
        for id in frames {
            self.awaiting_map.remove(&id);
        }
        if let Some((from, parent)) = handoff {
            for arrival in self.awaiting_map.values_mut() {
                if arrival.owner() == from {
                    *arrival = Arrival::Replacement(parent);
                }
            }
        }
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

    // Stop at the requested owner or the root. Bound the walk even if
    // a client supplies a cycle. An unparented modal hint has no effect.
    fn path(&self, owner: Surface, mut id: Surface) -> Option<(Surface, DialogPriority)> {
        if owner.client != id.client {
            return None;
        }
        let mut priority = DialogPriority::default();
        for _ in 0..=self.parents.len() {
            if id == owner {
                return Some((owner, priority));
            }
            let Some(parent) = self.parents.get(&id) else {
                return Some((id, priority));
            };
            priority.modal_links += usize::from(self.modal.contains(&id));
            priority.depth += 1;
            id = *parent;
        }
        None
    }

    pub fn priority(&self, owner: Surface, id: Surface) -> Option<DialogPriority> {
        let (root, priority) = self.path(owner, id)?;
        (root == owner).then_some(priority)
    }

    #[cfg(test)]
    pub fn depth(&self, owner: Surface, id: Surface) -> Option<usize> {
        self.priority(owner, id).map(|priority| priority.depth)
    }

    // Prefer an explicit descendant. Only ordinary arrivals
    // and quit prompts can use a newly arrived root as a fallback.
    fn select(
        &self,
        owner: Surface,
        candidates: impl Iterator<Item = Surface>,
        fallback: impl Fn(Surface, Surface) -> bool,
    ) -> Option<Surface> {
        candidates
            .filter(|&id| id != owner)
            .filter_map(|id| {
                let (root, priority) = self.path(owner, id)?;
                (root == owner || fallback(id, root)).then_some((root == owner, priority, id))
            })
            .max()
            .map(|(_, _, id)| id)
    }

    // Explicit selection only follows uninterrupted modal links. A
    // palette with a modal child is still independent of its document.
    // Fold from leaves, visiting each eligible link once. A cycle never
    // finishes, so none of its members can redirect a selection.
    fn blockers(
        &self,
        eligible: impl Fn(Surface) -> bool,
    ) -> impl Iterator<Item = (Surface, Surface)> {
        #[derive(Default)]
        struct Branch {
            parent: Option<Surface>,
            remaining: usize,
            best: Option<(usize, Surface)>,
        }
        let mut branches = BTreeMap::<Surface, Branch>::new();
        for &child in &self.modal {
            if let Some(&parent) = self.parents.get(&child)
                && eligible(child)
            {
                branches.entry(child).or_default().parent = Some(parent);
                branches.entry(parent).or_default().remaining += 1;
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
            // All links here are modal. Depth, then creation order, is
            // the same priority used for automatic selection.
            let (depth, prompt) = branch.best.unwrap_or((0, id));
            let owner = branches.get_mut(&parent).unwrap();
            owner.best = owner.best.max(Some((depth + 1, prompt)));
            owner.remaining -= 1;
            if owner.remaining == 0 {
                ready.push(parent);
            }
        }
        branches
            .into_iter()
            .filter_map(|(id, branch)| (branch.remaining == 0).then_some((id, branch.best?.1)))
    }

    pub fn preferred(
        &self,
        owner: Surface,
        arrivals: &BTreeSet<Surface>,
        eligible: impl Fn(Surface) -> bool,
    ) -> Option<Surface> {
        self.select(
            owner,
            arrivals.iter().copied().filter(|&id| eligible(id)),
            |_, root| arrivals.contains(&root),
        )
    }

    fn first_frame_target(
        &self,
        foreground: Surface,
        owner: Surface,
        frames: &BTreeSet<Surface>,
        eligible: impl Fn(Surface) -> bool,
    ) -> Option<Surface> {
        let candidates = frames.iter().copied().filter(|id| {
            self.awaiting_map
                .get(id)
                .is_some_and(|a| a.owner() == foreground)
                && eligible(*id)
        });
        // A detached replacement must not confer the ordinary same-client
        // fallback on its own children.
        let ordinary = |id| self.awaiting_map.get(&id) == Some(&Arrival::Foreground(owner));
        self.select(owner, candidates, |id, root| {
            frames.contains(&root) && ordinary(id) && ordinary(root)
        })
    }
}

impl WindowBindings {
    pub fn set_parent(&mut self, child: Surface, parent: Option<Surface>) {
        if self.names.contains_key(&child) {
            self.native
                .reparent(child, parent.filter(|id| self.names.contains_key(id)));
        }
    }

    pub fn set_modal(&mut self, id: Surface, modal: bool) {
        if modal && self.names.contains_key(&id) {
            self.native.modal.insert(id);
        } else {
            self.native.modal.remove(&id);
        }
    }

    /// Project native identities into the shell only for a selection.
    /// The session retains the sole source of buffer readiness.
    pub fn navigation_targets(
        &self,
        mapped: impl Fn(Surface) -> bool,
    ) -> BTreeMap<WindowId, WindowId> {
        if self.native.modal.is_empty() {
            return BTreeMap::new();
        }
        let keys: BTreeMap<_, _> = self
            .contents
            .iter()
            .filter_map(|(&key, &content)| match content {
                Content::Native(id) => Some((id, key)),
                _ => None,
            })
            .collect();
        self.native
            .blockers(|id| mapped(id) && !self.shell.minimized(keys[&id]))
            .map(|(owner, prompt)| (keys[&owner], keys[&prompt]))
            .collect()
    }

    fn available(&self, id: Surface) -> bool {
        self.lookup(Content::Native(id))
            .is_some_and(|key| !self.shell.minimized(key))
    }

    /// Resolve once after buffer and minimize changes, before shell
    /// teardown. A replacement may paint in this batch or a later one.
    pub fn resolve_native_focus(
        &mut self,
        foreground: Option<Surface>,
        changes: BTreeMap<Surface, ParentChange>,
        first_frames: BTreeSet<Surface>,
        mapped: impl Fn(Surface) -> bool,
    ) -> bool {
        for (&child, &change) in &changes {
            let parent = match change {
                ParentChange::Set(parent) => parent,
                ParentChange::Unmapped(_) => None,
            };
            self.set_parent(child, parent);
        }
        let foreground = foreground.filter(|&id| self.guest() == Some(id));
        let parent = foreground.and_then(|child| {
            if !matches!(changes.get(&child), Some(ParentChange::Unmapped(_))) || mapped(child) {
                return None;
            }
            self.native
                .return_target(child, &changes, |id| mapped(id) && self.available(id))
        });
        let target = foreground.and_then(|from| {
            let owner = parent.or_else(|| mapped(from).then_some(from))?;
            self.native
                .first_frame_target(from, owner, &first_frames, |id| self.available(id))
                .or(parent)
        });
        self.native
            .finish_batch(first_frames, foreground.zip(parent));
        if let Some(id) = target {
            self.activate(Content::Native(id));
        }
        target.is_some()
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
        focus.modal.insert(child);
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
        assert!(
            windows.resolve_native_focus(Some(FOLDER), change, BTreeSet::new(), |id| id != FOLDER)
        );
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
            assert!(windows.resolve_native_focus(
                Some(child),
                changes.into(),
                BTreeSet::new(),
                |id| id == EDITOR
            ));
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
        assert!(windows.resolve_native_focus(
            Some(FOLDER),
            changes.into(),
            BTreeSet::new(),
            |id| id == EDITOR
        ));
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
            assert!(!windows.resolve_native_focus(
                foreground,
                [(FOLDER, change)].into(),
                BTreeSet::new(),
                |id| id != FOLDER || remapped
            ));
            assert_eq!(windows.guest(), Some(FOLDER));
            assert_eq!(windows.native.depth(EDITOR, FOLDER), None);
            windows.closed(FOLDER, App::Files);
            assert_eq!(windows.active(), Some(Content::Builtin(App::Files)));
        }
    }

    const REPLACE: Surface = Surface {
        client: 0,
        number: 3,
    };
    const OTHER: Surface = Surface {
        client: 0,
        number: 4,
    };

    #[test]
    fn a_parented_modal_branch_beats_deeper_tools_only_during_automatic_selection() {
        let mut windows = dialogs();
        windows.activate(Content::Native(EDITOR));
        windows.open(REPLACE, "Tools".into(), false);
        windows.open(OTHER, "Palette".into(), false);
        windows.set_parent(REPLACE, Some(EDITOR));
        windows.set_parent(OTHER, Some(REPLACE));
        windows.set_modal(SAVE, true);
        let frames = BTreeSet::from([SAVE, REPLACE, OTHER]);
        for &id in &frames {
            windows.native.arriving(id, EDITOR);
        }
        assert!(windows.resolve_native_focus(Some(EDITOR), BTreeMap::new(), frames, |_| true));
        assert_eq!(windows.guest(), Some(SAVE));

        // The folder chooser inherits Save's priority. A hint by itself
        // cannot activate a different branch or bypass an eligibility check.
        let all = [SAVE, FOLDER, REPLACE, OTHER].into();
        assert_eq!(
            windows.native.preferred(EDITOR, &all, |_| true),
            Some(FOLDER)
        );
        assert_eq!(
            windows.native.preferred(EDITOR, &all, |id| id != FOLDER),
            Some(SAVE)
        );
        windows.set_modal(OTHER, true);
        assert!(!windows.resolve_native_focus(
            Some(SAVE),
            BTreeMap::new(),
            BTreeSet::new(),
            |_| true
        ));
        assert_eq!(windows.guest(), Some(SAVE));
        windows.set_modal(OTHER, false);
        windows.set_parent(SAVE, None);
        assert_eq!(
            windows.native.preferred(EDITOR, &all, |_| true),
            Some(OTHER)
        );
        windows.set_parent(SAVE, Some(EDITOR));
        assert_eq!(
            windows.native.preferred(EDITOR, &all, |_| true),
            Some(FOLDER)
        );
        windows.closed(SAVE, App::Files);
        windows.set_modal(SAVE, true);
        assert!(windows.native.modal.is_empty());
    }

    #[test]
    fn navigation_follows_only_an_unbroken_live_modal_chain() {
        let mut windows = dialogs();
        windows.open(REPLACE, "Other document".into(), false);
        windows.open(OTHER, "Tools".into(), false);
        windows.set_parent(OTHER, Some(EDITOR));
        // Two modal children compete. The nested prompt takes priority
        // until one of its links stops being available.
        for id in [SAVE, FOLDER, OTHER] {
            windows.set_modal(id, true);
        }
        let target = |windows: &WindowBindings, owner, missing| {
            let targets = windows.navigation_targets(|id| Some(id) != missing);
            let key = windows.lookup(Content::Native(owner)).unwrap();
            windows.content(*targets.get(&key).unwrap_or(&key))
        };
        assert_eq!(target(&windows, EDITOR, None), Content::Native(FOLDER));
        for missing in [SAVE, FOLDER] {
            assert_eq!(
                target(&windows, EDITOR, Some(missing)),
                Content::Native(OTHER)
            );
        }
        windows.hide(Content::Native(SAVE));
        assert_eq!(target(&windows, EDITOR, None), Content::Native(OTHER));
        windows.activate(Content::Native(SAVE));
        windows.set_parent(SAVE, Some(REPLACE));
        assert_eq!(target(&windows, EDITOR, None), Content::Native(OTHER));
        assert_eq!(target(&windows, REPLACE, None), Content::Native(FOLDER));
        windows.set_modal(SAVE, false);
        assert_eq!(target(&windows, REPLACE, None), Content::Native(REPLACE));
        assert_eq!(target(&windows, SAVE, None), Content::Native(FOLDER));
        let peer = Surface::first(1);
        windows.open(peer, "Separate app".into(), false);
        windows.set_parent(OTHER, Some(peer));
        assert_eq!(windows.navigation_targets(|_| true).len(), 1);
        assert_eq!(target(&windows, peer, None), Content::Native(peer));
        windows.closed(FOLDER, App::Files);
        assert!(windows.navigation_targets(|_| true).is_empty());
    }

    #[test]
    fn cyclic_modal_links_cannot_redirect_navigation() {
        let mut windows = dialogs();
        windows.set_modal(FOLDER, true);
        windows.set_modal(SAVE, true);
        windows.set_parent(SAVE, Some(FOLDER));
        assert!(windows.navigation_targets(|_| true).is_empty());
    }

    fn with_pending_dialog() -> WindowBindings {
        let mut windows = dialogs();
        windows.open(REPLACE, "Replace file?".into(), false);
        windows.native.arriving(REPLACE, FOLDER);
        windows
    }

    #[test]
    fn ready_replacement_bypasses_its_parent_in_the_focus_history() {
        let mut windows = with_pending_dialog();
        windows.open(OTHER, "Other tools".into(), false);
        windows.native.arriving(OTHER, FOLDER);
        // Both arrive on the same connection. Only one belongs to Save.
        let changes = [
            (FOLDER, ParentChange::Unmapped(SAVE)),
            (REPLACE, ParentChange::Set(Some(SAVE))),
            (OTHER, ParentChange::Set(Some(EDITOR))),
        ];
        assert!(windows.resolve_native_focus(
            Some(FOLDER),
            changes.into(),
            [REPLACE, OTHER].into(),
            |id| id != FOLDER
        ));
        windows.closed(FOLDER, App::Files);
        assert_eq!(windows.guest(), Some(REPLACE));
        assert_eq!(windows.recent().nth(1), Some(Content::Builtin(App::Files)));
    }

    #[test]
    fn delayed_replacement_requires_a_live_link_when_it_paints() {
        for parent in [Some(SAVE), Some(EDITOR), None] {
            let mut windows = with_pending_dialog();
            windows.set_parent(REPLACE, Some(SAVE));
            assert!(windows.resolve_native_focus(
                Some(FOLDER),
                [(FOLDER, ParentChange::Unmapped(SAVE))].into(),
                BTreeSet::new(),
                |id| id == EDITOR || id == SAVE,
            ));
            windows.closed(FOLDER, App::Files);
            assert_eq!(windows.guest(), Some(SAVE));
            let accepted = windows.resolve_native_focus(
                Some(SAVE),
                [(REPLACE, ParentChange::Set(parent))].into(),
                [REPLACE].into(),
                |_| true,
            );
            assert_eq!(accepted, parent == Some(SAVE));
            assert_eq!(windows.guest(), Some(if accepted { REPLACE } else { SAVE }));
            assert!(windows.native.awaiting_map.is_empty());
        }
    }

    #[test]
    fn delayed_replacement_cannot_cross_a_switch_or_reactivate_on_remap() {
        let mut windows = with_pending_dialog();
        let changes = [
            (FOLDER, ParentChange::Unmapped(SAVE)),
            (SAVE, ParentChange::Unmapped(EDITOR)),
        ];
        assert!(windows.resolve_native_focus(
            Some(FOLDER),
            changes.into(),
            BTreeSet::new(),
            |id| id == EDITOR,
        ));
        windows.closed(FOLDER, App::Files);
        windows.closed(SAVE, App::Files);
        assert_eq!(windows.guest(), Some(EDITOR));
        windows.open(OTHER, "Other document".into(), true);
        windows.set_parent(REPLACE, Some(EDITOR));
        for owner in [OTHER, EDITOR] {
            windows.activate(Content::Native(owner));
            assert!(!windows.resolve_native_focus(
                Some(owner),
                BTreeMap::new(),
                [REPLACE].into(),
                |_| true,
            ));
            assert_eq!(windows.guest(), Some(owner));
        }
    }

    #[test]
    fn a_detached_replacement_cannot_admit_its_child_via_the_peer_fallback() {
        let mut windows = with_pending_dialog();
        assert!(windows.resolve_native_focus(
            Some(FOLDER),
            [(FOLDER, ParentChange::Unmapped(SAVE))].into(),
            BTreeSet::new(),
            |id| id != FOLDER && id != REPLACE,
        ));
        windows.closed(FOLDER, App::Files);
        windows.open(OTHER, "Tool".into(), false);
        windows.native.arriving(OTHER, SAVE);
        let changes = [
            (REPLACE, ParentChange::Set(None)),
            (OTHER, ParentChange::Set(Some(REPLACE))),
        ];
        assert!(!windows.resolve_native_focus(
            Some(SAVE),
            changes.into(),
            [REPLACE, OTHER].into(),
            |_| true,
        ));
        assert_eq!(windows.guest(), Some(SAVE));
    }

    #[test]
    fn a_handoff_preserves_another_clients_pending_first_frame() {
        let mut windows = with_pending_dialog();
        let peer = Surface::first(1);
        let tool = Surface {
            client: 1,
            number: 1,
        };
        windows.open(peer, "Other editor".into(), false);
        windows.open(tool, "Tool".into(), false);
        windows.native.arriving(tool, peer);
        let changes = [
            (FOLDER, ParentChange::Unmapped(SAVE)),
            (REPLACE, ParentChange::Set(Some(SAVE))),
        ];
        assert!(windows.resolve_native_focus(
            Some(FOLDER),
            changes.into(),
            [REPLACE].into(),
            |id| id != FOLDER && id != tool,
        ));
        windows.closed(FOLDER, App::Files);
        windows.activate(Content::Native(peer));
        // This client omits set_parent. Ordinary arrivals still get the
        // same-connection fallback when their original owner is active.
        assert!(windows.resolve_native_focus(Some(peer), BTreeMap::new(), [tool].into(), |_| true));
        assert_eq!(windows.guest(), Some(tool));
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
        let first_frame = |windows: &mut WindowBindings| {
            windows.resolve_native_focus(Some(owner), BTreeMap::new(), [child].into(), |_| true)
        };
        assert!(windows.native.awaiting_map.contains_key(&child));
        assert!(!first_frame(&mut windows));
        assert!(windows.native.awaiting_map.is_empty());
        windows.activate(Content::Native(owner));
        windows.native.arriving(child, owner);
        windows.hide(Content::Native(child));
        assert!(!first_frame(&mut windows));
        windows.native.arriving(child, owner);
        windows.closed(child, App::Files);
        windows.set_parent(child, Some(owner));
        assert_eq!(windows.native.depth(owner, child), None);
        assert!(!first_frame(&mut windows));
    }
}
