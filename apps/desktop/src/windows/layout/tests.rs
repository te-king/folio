use super::*;
use folio_shell::Placement;
use std::{ffi::OsString, fs, path::Path};

fn profile(
    path: PathBuf,
    clients: &[&[OsString]],
    writable: bool,
    fresh: bool,
) -> Result<LayoutSession> {
    LayoutSession::open(path, Launches::new(clients, &[])?, writable, fresh)
}
use folio_shell::{Rect, Snap};
use folio_wayland::WindowId;

fn workspace(n: usize) -> WindowBindings {
    let mut ws = WindowBindings::new(Mode::Calendar, App::CALENDAR);
    ws.launch((0..n).map(|_| "Private document".into()), false);
    ws
}

#[test]
fn same_program_instances_reordered_launches_and_late_siblings() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("profile/layout.json");
    let a: &[OsString] = &["/private/editor".into(), "/home/demo/Report.txt".into()];
    let b: &[OsString] = &["terminal".into(), "--private".into()];
    let area = Area::new(1500, 900);
    let mut file = profile(path.clone(), &[a, b, a], true, false)?;
    let mut ws = workspace(3);
    let sibling = WindowId {
        client: 0,
        number: 1,
    };
    ws.open(sibling, "Second document".into(), true);
    ws.shell.resize(area);
    ws.shell.float(&[]);
    let hidden = Content::Native(WindowId::first(2));
    ws.hide(hidden);
    let rect = Rect {
        x: 42,
        y: 25,
        width: 690,
        height: 540,
    };
    let placement = Placement {
        free: rect,
        snap: Some(Snap::Right),
    };
    ws.shell.position(
        ws.lookup(Content::Native(WindowId::first(0))).unwrap(),
        Placement::new(rect),
    );
    ws.shell
        .position(ws.lookup(Content::Native(sibling)).unwrap(), placement);
    ws.toggle_zoom(Content::Native(sibling));
    file.commit(&ws);
    file.flush()?;
    let text = fs::read_to_string(&path)?;
    for private in ["Report", "private", "document", "/home/"] {
        assert!(!text.contains(private));
    }
    let mut file = profile(path, &[b, a, a], true, false)?;
    let mut next = workspace(3);
    file.restore(&mut next, area);
    assert!(next.shell.minimized(next.lookup(hidden).unwrap()));
    assert_eq!(
        next.shell
            .placement(next.lookup(Content::Native(WindowId::first(1))).unwrap()),
        Some(Placement::new(rect))
    );
    assert!(!next.expanded());
    file.commit(&next);
    file.flush()?;
    let late = WindowId {
        client: 1,
        number: 1,
    };
    next.open(late, "Another title".into(), false);
    assert!(file.restore_arrival(&mut next, Content::Native(late)));
    assert_eq!(
        next.shell
            .placement(next.lookup(Content::Native(late)).unwrap()),
        Some(placement)
    );
    assert_eq!(next.guest(), Some(late));
    assert!(next.expanded());
    Ok(())
}

#[test]
fn builtins_opened_from_the_dock_and_tile_reset_round_trip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("state.json");
    let area = Area::new(1400, 840);
    let mut file = profile(path.clone(), &[], true, false)?;
    let mut ws = WindowBindings::new(Mode::Files, App::FILES);
    ws.shell.resize(area);
    ws.shell.float(&[]);
    ws.show(Content::Builtin(App::CALENDAR));
    ws.hide(Content::Builtin(App::FILES));
    file.commit(&ws);
    file.flush()?;
    let mut file = profile(path.clone(), &[], true, false)?;
    let mut next = WindowBindings::new(Mode::Files, App::FILES);
    file.restore(&mut next, Area::new(390, 844));
    next.shell.resize(area);
    assert_eq!(next.shown(), [Content::Builtin(App::CALENDAR)]);
    assert_eq!(
        next.shell
            .placement(next.lookup(Content::Builtin(App::FILES)).unwrap()),
        ws.shell
            .placement(ws.lookup(Content::Builtin(App::FILES)).unwrap())
    );
    next.tile(App::CALENDAR);
    file.commit(&next);
    file.flush()?;
    let mut file = profile(path, &[], false, false)?;
    let mut restored = WindowBindings::new(Mode::Files, App::FILES);
    file.restore(&mut restored, area);
    assert_eq!(next.shown(), restored.shown());
    assert!(!restored.shell.floating());
    Ok(())
}

#[test]
fn inactive_maximize_round_trip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("maximized.json");
    fs::write(
        &path,
        r#"{"version":2,"layout":"tiled","windows":[{"window":"calendar","slot":0,"maximized":true},{"window":"files","slot":1}]}"#,
    )?;
    let mut store = profile(path.clone(), &[], true, false)?;
    let area = Area::new(1600, 880);
    let mut ws = WindowBindings::new(Mode::Both, App::CALENDAR);
    store.restore(&mut ws, area);
    assert!(ws.expanded());
    ws.show(Content::Builtin(App::FILES));
    assert!(!ws.expanded());
    store.commit(&ws);
    store.flush()?;
    let mut next = WindowBindings::new(Mode::Both, App::CALENDAR);
    profile(path, &[], false, false)?.restore(&mut next, area);
    assert_eq!(next.shown(), [Content::Builtin(App::FILES)]);
    let calendar = next.lookup(Content::Builtin(App::CALENDAR)).unwrap();
    assert!(!next.shell.minimized(calendar));
    assert!(next.shell.maximized(calendar));
    next.shell.activate(calendar);
    assert!(next.expanded());
    Ok(())
}

#[test]
fn invalid_files_are_never_overwritten_and_exports_are_read_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("state.json");
    for text in [
        "broken",
        r#"{"version":1,"windows":[],"layout":"tiled"}"#,
        r#"{"version":100,"windows":[],"layout":"tiled"}"#,
        r#"{"version":2,"layout":"tiled","windows":[{"window":"files"},{"window":"files"}]}"#,
    ] {
        fs::write(&path, text)?;
        assert!(profile(path.clone(), &[], true, false).is_err());
        assert_eq!(fs::read_to_string(&path)?, text);
    }
    let empty = r#"{"version":2,"windows":[],"layout":"tiled"}"#;
    fs::write(&path, empty)?;
    let mut file = profile(path.clone(), &[], false, false)?;
    file.commit(&WindowBindings::new(Mode::Calendar, App::CALENDAR));
    file.flush()?;
    assert_eq!(fs::read_to_string(path)?, empty);
    Ok(())
}

const LATE: WindowId = WindowId {
    client: 0,
    number: 1,
};

fn terminal(dir: &Path) -> Result<LayoutSession> {
    profile(
        dir.join("layout.json"),
        &[&["terminal".into()]],
        true,
        false,
    )
}

fn initial_workspace() -> WindowBindings {
    let mut ws = WindowBindings::new(Mode::Both, App::CALENDAR);
    ws.launch(["Terminal".into()], true);
    ws
}

fn save_with_late_sibling(dir: &Path) -> Result<Placement> {
    let mut ws = initial_workspace();
    ws.open(LATE, "Extra".into(), true);
    ws.shell.float(&[]);
    ws.toggle_zoom(Content::Native(LATE));
    let id = ws.lookup(Content::Native(LATE)).unwrap();
    let p = Placement {
        free: Rect {
            x: 70,
            y: 80,
            width: 640,
            height: 480,
        },
        snap: Some(Snap::Right),
    };
    ws.shell.position(id, p);
    terminal(dir)?.commit(&ws);
    Ok(p)
}

#[test]
fn partial_startup_survives_two_restarts_and_claims_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let placement = save_with_late_sibling(dir.path())?;
    for _ in 0..2 {
        let mut store = terminal(dir.path())?;
        let mut ws = initial_workspace();
        store.restore(&mut ws, Area::new(1600, 880));
        store.commit(&ws);
        store.flush()?;
    }
    let mut store = terminal(dir.path())?;
    let mut ws = initial_workspace();
    store.restore(&mut ws, Area::new(1600, 880));
    ws.open(LATE, "Extra".into(), false);
    let extra = Content::Native(LATE);
    assert!(store.restore_arrival(&mut ws, extra));
    assert_eq!(ws.guest(), Some(LATE));
    assert!(ws.expanded());
    assert_eq!(
        ws.shell.placement(ws.lookup(extra).unwrap()),
        Some(placement)
    );
    assert!(!store.restore_arrival(&mut ws, extra));
    Ok(())
}

#[test]
fn newer_focus_wins_during_restore_and_after_another_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let placement = save_with_late_sibling(dir.path())?;
    let files = Content::Builtin(App::FILES);
    let mut ws = initial_workspace();
    let mut store = terminal(dir.path())?;
    store.restore(&mut ws, Area::new(1600, 880));
    ws.activate(files);
    store.commit(&ws);
    store.flush()?;
    for restart in [false, true] {
        if restart {
            ws = initial_workspace();
            store = terminal(dir.path())?;
            store.restore(&mut ws, Area::new(1600, 880));
        }
        ws.open(LATE, "Extra".into(), false);
        let extra = Content::Native(LATE);
        assert!(store.restore_arrival(&mut ws, extra));
        assert_eq!(ws.active(), Some(files));
        assert!(!ws.expanded());
        assert_eq!(
            ws.shell.placement(ws.lookup(extra).unwrap()),
            Some(placement)
        );
    }
    Ok(())
}

#[test]
fn reverse_arrivals_keep_switch_and_tile_order_across_partial_saves() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut ws = initial_workspace();
    let siblings = [1, 2, 3, 4].map(|number| WindowId { client: 0, number });
    for id in siblings {
        ws.open(id, "Extra".into(), true);
    }
    ws.shell.float(&[]);
    ws.hide(Content::Native(siblings[1]));
    let order: Vec<_> = ws.recent().collect();
    let tiles = ws.shown();
    terminal(dir.path())?.commit(&ws);

    let mut store = terminal(dir.path())?;
    let mut restored = initial_workspace();
    store.restore(&mut restored, Area::new(1600, 880));
    for id in [siblings[0], siblings[2], siblings[1], siblings[3]] {
        restored.open(id, "Extra".into(), false);
        assert!(store.restore_arrival(&mut restored, Content::Native(id)));
        store.commit(&restored);
    }
    assert_eq!(restored.shown(), tiles);
    assert_eq!(restored.recent().collect::<Vec<_>>(), order);
    Ok(())
}

#[test]
fn closed_and_reset_records_do_not_come_back() -> Result<()> {
    let extra = Content::Native(LATE);
    for action in ["closed", "never-presented", "tiled", "fresh"] {
        let dir = tempfile::tempdir()?;
        save_with_late_sibling(dir.path())?;
        let mut store = profile(
            dir.path().join("layout.json"),
            &[&["terminal".into()]],
            true,
            action == "fresh",
        )?;
        let mut ws = initial_workspace();
        store.restore(&mut ws, Area::new(1600, 880));
        match action {
            "closed" => {
                ws.open(LATE, "Extra".into(), false);
                assert!(store.restore_arrival(&mut ws, extra));
                ws.closed(LATE, App::CALENDAR);
            }
            "never-presented" => store.forget(extra),
            "tiled" => {
                ws.tile(App::CALENDAR);
                store.reset();
            }
            _ => ws.shell.float(&[]),
        }
        store.commit(&ws);
        drop(store);
        let mut store = terminal(dir.path())?;
        let mut ws = initial_workspace();
        store.restore(&mut ws, Area::new(1600, 880));
        ws.open(LATE, "Extra".into(), false);
        assert!(!store.restore_arrival(&mut ws, extra), "{action}");
    }
    Ok(())
}

#[test]
fn labels_follow_reordered_clients_and_never_store_argv() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("named.json");
    let cmd: &[OsString] = &["/private/editor".into(), "report.txt".into()];
    let clients = &[cmd, cmd];
    let left = Content::Native(WindowId::first(0));
    let right = Content::Native(WindowId::first(1));
    let mut ws = workspace(2);
    ws.shell.float(&[]);
    ws.toggle_zoom(left);
    let keys = Launches::new(clients, &["work".into(), "notes".into()])?;
    LayoutSession::open(path.clone(), keys, true, false)?.commit(&ws);
    let saved = fs::read_to_string(&path)?;
    assert!(!saved.contains("private") && !saved.contains("report.txt"));
    let mut next = workspace(2);
    let reversed = Launches::new(clients, &["notes".into(), "work".into()])?;
    LayoutSession::open(path, reversed, false, false)?.restore(&mut next, Area::new(1080, 810));
    assert_eq!(next.active(), Some(right));
    assert!(next.expanded());
    assert!(!next.shell.maximized(next.lookup(left).unwrap()));
    for invalid in [
        vec!["one".into()],
        vec!["one".into(), "one".into()],
        vec!["a/b".into(), "work".into()],
    ] {
        assert!(Launches::new(clients, &invalid).is_err());
    }
    Ok(())
}

#[test]
fn unmatched_duplicate_counts_do_not_alias_anonymous_clients() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let cmd: &[OsString] = &["terminal".into()];
    let mut ws = workspace(2);
    ws.toggle_zoom(Content::Native(WindowId::first(0)));
    profile(path.clone(), &[cmd, cmd], true, false)?.commit(&ws);
    let mut next = workspace(1);
    profile(path, &[cmd], false, false)?.restore(&mut next, Area::new(1080, 810));
    assert!(!next.expanded());
    Ok(())
}

#[test]
fn slow_writer_coalesces_and_drains_the_final_commit_on_shutdown() -> Result<()> {
    use std::sync::mpsc;
    use std::time::Duration;
    let (written, observed) = mpsc::channel();
    let (resume, blocked) = mpsc::channel();
    let writer = Writer::start(move |snapshot| {
        written.send(snapshot.layout)?;
        if snapshot.layout == Layout::Solo {
            blocked.recv_timeout(Duration::from_secs(5))?;
        }
        Ok(())
    })?;
    let snapshot = |layout| {
        Arc::new(Snapshot {
            layout,
            windows: vec![],
            closed: vec![],
        })
    };
    writer.submit(snapshot(Layout::Solo));
    assert_eq!(observed.recv_timeout(Duration::from_secs(5))?, Layout::Solo);
    for _ in 0..100 {
        writer.submit(snapshot(Layout::Tiled));
    }
    writer.submit(snapshot(Layout::Floating));
    resume.send(())?;
    drop(writer);
    assert_eq!(observed.into_iter().collect::<Vec<_>>(), [Layout::Floating]);
    Ok(())
}

#[test]
fn example_profile_is_read_only_until_a_committed_change() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("side-by-side.json");
    let original = include_bytes!("../../../../../examples/side-by-side.json");
    fs::write(&path, original)?;
    let mut ws = WindowBindings::new(Mode::Both, App::CALENDAR);
    let mut store = profile(path.clone(), &[], true, false)?;
    store.restore(&mut ws, Area::new(1180, 800));
    assert_eq!(ws.active(), Some(Content::Builtin(App::FILES)));
    assert_eq!(ws.shown().len(), 2);
    store.commit(&ws);
    store.flush()?;
    assert_eq!(fs::read(&path)?, original);
    ws.activate(Content::Builtin(App::CALENDAR));
    store.commit(&ws);
    drop(store);
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert_eq!(saved["version"], 2);
    assert_eq!(saved["layout"], "floating");
    assert_eq!(saved["windows"][0]["window"], "calendar");
    assert_eq!(saved["windows"][0]["placement"]["snap"], "left");
    let mut restored = WindowBindings::new(Mode::Both, App::CALENDAR);
    profile(path, &[], false, false)?.restore(&mut restored, Area::new(1180, 800));
    assert_eq!(restored.active(), ws.active());
    assert_eq!(restored.shown(), ws.shown());
    Ok(())
}

#[test]
fn early_restart_with_real_edits_retains_both_live_and_pending_positions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let late = save_with_late_sibling(dir.path())?;
    let current = Content::Builtin(App::FILES);
    let mut ws = initial_workspace();
    let mut file = terminal(dir.path())?;
    file.restore(&mut ws, Area::new(1600, 880));
    let id = ws.lookup(current).unwrap();
    let edited = Placement::new(Rect {
        x: 80,
        y: 100,
        width: 800,
        height: 450,
    });
    ws.shell.activate(id);
    ws.shell.position(id, edited);
    ws.hide(Content::Builtin(App::CALENDAR));
    file.commit(&ws);
    drop(file);
    let mut ws = initial_workspace();
    let mut file = terminal(dir.path())?;
    file.restore(&mut ws, Area::new(1600, 880));
    ws.open(LATE, "Extra".into(), false);
    let extra = Content::Native(LATE);
    assert!(file.restore_arrival(&mut ws, extra));
    assert_eq!(ws.active(), Some(current));
    assert_eq!(ws.shell.placement(ws.lookup(extra).unwrap()), Some(late));
    assert_eq!(
        ws.shell.placement(ws.lookup(current).unwrap()),
        Some(edited)
    );
    assert!(
        ws.shell
            .minimized(ws.lookup(Content::Builtin(App::CALENDAR)).unwrap())
    );
    Ok(())
}

#[test]
fn intentional_builtin_close_survives_default_launch_until_reopened() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("desktop.json");
    let app = Content::Builtin(App::CALENDAR);
    let desktop = || WindowBindings::new(Mode::Both, App::CALENDAR);
    let mut ws = desktop();
    ws.close(app);
    profile(path.clone(), &[], true, false)?.commit(&ws);
    let mut store = profile(path.clone(), &[], true, false)?;
    let mut next = desktop();
    store.restore(&mut next, Area::new(1600, 880));
    assert!(next.lookup(app).is_none());
    assert_eq!(next.shown(), [Content::Builtin(App::FILES)]);
    next.show(app);
    store.commit(&next);
    drop(store);
    let mut reopened = desktop();
    profile(path, &[], false, false)?.restore(&mut reopened, Area::new(1600, 880));
    assert_eq!(reopened.active(), Some(app));
    Ok(())
}

#[test]
fn secondary_files_geometry_survives_primary_close() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let area = Area::new(1440, 900);
    let mut store = profile(path.clone(), &[], true, false)?;
    let mut ws = WindowBindings::new(Mode::Files, App::FILES);
    let second = Content::Builtin(App::files(2));
    ws.activate(second);
    ws.close(Content::Builtin(App::FILES));
    ws.shell.resize(area);
    ws.shell.float(&[]);
    store.commit(&ws);
    store.flush()?;
    let mut restored = WindowBindings::new(Mode::Files, App::FILES);
    profile(path, &[], false, false)?.restore(&mut restored, area);
    assert_eq!(restored.shown(), [second]);
    assert_eq!(
        ws.shell.placement(ws.lookup(second).unwrap()),
        restored.shell.placement(restored.lookup(second).unwrap())
    );
    Ok(())
}

#[test]
fn generated_windows_are_ephemeral_and_leave_no_slot_gaps() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let mut store = profile(path.clone(), &[], true, false)?;
    let mut ws = WindowBindings::new(Mode::Calendar, App::CALENDAR);
    ws.activate(Content::Tool(App::CALENDAR));
    ws.activate(Content::Builtin(App::FILES));
    store.commit(&ws);
    store.flush()?;
    let mut fresh = profile(path, &[], false, false)?;
    let mut next = WindowBindings::new(Mode::Calendar, App::CALENDAR);
    fresh.restore(&mut next, Area::new(1600, 880));
    assert_eq!(
        next.shown(),
        [
            Content::Builtin(App::CALENDAR),
            Content::Builtin(App::FILES)
        ]
    );
    Ok(())
}

#[test]
fn notes_preserves_existing_explicit_workspace() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("desktop.json");
    let original = include_bytes!("../../../../../examples/side-by-side.json");
    fs::write(&path, original)?;
    let mode: Mode = "notes".parse().unwrap();
    let mut state = crate::state::Desktop::new(
        mode,
        "2026-05-13".parse()?,
        folio_files::storage::Source::Demo,
        None,
        true,
    )?;
    let mut file = LayoutSession::explicit(mode, path.clone(), Launches::default(), true, false)?;
    file.restore(&mut state.windows, Area::new(1280, 800));
    state.windows.request_builtins(mode);
    state.restore_instances()?;
    file.commit(&state.windows);
    file.flush()?;
    assert_eq!(fs::read(&path)?, original);
    Ok(())
}
