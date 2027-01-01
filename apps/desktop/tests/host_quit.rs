//! Run the real window and GPU renderer on a private outer Wayland display.
use anyhow::{Result, ensure};
use folio_wayland::{Compositor, Input, Launch, WindowId};
use std::time::{Duration, Instant};

const HOST: WindowId = WindowId::first(0);
const WAIT: Duration = Duration::from_secs(20);

/// Refuses to close once, as a program with unsaved work would.
const EDITOR: &str = r#"import gi, sys
gi.require_version("Gtk","3.0")
from gi.repository import Gtk
window = Gtk.Window(title="Editor")
window.connect("map-event", lambda *_: open(sys.argv[1] + "/shown", "w") and None)
def decline_once(window, event):
    window.disconnect(handler)
    open(sys.argv[1] + "/declined", "w")
    return True
handler = window.connect("delete-event", decline_once)
window.connect("destroy", Gtk.main_quit)
window.show_all()
Gtk.main()"#;

#[test]
#[ignore = "requires GTK3, PyGObject and software Vulkan with Wayland SHM"]
fn closing_the_window_waits_for_programs_and_can_be_cancelled() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let args = [
        env!("CARGO_BIN_EXE_folio").into(),
        "--no-layout".into(),
        "--size".into(),
        "800x600".into(),
        "--embed".into(),
        "/usr/bin/python3".into(),
        "-c".into(),
        EDITOR.into(),
        dir.path().into(),
    ];
    let display = Compositor::start(
        &[Launch {
            argv: &args,
            size: (800, 600),
        }],
        || {},
    )?;
    let wait_for = |name: &str| -> Result<()> {
        let start = Instant::now();
        while !dir.path().join(name).exists() {
            ensure!(start.elapsed() < WAIT, "The editor was not {name}");
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    };
    display.wait_for_frame(HOST, WAIT)?;
    wait_for("shown")?;
    let host = display.control(HOST);
    host.input(Input::Focus(true));
    host.close();
    wait_for("declined")?;
    // Escape returns to the desktop. Without it, closing again would only
    // cancel, and Folio would never exit.
    for down in [true, false] {
        host.input(Input::Key { code: 1, down });
    }
    // Winit handles a close before keys that arrive together with it.
    std::thread::sleep(Duration::from_secs(1));
    host.close();
    let start = Instant::now();
    loop {
        ensure!(
            start.elapsed() < WAIT
                && display.wait_for_updates(WAIT.saturating_sub(start.elapsed())),
            "Folio did not quit"
        );
        if let Some(exit) = display.take().exits.remove(&HOST.client) {
            return exit.map_err(anyhow::Error::msg);
        }
    }
}
