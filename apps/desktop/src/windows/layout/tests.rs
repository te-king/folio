use super::*;
use crate::windows::Area;
use folio_shell::{Placement, Rect, Snap};
use folio_wayland::WindowId;
use std::fs;

const FILES: Content = Content::Window(App::FILES);
/// A second window of the first program.
const LATE: WindowId = WindowId {
    client: 0,
    number: 1,
};

fn second() -> Content {
    Content::Window(App::Files(2))
}
fn native(index: usize) -> Content {
    Content::Window(App::Guest(WindowId::first(index)))
}
fn args(program: &str) -> Vec<OsString> {
    vec![program.into(), "/home/me/Report.txt".into()]
}
fn open(path: &Path, programs: &[&str], writable: bool) -> Result<LayoutSession> {
    let clients: Vec<_> = programs.iter().map(|p| args(p)).collect();
    let clients: Vec<_> = clients.iter().map(Vec::as_slice).collect();
    LayoutSession::open(path.into(), &clients, writable, false)
}
fn workspace(natives: usize, files: bool) -> WindowBindings {
    let mut ws = WindowBindings::new();
    ws.launch((0..natives).map(|_| "Private document".into()), files);
    ws.shell.resize(Area::new(1600, 880));
    ws
}
fn save(path: &Path, programs: &[&str], ws: &WindowBindings) -> Result<()> {
    let mut session = open(path, programs, true)?;
    session.commit(ws);
    session.flush()
}
fn placement(ws: &WindowBindings, content: Content) -> Option<Placement> {
    ws.shell.placement(ws.lookup(content).unwrap())
}
fn put(ws: &mut WindowBindings, content: Content, x: i32, snap: Option<Snap>) -> Placement {
    let free = Rect {
        x,
        y: 25,
        width: 690,
        height: 540,
    };
    let id = ws.lookup(content).unwrap();
    ws.shell.position(id, Placement { free, snap });
    Placement { free, snap }
}

#[test]
fn programs_keep_their_places_when_the_launch_order_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("profile/layout.json");
    let mut ws = workspace(3, false);
    ws.open(LATE, "Second document".into(), true);
    ws.shell.float(&[]);
    ws.hide(native(2));
    let first = put(&mut ws, native(0), 42, None);
    let terminal = put(&mut ws, native(1), 60, Some(Snap::Left));
    let late = put(
        &mut ws,
        Content::Window(App::Guest(LATE)),
        80,
        Some(Snap::Right),
    );
    ws.toggle_zoom(Content::Window(App::Guest(LATE)));
    save(
        &path,
        &["/private/editor", "terminal", "/private/editor"],
        &ws,
    )?;
    let text = fs::read_to_string(&path)?;
    for private in ["Report", "private", "document", "/home/"] {
        assert!(!text.contains(private));
    }

    let session = open(&path, &["terminal", "editor", "editor"], true)?;
    let mut next = workspace(3, false);
    session.restore(&mut next);
    assert!(next.shell.floating());
    assert_eq!(placement(&next, native(0)), Some(terminal));
    assert_eq!(placement(&next, native(1)), Some(first));
    assert!(next.shell.minimized(next.lookup(native(2)).unwrap()));
    let active = next.active();
    let arrival = Content::Window(App::Guest(WindowId {
        client: 1,
        number: 1,
    }));
    let Content::Window(App::Guest(id)) = arrival else {
        unreachable!()
    };
    next.open(id, "Another title".into(), false);
    session.place(&mut next, arrival);
    assert_eq!(placement(&next, arrival), Some(late));
    assert!(next.shell.maximized(next.lookup(arrival).unwrap()));
    assert_eq!(next.active(), active, "a late window took the focus");
    Ok(())
}

#[test]
fn closed_windows_and_absent_programs_are_remembered() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let mut ws = workspace(1, true);
    ws.shell.float(&[]);
    let editor = put(&mut ws, native(0), 42, None);
    let files = put(&mut ws, FILES, 300, None);
    let mut session = open(&path, &["editor"], true)?;
    session.commit(&ws);
    ws.closed(WindowId::first(0));
    session.commit(&ws);
    drop(session);

    // Neither Files nor the editor is part of this launch.
    let mut other = workspace(1, false);
    let mut session = open(&path, &["terminal"], true)?;
    session.restore(&mut other);
    assert_eq!(other.recent().collect::<Vec<_>>(), [native(0)]);
    session.commit(&other);
    drop(session);

    let mut next = workspace(1, true);
    open(&path, &["editor"], false)?.restore(&mut next);
    assert_eq!(placement(&next, native(0)), Some(editor));
    assert_eq!(placement(&next, FILES), Some(files));
    assert_eq!(next.shown().len(), 2);
    Ok(())
}

#[test]
fn files_windows_come_back_only_when_they_were_open() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let restored = || -> Result<Vec<Content>> {
        let mut ws = workspace(0, true);
        open(&path, &[], false)?.restore(&mut ws);
        Ok(ws.shown())
    };
    let mut ws = WindowBindings::pair();
    save(&path, &[], &ws)?;
    assert_eq!(restored()?, [FILES, second()]);
    ws.close(FILES);
    save(&path, &[], &ws)?;
    assert_eq!(restored()?, [second()]);
    // Folio never starts with nothing to show.
    ws.close(second());
    save(&path, &[], &ws)?;
    assert_eq!(restored()?, [FILES]);
    Ok(())
}

#[test]
fn tiling_clears_saved_positions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let mut ws = WindowBindings::pair();
    ws.shell.resize(Area::new(1600, 880));
    ws.shell.float(&[]);
    ws.hide(FILES);
    save(&path, &[], &ws)?;
    let mut next = workspace(0, true);
    open(&path, &[], false)?.restore(&mut next);
    assert_eq!(next.shown(), [second()]);
    assert_eq!(placement(&next, FILES), placement(&ws, FILES));
    next.shell.tile_all();
    save(&path, &[], &next)?;
    let mut tiled = workspace(0, true);
    open(&path, &[], false)?.restore(&mut tiled);
    assert!(!tiled.shell.floating());
    assert_eq!(tiled.shown(), next.shown());
    assert_eq!(placement(&tiled, FILES), None);
    Ok(())
}

#[test]
fn maximization_belongs_to_a_window() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let mut ws = WindowBindings::pair();
    ws.toggle_zoom(FILES);
    ws.activate(second());
    save(&path, &[], &ws)?;
    let mut next = workspace(0, true);
    open(&path, &[], false)?.restore(&mut next);
    assert_eq!(next.active(), Some(second()));
    assert!(!next.expanded());
    next.activate(FILES);
    assert!(next.expanded());
    Ok(())
}

#[test]
fn a_fresh_session_ignores_and_replaces_earlier_records() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let mut ws = WindowBindings::pair();
    ws.shell.float(&[]);
    save(&path, &[], &ws)?;
    let mut session = LayoutSession::open(path.clone(), &[], true, true)?;
    let mut fresh = workspace(0, true);
    session.restore(&mut fresh);
    assert_eq!(fresh.shown(), [FILES]);
    assert!(!fresh.shell.floating());
    session.commit(&fresh);
    session.flush()?;
    assert!(!fs::read_to_string(&path)?.contains("\"files\": 2"));
    Ok(())
}

#[test]
fn generated_windows_are_not_saved() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let mut ws = WindowBindings::pair();
    ws.activate(Content::Tool(App::FILES));
    save(&path, &[], &ws)?;
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert_eq!(saved["windows"].as_array().unwrap().len(), 2);
    Ok(())
}

#[test]
fn old_records_are_dropped_before_the_file_grows_without_bound() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    for n in 0..MAX_RECORDS + 5 {
        save(&path, &[&format!("app-{n}")], &workspace(1, false))?;
    }
    let saved = open(&path, &[], false)?.saved;
    assert_eq!(saved.windows.len(), MAX_RECORDS);
    let Key::Native { program, .. } = &saved.windows[0].window else {
        panic!("expected a program")
    };
    assert_eq!(*program, format!("app-{}", MAX_RECORDS + 4));
    Ok(())
}

#[test]
fn invalid_files_are_never_overwritten_and_exports_are_read_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("state.json");
    for text in [
        "broken",
        r#"{"version":2,"windows":[],"layout":"tiled"}"#,
        r#"{"version":100,"windows":[],"floating":false}"#,
        r#"{"version":3,"floating":false,"windows":[{"window":{"files":1}},{"window":{"files":1}}]}"#,
        r#"{"version":3,"floating":false,"windows":[{"window":{"files":9}}]}"#,
    ] {
        fs::write(&path, text)?;
        assert!(open(&path, &[], true).is_err());
        assert_eq!(fs::read_to_string(&path)?, text);
    }
    let empty = r#"{"version":3,"windows":[],"floating":false}"#;
    fs::write(&path, empty)?;
    let mut session = open(&path, &[], false)?;
    session.commit(&WindowBindings::new());
    session.flush()?;
    assert_eq!(fs::read_to_string(path)?, empty);
    Ok(())
}

#[test]
fn the_example_is_written_only_after_a_change() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("side-by-side.json");
    let original = include_bytes!("../../../../../examples/side-by-side.json");
    fs::write(&path, original)?;
    let mut ws = workspace(0, true);
    let mut session = open(&path, &[], true)?;
    session.restore(&mut ws);
    assert_eq!(ws.active(), Some(second()));
    assert_eq!(ws.shown().len(), 2);
    session.commit(&ws);
    session.flush()?;
    assert_eq!(fs::read(&path)?, original);
    ws.activate(FILES);
    session.commit(&ws);
    session.flush()?;
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert_eq!(saved["floating"], true);
    assert_eq!(saved["windows"][0]["window"]["files"], 1);
    assert_eq!(saved["windows"][0]["placement"]["snap"], "left");
    Ok(())
}

#[test]
fn slow_writer_coalesces_and_drains_the_final_commit_on_shutdown() -> Result<()> {
    use std::sync::mpsc;
    use std::time::Duration;
    let (written, observed) = mpsc::channel();
    let (resume, blocked) = mpsc::channel();
    let writer = Writer::start(move |snapshot: &Snapshot| {
        let count = snapshot.windows.len();
        written.send(count)?;
        if count == 1 {
            blocked.recv_timeout(Duration::from_secs(5))?;
        }
        Ok(())
    })?;
    let snapshot = |count: u8| {
        let windows = (1..=count)
            .map(|n| Entry {
                window: Key::Files(n),
                state: State::Open,
                maximized: false,
                placement: None,
            })
            .collect();
        Arc::new(Snapshot {
            floating: false,
            windows,
        })
    };
    writer.submit(snapshot(1));
    assert_eq!(observed.recv_timeout(Duration::from_secs(5))?, 1);
    for _ in 0..100 {
        writer.submit(snapshot(2));
    }
    writer.submit(snapshot(3));
    resume.send(())?;
    drop(writer);
    assert_eq!(observed.into_iter().collect::<Vec<_>>(), [3]);
    Ok(())
}
