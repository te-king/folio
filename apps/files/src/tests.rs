use super::*;
use folio_components::agent;
use std::{fs, os::unix::fs::symlink, time::Duration};

fn app() -> Files {
    Files::new(sheet::BASE, Source::Demo, true).unwrap()
}
fn press(a: &mut Files, k: Key) {
    a.input(Input::Key(k));
    assert!(a.notice.is_empty(), "{}", a.notice)
}
fn click(a: &mut Files, c: &mut Canvas, matches: impl Fn(Action) -> bool) {
    c.clear();
    a.draw(c, 1280., 800.);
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
    a.perform(Action::Select(6))?;
    a.perform(Action::View(View::List))?;
    a.data.query = "jpg".into();
    a.patch(sheet::IMAGES)?;
    assert_eq!(a.ui.layout.body, Some(Feed::Images));
    a.patch(sheet::COMPACT)?;
    let p = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(p.metric, None);
    assert_eq!(p.list, Some((2, Feed::Images)));
    assert!(a.patch("@drop images;").is_err());
    assert_eq!(a.ui.revision, 2);
    a.perform(Action::Compact)?;
    let p = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(p.singular.as_deref(), Some("Image"));
    assert_eq!(p.list, Some((6, Feed::Images)));
    a.perform(Action::Dismiss)?;
    assert_eq!(a.ui.layout, app().ui.layout);
    assert_eq!(a.data.view, View::List);
    assert_eq!(a.data.query, "jpg");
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
            .filter(|(_, a)| matches!(a, Action::Open(0 | 1)))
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
    click(&mut a, &mut c, |a| matches!(a, Action::Select(2)));
    click(&mut a, &mut c, |a| matches!(a, Action::Open(2)));
    assert!(matches!(&a.overlay,Overlay::Inspect{text:Some(s),..} if s.contains("Spring launch")));
    press(&mut a, Key::Named(NamedKey::Escape));
    click(&mut a, &mut c, |a| {
        matches!(a, Action::Place(Place::Recents))
    });
    assert_eq!(a.data.entries.len(), 1);
    assert_eq!(a.data.entries[0].name, "Brief.md");
    click(&mut a, &mut c, |a| matches!(a, Action::Back));
    click(&mut a, &mut c, |a| matches!(a, Action::View(View::List)));
    assert_eq!(a.data.view, View::List);
    press(&mut a, Key::Character("/".into()));
    press(&mut a, Key::Character("FeRn".into()));
    press(&mut a, Key::Named(NamedKey::Enter));
    assert_eq!(a.data.feed(Feed::Entries), [6]);
    press(&mut a, Key::Named(NamedKey::ArrowDown));
    press(&mut a, Key::Named(NamedKey::Enter));
    assert!(matches!(a.overlay, Overlay::Inspect { index: 6, .. }));
}

#[test]
fn feeds_follow_navigation_and_filter() -> Result<()> {
    let mut a = app();
    a.perform(Action::Images)?;
    assert_eq!(a.data.feed(Feed::Images).len(), 4);
    let sizes: Vec<_> = a
        .data
        .feed(Feed::Largest)
        .iter()
        .map(|&i| a.data.entries[i].bytes)
        .collect();
    assert_eq!(sizes.len(), 6);
    assert!(sizes.windows(2).all(|w| w[0] >= w[1]));
    a.perform(Action::Open(0))?;
    assert_eq!(a.data.location.name(), "Assets");
    assert!(a.data.feed(Feed::Images).is_empty());
    a.perform(Action::Back)?;
    assert_eq!(a.data.feed(Feed::Images).len(), 4);
    a.perform(Action::Forward)?;
    assert_eq!(a.data.location.name(), "Assets");
    a.perform(Action::Up)?;
    assert_eq!(a.data.location.name(), "Spring launch");
    assert!(a.ui.has("images"));
    a.data.query = "jpg".into();
    assert_eq!(a.data.feed(Feed::Largest).len(), 4);
    a.perform(Action::Pin(1))?;
    assert_eq!(a.data.location.name(), "Pictures");
    assert!(a.data.forward.is_empty());
    assert!(a.data.query.is_empty());
    Ok(())
}

#[test]
fn scrolling_zoom_and_resize_keep_items_reachable() -> Result<()> {
    let mut a = app();
    let mut c = Canvas::default();
    a.draw(&mut c, 390., 844.);
    assert_eq!(
        (a.viewport.first, a.viewport.columns, a.viewport.rows),
        (0, 2, 4)
    );
    a.perform(Action::ClearSelection)?;
    a.perform(Action::Zoom(4))?;
    a.draw(&mut c, 360., 480.);
    a.input(Input::Scroll(1.));
    a.draw(&mut c, 360., 480.);
    assert_eq!(a.viewport.first, 1);
    a.input(Input::Scroll(99.));
    a.draw(&mut c, 360., 480.);
    assert!(a.hits.iter().any(|(_, a)| matches!(a, Action::Select(7))));
    press(&mut a, Key::Named(NamedKey::ArrowRight));
    a.draw(&mut c, 360., 480.);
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
            for desktop in [false, true] {
                a.desktop = desktop;
                c.clear();
                a.draw(&mut c, w, h);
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
    let mut app = Files::new(sheet::BASE, source.clone(), true)?;
    assert_eq!(app.data.entries.len(), 2);
    assert_eq!(app.data.entries[0].name, "Folder");
    assert!(source.entries(Path::new("..")).is_err());
    assert!(source.entries(Path::new("link")).is_err());
    assert!(source.read(Path::new("/etc/hosts"), 1024).is_err());
    assert!(source.read(Path::new("Folder/readme.txt"), 2).is_err());
    assert_eq!(source.read(Path::new("Folder/readme.txt"), 3)?, b"abc");
    assert!(app.previews.get(&source, Path::new("bad.png")).is_none());
    app.perform(Action::Open(0))?;
    app.perform(Action::Back)?;
    fs::rename(root.join("Folder"), root.join("Moved"))?;
    symlink("Moved", root.join("Folder"))?;
    assert!(app.perform(Action::Forward).is_err());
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
    assert_eq!(panel.metric.as_ref().unwrap().1, Feed::Entries);
    assert_eq!(panel.list, Some((3, Feed::Entries)));
    a.patch("@drop quickLook;")?;
    assert_eq!(a.ui.layout, app().ui.layout);
    Ok(())
}
