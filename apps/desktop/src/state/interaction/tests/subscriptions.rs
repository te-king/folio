//! Use the real framed stream and worker, including idle notification and EOF.
use super::*;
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
fn inspected() -> Result<(Desktop, App, UnixStream)> {
    let (mut d, owner, socket) = setup()?;
    d.inspect(owner)?;
    exchange(&mut d, &socket, live("first", 10)?)?;
    Ok((d, owner, socket))
}
fn next(d: &mut Desktop) -> Result<()> {
    let msg = d.rx.recv_timeout(Duration::from_secs(2))?;
    d.receive(msg)
}
fn notify(d: &mut Desktop, mut socket: &UnixStream, revision: &str) -> Result<()> {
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
    next(d)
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
    d.accept_proposal(owner, source.into(), d.parse_proposal(owner, source)?);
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
        if model {
            d.command(owner, "ask", "")?;
            d.pending = Some((owner, 99));
        } else {
            d.panel_command(owner, "increase:a1", "")?;
            d.panel_command(owner, "preview-change", "")?;
            exchange(&mut d, &socket, prepared())?;
        }
        drop(socket);
        assert!(next(&mut d).is_err());
        assert!(d.dialog.is_none() && d.layer(owner).is_none());
        assert!(d.pending.is_none() && !d.plugins.contains_key(&owner));
        d.receive(Message::Model(
            99,
            owner,
            Ok("<aside hidden></aside>".into()),
        ))?;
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
    assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(18));
    assert!(d.plugins[&owner].busy.is_none());
    Ok(())
}
