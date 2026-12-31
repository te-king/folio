//! Asking for a new inspection can retire an existing provider watch.
//! Cancellation is safe only before that request leaves the desktop.
use super::*;

#[test]
fn both_manual_routes_review_before_sending_and_cancel_keeps_edits() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.panel_command(owner, "increase:a1", "")?;
    let original = d.current_inspection(owner)?;
    for ask in [false, true] {
        if ask {
            d.command(owner, "ask", "")?;
            d.command(owner, "inspect", "")?;
        } else {
            d.panel_command(owner, "inspect", "")?;
        }
        assert!(d.plugins[&owner].busy.is_none());
        let Some(Dialog::PanelReview(review)) = &d.dialog else {
            bail!("Missing inspection review")
        };
        assert_eq!(review.change.drafts().discarded, ["a1"]);
        assert!(!review.change.drafts().clears_undo);
        d.command(owner, "cancel", "")?;
        assert!(d.dialog.is_none());
        assert_eq!(d.current_inspection(owner)?, original);
        assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(11));
        assert!(d.command(owner, "confirm-panel", "").is_err());
    }
    // The old subscription still works after both cancellations.
    notify(&mut d, &socket, "first")?;
    exchange(&mut d, &socket, live("second", 20)?)?;
    assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(20));
    Ok(())
}

#[test]
fn approval_sends_only_one_inspection_for_its_owner() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    let other = App::Guest(WindowId::first(1));
    d.panel_command(owner, "detach", "")?;
    d.panel_command(owner, "increase:a1", "")?;
    d.windows.activate(owner.owner());
    d.command(owner, "ask", "")?;
    d.command(owner, "inspect", "")?;
    d.command(other, "confirm-panel", "")?;
    for action in ["inspect", "confirm-change", "accept", "increase:a1"] {
        d.command(owner, action, "")?;
    }
    assert!(d.plugins[&owner].busy.is_none());
    assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(11));

    d.command(owner, "confirm-panel", "")?;
    assert!(matches!(d.dialog, Some(Dialog::Waiting(_, Job::Inspect))));
    d.command(owner, "confirm-panel", "")?;
    assert_eq!(d.windows.active(), Some(owner.owner()));
    let request = exchange(&mut d, &socket, live("second", 18)?)?;
    assert_eq!(d.windows.active(), Some(Content::Tool(owner)));
    assert!(matches!(request, Request::Inspect { pid: 11 }));
    let layer = d.layer(owner).unwrap();
    assert_eq!(layer.presentation, Presentation::Window);
    assert_eq!(layer.values.get("a1"), Some(18));
    assert!(d.binding(owner).unwrap().notice.is_none());
    assert!(d.command(owner, "confirm-panel", "").is_err());
    assert!(d.plugins[&owner].busy.is_none());

    // No second prompt for a reverted edit.
    d.panel_command(owner, "increase:a1", "")?;
    d.panel_command(owner, "decrease:a1", "")?;
    d.panel_command(owner, "inspect", "")?;
    assert!(matches!(d.dialog, Some(Dialog::Waiting(_, Job::Inspect))));
    exchange(&mut d, &socket, live("third", 18)?)?;
    Ok(())
}

#[test]
fn invalidation_blocks_approval_even_before_the_desktop_polls() -> Result<()> {
    for queued in [true, false] {
        let (mut d, owner, socket) = inspected()?;
        d.panel_command(owner, "increase:a1", "")?;
        d.panel_command(owner, "inspect", "")?;
        let msg = queued_change(&d, &socket, "first")?;
        if queued {
            assert!(d.command(owner, "confirm-panel", "").is_err());
            assert!(d.dialog.is_none() && d.plugins[&owner].busy.is_none());
            assert!(d.panel_command(owner, "inspect", "").is_err());
        }
        d.receive(msg)?;
        assert!(d.dialog.is_none());
        assert!(d.command(owner, "confirm-panel", "").is_err());
        let request = exchange(&mut d, &socket, live("second", 16)?)?;
        assert!(matches!(request, Request::Refresh { revision } if revision == "first"));
        assert_eq!(
            d.binding(owner).unwrap().notice.as_ref().unwrap().discarded,
            ["a1"]
        );
    }
    Ok(())
}

#[test]
fn disconnect_retires_the_review_and_preserves_a_local_calculator() -> Result<()> {
    for bound in [true, false] {
        let (mut d, owner, socket) = setup()?;
        if bound {
            d.inspect(owner)?;
            exchange(&mut d, &socket, snapshot()?)?;
            d.panel_command(owner, "increase:a1", "")?;
        } else {
            d.install(owner, PRINT.into())?;
            d.panel_command(owner, "increase:copies", "")?;
        }
        d.command(owner, "ask", "")?;
        d.command(owner, "inspect", "")?;
        assert!(matches!(d.dialog, Some(Dialog::PanelReview(_))));
        drop(socket);
        assert!(next(&mut d).is_err());
        assert!(d.dialog.is_none() && !d.plugins.contains_key(&owner));
        assert!(d.command(owner, "confirm-panel", "").is_err());
        if bound {
            assert!(d.layer(owner).is_none());
        } else {
            assert_eq!(d.layer(owner).unwrap().values.get("copies"), Some(5));
        }
    }
    Ok(())
}

#[test]
fn undo_is_reviewed_only_when_the_replacement_releases_the_grant() -> Result<()> {
    let (mut d, owner, socket) = setup()?;
    d.inspect(owner)?;
    exchange(&mut d, &socket, reversible("first", 10)?)?;
    d.panel_command(owner, "increase:a1", "")?;
    d.panel_command(owner, "preview-change", "")?;
    exchange(&mut d, &socket, prepared())?;
    d.command(owner, "confirm-change", "")?;
    exchange(&mut d, &socket, reversible("second", 11)?)?;

    for (source, loses_undo) in [(COMPACT, false), ("<aside hidden></aside>", true)] {
        d.command(owner, "ask", "")?;
        d.begin_generation("Change the layout")?
            .complete(Ok(source.into()));
        next(&mut d)?;
        let Some(Dialog::Review(review)) = &d.dialog else {
            bail!("Missing layout review")
        };
        assert_eq!(review.replacement.drafts.clears_undo, loses_undo);
        d.command(owner, if loses_undo { "cancel" } else { "accept" }, "")?;
    }
    for action in ["dismiss", "inspect"] {
        d.panel_command(owner, action, "")?;
        let Some(Dialog::PanelReview(review)) = &d.dialog else {
            bail!("Missing panel review")
        };
        assert!(review.change.drafts().clears_undo && review.change.drafts().discarded.is_empty());
        assert!(crate::view::page(&d).contains("Lose the option to undo"));
        d.command(owner, "cancel", "")?;
        assert!(d.binding(owner).unwrap().undo.is_some());
    }
    // A close request could lose undo, but cannot release the grant
    // itself. The app may stay open and accept another interaction.
    let inspection = d.current_inspection(owner)?;
    d.command(owner, "guest-close:0-0", "")?;
    let Some(Dialog::PanelReview(review)) = &d.dialog else {
        bail!("Missing native close review")
    };
    assert!(review.change.drafts().clears_undo && !review.releases_access());
    assert!(matches!(
        d.command(owner, "confirm-panel", "")?,
        CommandEffect::CloseGuest(_)
    ));
    assert_eq!(d.current_inspection(owner)?, inspection);
    assert!(d.binding(owner).unwrap().undo.is_some());
    assert!(d.plugins[&owner].busy.is_none());

    d.panel_command(owner, "inspect", "")?;
    d.command(owner, "confirm-panel", "")?;
    exchange(&mut d, &socket, reversible("third", 11)?)?;
    assert!(d.binding(owner).unwrap().undo.is_none());
    assert!(d.panel_command(owner, "restore-change", "").is_err());
    Ok(())
}

#[test]
fn a_pending_model_turn_cannot_be_displaced_by_inspection() -> Result<()> {
    let (mut d, owner, _socket) = inspected()?;
    d.panel_command(owner, "increase:a1", "")?;
    d.command(owner, "ask", "")?;
    let turn = d.begin_generation("Make this smaller")?;
    assert!(d.command(owner, "inspect", "").is_err());
    assert!(d.generating() && matches!(d.dialog, Some(Dialog::Ask)));
    turn.complete(Ok(COMPACT.into()));
    next(&mut d)?;
    assert!(matches!(d.dialog, Some(Dialog::Review(_))));
    Ok(())
}

#[test]
fn export_cannot_approve_replacement_or_leave_an_interactive_dialog() -> Result<()> {
    let (mut d, owner, _socket) = inspected()?;
    d.panel_command(owner, "increase:a1", "")?;
    let original = d.current_inspection(owner)?;
    assert!(d.inspect_for_export(owner).is_err());
    assert!(d.dialog.is_none() && d.plugins[&owner].busy.is_none());
    assert_eq!(d.current_inspection(owner)?, original);
    assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(11));
    Ok(())
}
