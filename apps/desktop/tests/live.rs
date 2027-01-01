//! Run the real window and GPU renderer on a private outer Wayland display.
use anyhow::{Result, ensure};
use folio_wayland::{Changes, Compositor, Cursor, CursorIcon, Input, Launch, WindowId};
use std::{
    ffi::OsString,
    fs,
    path::Path,
    time::{Duration, Instant},
};

const HOST: WindowId = WindowId::first(0);
const SIZE: (i32, i32) = (800, 600);
const WAIT: Duration = Duration::from_secs(20);

/// Refuses to close once, as a program with unsaved work would.
const EDITOR: &str = r#"
def decline_once(window, event):
    window.disconnect(handler)
    note("declined")
    return True
handler = window.connect("delete-event", decline_once)
"#;
/// Pastes when it gets the keyboard, and copies when Return is pressed.
const COPIER: &str = r#"
clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
def paste(*_):
    clipboard.request_text(lambda _, text: note("pasted", text or ""))
window.connect("focus-in-event", paste)
window.connect("key-press-event", lambda *_: clipboard.set_text("from inside é", -1))
def crosshair(*_):
    window.get_window().set_cursor(Gdk.Cursor.new_from_name(window.get_display(), "crosshair"))
window.connect("realize", crosshair)
"#;

/// Names the letter of each pressed key.
const TYPIST: &str = r#"
window.connect("key-press-event", lambda _, event: note("typed", event.string))
"#;

struct Live {
    outer: Compositor,
    dir: tempfile::TempDir,
}
impl Live {
    /// Start Folio with one GTK program in it, named on the command line.
    fn start(program: &str) -> Result<Self> {
        Self::run(program, |script, dir| {
            vec![
                "--config".into(),
                "/dev/null".into(),
                "--embed".into(),
                "/usr/bin/python3".into(),
                script.into(),
                dir.into(),
            ]
        })
    }
    fn run(program: &str, options: impl FnOnce(&Path, &Path) -> Vec<OsString>) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let script = format!(
            r#"import gi, sys
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Gdk
def note(name, text=""):
    open(sys.argv[1] + "/" + name, "a").write(text + "\n")
window = Gtk.Window(title="Editor")
window.connect("map-event", lambda *_: note("shown"))
{program}
window.connect("destroy", Gtk.main_quit)
window.show_all()
Gtk.main()"#
        );
        let file = dir.path().join("program.py");
        fs::write(&file, script)?;
        let mut args = vec![
            "env".into(),
            format!("XDG_DATA_HOME={}", dir.path().display()).into(),
            env!("CARGO_BIN_EXE_folio").into(),
            "--no-layout".into(),
            "--size".into(),
            format!("{}x{}", SIZE.0, SIZE.1).into(),
        ];
        args.extend(options(&file, dir.path()));
        let outer = Compositor::start(&[Launch::new(&args, SIZE)], || {})?;
        outer.set_clipboard("from outside ü".into());
        outer.wait_for_frame(HOST, WAIT)?;
        let live = Self { outer, dir };
        live.wait_for("shown")?;
        live.input(Input::Focus(true));
        Ok(live)
    }
    fn path(&self) -> &Path {
        self.dir.path()
    }
    fn wait_for(&self, name: &str) -> Result<()> {
        let start = Instant::now();
        while !self.path().join(name).exists() {
            ensure!(start.elapsed() < WAIT, "The program was not {name}");
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
    fn input(&self, input: Input) {
        self.outer.control(HOST).input(input);
    }
    fn key(&self, code: u32) {
        for down in [true, false] {
            self.input(Input::Key { code, down });
        }
    }
    fn until<T>(&self, what: &str, mut find: impl FnMut(Changes) -> Option<T>) -> Result<T> {
        let start = Instant::now();
        loop {
            let left = WAIT.saturating_sub(start.elapsed());
            ensure!(
                !left.is_zero() && self.outer.wait_for_updates(left),
                "Folio did not {what}"
            );
            if let Some(found) = find(self.outer.take()) {
                return Ok(found);
            }
        }
    }
}

#[test]
#[ignore = "requires GTK3, PyGObject and software Vulkan with Wayland SHM"]
fn closing_the_window_waits_for_programs_and_can_be_cancelled() -> Result<()> {
    let live = Live::start(EDITOR)?;
    let host = live.outer.control(HOST);
    host.close();
    live.wait_for("declined")?;
    // Escape returns to the desktop. Without it, closing again would only
    // cancel, and Folio would never exit.
    live.key(1);
    // Winit handles a close before keys that arrive together with it.
    std::thread::sleep(Duration::from_secs(1));
    host.close();
    live.until("quit", |mut changes| changes.exits.remove(&HOST.client))?
        .map_err(anyhow::Error::msg)
}

#[test]
#[ignore = "requires GTK3, PyGObject and software Vulkan with Wayland SHM"]
fn text_and_cursors_cross_both_displays() -> Result<()> {
    let live = Live::start(COPIER)?;
    let pasted = live.path().join("pasted");
    let start = Instant::now();
    // The text may arrive after the program gets the keyboard.
    while !fs::read_to_string(&pasted).is_ok_and(|t| t.contains("from outside ü")) {
        ensure!(start.elapsed() < WAIT, "Nothing to paste");
        live.input(Input::Focus(false));
        std::thread::sleep(Duration::from_millis(200));
        live.input(Input::Focus(true));
        std::thread::sleep(Duration::from_millis(200));
    }
    live.key(28);
    let copied = live.until("copy", |changes| changes.clipboard)?;
    assert_eq!(&*copied, "from inside é");

    // The program draws its own crosshair. Folio names the hand for its dock.
    // Blitz needs a movement after the pointer enters the window.
    for x in [400., 405.] {
        live.input(Input::Motion(x, 250.));
        std::thread::sleep(Duration::from_millis(100));
    }
    live.until("show the program's cursor", |changes| {
        match changes.cursor? {
            Cursor::Image { image, hotspot } => {
                let inside = |at: i32, size: u32| at > 0 && at < size as i32;
                (inside(hotspot.0, image.width) && inside(hotspot.1, image.height)).then_some(())
            }
            Cursor::Named(icon) => (icon == CursorIcon::Crosshair).then_some(()),
            Cursor::Hidden => None,
        }
    })?;
    for x in (250..550).step_by(5) {
        live.input(Input::Motion(x as f64, 555.));
        std::thread::sleep(Duration::from_millis(20));
        if let Some(Cursor::Named(CursorIcon::Pointer)) = live.outer.take().cursor {
            return Ok(());
        }
    }
    anyhow::bail!("The dock did not show a hand")
}

#[test]
#[ignore = "requires GTK3, PyGObject and software Vulkan with Wayland SHM"]
fn settings_start_programs_and_choose_their_keyboard() -> Result<()> {
    let live = Live::run(TYPIST, |script, dir| {
        let (script, config) = (script.display(), dir.join("config.toml"));
        let apps = dir.join("applications");
        fs::create_dir(&apps).unwrap();
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Typist\nExec=/usr/bin/python3 {script} {}\n",
            dir.display()
        );
        fs::write(apps.join("typist.desktop"), entry).unwrap();
        fs::write(&config, "startup = ['typist']\n[keyboard]\nlayout = 'de'\n").unwrap();
        vec!["--config".into(), config.into()]
    })?;
    // The key that types y on a US keyboard.
    live.key(21);
    live.wait_for("typed")?;
    assert_eq!(fs::read_to_string(live.path().join("typed"))?.trim(), "z");
    Ok(())
}
