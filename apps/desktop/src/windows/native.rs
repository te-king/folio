//! Focus relationships for native toplevels. The compositor owns xdg
//! semantics. These links never grant inspection or action permission.
use super::{Content, Surface, WindowBindings};
use crate::App;
use folio_shell::Navigation;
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

/// Changes that affect navigation in a single compositor dispatch.
/// Keep first frames and minimizations distinct even if they overlap.
#[derive(Default)]
pub struct FocusBatch {
    pub parents: BTreeMap<Surface, ParentChange>,
    pub modal: BTreeMap<Surface, bool>,
    pub first_frames: BTreeSet<Surface>,
    pub unmapped: BTreeSet<Surface>,
    pub minimized: BTreeSet<Surface>,
}

impl FocusBatch {
    pub fn is_empty(&self) -> bool {
        self.parents.is_empty()
            && self.modal.is_empty()
            && self.first_frames.is_empty()
            && self.unmapped.is_empty()
            && self.minimized.is_empty()
    }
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
    /// Commit the current selection to the desktop. A window selected
    /// before its first frame has already had its chance to come forward.
    pub fn commit_selection(&mut self) -> Option<Content> {
        let selected = self.active()?;
        if let Content::Window(App::Guest(id)) = selected {
            self.native.awaiting_map.remove(&id);
        }
        Some(selected)
    }

    fn set_parent(&mut self, child: Surface, parent: Option<Surface>) {
        if self.names.contains_key(&child) {
            self.native
                .reparent(child, parent.filter(|id| self.names.contains_key(id)));
        }
    }

    fn set_modal(&mut self, id: Surface, modal: bool) {
        if modal && self.names.contains_key(&id) {
            self.native.modal.insert(id);
        } else {
            self.native.modal.remove(&id);
        }
    }

    // Translate the live session into generic navigation rules. The
    // shell owns minimization and never needs a Surface or a buffer.
    pub fn sync_navigation(&mut self, mapped: impl Fn(Surface) -> bool) {
        let mut keys = BTreeMap::new();
        if !self.native.modal.is_empty() {
            for (&key, &content) in &self.contents {
                if let Content::Window(App::Guest(id)) = content {
                    keys.insert(id, key);
                }
            }
        }
        self.shell
            .set_navigation(self.contents.iter().filter_map(|(&key, &content)| {
                let Content::Window(App::Guest(id)) = content else {
                    return None;
                };
                if !mapped(id) {
                    return Some((key, Navigation::Waiting));
                }
                if !self.native.modal.contains(&id) {
                    return None;
                }
                let parent = self.native.parents.get(&id)?;
                Some((key, Navigation::Modal(keys[parent])))
            }));
    }

    fn available(&self, id: Surface) -> bool {
        self.lookup(Content::Window(App::Guest(id)))
            .is_some_and(|key| !self.shell.minimized(key))
    }

    /// Apply all focus changes after updating buffers and before shell
    /// teardown. Return whether visibility or selection needs a refresh.
    pub fn resolve_native_focus(
        &mut self,
        foreground: Option<Surface>,
        batch: FocusBatch,
        mapped: impl Fn(Surface) -> bool,
    ) -> bool {
        for (id, modal) in batch.modal {
            self.set_modal(id, modal);
        }
        for (&child, &change) in &batch.parents {
            let parent = match change {
                ParentChange::Set(parent) => parent,
                ParentChange::Unmapped(_) => None,
            };
            self.set_parent(child, parent);
        }
        // A hint and a minimize request may share one dispatch. Choose
        // fallback focus using the final relationships and tile set.
        self.sync_navigation(&mapped);
        let hidden = !batch.minimized.is_empty()
            && self.shell.hide_where(|key| {
                matches!(self.contents[&key], Content::Window(App::Guest(id)) if batch.minimized.contains(&id))
            });
        let foreground = foreground.filter(|&id| self.guest() == Some(id));
        let parent = foreground.and_then(|child| {
            if !matches!(batch.parents.get(&child), Some(ParentChange::Unmapped(_)))
                || mapped(child)
            {
                return None;
            }
            self.native
                .return_target(child, &batch.parents, |id| mapped(id) && self.available(id))
        });
        let target = foreground.and_then(|from| {
            let owner = parent.or_else(|| mapped(from).then_some(from))?;
            self.native
                .first_frame_target(from, owner, &batch.first_frames, |id| self.available(id))
                .or(parent)
        });
        self.native
            .finish_batch(batch.first_frames, foreground.zip(parent));
        let activated = target
            .and_then(|id| self.lookup(Content::Window(App::Guest(id))))
            .is_some_and(|key| self.shell.navigate(key));
        if !activated && foreground.is_some_and(|id| batch.unmapped.contains(&id)) {
            // An unparented window can withdraw its buffer without
            // closing. A ready ancestor or replacement takes precedence.
            return self.shell.fallback() || hidden;
        }
        hidden || activated
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;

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
        let mut windows = WindowBindings::new();
        windows.launch(["Editor".into()], true);
        windows.open(SAVE, "Save".into(), false);
        windows.open(FOLDER, "Folder".into(), false);
        windows.set_parent(SAVE, Some(EDITOR));
        windows.set_parent(FOLDER, Some(SAVE));
        windows.activate(Content::Window(App::FILES));
        windows.activate(Content::Window(App::Guest(FOLDER)));
        windows
    }

    #[test]
    fn return_stops_at_the_nearest_mapped_ancestor_and_clears_the_link() {
        let mut windows = dialogs();
        let change = [(FOLDER, ParentChange::Unmapped(SAVE))].into();
        assert!(windows.resolve_native_focus(
            Some(FOLDER),
            FocusBatch {
                parents: change,
                ..Default::default()
            },
            |id| id != FOLDER
        ));
        assert_eq!(windows.guest(), Some(SAVE));
        assert_eq!(windows.native.depth(EDITOR, FOLDER), None);
        assert_eq!(windows.native.depth(EDITOR, SAVE), Some(1));
        windows.closed(FOLDER);
        assert_eq!(windows.guest(), Some(SAVE));
    }

    #[test]
    fn coalesced_closes_follow_the_final_chain_in_either_order() {
        for (parent, child) in [(SAVE, FOLDER), (FOLDER, SAVE)] {
            let mut windows = dialogs();
            windows.activate(Content::Window(App::Guest(child)));
            // Both links may have changed since the previous dispatch.
            let changes = [
                (child, ParentChange::Unmapped(parent)),
                (parent, ParentChange::Unmapped(EDITOR)),
            ];
            assert!(windows.resolve_native_focus(
                Some(child),
                FocusBatch {
                    parents: changes.into(),
                    ..Default::default()
                },
                |id| id == EDITOR
            ));
            for id in [SAVE, FOLDER] {
                windows.closed(id);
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
            FocusBatch {
                parents: changes.into(),
                ..Default::default()
            },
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
                FocusBatch {
                    parents: [(FOLDER, change)].into(),
                    ..Default::default()
                },
                |id| id != FOLDER || remapped
            ));
            assert_eq!(windows.guest(), Some(FOLDER));
            assert_eq!(windows.native.depth(EDITOR, FOLDER), None);
            windows.closed(FOLDER);
            assert_eq!(windows.active(), Some(Content::Window(App::FILES)));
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
        windows.activate(Content::Window(App::Guest(EDITOR)));
        windows.open(REPLACE, "Tools".into(), false);
        windows.open(OTHER, "Palette".into(), false);
        windows.set_parent(REPLACE, Some(EDITOR));
        windows.set_parent(OTHER, Some(REPLACE));
        windows.set_modal(SAVE, true);
        let frames = BTreeSet::from([SAVE, REPLACE, OTHER]);
        for &id in &frames {
            windows.native.arriving(id, EDITOR);
        }
        assert!(windows.resolve_native_focus(
            Some(EDITOR),
            FocusBatch {
                first_frames: frames,
                ..Default::default()
            },
            |_| true
        ));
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
        assert!(!windows.resolve_native_focus(Some(SAVE), FocusBatch::default(), |_| true));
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
        windows.closed(SAVE);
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
        let target = |windows: &mut WindowBindings, owner, missing| {
            windows.sync_navigation(|id| Some(id) != missing);
            windows.show(Content::Window(App::Guest(owner)));
            windows.active().unwrap()
        };
        assert_eq!(
            target(&mut windows, EDITOR, None),
            Content::Window(App::Guest(FOLDER))
        );
        for missing in [SAVE, FOLDER] {
            assert_eq!(
                target(&mut windows, EDITOR, Some(missing)),
                Content::Window(App::Guest(OTHER))
            );
        }
        windows.hide(Content::Window(App::Guest(SAVE)));
        assert_eq!(
            target(&mut windows, EDITOR, None),
            Content::Window(App::Guest(OTHER))
        );
        windows.activate(Content::Window(App::Guest(SAVE)));
        windows.set_parent(SAVE, Some(REPLACE));
        assert_eq!(
            target(&mut windows, EDITOR, None),
            Content::Window(App::Guest(OTHER))
        );
        assert_eq!(
            target(&mut windows, REPLACE, None),
            Content::Window(App::Guest(FOLDER))
        );
        windows.set_modal(SAVE, false);
        assert_eq!(
            target(&mut windows, REPLACE, None),
            Content::Window(App::Guest(REPLACE))
        );
        assert_eq!(
            target(&mut windows, SAVE, None),
            Content::Window(App::Guest(FOLDER))
        );
        let peer = Surface::first(1);
        windows.open(peer, "Separate app".into(), false);
        windows.set_parent(OTHER, Some(peer));
        assert_eq!(
            target(&mut windows, EDITOR, None),
            Content::Window(App::Guest(EDITOR))
        );
        assert_eq!(
            target(&mut windows, SAVE, None),
            Content::Window(App::Guest(FOLDER))
        );
        assert_eq!(
            target(&mut windows, peer, None),
            Content::Window(App::Guest(peer))
        );
        windows.closed(FOLDER);
        windows.show(Content::Window(App::Guest(SAVE)));
        assert_eq!(windows.guest(), Some(SAVE));
    }

    #[test]
    fn native_minimize_uses_the_final_parent_hint_and_buffer_in_the_same_batch() {
        for (parent, modal, mapped, expected) in [
            (Some(EDITOR), true, true, SAVE),
            (None, true, true, EDITOR),
            (Some(EDITOR), false, true, EDITOR),
            (Some(EDITOR), true, false, EDITOR),
        ] {
            let mut windows = dialogs();
            windows.activate(Content::Window(App::Guest(EDITOR)));
            windows.open(OTHER, "Other document".into(), true);
            windows.set_modal(SAVE, true);
            windows.sync_navigation(|_| true);
            assert!(windows.resolve_native_focus(
                Some(OTHER),
                FocusBatch {
                    parents: [(SAVE, ParentChange::Set(parent))].into(),
                    minimized: [OTHER].into(),
                    modal: [(SAVE, modal)].into(),
                    ..Default::default()
                },
                |id| id != SAVE || mapped,
            ));
            // A repeated request does not move focus or require a redraw.
            assert!(!windows.resolve_native_focus(
                Some(expected),
                FocusBatch {
                    minimized: [OTHER].into(),
                    ..Default::default()
                },
                |id| id != SAVE || mapped,
            ));
            assert_eq!(windows.guest(), Some(expected));
            assert_eq!(
                windows.recent().nth(1),
                Some(Content::Window(App::Guest(OTHER)))
            );
        }
    }

    #[test]
    fn returning_from_a_dialog_respects_a_remaining_modal_sibling() {
        let mut windows = dialogs();
        windows.set_modal(SAVE, true);
        assert!(windows.resolve_native_focus(
            Some(FOLDER),
            FocusBatch {
                parents: [(FOLDER, ParentChange::Unmapped(EDITOR))].into(),
                ..Default::default()
            },
            |id| id != FOLDER,
        ));
        assert_eq!(windows.guest(), Some(SAVE));
        assert_eq!(
            windows.recent().nth(1),
            Some(Content::Window(App::Guest(FOLDER)))
        );
    }

    #[test]
    fn cyclic_modal_links_cannot_redirect_navigation() {
        let mut windows = dialogs();
        windows.set_modal(FOLDER, true);
        windows.set_modal(SAVE, true);
        windows.set_parent(SAVE, Some(FOLDER));
        windows.sync_navigation(|_| true);
        for id in [FOLDER, SAVE] {
            windows.show(Content::Window(App::Guest(id)));
            assert_eq!(windows.guest(), Some(id));
        }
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
            FocusBatch {
                parents: changes.into(),
                first_frames: [REPLACE, OTHER].into(),
                ..Default::default()
            },
            |id| id != FOLDER
        ));
        windows.closed(FOLDER);
        assert_eq!(windows.guest(), Some(REPLACE));
        assert_eq!(windows.recent().nth(1), Some(Content::Window(App::FILES)));
    }

    #[test]
    fn delayed_replacement_requires_a_live_link_when_it_paints() {
        for parent in [Some(SAVE), Some(EDITOR), None] {
            let mut windows = with_pending_dialog();
            windows.set_parent(REPLACE, Some(SAVE));
            assert!(windows.resolve_native_focus(
                Some(FOLDER),
                FocusBatch {
                    parents: [(FOLDER, ParentChange::Unmapped(SAVE))].into(),
                    ..Default::default()
                },
                |id| id == EDITOR || id == SAVE,
            ));
            windows.closed(FOLDER);
            assert_eq!(windows.guest(), Some(SAVE));
            let accepted = windows.resolve_native_focus(
                Some(SAVE),
                FocusBatch {
                    parents: [(REPLACE, ParentChange::Set(parent))].into(),
                    first_frames: [REPLACE].into(),
                    ..Default::default()
                },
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
            FocusBatch {
                parents: changes.into(),
                ..Default::default()
            },
            |id| id == EDITOR,
        ));
        windows.closed(FOLDER);
        windows.closed(SAVE);
        assert_eq!(windows.guest(), Some(EDITOR));
        windows.open(OTHER, "Other document".into(), true);
        windows.set_parent(REPLACE, Some(EDITOR));
        for owner in [OTHER, EDITOR] {
            windows.activate(Content::Window(App::Guest(owner)));
            assert!(!windows.resolve_native_focus(
                Some(owner),
                FocusBatch {
                    first_frames: [REPLACE].into(),
                    ..Default::default()
                },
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
            FocusBatch {
                parents: [(FOLDER, ParentChange::Unmapped(SAVE))].into(),
                ..Default::default()
            },
            |id| id != FOLDER && id != REPLACE,
        ));
        windows.closed(FOLDER);
        windows.open(OTHER, "Tool".into(), false);
        windows.native.arriving(OTHER, SAVE);
        let changes = [
            (REPLACE, ParentChange::Set(None)),
            (OTHER, ParentChange::Set(Some(REPLACE))),
        ];
        assert!(!windows.resolve_native_focus(
            Some(SAVE),
            FocusBatch {
                parents: changes.into(),
                first_frames: [REPLACE, OTHER].into(),
                ..Default::default()
            },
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
            FocusBatch {
                parents: changes.into(),
                first_frames: [REPLACE].into(),
                ..Default::default()
            },
            |id| id != FOLDER && id != tool,
        ));
        windows.closed(FOLDER);
        windows.activate(Content::Window(App::Guest(peer)));
        // This client omits set_parent. Ordinary arrivals still get the
        // same-connection fallback when their original owner is active.
        assert!(windows.resolve_native_focus(
            Some(peer),
            FocusBatch {
                first_frames: [tool].into(),
                ..Default::default()
            },
            |_| true
        ));
        assert_eq!(windows.guest(), Some(tool));
    }

    #[test]
    fn only_a_committed_switch_consumes_a_waiting_windows_arrival() {
        for commit in [false, true] {
            let mut windows = WindowBindings::new();
            windows.launch(["Editor".into()], false);
            windows.open(SAVE, "Save".into(), false);
            windows.native.arriving(SAVE, EDITOR);
            windows.sync_navigation(|id| id == EDITOR);
            let choice = windows.shell.switcher(false).unwrap();
            if commit {
                assert!(choice.commit(&mut windows.shell));
                assert_eq!(
                    windows.commit_selection(),
                    Some(Content::Window(App::Guest(SAVE)))
                );
                windows.show(Content::Window(App::Guest(EDITOR)));
            }
            assert_eq!(
                windows.commit_selection(),
                Some(Content::Window(App::Guest(EDITOR)))
            );
            let changed = windows.resolve_native_focus(
                Some(EDITOR),
                FocusBatch {
                    first_frames: [SAVE].into(),
                    ..Default::default()
                },
                |_| true,
            );
            assert_eq!(changed, !commit);
            assert_eq!(windows.guest(), Some(if commit { EDITOR } else { SAVE }));
        }
    }

    #[test]
    fn delayed_first_frame_respects_switching_minimization_and_exit() {
        let mut windows = WindowBindings::new();
        windows.launch(["Editor".into()], true);
        let owner = Surface::first(0);
        let child = Surface {
            client: 0,
            number: 1,
        };
        windows.open(child, "Dialog".into(), false);
        windows.native.arriving(child, owner);
        windows.set_parent(child, Some(owner));
        windows.activate(Content::Window(App::FILES));
        let first_frame = |windows: &mut WindowBindings| {
            windows.resolve_native_focus(
                Some(owner),
                FocusBatch {
                    first_frames: [child].into(),
                    ..Default::default()
                },
                |_| true,
            )
        };
        assert!(windows.native.awaiting_map.contains_key(&child));
        assert!(!first_frame(&mut windows));
        assert!(windows.native.awaiting_map.is_empty());
        windows.activate(Content::Window(App::Guest(owner)));
        windows.native.arriving(child, owner);
        windows.hide(Content::Window(App::Guest(child)));
        assert!(!first_frame(&mut windows));
        windows.native.arriving(child, owner);
        windows.closed(child);
        windows.set_parent(child, Some(owner));
        assert_eq!(windows.native.depth(owner, child), None);
        assert!(!first_frame(&mut windows));
    }
}
