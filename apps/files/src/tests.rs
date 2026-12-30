use super::*;
use folio_components::preview;

fn model_reply(app: &mut Files, result: Result<String>) {
    let reply = Reply {
        id: app.assistant.pending_id().unwrap(),
        result,
    };
    app.message(Message::Model(reply));
}
use folio_components::agent;
use std::{fs, os::unix::fs::symlink, path::Path, time::Duration};

fn app() -> Files {
    Files::new(sheet::BASE, Source::Demo).unwrap()
}
fn press(a: &mut Files, k: Key) {
    a.input(Input::Key(k));
    assert!(a.notice.is_empty(), "{}", a.notice)
}
fn click(a: &mut Files, c: &mut Canvas, matches: impl Fn(Action) -> bool) {
    c.clear();
    preview::draw_preview(a, c, 1280., 800.);
    let target = a
        .hits
        .iter()
        .find(|(_, x)| matches(*x))
        .expect("missing control")
        .0
        .center();
    a.input(Input::Click(target));
    assert!(a.notice.is_empty(), "{}", a.notice);
}

#[test]
fn layers_compose_without_resetting_user_state() -> Result<()> {
    let mut a = app();
    a.perform(Action::Select(a.data.id(6)))?;
    a.perform(Action::View(View::List))?;
    a.data.set_query("jpg".into());
    a.patch(sheet::IMAGES)?;
    assert_eq!(a.ui.layout.body, Some(Feed::Images));
    a.patch(sheet::COMPACT)?;
    let p = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(p.metric(), None);
    assert_eq!(p.list(), Some((2, Feed::Images)));
    assert!(a.patch("@drop images;").is_err());
    assert_eq!(a.ui.revision, 2);
    a.perform(Action::Compact)?;
    let p = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(p.singular(), Some("Image"));
    assert_eq!(p.list(), Some((6, Feed::Images)));
    a.perform(Action::Dismiss)?;
    assert_eq!(a.ui.layout, app().ui.layout);
    assert_eq!(a.data.view, View::List);
    assert_eq!(a.data.query(), "jpg");
    assert_eq!(a.data.selection, Some(6));
    Ok(())
}

#[test]
fn schema_rejects_cross_app_bindings_and_unrenderable_descendants() {
    let mut a = app();
    assert!(Interface::new(include_str!("../../calendar/fis/calendar.fis")).is_err());
    for bad in [
        "@layer x {#grid {items:$visibleEvents;}}",
        "@layer x {#grid {highlight:$largest;}}",
        "@layer x {#bar {actions:[today];}}",
        "@layer x {#bar {actions:[grid,grid];}}",
        "@layer x {#nav {places:[downloads,system];}}",
        "@layer x {#nav {selected:$files;}}",
        "@layer x {#grid {path:\"/tmp\";}}",
        "@layer x { @create panel#wrong in #grid { title:\"Nested\"; } }",
        "@layer x { @create header#dup in #files { navigation:$path; actions:[list]; } }",
        "@layer x { @create panel#p in #workspace { title:\"Bad\"; } @create metric#n in #p {label:\"Bad\";value:count($gaps);} }",
    ] {
        assert!(a.patch(bad).is_err(), "{bad}");
        assert_eq!(a.ui.revision, 0);
        assert_eq!(a.ui.layers(), "base");
    }
}

#[test]
fn external_dependencies_block_panel_swap_until_removed() -> Result<()> {
    let mut a = app();
    a.perform(Action::Images)?;
    a.patch("@layer custom {#matches {limit:3;} #bar {actions:[search];}}")?;
    a.perform(Action::Compact)?;
    assert!(a.perform(Action::Largest).is_err());
    assert_eq!(a.ui.layers(), "base → images → custom → compact");
    assert_eq!(a.ui.layout.tools, [sheet::Tool::Search]);
    a.patch("@drop custom;")?;
    a.perform(Action::Largest)?;
    assert_eq!(a.ui.layers(), "base → largest");
    assert_eq!(a.ui.layout.tools.len(), 3);
    assert_eq!(a.ui.layout.body, None);
    Ok(())
}
#[test]
fn generated_panels_can_only_see_declared_collections() -> Result<()> {
    let mut a = app();
    let valid = r#"@layer assistant {
        #grid {highlight:$folders;}
        @create panel#info in #workspace {title:"Folders";}
        @create metric#count in #info {label:"Items";value:count($entries);}
        @create list#items in #info {items:$folders;limit:2;}
    }"#;
    agent::apply(&mut a.ui, valid)?;
    assert_eq!(a.ui.layout.body, Some(Feed::Folders));
    for bad in [
        valid.replace("$folders", "$calendars"),
        valid.replace("$entries", "$fileContents"),
        valid.replace("highlight:$folders", "view:$view"),
        valid.replace("limit:2", "limit:100"),
        valid.replace("limit:2", "limit:2;open:\"/etc\""),
        "@drop base;".into(),
    ] {
        assert!(agent::apply(&mut a.ui, &bad).is_err());
        assert_eq!(a.ui.revision, 1);
    }
    let mut c = Canvas::default();
    a.draw(&mut c, 1280., 800.);
    assert_eq!(
        a.hits
            .iter()
            .filter(|(_, a)| matches!(a, Action::Open(EntryId { index: 0 | 1, .. })))
            .count(),
        4
    );
    agent::apply(&mut a.ui, "@drop assistant;")?;
    assert_eq!(a.ui.layers(), "base");
    Ok(())
}

#[test]
fn click_and_keyboard_drive_app_and_layers() {
    let mut a = app();
    let mut c = Canvas::default();
    click(&mut a, &mut c, |a| matches!(a, Action::Ask));
    click(&mut a, &mut c, |a| matches!(a, Action::Images));
    click(&mut a, &mut c, |a| matches!(a, Action::Compact));
    assert_eq!(a.ui.layers(), "base → images → compact");
    click(&mut a, &mut c, |a| matches!(a, Action::Dismiss));
    click(&mut a, &mut c, |a| {
        matches!(a, Action::Select(EntryId { index: 2, .. }))
    });
    click(&mut a, &mut c, |a| {
        matches!(a, Action::Open(EntryId { index: 2, .. }))
    });
    assert!(matches!(&a.overlay,Overlay::Inspect{text:Some(s),..} if s.contains("Spring launch")));
    press(&mut a, Key::Named(NamedKey::Escape));
    click(&mut a, &mut c, |a| {
        matches!(a, Action::Place(Place::Recents))
    });
    assert_eq!(a.data.entries().len(), 1);
    assert_eq!(a.data.entries()[0].name, "Brief.md");
    click(&mut a, &mut c, |a| matches!(a, Action::Back));
    click(&mut a, &mut c, |a| matches!(a, Action::View(View::List)));
    assert_eq!(a.data.view, View::List);
    press(&mut a, Key::Character("/".into()));
    press(&mut a, Key::Character("FeRn".into()));
    press(&mut a, Key::Named(NamedKey::Enter));
    assert_eq!(a.data.visible(), [6]);
    press(&mut a, Key::Named(NamedKey::ArrowDown));
    press(&mut a, Key::Named(NamedKey::Enter));
    assert!(matches!(
        a.overlay,
        Overlay::Inspect {
            id: EntryId { index: 6, .. },
            ..
        }
    ));
}

#[test]
fn feeds_follow_navigation_and_filter() -> Result<()> {
    let mut a = app();
    a.perform(Action::Images)?;
    assert_eq!(a.data.feed(Feed::Images, 0).count, 4);
    let sizes: Vec<_> = a
        .data
        .feed(Feed::Largest, 10)
        .ids
        .iter()
        .map(|&i| a.data.entries()[i].bytes)
        .collect();
    assert_eq!(sizes.len(), 6);
    assert!(sizes.windows(2).all(|w| w[0] >= w[1]));
    a.perform(Action::Open(a.data.id(0)))?;
    assert_eq!(a.data.location.name(), "Assets");
    assert!(a.data.feed(Feed::Images, 0).count == 0);
    a.perform(Action::Back)?;
    assert_eq!(a.data.feed(Feed::Images, 0).count, 4);
    a.perform(Action::Forward)?;
    assert_eq!(a.data.location.name(), "Assets");
    a.perform(Action::Up)?;
    assert_eq!(a.data.location.name(), "Spring launch");
    assert!(a.ui.has("images"));
    a.data.set_query("jpg".into());
    assert_eq!(a.data.feed(Feed::Largest, 0).count, 4);
    a.perform(Action::Pin(1))?;
    assert_eq!(a.data.location.name(), "Pictures");
    assert!(a.data.forward.is_empty());
    assert!(a.data.query().is_empty());
    Ok(())
}

#[test]
fn scrolling_zoom_and_resize_keep_items_reachable() -> Result<()> {
    let mut a = app();
    let mut c = Canvas::default();
    preview::draw_preview(&mut a, &mut c, 390., 844.);
    assert_eq!(
        (a.viewport.first, a.viewport.columns, a.viewport.rows),
        (0, 2, 4)
    );
    a.perform(Action::ClearSelection)?;
    a.perform(Action::Zoom(4))?;
    preview::draw_preview(&mut a, &mut c, 360., 480.);
    a.input(Input::Scroll(folio_ui::Point::ZERO, 1.));
    preview::draw_preview(&mut a, &mut c, 360., 480.);
    assert_eq!(a.viewport.first, 1);
    a.input(Input::Scroll(folio_ui::Point::ZERO, 99.));
    preview::draw_preview(&mut a, &mut c, 360., 480.);
    assert!(
        a.hits
            .iter()
            .any(|(_, a)| matches!(a, Action::Select(EntryId { index: 7, .. })))
    );
    press(&mut a, Key::Named(NamedKey::ArrowRight));
    preview::draw_preview(&mut a, &mut c, 360., 480.);
    assert_eq!(a.data.selection, Some(0));
    assert_eq!(a.viewport.first, 0);
    for (w, h) in [
        (360., 480.),
        (390., 844.),
        (700., 480.),
        (960., 540.),
        (1280., 800.),
        (1920., 1080.),
    ] {
        for mode in [View::Grid, View::List] {
            a.perform(Action::View(mode))?;
            a.perform(Action::Images)?;
            for preview in [false, true] {
                c.clear();
                if preview {
                    preview::draw_preview(&mut a, &mut c, w, h);
                } else {
                    a.draw(&mut c, w, h);
                }
                for (r, _) in &a.hits {
                    assert!(
                        r.x0 >= 0.
                            && r.x1 <= w
                            && r.y0 >= 0.
                            && r.y1 <= h
                            && r.width() > 0.
                            && r.height() > 0.,
                        "{w}x{h}: {r:?}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn disk_reads_are_rooted_and_history_failures_are_atomic() -> Result<()> {
    let root = std::env::temp_dir().join(format!("folio-files-{}", std::process::id()));
    fs::create_dir(&root)?;
    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Temp(root.clone());
    fs::create_dir(root.join("Folder"))?;
    fs::write(root.join("Folder/readme.txt"), b"abc")?;
    fs::write(root.join(".hidden"), b"secret")?;
    fs::write(root.join("bad.png"), b"broken")?;
    symlink("Folder", root.join("link"))?;
    let source = Source::disk(&root)?;
    let mut app = Files::new(sheet::BASE, source.clone())?;
    assert_eq!(app.data.entries().len(), 2);
    assert_eq!(app.data.entries()[0].name, "Folder");
    assert_eq!(app.data.feed(Feed::Largest, 1).ids, [1]);
    fs::write(root.join("extra.txt"), b"a longer file")?;
    app.perform(Action::Refresh)?;
    let latest = app.data.feed(Feed::Largest, 1);
    assert_eq!(latest.count, 2);
    assert_eq!(app.data.entries()[latest.ids[0]].name, "extra.txt");
    assert!(source.entries(Path::new("..")).is_err());
    assert!(source.entries(Path::new("link")).is_err());
    assert!(source.read(Path::new("/etc/hosts"), 1024).is_err());
    assert!(source.read(Path::new("Folder/readme.txt"), 2).is_err());
    assert_eq!(source.read(Path::new("Folder/readme.txt"), 3)?, b"abc");
    assert!(app.previews.get(&source, Path::new("bad.png")).is_none());
    app.perform(Action::Open(app.data.id(0)))?;
    app.perform(Action::Back)?;
    fs::rename(root.join("Folder"), root.join("Moved"))?;
    symlink("Moved", root.join("Folder"))?;
    app.data.set_query("extra".to_owned());
    let before = app.data.visible().to_vec();
    assert!(app.perform(Action::Forward).is_err());
    assert_eq!(app.data.visible(), before);
    assert_eq!(app.data.query(), "extra");
    assert_eq!(app.data.location, Location::home());
    assert_eq!(app.data.forward.len(), 1);
    assert!(source.read(Path::new("Folder/readme.txt"), 3).is_err());
    assert_eq!(fs::read(root.join("Moved/readme.txt"))?, b"abc");
    Ok(())
}

#[test]
fn background_thumbnail_is_ignored_after_refresh() -> Result<()> {
    let mut previews = Previews::default();
    let (wake, events) = std::sync::mpsc::channel();
    previews.start(
        Source::Demo,
        Box::new(move || {
            let _ = wake.send(());
        }),
    );
    let path = Path::new("Pictures/Fern.jpg");
    assert!(previews.get(&Source::Demo, path).is_none());
    events.recv_timeout(Duration::from_secs(5))?;
    previews.invalidate();
    previews.begin(&[path]);
    assert!(previews.get(&Source::Demo, path).is_none());
    events.recv_timeout(Duration::from_secs(5))?;
    previews.begin(&[path]);
    assert!(previews.get(&Source::Demo, path).is_some());
    Ok(())
}

#[test]
fn portable_panel_binds_to_visible_items() -> Result<()> {
    let mut a = app();
    a.patch(include_str!("../../../examples/quick-look.fis"))?;
    let panel = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(panel.metric().as_ref().unwrap().1, Feed::Entries);
    assert_eq!(panel.list(), Some((3, Feed::Entries)));
    a.patch("@drop quickLook;")?;
    assert_eq!(a.ui.layout, app().ui.layout);
    Ok(())
}

#[test]
fn refine_form_routes_only_submitted_values() -> Result<()> {
    use folio_components::{Answer, Target};
    let mut a = app();
    let mut c = Canvas::default();
    press(&mut a, Key::Character("r".into()));
    let index = |name| a.ui.layout.panel.as_ref().unwrap().control(name).unwrap();
    let (pattern, display, go, reset, clear) = (
        index("pattern"),
        index("display"),
        index("actions.go"),
        index("actions.reset"),
        index("clear"),
    );
    let mut hit = |a: &mut Files, t| {
        click(
            a,
            &mut c,
            |act| matches!(act, Action::Control(target) if target == t),
        )
    };
    hit(&mut a, Target::Control(pattern));
    press(&mut a, Key::Character("fern".into()));
    hit(&mut a, Target::Option(display, 1));
    assert!(a.data.query().is_empty());
    assert_eq!(a.data.view, View::Grid);
    hit(&mut a, Target::Control(go));
    assert_eq!(a.data.view, View::List);
    assert_eq!(a.data.visible(), [6]);
    hit(&mut a, Target::Control(reset));
    assert_eq!(a.data.query(), "fern");
    assert_eq!(a.ui.answer("pattern"), Some(Answer::Text(String::new())));
    assert_eq!(a.ui.answer("display"), Some(Answer::Choice("grid".into())));
    hit(&mut a, Target::Control(clear));
    assert!(a.data.query().is_empty());
    assert_eq!(a.data.view, View::List);
    Ok(())
}

#[test]
fn instances_have_independent_forms_and_generated_scope() -> Result<()> {
    use folio_components::{Answer, Target};
    let mut a = app();
    let search = include_str!("../../../examples/search.fis")
        .replace("@layer find", "@layer assistant")
        .replace("panel#find", "panel#info")
        .replace(
            "metric#total",
            r#"SearchBox#second {heading:"Or";hint:"Another term";} metric#total"#,
        );
    agent::apply(&mut a.ui, &search)?;
    let activate = |a: &mut Files, id| -> Result<()> {
        let i = a.ui.layout.panel.as_ref().unwrap().control(id).unwrap();
        a.perform(Action::Control(Target::Control(i)))?;
        Ok(())
    };
    activate(&mut a, "lookup.term")?;
    press(&mut a, Key::Character("first".into()));
    activate(&mut a, "second.term")?;
    press(&mut a, Key::Character("next".into()));
    activate(&mut a, "second.go")?;
    assert_eq!(a.data.query(), "next");
    assert_eq!(
        a.ui.answer("lookup.term"),
        Some(Answer::Text("first".into()))
    );
    for bad in [
        search.replace("action: submit", "action: open"),
        search.replace("action: clearFilter", "action: today"),
        search.replace("form {", "window {"),
        search.replace("submit: filter", "submit: draft"),
        search.replace("list#results", "script#hidden {} list#results"),
        search.replace(
            "@component SearchBox",
            "#bar {actions:[list];} @component SearchBox",
        ),
        search.replace(
            "@create panel",
            "@create row#rogue in #workspace {} @create panel",
        ),
        search.replace(
            "@create panel",
            "@create SearchBox#rogue in #grid {heading:\"X\";hint:\"Y\";} @create panel",
        ),
    ] {
        assert!(agent::apply(&mut a.ui, &bad).is_err(), "{bad}");
        assert_eq!(a.ui.revision, 1);
        assert_eq!(
            a.ui.answer("second.term"),
            Some(Answer::Text("next".into()))
        );
    }
    let replacement = search
        .replace("@layer", "@ layer")
        .replace("action: clearFilter", "action: reset");
    agent::apply(&mut a.ui, &replacement)?;
    assert_eq!(
        a.ui.answer("second.term"),
        Some(Answer::Text(String::new()))
    );
    activate(&mut a, "lookup.term")?;
    press(&mut a, Key::Character("keep".into()));
    activate(&mut a, "second.term")?;
    press(&mut a, Key::Character("discard".into()));
    activate(&mut a, "second.clear")?;
    assert_eq!(
        a.ui.answer("lookup.term"),
        Some(Answer::Text("keep".into()))
    );
    assert_eq!(
        a.ui.answer("second.term"),
        Some(Answer::Text(String::new()))
    );
    Ok(())
}

#[test]
fn small_panel_scrolls_to_each_focused_control() -> Result<()> {
    use folio_components::Target;
    let mut a = app();
    let mut c = Canvas::default();
    a.patch(sheet::FORM)?;
    for (w, h) in [(360., 480.), (390., 844.), (700., 480.), (1100., 540.)] {
        a.ui.forms.blur();
        for name in ["pattern", "display", "actions.reset", "actions.go", "clear"] {
            press(&mut a, Key::Named(NamedKey::Tab));
            c.clear();
            a.draw(&mut c, w, h);
            let i = a.ui.layout.panel.as_ref().unwrap().control(name).unwrap();
            assert_eq!(a.ui.forms.focused_id(), Some(name));
            let tree = c.access.tree("Files", folio_ui::rect(0., 0., w, h), 1.5);
            let focused = &tree
                .nodes
                .iter()
                .find(|(id, _)| *id == tree.focus)
                .unwrap()
                .1;
            assert!(
                a.hits.iter().any(|(r, act)| {
                    matches!(act,Action::Control(Target::Control(n) | Target::Option(n,_)) if *n==i)
                        && r.height() >= 35.
                        && focused.bounds() == Some(folio_ui::bounds(*r))
                }),
                "accessible bounds must match the visible target for {name} at {w}×{h}"
            );
            assert!(a.hits.iter().all(|(r, _)| r.width() > 0.
                && r.height() > 0.
                && r.x0 >= 0.
                && r.x1 <= w
                && r.y0 >= 0.
                && r.y1 <= h));
        }
    }
    Ok(())
}

#[test]
fn wheel_motion_stays_in_the_panel_under_the_pointer() -> Result<()> {
    use folio_components::Target;
    let mut a = app();
    let mut c = Canvas::default();
    a.patch(sheet::FORM)?;
    a.draw(&mut c, 390., 844.);
    let first = a.viewport.first;
    let p = a
        .hits
        .iter()
        .find(|(_, act)| matches!(act, Action::Control(Target::Control(_))))
        .unwrap()
        .0
        .center();
    a.input(Input::Scroll(p, 10.));
    c.clear();
    a.draw(&mut c, 390., 844.);
    assert_eq!(a.viewport.first, first);
    assert!(
        a.hits
            .iter()
            .any(|(_, act)| matches!(act, Action::Control(Target::Scroll(-1))))
    );
    assert!(
        !a.hits
            .iter()
            .any(|(_, act)| matches!(act, Action::Control(Target::Scroll(1))))
    );
    Ok(())
}

#[test]
fn adding_a_field_to_a_live_instance_is_reversible() -> Result<()> {
    let mut a = app();
    a.patch(include_str!("../../../examples/search.fis"))?;
    press(&mut a, Key::Named(NamedKey::Tab));
    press(&mut a, Key::Character("jpg".into()));
    let extra = r#"@layer display {
        @create choice#mode in #lookup {name:view;label:"View";options:[list,grid];}
    }"#;
    a.patch(extra)?;
    assert_eq!(a.ui.forms.focused_id(), Some("lookup.term"));
    press(&mut a, Key::Named(NamedKey::Enter));
    assert_eq!(a.data.query(), "jpg");
    assert_eq!(a.data.view, View::List);
    a.patch("@drop display;")?;
    assert_eq!(a.ui.answer("mode"), None);
    assert_eq!(a.data.view, View::List);
    assert_eq!(
        a.ui.answer("lookup.term"),
        Some(folio_components::Answer::Text("jpg".into()))
    );
    Ok(())
}

#[test]
fn files_cli_accepts_native_paths_and_unicode_queries() -> Result<()> {
    use clap::Parser;
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    let root = OsString::from_vec(b"/data/\xff".to_vec());
    let options = Options::try_parse_from([
        OsString::from("files"),
        "--root".into(),
        root.clone(),
        "--list".into(),
        "--query=étude".into(),
    ])?;
    assert_eq!(options.root, Some(PathBuf::from(root)));
    assert_eq!(options.query, "étude");
    assert!(options.list);
    Ok(())
}

#[test]
fn modification_dates_use_utc_and_handle_invalid_timestamps() {
    let mut entry = Source::Demo.entries(Path::new("")).unwrap().remove(0);
    for (seconds, label) in [
        (-1, "Dec 31, 1969"),
        (0, "Jan 1, 1970"),
        (i64::MAX, "—"),
        (i64::MIN, "—"),
    ] {
        entry.modified = seconds;
        assert_eq!(entry.date(), label);
    }
}

#[test]
fn search_only_filters_committed_input_and_backspace_removes_a_grapheme() {
    let mut a = app();
    press(&mut a, Key::Character("/".into()));
    a.input(Input::Edit(Edit::Preedit("👩‍🎨".into(), None)));
    assert!(a.data.query().is_empty());
    a.input(Input::Edit(Edit::Insert("a👩‍🎨".into())));
    press(&mut a, Key::Named(NamedKey::Backspace));
    assert_eq!(a.data.query(), "a");
    a.input(Input::Edit(Edit::SelectAll));
    a.input(Input::Edit(Edit::Insert("海".into())));
    assert_eq!(a.data.query(), "海");
}

#[test]
fn accessible_files_form_filters_without_triggering_navigation() {
    use folio_ui::accesskit::{Action as A, ActionData, ActionRequest, TreeId};
    let mut a = app();
    a.perform(Action::Form).unwrap();
    let mut c = Canvas::default();
    a.draw(&mut c, 1100., 720.);
    let tree = c
        .access
        .tree("Files", folio_ui::rect(0., 0., 1100., 720.), 1.);
    let request = |label: &str, action, value: Option<&str>| {
        Input::Access(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: tree
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .unwrap()
                .0,
            data: value.map(|v| ActionData::Value(v.into())),
        })
    };
    a.input(request("Name contains", A::SetValue, Some("jpg")));
    a.input(request("list", A::Click, None));
    a.input(request("Apply filter", A::Click, None));
    assert_eq!(a.data.query(), "jpg");
    assert_eq!(a.data.view, View::List);
    assert!(a.data.selection.is_none());
    assert!(a.notice.is_empty());
}

const ADAPTIVE: &str = include_str!("../../../examples/responsive.fis");

#[test]
fn responsive_sizing_is_checked_before_publishing_a_layer() -> Result<()> {
    let mut a = app();
    let panel = ADAPTIVE
        .replace("@layer adaptive", "@layer assistant")
        .replace("panel#lookup", "panel#info");
    agent::apply(&mut a.ui, &panel)?;
    press(&mut a, Key::Named(NamedKey::Tab));
    press(&mut a, Key::Character("jpg".into()));
    for rule in [
        "#criteria { basis:79; }",
        "#criteria { basis:641; }",
        "#criteria { grow:0; }",
        "#criteria { grow:13; }",
        "#go { basis:auto; }",
        "#go { grow:true; }",
        "#term { grow:1; }",
        "#sections { basis:100; }",
        "#info { grow:2; }",
        "#clear { width:100; }",
    ] {
        assert!(
            a.patch(&format!(
                "@layer change {{ #go {{label:\"Changed\";}} {rule} }}"
            ))
            .is_err(),
            "{rule}"
        );
        assert_eq!(a.ui.revision, 1);
        assert_eq!(a.ui.forms.focused_id(), Some("term"));
        assert_eq!(
            a.ui.answer("term"),
            Some(folio_components::Answer::Text("jpg".into()))
        );
    }
    a.patch("@layer valid { #go { basis:640; grow:12; } }")?;
    Ok(())
}

#[test]
fn resizing_and_restyling_a_nested_form_preserves_its_draft_and_targets() -> Result<()> {
    use folio_components::Target;
    let mut a = app();
    a.patch(ADAPTIVE)?;
    press(&mut a, Key::Named(NamedKey::Tab));
    press(&mut a, Key::Character("fern".into()));
    let mut canvas = Canvas::default();
    let mut geometry = |a: &mut Files, w| {
        canvas.clear();
        a.draw(&mut canvas, w, 844.);
        let tree = canvas
            .access
            .tree("Files", folio_ui::rect(0., 0., w, 844.), 1.5);
        let target = |name: &str| {
            let i = a.ui.layout.panel.as_ref().unwrap().control(name).unwrap();
            let b = a
                .hits
                .iter()
                .find(|(_, act)| matches!(act,Action::Control(Target::Control(n)) if *n==i))
                .unwrap()
                .0;
            let id = tree
                .nodes
                .iter()
                .find(|(_, n)| n.bounds() == Some(folio_ui::bounds(b)) && n.label().is_some())
                .unwrap()
                .0;
            if name == "term" {
                assert_eq!(id, tree.focus);
            }
            b
        };
        let field = target("term");
        let clear = target("clear");
        let go = target("go");
        let metric = tree
            .nodes
            .iter()
            .find(|(_, n)| n.value().is_some_and(|v| v.contains("Matches")))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        assert_eq!(clear.y0, go.y0);
        assert_eq!(clear.x1 + 8., go.x0);
        assert!(field.y1 < clear.y0 && go.width() > clear.width());
        (tree.focus, field, go, metric)
    };
    let wide = geometry(&mut a, 640.);
    assert_eq!(wide.1.y0, wide.3.y0);
    assert_eq!(wide.1.x1 + 14., wide.3.x0);
    let narrow = geometry(&mut a, 360.);
    assert_eq!(wide.0, narrow.0);
    assert_eq!(narrow.2.y1 + 14., narrow.3.y0);
    a.patch(
        r#"@layer translated {
        #results { basis: 500; }
        #term { label: "Suche nach vollständigem Namen oder Dateititel"; }
        #go { label: "عرض جميع العناصر المطابقة في هذا المجلد"; }
    }"#,
    )?;
    let changed = geometry(&mut a, 640.);
    assert!(changed.3.y0 > changed.2.y1);
    let small = geometry(&mut a, 360.);
    assert!(small.1.height() > narrow.1.height());
    assert!(small.2.height() > narrow.2.height());
    assert_eq!(wide.0, small.0);
    a.patch("@drop translated;")?;
    assert_eq!(geometry(&mut a, 640.), wide);
    a.input(Input::Click(wide.2.center()));
    assert_eq!(a.data.query(), "fern");
    Ok(())
}

#[test]
fn paged_panel_clamps_the_page_and_keeps_row_actions_after_resize() -> Result<()> {
    let mut a = app();
    a.patch(sheet::IMAGES)?;
    let mut c = Canvas::default();
    preview::draw_preview(&mut a, &mut c, 360., 480.);
    let next = a
        .hits
        .iter()
        .find(|(_, act)| matches!(act, Action::Page(1)))
        .unwrap()
        .0;
    a.input(Input::Click(next.center()));
    assert_eq!(a.ui.forms.page(), 1);
    let images = a.data.feed(Feed::Images, 10).ids.to_vec();
    for (w, h) in [(360., 480.), (390., 720.), (1280., 900.)] {
        c.clear();
        preview::draw_preview(&mut a, &mut c, w, h);
        let tree = c.access.tree("Files", folio_ui::rect(0., 0., w, h), 1.);
        let metric = tree
            .nodes
            .iter()
            .find(|(_, n)| n.value().is_some_and(|v| v.ends_with("Images")))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let mut rows = vec![];
        for &(area, action) in &a.hits {
            if let Action::Open(EntryId { index, .. }) = action
                && area.x0 == metric.x0
                && area.y0 >= metric.y1
            {
                let item = &a.data.entries()[index];
                let title = format!("{}, {}", item.name, item.size());
                assert!(
                    tree.nodes
                        .iter()
                        .any(|(_, node)| node.bounds() == Some(folio_ui::bounds(area))
                            && node.label() == Some(title.as_str()))
                );
                rows.push(index);
            }
        }
        assert!(!rows.is_empty());
        if w == 1280. {
            assert_eq!(rows, images);
            assert_eq!(a.ui.forms.page(), 0);
            assert!(
                a.hits
                    .iter()
                    .all(|(_, act)| !matches!(act, Action::Page(_)))
            );
        } else {
            assert!(rows.len() < images.len());
            assert_eq!(
                rows,
                if w == 360. {
                    &images[1..2]
                } else {
                    // The second image stays visible when two rows now fit.
                    &images[..2]
                }
            );
        }
    }
    Ok(())
}

mod retained;

#[test]
fn native_edit_requests_expire_on_leaving_search() {
    use folio_components::Answer;
    use folio_ui::accesskit::{Action as A, ActionData, ActionRequest, TreeId};
    let mut c = Canvas::default();
    let mut render = |a: &mut Files| {
        c.clear();
        a.draw(&mut c, 1280., 800.);
        c.access
            .tree("Files", folio_ui::rect(0., 0., 1280., 800.), 1.)
    };
    for exit in [NamedKey::Enter, NamedKey::Escape] {
        let mut a = app();
        a.perform(Action::Form).unwrap();
        press(&mut a, Key::Character("/".into()));
        let old = render(&mut a).focus;
        let stale = || {
            Input::Access(ActionRequest {
                action: A::SetValue,
                target_tree: TreeId::ROOT,
                target_node: old,
                data: Some(ActionData::Value("stale".into())),
            })
        };
        press(&mut a, Key::Named(exit));
        press(&mut a, Key::Named(NamedKey::Tab));
        press(&mut a, Key::Character("draft".into()));
        let form = render(&mut a);
        assert!(!form.nodes.iter().any(|(id, _)| *id == old));
        a.input(stale());
        assert_eq!(a.ui.answer("pattern"), Some(Answer::Text("draft".into())));
        assert_eq!(a.ui.forms.focused_id(), Some("pattern"));
        press(&mut a, Key::Named(NamedKey::Escape));
        press(&mut a, Key::Character("/".into()));
        assert_ne!(render(&mut a).focus, old);
        a.input(stale());
        assert!(a.data.query().is_empty());
    }
}

#[test]
fn accessible_preview_includes_file_content_and_metadata() {
    use folio_ui::accesskit::Role;
    let mut a = app();
    let i = a
        .data
        .entries()
        .iter()
        .position(|e| e.name == "Brief.md")
        .unwrap();
    a.perform(Action::Open(a.data.id(i))).unwrap();
    let mut c = Canvas::default();
    a.draw(&mut c, 1280., 800.);
    let tree = c
        .access
        .tree("Files", folio_ui::rect(0., 0., 1280., 800.), 1.);
    assert!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Dialog && n.label() == Some("Brief.md"))
    );
    for text in ["Spring launch", "Deliverables", &a.data.entries()[i].size()] {
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.value().is_some_and(|s| s.contains(text))),
            "missing {text}"
        );
    }
}

#[test]
fn title_drag_preserves_files_targets_until_redraw() {
    let mut a = app();
    let mut c = Canvas::default();
    a.draw(&mut c, 1280., 800.);
    let bar = a
        .hits
        .iter()
        .find(|(_, act)| matches!(act, Action::Window(WindowAction::Drag)))
        .unwrap()
        .0;
    let back = a
        .hits
        .iter()
        .find(|(_, act)| matches!(act, Action::Back))
        .unwrap()
        .0;
    assert!(matches!(
        a.input(Input::Click(folio_ui::Point::new(
            bar.x0 + 12.,
            bar.center().y
        ))),
        Command::Drag
    ));
    a.input(Input::Click(back.center()));
    assert_eq!(a.data.location.name(), "Studio");
}

#[test]
fn accessibility_focus_can_leave_inline_search_but_cannot_cross_a_modal() {
    use folio_components::Answer;
    use folio_ui::accesskit::{Action as A, ActionData, ActionRequest, TreeId};
    let mut a = app();
    a.perform(Action::Form).unwrap();
    a.perform(Action::Search).unwrap();
    let mut c = Canvas::default();
    a.draw(&mut c, 1200., 800.);
    let tree = c
        .access
        .tree("Files", folio_ui::rect(0., 0., 1200., 800.), 1.);
    let field = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Name contains"))
        .unwrap()
        .0;
    let set = |target_node, value: &str| {
        Input::Access(ActionRequest {
            target_tree: TreeId::ROOT,
            target_node,
            action: A::SetValue,
            data: Some(ActionData::Value(value.into())),
        })
    };
    a.input(set(tree.focus, "jpg"));
    assert_eq!(a.data.query(), "jpg");
    a.input(set(field, "fern"));
    assert!(matches!(a.overlay, Overlay::None));
    assert_eq!(a.ui.forms.focused_id(), Some("pattern"));
    assert!(matches!(a.input(set(tree.focus, "old")), Command::Ignore));
    a.perform(Action::Prompt).unwrap();
    c.clear();
    a.draw(&mut c, 1200., 800.);
    let prompt = c
        .access
        .tree("Files", folio_ui::rect(0., 0., 1200., 800.), 1.);
    assert!(matches!(a.input(set(field, "hidden")), Command::Ignore));
    a.input(set(prompt.focus, "largest files"));
    assert!(matches!(&a.overlay, Overlay::Prompt(text, _) if text == "largest files"));
    a.perform(Action::Cancel).unwrap();
    assert!(matches!(a.input(set(prompt.focus, "old")), Command::Ignore));
    assert_eq!(a.ui.answer("pattern"), Some(Answer::Text("fern".into())));
    assert_eq!(a.data.query(), "jpg");
}

const SEARCH_TASK: &str = include_str!("../../../examples/assistant-search.fis");

#[test]
fn delayed_caption_change_preserves_the_active_editor() -> Result<()> {
    use folio_components::Answer;
    let mut a = app();
    a.assistant.model = Some("test".into());
    // Inject worker replies without invoking Ollama.
    let _ = a.assistant.request(&a.ui, sheet::GUIDE, "Add search")?;
    model_reply(&mut a, Ok(SEARCH_TASK.into()));
    let _ = a
        .assistant
        .request(&a.ui, sheet::GUIDE, "Rename Search to Find")?;
    press(&mut a, Key::Named(NamedKey::Tab));
    press(&mut a, Key::Character("draft".into()));
    a.input(Input::Edit(Edit::Move(NamedKey::ArrowLeft, true)));
    a.input(Input::Edit(Edit::Preedit("に".into(), Some((3, 3)))));
    let mut canvas = Canvas::default();
    let mut focus = |a: &mut Files| {
        canvas.clear();
        a.draw(&mut canvas, 1200., 800.);
        canvas
            .access
            .tree("Files", folio_ui::rect(0., 0., 1200., 800.), 1.)
            .focus
    };
    let field = focus(&mut a);
    model_reply(&mut a, Ok(SEARCH_TASK.replace("Search", "Find")));
    assert_eq!(a.ui.revision, 2);
    assert_eq!(a.ui.layout.panel.as_ref().unwrap().title, "Find");
    assert_eq!(a.ui.answer("term"), Some(Answer::Text("draft".into())));
    assert_eq!(a.ui.forms.focused_id(), Some("term"));
    assert_eq!(focus(&mut a), field);
    // Escape cancels preedit. Typing replaces the previously selected 't'.
    press(&mut a, Key::Named(NamedKey::Escape));
    press(&mut a, Key::Character("ts".into()));
    assert_eq!(a.ui.answer("term"), Some(Answer::Text("drafts".into())));
    Ok(())
}

#[test]
fn delayed_dismissal_is_reviewed_without_stealing_input() -> Result<()> {
    use folio_components::Answer;
    let mut a = app();
    a.assistant.model = Some("test".into());
    agent::apply(&mut a.ui, SEARCH_TASK)?;
    let mut c = Canvas::default();
    let _ = a.assistant.request(&a.ui, sheet::GUIDE, "Close search")?;
    press(&mut a, Key::Named(NamedKey::Tab));
    press(&mut a, Key::Character("draft".into()));
    model_reply(&mut a, Ok("@drop assistant;".into()));
    assert!(a.ui.has_offer());
    assert_eq!(a.ui.revision, 1);
    press(&mut a, Key::Character("s".into()));
    assert_eq!(a.ui.answer("term"), Some(Answer::Text("drafts".into())));
    // No dialog or focus transfer until the banner is explicitly opened.
    a.draw(&mut c, 390., 844.);
    let tree = c
        .access
        .tree("Files", folio_ui::rect(0., 0., 390., 844.), 1.);
    let field = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Contains"))
        .unwrap()
        .0;
    assert_eq!(tree.focus, field);
    let banner = a
        .hits
        .iter()
        .rfind(|(_, a)| matches!(a, Action::Ask))
        .unwrap()
        .0;
    a.input(Input::Click(banner.center()));
    assert!(matches!(a.overlay, Overlay::Review));
    assert!(matches!(
        a.input(Input::Edit(Edit::Insert("hidden".into()))),
        Command::Ignore
    ));
    press(&mut a, Key::Named(NamedKey::Enter));
    assert!(!a.ui.has_offer());
    assert_eq!(a.ui.forms.focused_id(), Some("term"));
    assert_eq!(a.ui.answer("term"), Some(Answer::Text("drafts".into())));
    // A subsequent, explicit acceptance retires the old task and its IDs.
    let _ = a.assistant.request(&a.ui, sheet::GUIDE, "Close search")?;
    model_reply(&mut a, Ok("@drop assistant;".into()));
    click(&mut a, &mut c, |x| matches!(x, Action::Ask));
    click(&mut a, &mut c, |x| matches!(x, Action::AcceptChange));
    assert_eq!(a.ui.revision, 2);
    assert_eq!(a.ui.forms.focused_id(), None);
    assert!(a.ui.assistant_source().is_none());
    agent::apply(&mut a.ui, SEARCH_TASK)?;
    assert_eq!(a.ui.answer("term"), Some(Answer::Text(String::new())));
    c.clear();
    a.draw(&mut c, 390., 844.);
    let tree = c
        .access
        .tree("Files", folio_ui::rect(0., 0., 390., 844.), 1.);
    assert!(tree.nodes.iter().all(|(id, _)| *id != field));
    Ok(())
}

#[test]
fn changed_layers_retire_a_pending_offer_and_invalid_replies_are_atomic() -> Result<()> {
    let mut a = app();
    a.assistant.model = Some("test".into());
    agent::apply(&mut a.ui, SEARCH_TASK)?;
    press(&mut a, Key::Named(NamedKey::Tab));
    press(&mut a, Key::Character("fern".into()));
    let _ = a.assistant.request(&a.ui, sheet::GUIDE, "Rename")?;
    model_reply(&mut a, Ok(SEARCH_TASK.replace("filter", "delete")));
    assert!(!a.notice.is_empty());
    assert_eq!(a.ui.revision, 1);
    assert!(!a.ui.has_offer());
    assert_eq!(a.ui.assistant_source(), Some(SEARCH_TASK));
    assert_eq!(a.ui.forms.focused_id(), Some("term"));
    let _ = a.assistant.request(&a.ui, sheet::GUIDE, "Close it")?;
    model_reply(&mut a, Ok("@drop assistant;".into()));
    a.perform(Action::Ask)?;
    assert!(matches!(a.overlay, Overlay::Review));
    a.input(Input::Patch(
        r#"@layer local { #go { label: "Look up"; } }"#.into(),
    ));
    assert!(matches!(a.overlay, Overlay::None));
    assert!(!a.ui.has_offer());
    a.ui.accept_change();
    assert_eq!(a.ui.layers(), "base → assistant → local");
    let _ = a.assistant.request(&a.ui, sheet::GUIDE, "Update title")?;
    model_reply(&mut a, Ok(SEARCH_TASK.replace("Search", "Find")));
    assert_eq!(a.ui.revision, 3);
    assert_eq!(
        a.ui.answer("term"),
        Some(folio_components::Answer::Text("fern".into()))
    );
    assert_eq!(
        a.ui.layout.panel.as_ref().unwrap().controls[1].label,
        "Look up"
    );
    Ok(())
}

#[test]
fn local_and_generated_caption_changes_keep_the_current_results_page() -> Result<()> {
    let mut a = app();
    a.assistant.model = Some("test".into());
    let images = sheet::IMAGES
        .replace("@layer images", "@layer assistant")
        .replace("photos", "info");
    agent::apply(&mut a.ui, &images)?;
    a.perform(Action::Page(1))?;
    a.patch(r#"@layer local { #total { label: "Images found"; } }"#)?;
    assert_eq!(a.ui.forms.page(), 1);
    let _ = a
        .assistant
        .request(&a.ui, sheet::GUIDE, "Rename the title")?;
    model_reply(&mut a, Ok(images.replace("Images", "Photos")));
    assert_eq!(a.ui.forms.page(), 1);
    a.patch("@drop local;")?;
    a.perform(Action::Dismiss)?;
    assert_eq!(a.ui.forms.page(), 0);
    Ok(())
}

#[test]
fn same_label_in_another_folder_gets_a_fresh_accessible_target() -> Result<()> {
    let root = std::env::temp_dir().join(format!("folio-targets-{}", std::process::id()));
    fs::create_dir(&root)?;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Temp(root.clone());
    fs::create_dir(root.join("child"))?;
    fs::write(root.join("plan.txt"), b"one")?;
    fs::write(root.join("child/plan.txt"), b"two")?;
    let mut a = Files::new(sheet::BASE, Source::disk(&root)?)?;
    let mut canvas = Canvas::default();
    let mut id = |app: &mut Files| {
        canvas.clear();
        app.draw(&mut canvas, 1280., 800.);
        let tree = canvas
            .access
            .tree("Files", folio_ui::rect(0., 0., 1280., 800.), 1.);
        tree.nodes
            .iter()
            .find(|(_, n)| n.label().is_some_and(|s| s.starts_with("plan.txt,")))
            .unwrap()
            .0
    };
    let parent = id(&mut a);
    a.perform(Action::Open(a.data.id(0)))?;
    let child = id(&mut a);
    assert_ne!(parent, child);
    a.perform(Action::Refresh)?;
    assert_ne!(child, id(&mut a));
    Ok(())
}

#[test]
fn button_emphasis_keeps_the_displayed_back_target_live() -> Result<()> {
    let mut a = app();
    a.patch(sheet::FORM)?;
    a.draw(&mut Canvas::default(), 1280., 800.);
    let back = a
        .hits
        .iter()
        .find(|(_, a)| matches!(a, Action::Back))
        .unwrap()
        .0;
    a.input(Input::Patch(
        "@layer paint { #actions.go { primary: false; } }".into(),
    ));
    assert_eq!(a.ui.revision, 2);
    a.input(Input::Click(back.center()));
    assert_eq!(a.data.location.name(), "Studio");
    Ok(())
}

#[test]
fn a_visible_image_survives_resize_and_changes_in_overflow_mode() -> Result<()> {
    let mut a = app();
    a.patch(sheet::IMAGES)?;
    let mut c = Canvas::default();
    let mut rows = |a: &mut Files, width, height| {
        c.clear();
        a.draw(&mut c, width, height);
        a.hits
            .iter()
            .filter_map(|(_, act)| match act {
                Action::Open(id) if a.data.entry(*id)?.kind == Kind::Image => Some(*id),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    a.data.selection = None;
    rows(&mut a, 360., 480.);
    a.perform(Action::Page(1))?;
    let reading = rows(&mut a, 360., 480.)[0];
    assert!(rows(&mut a, 1280., 900.).contains(&reading));
    assert_eq!(rows(&mut a, 360., 480.)[0], reading);
    a.patch(
        r#"@layer help { @create text#hint in #photos { value: "Click an image to open it"; } }"#,
    )?;
    assert!(rows(&mut a, 360., 480.).contains(&reading));
    a.patch("@drop help;")?;
    assert_eq!(rows(&mut a, 360., 480.)[0], reading);
    a.patch("@layer short { #matches { limit: 1; } }")?;
    assert_ne!(rows(&mut a, 360., 480.)[0], reading);
    assert_eq!(a.ui.forms.page(), 0);
    Ok(())
}

mod reads;

#[test]
fn accessible_actions_use_node_identity_even_for_coincident_bounds() {
    use folio_ui::accesskit::{Action as Request, ActionRequest, TreeId};
    let mut a = app();
    let area = folio_ui::rect(1., 1., 60., 60.);
    let first = folio_ui::node_id();
    a.hits.bind(first, area, Action::Zoom(1));
    a.hits.bind(folio_ui::node_id(), area, Action::Zoom(4));
    let click = || {
        Input::Access(ActionRequest {
            target_tree: TreeId::ROOT,
            target_node: first,
            action: Request::Click,
            data: None,
        })
    };
    a.input(click());
    assert_eq!(a.data.zoom, 1);
    assert!(matches!(a.input(click()), Command::Ignore));
}

#[test]
fn repeated_list_occurrences_are_distinct_and_retire_with_the_layer() -> Result<()> {
    let mut a = app();
    a.data.selection = None;
    let layer = r#"@layer copies {
      @create panel#p in #workspace {
        title: "Two lists";
        list#one {items:$entries; limit:1;}
        list#two {items:$entries; limit:1;}
      }
    }"#;
    a.patch(layer)?;
    let mut c = Canvas::default();
    let mut ids = |a: &mut Files| {
        c.clear();
        a.draw(&mut c, 1280., 800.);
        c.access
            .tree("Files", folio_ui::rect(0., 0., 1280., 800.), 1.)
            .nodes
            .into_iter()
            .filter_map(|(id, n)| {
                n.label()
                    .is_some_and(|s| s.starts_with("Assets,"))
                    .then_some(id)
            })
            .collect::<std::collections::HashSet<_>>()
    };
    let old = ids(&mut a);
    assert_eq!(old.len(), 3);
    a.patch(r#"@layer style { #p { title: "Updated"; } }"#)?;
    assert_eq!(old, ids(&mut a));
    a.ui.transaction(&["@drop style;", "@drop copies;", layer])?;
    assert_eq!(old.intersection(&ids(&mut a)).count(), 1);
    Ok(())
}
