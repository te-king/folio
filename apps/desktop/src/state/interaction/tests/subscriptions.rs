//! Use the real framed stream and worker, including idle notification and EOF.
use super::*;
mod inspection;
mod model;
mod notice;
use folio_interaction::{EVENT_ID, Envelope, Kind, VERSION};
use std::io::Write;

fn live(revision: &str, value: i64) -> Result<Reply> {
    let Reply::Snapshot(mut s) = snapshot()? else {
        unreachable!()
    };
    s.live = true;
    s.revision = revision.into();
    let Kind::Integer { value: current, .. } = &mut s.properties[0].kind else {
        unreachable!()
    };
    *current = value;
    Ok(Reply::Snapshot(s))
}
fn reversible(revision: &str, n: i64) -> Result<Reply> {
    let Reply::Snapshot(mut snapshot) = live(revision, n)? else {
        unreachable!()
    };
    snapshot.reversible = true;
    Ok(Reply::Snapshot(snapshot))
}

fn inspected() -> Result<(Desktop, App, UnixStream)> {
    let (mut d, owner, socket) = setup()?;
    d.inspect(owner)?;
    exchange(&mut d, &socket, live("first", 10)?)?;
    Ok((d, owner, socket))
}
fn next(d: &mut Desktop) -> Result<()> {
    let msg = d.rx.recv_timeout(Duration::from_secs(2))?;
    d.receive(msg).map(|_| ())
}
fn notify(d: &mut Desktop, socket: &UnixStream, revision: &str) -> Result<()> {
    let notice = queued_change(d, socket, revision)?;
    d.receive(notice).map(|_| ())
}

// Delay the UI poll after the real transport has validated the notice. A
// keyboard or pointer event can run first, even with the notification queued.
fn queued_change(d: &Desktop, mut socket: &UnixStream, revision: &str) -> Result<Message> {
    writeln!(
        socket,
        "{}",
        serde_json::to_string(&Envelope {
            version: VERSION,
            id: EVENT_ID,
            body: Reply::Changed {
                revision: revision.into()
            }
        })?
    )?;
    Ok(d.rx.recv_timeout(Duration::from_secs(2))?)
}
fn prepared() -> Reply {
    Reply::Prepared {
        revision: "first".into(),
        token: "private".into(),
        note: "Check".into(),
    }
}

#[test]
fn updating_an_inactive_panel_preserves_layout_focus_and_other_dialogs() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    let source = "<aside aria-label='Totals'><input data-bind='a1'><output data-calc='a1 * 2'>Total</output></aside>";
    d.command(owner, "ask", "")?;
    d.begin_generation("Add a total")?
        .complete(Ok(source.into()));
    next(&mut d)?;
    d.command(owner, "accept", "")?;
    d.panel_command(owner, "detach", "")?;
    d.panel_command(owner, "increase:a1", "")?;
    d.windows.activate(App::Calendar.owner());
    d.command(App::Calendar, "ask", "")?;
    let focus = d.windows.active();
    let blocks = d.layer(owner).unwrap().panel.blocks.as_ptr();
    notify(&mut d, &socket, "first")?;
    assert!(d.binding(owner).unwrap().stale);
    exchange(&mut d, &socket, live("second", 20)?)?;
    let layer = d.layer(owner).unwrap();
    assert_eq!(layer.source, source);
    assert_eq!(layer.panel.blocks.as_ptr(), blocks);
    assert_eq!(layer.values.get("a1"), Some(20));
    assert_eq!(layer.presentation, Presentation::Window);
    assert_eq!(d.windows.active(), focus);
    assert_eq!(d.context, App::Calendar);
    assert!(matches!(d.dialog, Some(Dialog::Ask)));
    assert!(!d.binding(owner).unwrap().stale);
    assert!(d.binding(owner).unwrap().undo.is_none());
    assert!(d.error.is_none());
    d.panel_command(owner, "dismiss-update", "")?;
    assert!(matches!(d.dialog, Some(Dialog::Ask)));
    let notice = d.binding(owner).unwrap().notice.as_ref().unwrap();
    assert_eq!(notice.discarded, ["a1"]);
    drop(socket);
    next(&mut d)?;
    assert!(d.layer(owner).is_none() && d.windows.lookup(Content::Tool(owner)).is_none());
    assert!(matches!(d.dialog, Some(Dialog::Ask)));
    Ok(())
}

#[test]
fn invalidation_before_or_after_prepare_never_leaves_a_usable_review() -> Result<()> {
    for in_flight in [false, true] {
        let (mut d, owner, socket) = inspected()?;
        d.panel_command(owner, "increase:a1", "")?;
        d.panel_command(owner, "preview-change", "")?;
        if in_flight {
            notify(&mut d, &socket, "first")?;
            exchange(&mut d, &socket, prepared())?;
        } else {
            exchange(&mut d, &socket, prepared())?;
            assert!(matches!(d.dialog, Some(Dialog::Proposal(_))));
            notify(&mut d, &socket, "first")?;
        }
        assert!(d.dialog.is_none());
        assert!(d.command(owner, "confirm-change", "").is_err());
        assert!(d.panel_command(owner, "increase:a1", "").is_err());
        exchange(&mut d, &socket, live("second", 21)?)?;
        assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(21));
        assert!(d.command(owner, "confirm-change", "").is_err());
    }
    Ok(())
}

#[test]
fn a_selection_change_retires_panel_consent_even_before_the_next_frame() -> Result<()> {
    for dismiss in [true, false] {
        for confirm_early in [true, false] {
            let (mut d, owner, socket) = inspected()?;
            d.panel_command(owner, "increase:a1", "")?;
            if dismiss {
                d.panel_command(owner, "dismiss", "")?;
            } else {
                d.command(owner, "ask", "")?;
                d.command(owner, "print-estimate", "")?;
            }
            assert!(matches!(d.dialog, Some(Dialog::PanelReview(_))));
            let notice = queued_change(&d, &socket, "first")?;
            if confirm_early {
                assert!(d.command(owner, "confirm-panel", "").is_err());
            }
            d.receive(notice)?;
            assert!(d.dialog.is_none());
            assert!(d.command(owner, "confirm-panel", "").is_err());
            let request = exchange(&mut d, &socket, live("second", 20)?)?;
            assert!(matches!(request, Request::Refresh { .. }));
            assert!(d.binding(owner).is_some());
            assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(20));
        }
    }
    Ok(())
}

#[test]
fn native_close_consent_cannot_outlive_its_inspection() -> Result<()> {
    for confirm_early in [false, true] {
        let (mut d, owner, socket) = inspected()?;
        d.panel_command(owner, "increase:a1", "")?;
        d.command(owner, "guest-close:0-0", "")?;
        let Some(Dialog::PanelReview(review)) = &d.dialog else {
            bail!("Expected close review")
        };
        assert!(!review.releases_access());
        let notice = queued_change(&d, &socket, "first")?;
        if confirm_early {
            assert!(d.command(owner, "confirm-panel", "").is_err());
        }
        d.receive(notice)?;
        assert!(d.dialog.is_none());
        assert!(d.command(owner, "confirm-panel", "").is_err());
        let request = exchange(&mut d, &socket, live("second", 20)?)?;
        assert!(matches!(request, Request::Refresh { .. }));
        assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(20));
        assert!(d.windows.lookup(owner.owner()).is_some());
    }
    Ok(())
}

#[test]
fn quit_checks_background_grants_before_and_after_poll() -> Result<()> {
    for queued in [true, false] {
        let (mut d, owner, socket) = inspected()?;
        let front = App::Guest(WindowId::first(1));
        d.panel_command(owner, "increase:a1", "")?;
        d.activate_owner(front);
        d.request_quit()?;
        let notice = queued_change(&d, &socket, "first")?;
        if queued {
            assert!(d.command(front, "confirm-quit", "").is_err());
            assert!(d.plugins[&owner].busy.is_none());
        }
        d.receive(notice)?;
        assert!(d.dialog.is_none());
        assert!(d.command(front, "confirm-quit", "").is_err());
        assert!(matches!(
            exchange(&mut d, &socket, live("second", 20)?)?,
            Request::Refresh { .. }
        ));
        assert_eq!(d.windows.active(), Some(front.owner()));
        d.request_quit()?;
        assert!(matches!(
            d.command(front, "confirm-quit", "")?,
            CommandEffect::CloseGuest(id) if App::Guest(id) == owner
        ));
        assert!(d.plugins[&owner].busy.is_none());
        d.guest_exited(WindowId::first(0));
        assert!(
            matches!(d.after_guest_updates(|_| true)?, CommandEffect::CloseGuest(id) if App::Guest(id) == front)
        );
        d.guest_exited(WindowId::first(1));
        assert!(matches!(
            d.after_guest_updates(|_| true)?,
            CommandEffect::Quit
        ));
    }
    Ok(())
}

#[test]
fn quit_rechecks_the_next_grant_while_the_first_client_is_saving() -> Result<()> {
    for queued in [true, false] {
        let (mut d, owner, socket) = setup_owner(1)?;
        d.inspect(owner)?;
        exchange(&mut d, &socket, live("first", 10)?)?;
        d.request_quit()?;
        assert!(
            matches!(d.command(d.context, "confirm-quit", "")?, CommandEffect::CloseGuest(id) if id == WindowId::first(0))
        );
        let notice = queued_change(&d, &socket, "first")?;
        if queued {
            d.guest_exited(WindowId::first(0));
            assert!(matches!(
                d.after_guest_updates(|_| true)?,
                CommandEffect::Unchanged
            ));
        }
        d.receive(notice)?;
        assert!(d.dialog.is_none());
        if !queued {
            d.guest_exited(WindowId::first(0));
        }
        assert!(matches!(
            d.after_guest_updates(|_| true)?,
            CommandEffect::Unchanged
        ));
        assert!(d.windows.lookup(owner.owner()).is_some());
        assert!(matches!(
            exchange(&mut d, &socket, live("second", 20)?)?,
            Request::Refresh { .. }
        ));
    }
    Ok(())
}

#[test]
fn quit_consent_expires_when_a_background_provider_disconnects() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.activate_owner(App::Guest(WindowId::first(1)));
    d.request_quit()?;
    assert!(matches!(d.dialog, Some(Dialog::Quit(_))));
    drop(socket);
    next(&mut d)?;
    assert!(d.dialog.is_none() && d.layer(owner).is_none());
    assert!(d.windows.lookup(owner.owner()).is_some());
    assert!(d.command(d.context, "confirm-quit", "").is_err());
    Ok(())
}

#[test]
fn native_close_consent_is_retired_on_disconnect() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.panel_command(owner, "detach", "")?;
    d.panel_command(owner, "increase:a1", "")?;
    d.command(owner, "guest-close:0-0", "")?;
    assert!(matches!(d.dialog, Some(Dialog::PanelReview(_))));
    drop(socket);
    assert!(next(&mut d).is_err());
    assert!(d.dialog.is_none() && d.layer(owner).is_none());
    assert!(d.command(owner, "confirm-panel", "").is_err());
    assert!(d.windows.lookup(owner.owner()).is_some());
    Ok(())
}

#[test]
fn disconnect_retires_only_panel_reviews_that_depend_on_the_provider() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.panel_command(owner, "increase:a1", "")?;
    d.panel_command(owner, "dismiss", "")?;
    assert!(matches!(d.dialog, Some(Dialog::PanelReview(_))));
    drop(socket);
    assert!(next(&mut d).is_err());
    assert!(d.dialog.is_none() && d.layer(owner).is_none());

    let (mut d, owner, socket) = setup()?;
    d.install(owner, PRINT.into())?;
    d.panel_command(owner, "increase:copies", "")?;
    d.panel_command(owner, "dismiss", "")?;
    drop(socket);
    next(&mut d)?;
    assert!(matches!(d.dialog, Some(Dialog::PanelReview(_))));
    d.command(owner, "confirm-panel", "")?;
    assert!(d.layer(owner).is_none());
    Ok(())
}

#[test]
fn disconnect_revokes_the_tool_without_retargeting_the_window_menu() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.panel_command(owner, "detach", "")?;
    d.command(owner, "windows", "")?;
    drop(socket);
    assert!(next(&mut d).is_err());
    assert!(d.layer(owner).is_none());
    assert!(matches!(d.dialog, Some(Dialog::Windows(_))));
    assert!(d.command(owner, "window:close:0", "").is_err());
    assert!(d.windows.lookup(owner.owner()).is_some());
    d.command(owner, "cancel", "")?;
    assert!(d.dialog.is_none());
    Ok(())
}

#[test]
fn dismissal_never_rearms_a_notice_or_resurrects_a_panel() -> Result<()> {
    for refreshing in [false, true] {
        let (mut d, owner, socket) = inspected()?;
        if refreshing {
            notify(&mut d, &socket, "first")?;
        }
        d.panel_command(owner, "dismiss", "")?;
        if refreshing {
            exchange(&mut d, &socket, live("second", 20)?)?;
        } else {
            notify(&mut d, &socket, "first")?;
        }
        assert!(d.plugins[&owner].busy.is_none());
        assert!(d.layer(owner).is_none());
    }
    Ok(())
}

#[test]
fn ungranted_or_mismatched_notices_disconnect_and_revoke_controls() -> Result<()> {
    for enabled in [false, true] {
        let (mut d, owner, socket) = setup()?;
        d.inspect(owner)?;
        exchange(
            &mut d,
            &socket,
            if enabled {
                live("first", 10)?
            } else {
                snapshot()?
            },
        )?;
        assert!(notify(&mut d, &socket, "secret_id").is_err());
        assert!(d.binding(owner).is_none() && !d.plugins.contains_key(&owner));
    }
    Ok(())
}

#[test]
fn a_live_snapshot_cannot_grant_new_actions() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    notify(&mut d, &socket, "first")?;
    let Reply::Snapshot(mut expanded) = live("second", 20)? else {
        unreachable!()
    };
    expanded.actions.push(folio_interaction::Action {
        name: "extra".into(),
        label: "Extra".into(),
        inputs: vec![],
    });
    assert!(exchange(&mut d, &socket, Reply::Snapshot(expanded)).is_err());
    assert!(d.layer(owner).is_none());
    assert!(d.panel_command(owner, "invoke:extra", "").is_err());
    Ok(())
}

#[test]
fn idle_disconnect_revokes_review_and_model_result() -> Result<()> {
    for model in [true, false] {
        let (mut d, owner, socket) = inspected()?;
        let mut request = None;
        if model {
            d.command(owner, "ask", "")?;
            request = Some(d.begin_generation("Hide this panel")?);
        } else {
            d.panel_command(owner, "increase:a1", "")?;
            d.panel_command(owner, "preview-change", "")?;
            exchange(&mut d, &socket, prepared())?;
        }
        drop(socket);
        assert!(next(&mut d).is_err());
        assert!(d.dialog.is_none() && d.layer(owner).is_none());
        assert!(d.pending.is_none() && !d.plugins.contains_key(&owner));
        if let Some(request) = request {
            request.complete(Ok("<aside hidden></aside>".into()));
            next(&mut d)?;
        }
        assert!(d.dialog.is_none());
        assert!(d.command(owner, "confirm-change", "").is_err());
    }
    Ok(())
}

#[test]
fn failed_reinspection_withdraws_the_old_grant_without_losing_the_channel() -> Result<()> {
    for pending in [false, true] {
        let (mut d, owner, socket) = inspected()?;
        d.panel_command(owner, "detach", "")?;
        d.inspect(owner)?;
        if pending {
            notify(&mut d, &socket, "first")?;
        }
        let error = exchange(
            &mut d,
            &socket,
            Reply::Error {
                message: "Choose a smaller selection".into(),
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "Choose a smaller selection");
        assert!(d.layer(owner).is_none());
        assert!(d.windows.lookup(Content::Tool(owner)).is_none());
        assert!(d.plugins[&owner].busy.is_none());
        assert!(d.panel_command(owner, "increase:a1", "").is_err());
        d.inspect(owner)?;
        exchange(&mut d, &socket, live("second", 20)?)?;
        assert_eq!(d.binding(owner).unwrap().snapshot.revision, "second");
    }
    Ok(())
}

#[test]
fn cancelled_reinspection_cannot_leave_a_superseded_subscription() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.inspect(owner)?;
    d.command(owner, "cancel", "")?;
    exchange(&mut d, &socket, live("second", 20)?)?;
    notify(&mut d, &socket, "second")?;
    assert!(d.layer(owner).is_none());
    assert!(d.plugins[&owner].busy.is_none());
    Ok(())
}

#[test]
fn change_during_apply_waits_for_the_receipt_and_never_retries_the_write() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.panel_command(owner, "increase:a1", "")?;
    d.panel_command(owner, "preview-change", "")?;
    exchange(&mut d, &socket, prepared())?;
    d.command(owner, "confirm-change", "")?;
    notify(&mut d, &socket, "first")?;
    assert!(matches!(d.dialog, Some(Dialog::Waiting(_, Job::Apply(_)))));
    let err = exchange(
        &mut d,
        &socket,
        Reply::Error {
            message: "Expired".into(),
        },
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "Expired");
    assert!(matches!(d.plugins[&owner].busy, Some(Flight::Refresh(_))));
    exchange(&mut d, &socket, live("second", 18)?)?;
    let b = d.binding(owner).unwrap();
    assert!(!b.stale && b.undo.is_none());
    assert_eq!(b.notice.as_ref().unwrap().discarded, ["a1"]);
    assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(18));
    assert!(d.plugins[&owner].busy.is_none());
    Ok(())
}

const COMPACT: &str = "<aside aria-label='Compact'><input data-bind='a1'></aside>";

#[test]
fn queued_change_blocks_model_approval_before_the_next_frame() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.command(owner, "ask", "")?;
    let id = d.begin_generation("Edit this panel")?.id;
    d.receive(Message::Model(id, owner, Ok(COMPACT.into())))?;
    assert!(matches!(d.dialog, Some(Dialog::Review(..))));
    let notice = queued_change(&d, &socket, "first")?;
    assert!(d.command(owner, "accept", "").is_err());
    d.receive(notice)?;
    exchange(&mut d, &socket, live("second", 34)?)?;
    assert!(d.dialog.is_none());
    let layer = d.layer(owner).unwrap();
    assert_ne!(layer.source, COMPACT);
    assert_eq!(layer.values.get("a1"), Some(34));
    Ok(())
}

#[test]
fn queued_change_blocks_confirmation_before_the_next_frame() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.panel_command(owner, "increase:a1", "")?;
    d.panel_command(owner, "preview-change", "")?;
    exchange(&mut d, &socket, prepared())?;
    let notice = queued_change(&d, &socket, "first")?;
    assert!(d.command(owner, "confirm-change", "").is_err());
    assert!(d.plugins[&owner].busy.is_none());
    d.receive(notice)?;
    assert!(matches!(d.plugins[&owner].busy, Some(Flight::Refresh(_))));
    exchange(&mut d, &socket, live("second", 34)?)?;
    assert!(d.dialog.is_none());
    Ok(())
}

#[test]
fn local_preset_cannot_inherit_a_private_value_by_name() -> Result<()> {
    let (mut d, owner, socket) = setup()?;
    d.inspect(owner)?;
    let Reply::Snapshot(mut snapshot) = live("first", 27)? else {
        unreachable!()
    };
    snapshot.properties[0].name = "copies".into();
    exchange(&mut d, &socket, Reply::Snapshot(snapshot))?;
    d.panel_command(owner, "increase:copies", "")?;
    assert_eq!(d.layer(owner).unwrap().values.get("copies"), Some(28));
    d.panel_command(owner, "detach", "")?;
    d.windows.activate(owner.owner());
    d.command(owner, "ask", "")?;
    let turn = d.begin_generation("Simplify the panel")?;
    d.command(owner, "print-estimate", "")?;
    assert!(!d.generating());
    turn.complete(Ok(COMPACT.into()));
    assert!(!d.poll());
    let Some(Dialog::PanelReview(review)) = &d.dialog else {
        bail!("Missing preset review")
    };
    assert!(review.releases_access());
    assert_eq!(review.change.drafts().discarded, ["copies"]);
    assert!(review.change.drafts().kept.is_empty());
    d.command(owner, "cancel", "")?;
    assert_eq!(d.windows.active(), Some(owner.owner()));
    assert!(d.current_inspection(owner)?.is_some());
    assert_eq!(d.layer(owner).unwrap().values.get("copies"), Some(28));
    d.command(owner, "ask", "")?;
    d.command(owner, "print-estimate", "")?;
    d.command(owner, "confirm-panel", "")?;
    assert_eq!(d.windows.active(), Some(Content::Tool(owner)));
    assert!(d.binding(owner).is_none());
    assert_eq!(d.layer(owner).unwrap().values.get("copies"), Some(4));
    notify(&mut d, &socket, "first")?;
    assert!(d.plugins[&owner].busy.is_none());
    Ok(())
}

#[test]
fn queued_revocation_stops_generation_and_rejects_an_undelivered_reply() -> Result<()> {
    for disconnect in [false, true] {
        let (mut d, owner, socket) = inspected()?;
        d.command(owner, "ask", "")?;
        let job = d.begin_generation("Make this compact")?;
        let notice = if disconnect {
            socket.shutdown(std::net::Shutdown::Both)?;
            d.rx.recv_timeout(Duration::from_secs(2))?
        } else {
            queued_change(&d, &socket, "first")?
        };
        job.complete(Ok(COMPACT.into()));
        assert!(next(&mut d).is_err());
        assert!(d.dialog.is_none() && !d.generating());
        assert!(d.panel_command(owner, "increase:a1", "").is_err());
        d.command(owner, "ask", "")?;
        assert!(d.begin_generation("Try again").is_err());
        assert!(!d.generating());
        assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(10));
        if disconnect {
            assert!(d.receive(notice).is_err());
            assert!(d.binding(owner).is_none());
        } else {
            d.receive(notice)?;
            exchange(&mut d, &socket, live("second", 34)?)?;
            assert!(d.begin_generation("Try again").is_ok());
        }
    }
    Ok(())
}

#[test]
fn an_old_reply_cannot_replace_a_new_request_after_refresh_or_reinspection() -> Result<()> {
    for lost_target in [false, true] {
        let (mut d, owner, socket) = inspected()?;
        d.command(owner, "ask", "")?;
        let old = d.begin_generation("Show only the cell")?;
        notify(&mut d, &socket, "first")?;
        assert!(d.dialog.is_none() && !d.generating());
        if lost_target {
            assert!(
                exchange(
                    &mut d,
                    &socket,
                    Reply::Error {
                        message: "Selection moved".into()
                    }
                )
                .is_err()
            );
            assert!(d.layer(owner).is_none());
            d.command(owner, "ask", "")?;
            let local = d.begin_generation("New panel")?;
            assert!(!local.request.system.contains("data-bind"));
            assert!(!local.request.prompt.contains("a1"));
            d.command(owner, "cancel", "")?;
            d.inspect(owner)?;
        }
        exchange(&mut d, &socket, live("second", 29123)?)?;
        let stale_submit = d.command(owner, "generate", "Old editor").err().unwrap();
        assert_eq!(stale_submit.to_string(), "Open Ask Folio first");
        assert!(!d.generating());
        d.command(owner, "ask", "")?;
        let current = d.begin_generation("Show only the cell")?;
        // The private revision and value changed, but the model's view did not.
        assert_eq!(old.request, current.request);
        old.complete(Ok("<aside hidden></aside>".into()));
        assert!(!d.poll());
        assert!(d.generating() && matches!(d.dialog, Some(Dialog::Ask)));
        current.complete(Ok(COMPACT.into()));
        next(&mut d)?;
        assert!(matches!(d.dialog, Some(Dialog::Review(_))));
        d.command(owner, "accept", "")?;
        let layer = d.layer(owner).unwrap();
        assert_eq!(layer.source, COMPACT);
        assert_eq!(layer.values.get("a1"), Some(29123));
        assert!(d.plugins[&owner].busy.is_none());
    }
    Ok(())
}

#[test]
fn unrelated_native_updates_leave_a_builtin_model_request_intact() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.command(App::Calendar, "ask", "")?;
    let job = d.begin_generation("Show today's agenda")?;
    notify(&mut d, &socket, "first")?;
    exchange(&mut d, &socket, live("second", 19)?)?;
    assert!(d.generating());
    job.complete(Ok(AGENDA.into()));
    next(&mut d)?;
    d.command(App::Calendar, "accept", "")?;
    assert_eq!(d.layer(App::Calendar).unwrap().source, AGENDA);
    assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(19));
    Ok(())
}

#[test]
fn removing_the_last_app_input_keeps_only_the_local_calculator() -> Result<()> {
    const MIXED: &str = include_str!("../../../../../../examples/attendance.html");
    const LOCAL: &str = r#"<aside aria-label="Estimate"><label>Shows<input type="number" name="shows" min="1" max="10" step="1" value="2"></label></aside>"#;
    let (mut d, owner, socket) = setup()?;
    let snapshot: Snapshot = serde_json::from_str(include_str!(
        "../../../../../../examples/calc-interaction.json"
    ))?;
    d.inspect(owner)?;
    exchange(&mut d, &socket, Reply::Snapshot(snapshot))?;
    d.command(owner, "ask", "")?;
    d.begin_generation("Add a local multiplier")?
        .complete(Ok(MIXED.into()));
    next(&mut d)?;
    assert!(crate::view::page(&d).contains("Folio will keep access to the inspected controls."));
    d.command(owner, "accept", "")?;
    d.panel_command(owner, "increase:shows", "")?;
    let layer = d.layer(owner).unwrap();
    assert!(!layer.binding.as_ref().unwrap().has_changes(layer));
    d.panel_command(owner, "increase:b2", "")?;
    let layer = d.layer(owner).unwrap();
    assert!(layer.binding.as_ref().unwrap().has_changes(layer));
    assert!(layer.panel.has_binding("b2"));
    assert!(!layer.panel.has_binding("shows"));
    assert_eq!(layer.values.get("shows"), Some(3));
    let Some(folio_html::Block::Calculation(total, _)) = layer.panel.blocks.last() else {
        bail!("Expected a total")
    };
    assert_eq!(total.evaluate(&layer.values, &|_| 0), Some(381 * 3));
    let proposed = layer.binding.as_ref().unwrap().proposed(layer);
    assert_eq!(proposed.len(), 2);
    assert_eq!(proposed["b2"], folio_interaction::Value::Integer(381));
    assert_eq!(proposed["b3"], folio_interaction::Value::Integer(55));
    assert!(!proposed.contains_key("shows"));

    d.command(owner, "ask", "")?;
    let edit = d.begin_generation("Keep only the multiplier")?;
    assert_eq!(
        edit.request.prompt,
        format!("Current panel definition: {MIXED}\nRequest: Keep only the multiplier")
    );
    edit.complete(Ok(LOCAL.into()));
    next(&mut d)?;
    assert!(crate::view::page(&d).contains("Folio will give up access to the inspected controls."));
    assert!(d.binding(owner).is_some());
    let Some(Dialog::Review(review)) = &d.dialog else {
        bail!("Expected review")
    };
    assert_eq!(review.replacement.drafts.kept, ["shows"]);
    assert_eq!(review.replacement.drafts.discarded, ["b2"]);
    d.command(owner, "accept", "")?;
    assert!(d.binding(owner).is_none());
    assert_eq!(d.layer(owner).unwrap().values.get("shows"), Some(3));
    notify(&mut d, &socket, "calc-demo-r1")?;
    assert!(d.plugins[&owner].busy.is_none());

    d.command(owner, "ask", "")?;
    let retry = d.begin_generation("Bring back the app cell")?;
    assert!(!retry.request.system.contains("data-bind"));
    assert!(!retry.request.prompt.contains("b2"));
    retry.complete(Ok(MIXED.into()));
    assert!(next(&mut d).is_err());
    assert_eq!(d.layer(owner).unwrap().source, LOCAL);
    assert!(d.binding(owner).is_none());
    Ok(())
}

#[test]
fn reviewing_dismissal_explains_access_without_releasing_it_on_cancel() -> Result<()> {
    let (mut d, owner, _socket) = inspected()?;
    d.command(owner, "ask", "")?;
    d.begin_generation("Dismiss")?
        .complete(Ok("<aside hidden></aside>".into()));
    next(&mut d)?;
    let page = crate::view::page(&d);
    assert!(page.contains("Dismiss the current panel?"));
    assert!(!page.contains("View HTML"));
    d.command(owner, "view-source", "")?;
    assert_eq!(crate::view::page(&d), page);
    assert!(page.contains("Folio will give up access to the inspected controls."));
    d.command(owner, "cancel", "")?;
    assert!(d.binding(owner).is_some());

    d.command(App::Calendar, "ask", "")?;
    d.begin_generation("Agenda")?.complete(Ok(AGENDA.into()));
    next(&mut d)?;
    let page = crate::view::page(&d);
    assert!(page.contains("Replace the current panel?"));
    assert!(!page.contains("access to the inspected controls"));
    Ok(())
}

#[test]
fn refinement_rechecks_the_inspection_before_sending() -> Result<()> {
    let (mut d, owner, plugin) = inspected()?;
    d.command(owner, "ask", "")?;
    d.begin_generation("Only show the cell")?
        .complete(Ok(COMPACT.into()));
    next(&mut d)?;
    d.command(owner, "refine-preview", "")?;
    let notice = queued_change(&d, &plugin, "first")?;
    assert!(d.begin_generation("Edit the heading").is_err());
    assert!(d.dialog.is_none() && !d.generating());
    d.receive(notice)?;
    exchange(&mut d, &plugin, live("second", 34)?)?;
    assert_ne!(d.layer(owner).unwrap().source, COMPACT);
    Ok(())
}

#[test]
fn refinement_uses_preview_source_but_only_apply_can_release_grants() -> Result<()> {
    let (mut d, owner, _plugin) = inspected()?;
    d.panel_command(owner, "increase:a1", "")?;
    d.command(owner, "ask", "")?;
    let local = "<aside aria-label='Notes'><p>Ready</p></aside>";
    d.begin_generation("Just say Ready")?
        .complete(Ok(local.into()));
    next(&mut d)?;
    assert!(d.begin_generation("Skip the review").is_err());
    d.command(owner, "view-source", "")?;
    d.command(owner, "refine-preview", "")?;
    for invalid in ["REFUSE", "<aside><input data-bind='b9'></aside>"] {
        let change = d.begin_generation("Include b9")?;
        change.complete(Ok(invalid.into()));
        assert!(next(&mut d).is_err());
        assert!(
            matches!(&d.dialog, Some(Dialog::Review(r)) if r.refining() && r.replacement.source == local)
        );
    }
    // A completed reply can already be in the desktop inbox when Back
    // wins the race with the next UI poll.
    d.begin_generation("Dismiss")?
        .complete(Ok("<aside hidden></aside>".into()));
    d.command(owner, "view-layout", "")?;
    d.command(owner, "refine-preview", "")?;
    let retry = d.begin_generation("Include the cell")?;
    assert_eq!(
        retry.request.prompt,
        format!("Current panel definition: {local}\nRequest: Include the cell")
    );
    assert!(!d.poll());
    assert!(d.generating());
    retry.complete(Ok(COMPACT.into()));
    next(&mut d)?;
    assert!(matches!(&d.dialog, Some(Dialog::Review(r)) if r.replacement.drafts.kept == ["a1"]));
    d.command(owner, "accept", "")?;
    assert!(d.binding(owner).is_some());
    assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(11));
    Ok(())
}

#[test]
fn model_review_source_switch_rechecks_the_inspection() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    d.command(owner, "ask", "")?;
    d.begin_generation("Only show the cell")?
        .complete(Ok(COMPACT.into()));
    next(&mut d)?;
    d.command(owner, "view-source", "")?;
    let notice = queued_change(&d, &socket, "first")?;
    assert!(d.command(owner, "view-layout", "").is_err());
    assert!(d.dialog.is_none());
    assert!(d.command(owner, "accept", "").is_err());
    d.receive(notice)?;
    exchange(&mut d, &socket, live("second", 34)?)?;
    let layer = d.layer(owner).unwrap();
    assert_ne!(layer.source, COMPACT);
    assert_eq!(layer.values.get("a1"), Some(34));
    Ok(())
}

#[test]
fn draft_review_tracks_only_edits_and_never_resurrects_omitted_inputs() -> Result<()> {
    let (mut d, owner, socket) = setup()?;
    let snapshot = print_studio()?;
    let initial = snapshot.values();
    d.inspect(owner)?;
    exchange(&mut d, &socket, Reply::Snapshot(snapshot))?;
    let check = |d: &Desktop, changed| {
        let layer = d.layer(owner).unwrap();
        let binding = layer.binding.as_ref().unwrap();
        assert_eq!(binding.has_changes(layer), changed);
        assert_eq!(binding.proposed(layer) != initial, changed);
    };
    check(&d, false);
    for (edit, revert) in [
        ("toggle:duplex", "toggle:duplex"),
        ("pick:sections:0", "pick:sections:0"),
        ("pick:paper:1", "pick:paper:0"),
        ("increase:copies", "decrease:copies"),
    ] {
        d.panel_command(owner, edit, "")?;
        check(&d, true);
        d.panel_command(owner, revert, "")?;
        check(&d, false);
    }
    d.panel_command(owner, "edit-property:job", "")?;
    d.command(owner, "save-property", "Sensitive text")?;
    d.panel_command(owner, "pick:paper:1", "")?;
    d.panel_command(owner, "pick:sections:0", "")?;
    check(&d, true);

    let full = d.layer(owner).unwrap().source.clone();
    let partial = r#"<aside aria-label="Settings"><input data-bind="paper"></aside>"#;
    for action in ["cancel", "accept"] {
        d.command(owner, "ask", "")?;
        let job = d.begin_generation("Keep paper")?;
        assert!(!job.request.prompt.contains("Sensitive text"));
        job.complete(Ok(partial.into()));
        next(&mut d)?;
        let Some(Dialog::Review(review)) = &d.dialog else {
            bail!("Expected review")
        };
        let changes = &review.replacement.drafts;
        assert_eq!(changes.kept, ["paper"]);
        assert_eq!(changes.discarded, ["job", "sections"]);
        assert!(changes.reset.is_empty());
        d.command(owner, action, "")?;
    }
    d.command(owner, "ask", "")?;
    d.begin_generation("Restore the layout")?.complete(Ok(full));
    next(&mut d)?;
    d.command(owner, "accept", "")?;
    check(&d, true);
    let binding = d.binding(owner).unwrap();
    let mut expected = initial.clone();
    expected.insert("paper".into(), folio_interaction::Value::Text("A4".into()));
    assert_eq!(binding.proposed(d.layer(owner).unwrap()), expected);
    assert_eq!(binding.snapshot.values(), initial);
    d.panel_command(owner, "pick:paper:0", "")?;
    check(&d, false);
    Ok(())
}

#[test]
fn read_only_fields_cannot_become_drafts() -> Result<()> {
    let (mut d, owner, socket) = setup()?;
    let mut snapshot = print_studio()?;
    snapshot.actions.clear();
    for p in &mut snapshot.properties {
        p.readonly = true;
    }
    snapshot.collections[0].selection = None;
    d.inspect(owner)?;
    exchange(&mut d, &socket, Reply::Snapshot(snapshot))?;
    for command in [
        "toggle:duplex",
        "increase:copies",
        "edit-property:job",
        "pick:paper:0",
        "pick:sections:0",
    ] {
        assert!(d.panel_command(owner, command, "").is_err(), "{command}");
    }
    assert!(
        !d.binding(owner)
            .unwrap()
            .has_changes(d.layer(owner).unwrap())
    );
    Ok(())
}
