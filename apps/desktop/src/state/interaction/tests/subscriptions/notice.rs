//! Refresh notices describe the last loss in this panel, even while a
//! different app has focus. Use the same transport as the other live tests.
use super::*;

#[test]
fn only_a_verified_refresh_that_loses_an_edit_needs_a_notice() -> Result<()> {
    let (mut d, owner, socket) = inspected()?;
    let dirty = |d: &Desktop| {
        d.binding(owner)
            .unwrap()
            .has_changes(d.layer(owner).unwrap())
    };
    let notice = |d: &Desktop| crate::view::page(d).contains("data-action=\"dismiss-update\"");
    d.panel_command(owner, "increase:a1", "")?;
    notify(&mut d, &socket, "first")?;
    assert!(!notice(&d));
    exchange(&mut d, &socket, live("second", 20)?)?;
    assert!(notice(&d));
    assert!(d.error.is_none());
    assert!(!dirty(&d));

    // A second tick shouldn't erase the explanation before the user sees it.
    notify(&mut d, &socket, "second")?;
    exchange(&mut d, &socket, live("third", 24)?)?;
    assert!(notice(&d));
    d.panel_command(owner, "increase:a1", "")?;
    assert!(d.command(owner, "dismiss-update", "").is_err());
    assert!(notice(&d));
    d.error = Some("Unrelated failure".into());
    d.panel_command(owner, "dismiss-update", "")?;
    assert_eq!(d.error.as_deref(), Some("Unrelated failure"));
    assert!(!notice(&d));
    assert_eq!(d.layer(owner).unwrap().values.get("a1"), Some(25));
    assert!(dirty(&d));

    // The native app independently arrived at the requested value.
    notify(&mut d, &socket, "third")?;
    exchange(&mut d, &socket, live("fourth", 25)?)?;
    assert!(!notice(&d));
    assert!(!dirty(&d));
    Ok(())
}

#[test]
fn live_reset_reports_only_lost_keys_and_keeps_the_notice_out_of_the_prompt() -> Result<()> {
    let (mut d, owner, socket) = setup()?;
    let mut snapshot = print_studio()?;
    snapshot.live = true;
    d.inspect(owner)?;
    exchange(&mut d, &socket, Reply::Snapshot(snapshot.clone()))?;
    let source = r#"<aside aria-label="Booklet">
        <input data-bind="job"><input data-bind="duplex"><ol data-bind="sections"></ol>
        <label>Shows<input type="number" name="shows" min="1" max="10" step="1" value="2"></label>
    </aside>"#;
    d.command(owner, "ask", "")?;
    d.begin_generation("Add shows")?.complete(Ok(source.into()));
    next(&mut d)?;
    d.command(owner, "accept", "")?;

    d.panel_command(owner, "edit-property:job", "")?;
    d.command(owner, "save-property", "Private draft")?;
    d.panel_command(owner, "pick:sections:0", "")?;
    d.panel_command(owner, "toggle:duplex", "")?;
    d.panel_command(owner, "increase:shows", "")?;
    notify(&mut d, &socket, "r1")?;
    snapshot.revision = "r2".into();
    // This change matches the draft. Only job, sections and the local
    // calculator actually lose their edited values.
    let duplex = snapshot
        .properties
        .iter_mut()
        .find(|p| p.name == "duplex")
        .unwrap();
    duplex.kind = Kind::Boolean { value: false };
    let expected = snapshot.values();
    exchange(&mut d, &socket, Reply::Snapshot(snapshot))?;
    let layer = d.layer(owner).unwrap();
    let binding = layer.binding.as_ref().unwrap();
    let notice = binding.notice.as_ref().unwrap();
    assert_eq!(notice.discarded, ["shows", "job", "sections"]);
    assert!(!notice.undo_lost);
    assert_eq!(layer.values.get("shows"), Some(2));
    assert_eq!(binding.proposed(layer), expected);
    assert!(!crate::view::page(&d).contains("Private draft"));
    d.command(owner, "ask", "")?;
    let job = d.begin_generation("Keep this layout")?;
    assert_eq!(
        job.request.prompt,
        format!("Current panel definition: {source}\nRequest: Keep this layout")
    );
    job.complete(Ok(source.into()));
    next(&mut d)?;
    d.command(owner, "accept", "")?;
    assert!(d.binding(owner).unwrap().notice.is_none());
    Ok(())
}

#[test]
fn a_receipt_can_create_undo_and_only_the_next_live_refresh_retires_it() -> Result<()> {
    let (mut d, owner, socket) = setup()?;
    let reversible = |revision, n| -> Result<Reply> {
        let Reply::Snapshot(mut snapshot) = live(revision, n)? else {
            unreachable!()
        };
        snapshot.reversible = true;
        Ok(Reply::Snapshot(snapshot))
    };
    d.inspect(owner)?;
    exchange(&mut d, &socket, reversible("first", 10)?)?;
    d.panel_command(owner, "increase:a1", "")?;
    d.panel_command(owner, "preview-change", "")?;
    exchange(&mut d, &socket, prepared())?;
    d.command(owner, "confirm-change", "")?;
    notify(&mut d, &socket, "first")?;
    exchange(&mut d, &socket, reversible("second", 11)?)?;
    let binding = d.binding(owner).unwrap();
    assert!(binding.notice.is_none() && binding.undo.is_some());
    assert!(d.plugins[&owner].busy.is_none());
    notify(&mut d, &socket, "second")?;
    exchange(&mut d, &socket, reversible("third", 14)?)?;
    let binding = d.binding(owner).unwrap();
    let notice = binding.notice.as_ref().unwrap();
    assert!(notice.discarded.is_empty() && notice.undo_lost);
    assert!(binding.undo.is_none());
    assert!(crate::view::page(&d).contains("Undo is no longer available."));
    assert!(d.panel_command(owner, "restore-change", "").is_err());
    Ok(())
}
