use super::*;

#[test]
fn retained_panel_updates_only_changed_layout_inputs() -> Result<()> {
    let mut a = app();
    a.patch(ADAPTIVE)?;
    let mut c = Canvas::default();
    let mut frame = |app: &mut Files| {
        c.clear();
        app.draw(&mut c, 640., 844.);
        let stats = app.ui.panel_layout.stats();
        let targets: Vec<_> = app
            .hits
            .iter()
            .filter_map(|(r, act)| match act {
                Action::Control(target) => Some((*r, *target)),
                _ => None,
            })
            .collect();
        (stats, targets)
    };
    let (cold, initial) = frame(&mut a);
    assert_eq!(cold.nodes, 12);
    assert_eq!(cold.created, cold.nodes);
    let unchanged = folio_ui::LayoutStats {
        nodes: cold.nodes,
        ..Default::default()
    };
    let (warm, targets) = frame(&mut a);
    assert_eq!(warm, unchanged);
    assert_eq!(targets, initial);
    press(&mut a, Key::Named(NamedKey::Tab));
    press(&mut a, Key::Character("fern".into()));
    assert_eq!(frame(&mut a).0, unchanged);
    a.patch(r#"@layer paint {#go {primary:false;} #term {placeholder:"Another hint";}}"#)?;
    assert_eq!(frame(&mut a).0, unchanged);
    let revision = a.ui.revision;
    assert!(
        a.ui.transaction(&[
            r#"@layer rename {#go {label:"Changed";}}"#,
            "@layer invalid {#clear {basis:3;}}"
        ])
        .is_err()
    );
    assert_eq!(a.ui.revision, revision);
    assert_eq!(frame(&mut a).0, unchanged);
    a.patch(r#"@layer rename {#go {label:"Find all matching files in this folder";}}"#)?;
    let (edit, updated) = frame(&mut a);
    eprintln!("Quick search at 640x844\ncold {cold:?}\nrepeat {warm:?}\nlabel edit {edit:?}");
    assert_eq!(edit.created, 0);
    assert_eq!(edit.removed, 0);
    assert!(!edit.reconciled);
    assert_eq!(edit.changed_inputs, 1);
    assert_eq!(edit.changed_children, 0);
    assert_eq!(edit.restyled, 0);
    assert!(edit.measurements > 0 && edit.measurements < cold.measurements);
    assert_ne!(updated, initial);
    assert_eq!(frame(&mut a).0, unchanged);
    a.patch("@drop rename;")?;
    assert_eq!(frame(&mut a).1, initial);
    // Only the final value matters when several validated edits precede
    // presentation. A rejected intermediate edit leaves the pending one live.
    a.patch(r#"@layer edit1 {#go {label:"First";}}"#)?;
    assert!(a.patch("@layer bad {#go {basis:0;}}").is_err());
    a.patch(r#"@layer edit2 {#go {label:"Second";}}"#)?;
    a.patch("@drop edit2;")?;
    a.patch("@drop edit1;")?;
    assert_eq!(frame(&mut a).0, unchanged);
    a.patch("@layer stack {#results {basis:500;}}")?;
    let (sized, stacked) = frame(&mut a);
    assert_eq!(sized.created, 0);
    assert_eq!(sized.changed_inputs, 0);
    assert_eq!(sized.restyled, 1);
    assert_ne!(stacked, initial);
    a.patch("@drop stack;")?;
    assert_eq!(frame(&mut a).1, initial);
    assert_eq!(a.ui.forms.focused_id(), Some("term"));
    assert_eq!(
        a.ui.answer("term"),
        Some(folio_components::Answer::Text("fern".into()))
    );
    Ok(())
}

#[test]
fn retained_slots_follow_structure_and_uninterrupted_layer_lifetimes() -> Result<()> {
    use folio_components::Target;
    let mut a = app();
    let mut c = Canvas::default();
    let mut frame = |a: &mut Files| {
        c.clear();
        a.draw(&mut c, 640., 844.);
        a.ui.panel_layout.stats()
    };
    a.patch(ADAPTIVE)?;
    let initial = frame(&mut a);
    let note = r#"@layer note { @create text#hint in #results {value:"Hint";} }"#;
    a.patch(note)?;
    assert_eq!(frame(&mut a).created, 1);
    a.ui.transaction(&["@drop note;", note])?;
    let recycled = frame(&mut a);
    assert_eq!((recycled.created, recycled.removed), (1, 1));
    a.patch("@drop note;")?;
    assert_eq!(frame(&mut a).nodes, initial.nodes);
    let add = r#"@layer extra { @create column#more in #results {
        text#hint { value:"An extra hint"; }
        button#resetView { action:grid; label:"Grid"; }
    }}"#;
    for _ in 0..10 {
        a.patch(add)?;
        let stats = frame(&mut a);
        assert_eq!(stats.nodes, initial.nodes + 3);
        assert_eq!(stats.created, 3);
        a.ui.transaction(&["@drop extra;", add])?;
        let replaced = frame(&mut a);
        assert_eq!(replaced.created, 3);
        assert_eq!(replaced.nodes, stats.nodes);
        a.patch("@drop extra;")?;
        assert_eq!(frame(&mut a).nodes, initial.nodes);
    }
    press(&mut a, Key::Named(NamedKey::Tab));
    press(&mut a, Key::Character("fern".into()));
    a.patch("@layer shorter { @remove #clear; }")?;
    let changed = frame(&mut a);
    assert_eq!(changed.created, 0);
    assert_eq!(changed.removed, 1);
    let go = a.ui.layout.panel.as_ref().unwrap().control("go").unwrap();
    assert_eq!(go, 1);
    let hit = a
        .hits
        .iter()
        .find(|(_, act)| matches!(act,Action::Control(Target::Control(i)) if *i==go))
        .unwrap()
        .0;
    a.input(Input::Click(hit.center()));
    assert_eq!(a.data.query(), "fern");
    a.ui.transaction(&["@drop shorter;", "@drop adaptive;", ADAPTIVE])?;
    assert_eq!(a.ui.forms.focused_id(), None);
    let fresh = frame(&mut a);
    assert_eq!(fresh.created, fresh.nodes);
    a.patch("@drop adaptive;")?;
    assert_eq!(a.ui.panel_layout.stats().nodes, 0);
    Ok(())
}

#[test]
fn paint_changes_keep_a_scrolled_panel_in_place() -> Result<()> {
    use folio_components::Target;
    let mut a = app();
    let mut c = Canvas::default();
    a.patch(sheet::FORM)?;
    let mut render = |app: &mut Files| {
        c.clear();
        app.draw(&mut c, 390., 844.);
        app.hits
            .iter()
            .filter_map(|&(r, act)| match act {
                Action::Control(target) => Some((r, target)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let before = render(&mut a);
    let field = before
        .iter()
        .find(|(_, target)| matches!(target, Target::Control(_)))
        .unwrap()
        .0
        .center();
    a.input(Input::Scroll(field, 10.));
    let bottom = render(&mut a);
    assert_ne!(bottom, before);
    assert!(!a.ui.panel_layout.stats().computed);
    a.patch("@layer colour {#actions.go {primary:false;}}")?;
    assert_eq!(render(&mut a), bottom);
    assert!(!a.ui.panel_layout.stats().computed);
    a.ui.transaction(&["@drop colour;", "@drop refine;", sheet::FORM])?;
    assert_eq!(render(&mut a), before);
    Ok(())
}
