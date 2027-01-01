use super::*;

const MIN: Minimum = Minimum(540, 280);

fn pair() -> (Workspace, WindowId, WindowId) {
    let mut ws = Workspace::new(Area::new(1600, 880));
    let first = ws.open(MIN, true);
    let other = ws.open(MIN, false);
    (ws, first, other)
}

#[test]
fn closed_ids_cannot_target_a_replacement() {
    let (mut ws, a, b) = pair();
    ws.close(a);
    let new = ws.open(MIN, false);
    assert_ne!(a, new);
    ws.activate(a);
    ws.show(a);
    ws.toggle_maximize(a);
    assert_eq!(ws.active(), Some(b));
    assert_eq!(ws.shown(), [b, new]);
    assert_eq!(ws.frame(a), None);
    assert!(!ws.maximized(new));
}

#[test]
fn keyboard_is_suspended_without_changing_window_selection() {
    let (mut ws, a, b) = pair();
    assert_eq!(ws.keyboard(true, false, false), Keyboard::Window(a));
    assert_eq!(ws.keyboard(true, false, true), Keyboard::Switcher);
    assert_eq!(ws.keyboard(true, true, true), Keyboard::Dialog);
    assert_eq!(ws.keyboard(false, true, false), Keyboard::Unfocused);
    assert_eq!(ws.active(), Some(a));
    ws.close(a);
    assert_eq!(ws.keyboard(true, true, false), Keyboard::Dialog);
    assert_eq!(ws.keyboard(true, false, false), Keyboard::Window(b));
    ws.hide(b);
    assert_eq!(ws.keyboard(true, false, false), Keyboard::Desktop);
}

#[test]
fn pages_and_compact_presentations_never_minimize() {
    let (mut ws, a, b) = pair();
    let c = ws.open(MIN, false);
    let d = ws.open(MIN, false);
    let e = ws.open(MIN, true);
    assert_eq!(ws.shown(), [e]);
    assert!(!ws.minimized(a));
    ws.activate(b);
    assert_eq!(ws.shown(), [a, b, c, d]);
    ws.resize(Area::new(1180, 800));
    assert_eq!(ws.shown(), [b]);
    assert!(!ws.minimized(c));
    ws.resize(Area::new(1181, 800));
    assert_eq!(ws.shown(), [a, b, c, d]);
    ws.show(a);
    assert_eq!(ws.shown(), [a]);
    assert!(!ws.minimized(b));
    ws.hide(a);
    assert_eq!(ws.active(), Some(b));
    assert!(ws.minimized(a));
}

#[test]
fn snapped_pair_reflows_as_a_unit_and_restores_both_free_rectangles() {
    let (mut ws, a, b) = pair();
    ws.float(&[]);
    for (id, snap) in [(a, Snap::Left), (b, Snap::Right)] {
        let mut p = ws.placement(id).unwrap();
        p.snap = Some(snap);
        ws.position(id, p);
    }
    let saved = (ws.placement(a), ws.placement(b));
    for width in [1181, 1180, 1112, 1111, 721, 720, 390, 1111, 1112, 1600] {
        ws.resize(Area::new(width, 800));
        let left = ws.frame(a).unwrap().bounds;
        if width >= 1112 {
            let right = ws.frame(b).unwrap().bounds;
            assert_eq!(left.x + left.width + 12, right.x);
            assert_eq!(right.x + right.width, width - 10);
            assert!(left.width >= MIN.0 && right.width >= MIN.0);
        } else {
            assert_eq!(ws.shown(), [a]);
            assert!(ws.frame(b).is_none());
            ws.activate(b);
            assert_eq!(ws.shown(), [b]);
            ws.activate(a);
        }
        assert!(!ws.minimized(b));
        assert_eq!((ws.placement(a), ws.placement(b)), saved);
    }
}

#[test]
fn maximize_is_per_window_and_cancel_restores_the_previous_mode() {
    let (mut ws, a, b) = pair();
    ws.float(&[]);
    let original = ws.placement(a);
    ws.toggle_maximize(a);
    ws.activate(b);
    assert!(ws.maximized(a));
    assert!(!ws.maximized(b));
    ws.activate(a);
    let mut drag = ws.begin_drag(a, Drag::Move, 340).unwrap();
    drag.motion(&mut ws, 70, 40, Some((410, 51)));
    assert_eq!(ws.layout(), Layout::Floating);
    drag.cancel(&mut ws);
    assert_eq!(ws.layout(), Layout::Maximized);
    ws.toggle_maximize(a);
    assert_eq!(ws.placement(a), original);
}

#[test]
fn saved_windows_keep_their_order_and_a_late_one_does_not_steal_focus() {
    let (mut ws, a, b) = pair();
    ws.float(&[]);
    ws.activate(b);
    ws.hide(a);
    let records: Vec<_> = ws.saved().collect();
    let (mut next, a2, b2) = pair();
    assert_eq!((a2, b2), (a, b));
    let unsaved = next.open(MIN, false);
    next.restore(&records, true);
    assert_eq!(next.active(), Some(b));
    assert!(next.minimized(a));
    assert_eq!(next.recent().collect::<Vec<_>>(), [b, a, unsaved]);
    assert_eq!(next.placement(b), ws.placement(b));
    let late = next.open(MIN, false);
    let placement = Placement::new(Rect {
        x: 12,
        y: 13,
        width: 780,
        height: 500,
    });
    next.place(late, Some(placement), true);
    assert_eq!(next.placement(late), Some(placement));
    assert_eq!(next.active(), Some(b));
    assert!(next.maximized(late));
}

#[test]
fn switch_commit_revalidates_the_frozen_order() {
    let (mut ws, a, b) = pair();
    let c = ws.open(MIN, false);
    ws.hide(b);
    let mut cycle = ws.switcher(false).unwrap();
    assert_eq!(cycle.candidates(), [a, b, c]);
    assert_eq!(cycle.selected(), 1);
    assert_eq!(ws.active(), Some(a));
    cycle.step(false);
    assert_eq!(cycle.selected(), 2);
    ws.close(c);
    assert!(!cycle.commit(&mut ws));
    assert_eq!(ws.active(), Some(a));
    assert!(ws.switcher(true).unwrap().commit(&mut ws));
    assert_eq!(ws.active(), Some(b));
    assert!(!ws.minimized(b));
}

#[test]
fn switcher_groups_destinations_and_rechecks_even_hidden_owners() {
    let (mut ws, owner, other) = pair();
    let prompt = ws.open(MIN, false);
    ws.set_navigation([(prompt, Navigation::Modal(owner))]);
    let choice = ws.switcher(false).unwrap();
    assert_eq!(choice.candidates(), [prompt, other]);
    assert_eq!(choice.selected(), 0);
    assert!(choice.commit(&mut ws));
    assert_eq!(ws.active(), Some(prompt));
    let choice = ws.switcher(false).unwrap();
    assert_eq!(choice.selected(), 1);
    ws.set_navigation([]);
    assert!(!choice.commit(&mut ws));
    assert_eq!(ws.active(), Some(prompt));
    ws.set_navigation([(prompt, Navigation::Modal(owner))]);
    let choice = ws.switcher(false).unwrap();
    ws.close(owner);
    assert!(!choice.commit(&mut ws));
    assert_eq!(ws.active(), Some(prompt));

    // A stale projection must never put a departed ID in the chooser.
    ws.set_navigation([(owner, Navigation::Modal(other))]);
    assert_eq!(ws.switcher(false).unwrap().candidates(), [prompt, other]);
    ws.set_navigation([(other, Navigation::Modal(owner))]);
    assert!(!ws.navigate(owner));
    assert_eq!(ws.active(), Some(prompt));
}

#[test]
fn fallback_promotes_only_the_final_prompt_and_preserves_window_state() {
    for close in [false, true] {
        let (mut ws, document, other) = pair();
        let save = ws.open(MIN, false);
        let folder = ws.open(MIN, false);
        ws.set_navigation([
            (save, Navigation::Modal(document)),
            (folder, Navigation::Modal(save)),
        ]);
        ws.show(other);
        assert_eq!(ws.shown(), [other]);
        if close {
            ws.close(other);
        } else {
            ws.hide(other);
        }
        assert_eq!(ws.keyboard(true, false, false), Keyboard::Window(folder));
        assert_eq!(ws.shown(), [folder]);
        assert_eq!(
            ws.recent().nth(1),
            Some(if close { document } else { other })
        );
        // Minimizing the active leaf can't immediately restore it.
        ws.hide(folder);
        assert_eq!(ws.active(), Some(save));
        ws.close(save);
        assert_eq!(ws.active(), Some(document));
        ws.tile_all();
        assert_eq!(ws.active(), Some(document));
    }
}

#[test]
fn batched_minimization_never_promotes_a_departing_sibling() {
    let (mut ws, document, other) = pair();
    let older = ws.open(MIN, false);
    let newer = ws.open(MIN, false);
    ws.set_navigation([
        (older, Navigation::Modal(document)),
        (newer, Navigation::Modal(document)),
    ]);
    ws.activate(other);
    ws.hide_where(|id| [other, newer].contains(&id));
    assert_eq!(ws.active(), Some(older));
    assert_eq!(
        ws.recent().collect::<Vec<_>>(),
        [older, other, document, newer]
    );
    // Restoring the group re-enables the newer prompt, even though
    // the older sibling is closer to the front of the stack.
    ws.tile_all();
    ws.show(document);
    assert_eq!(ws.active(), Some(newer));
    ws.close(newer);
    ws.show(document);
    assert_eq!(ws.active(), Some(older));
}

#[test]
fn waiting_windows_preserve_layout_and_explicit_choices_but_yield_fallback() {
    for close in [false, true] {
        let (mut ws, document, waiting) = pair();
        let prompt = ws.open(MIN, false);
        let current = ws.open(MIN, false);
        ws.float(&[]);
        ws.activate(waiting);
        ws.activate(current);
        let placement = ws.placement(waiting);
        ws.set_navigation([
            (waiting, Navigation::Waiting),
            (prompt, Navigation::Modal(document)),
        ]);
        assert_eq!(ws.active(), Some(current));
        if close {
            ws.close(current);
        } else {
            ws.hide(current);
        }
        assert_eq!(ws.active(), Some(prompt));
        assert_eq!(ws.placement(waiting), placement);
        assert!(!ws.minimized(waiting));
        assert!(ws.switcher(false).unwrap().candidates().contains(&waiting));
        ws.set_navigation([(prompt, Navigation::Modal(document))]);
        assert_eq!(ws.active(), Some(prompt));
        ws.close(prompt);
        assert_eq!(ws.active(), Some(waiting));
    }
}

#[test]
fn a_waiting_tile_can_finish_startup_without_restoring_minimized_windows() {
    let (mut ws, ready, waiting) = pair();
    ws.resize(Area::new(390, 844));
    ws.set_navigation([(waiting, Navigation::Waiting)]);
    ws.hide(ready);
    assert_eq!(ws.shown(), [waiting]);
    assert_eq!(ws.keyboard(true, false, false), Keyboard::Desktop);
    assert_eq!(ws.keyboard(true, true, false), Keyboard::Dialog);
    assert_eq!(ws.keyboard(true, false, true), Keyboard::Switcher);
    assert!(ws.minimized(ready));
    ws.set_navigation([]);
    assert_eq!(ws.active(), Some(waiting));
    assert_eq!(ws.keyboard(true, false, false), Keyboard::Window(waiting));
    ws.hide(waiting);
    assert_eq!(ws.active(), None);
}
