//! Runs real X11 programs through Xwayland.
use anyhow::{Result, ensure};
use folio_wayland::{Changes, Compositor, Frame, Input, Launch, Layer, Update, WindowId};
use std::{
    cell::RefCell,
    ffi::OsString,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(10);
const FIRST: WindowId = WindowId {
    client: 0,
    number: 0,
};

/// A GTK program. Every line that it prints ends up in the title of its window,
/// which the host can see.
fn program(backend: &str, body: &str) -> Vec<OsString> {
    let script = format!(
        r#"
import os, subprocess, sys
os.environ["GDK_BACKEND"] = "{backend}"
import gi
gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, GLib, Gtk
clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
window = Gtk.Window(title="{backend} ready")
window.connect("destroy", Gtk.main_quit)
window.set_decorated(False)
{body}
window.show_all()
Gtk.main()
"#
    );
    vec!["/usr/bin/python3".into(), "-c".into(), script.into()]
}
const TYPING: &str = r#"
entry = Gtk.Entry()
entry.connect("changed", lambda e: window.set_title(e.get_text()))
window.add(entry)
"#;

struct Display {
    compositor: Compositor,
    /// Changes that no check has asked for yet.
    seen: RefCell<Changes>,
}
impl Display {
    fn start(argv: &[OsString]) -> Result<Self> {
        Ok(Self {
            compositor: Compositor::start(&[Launch::new(argv, (400, 300))], || {})?,
            seen: RefCell::default(),
        })
    }
    fn until<T>(&self, what: &str, mut check: impl FnMut(&mut Changes) -> Option<T>) -> Result<T> {
        let start = Instant::now();
        loop {
            let mut seen = self.seen.borrow_mut();
            if let Some(value) = check(&mut seen) {
                return Ok(value);
            }
            ensure!(
                start.elapsed() < WAIT,
                "{what}: {:?} {:?}",
                seen.titles,
                seen.exits
            );
            self.compositor.wait_for_updates(Duration::from_millis(50));
            let new = self.compositor.take();
            seen.windows.extend(new.windows);
            seen.titles.extend(new.titles);
            seen.exits.extend(new.exits);
            seen.connected.extend(new.connected);
            seen.parents.extend(new.parents);
            seen.clipboard = new.clipboard.or(seen.clipboard.take());
        }
    }
    fn frame(&self, id: WindowId, check: impl Fn(&Frame) -> bool) -> Result<Vec<Layer>> {
        self.until("show a frame", |seen| match seen.windows.get(&id) {
            Some(Update::Present(Some(frame))) if check(frame) => Some(frame.layers.clone()),
            _ => None,
        })
    }
    fn title(&self, id: WindowId, title: &str) -> Result<()> {
        self.until(title, |seen| {
            (seen.titles.get(&id).map(String::as_str) == Some(title)).then_some(())
        })
    }
    fn key(&self, id: WindowId, codes: &[u32]) {
        let control = self.compositor.control(id);
        for &code in codes {
            control.input(Input::Key { code, down: true });
        }
        for &code in codes.iter().rev() {
            control.input(Input::Key { code, down: false });
        }
    }
}

#[test]
#[ignore = "requires Xwayland, GTK3 and PyGObject"]
fn the_x11_display_goes_away_with_folio() -> Result<()> {
    let show = r#"window.set_title(os.environ["DISPLAY"])"#;
    let display = Display::start(&program("x11", show))?;
    let number = display.until("name its display", |seen| {
        Some(seen.titles.get(&FIRST)?.strip_prefix(':')?.to_owned())
    })?;
    let lock = format!("/tmp/.X{number}-lock");
    let ours = || {
        let pid = std::fs::read_to_string(&lock).unwrap_or_default();
        pid.trim() == std::process::id().to_string()
    };
    assert!(ours());
    drop(display);
    assert!(!ours());
    Ok(())
}

#[test]
#[ignore = "requires Xwayland, GTK3 and PyGObject"]
fn an_x11_window_is_sized_typed_in_and_closed() -> Result<()> {
    let display = Display::start(&program("x11", TYPING))?;
    display.title(FIRST, "x11 ready")?;
    display.frame(FIRST, |f| f.size == (400, 300))?;
    let control = display.compositor.control(FIRST);
    control.resize((640, 420));
    display.frame(FIRST, |f| f.size == (640, 420))?;
    control.input(Input::Focus(true));
    display.key(FIRST, &[30]);
    display.key(FIRST, &[42, 48]);
    display.title(FIRST, "aB")?;
    control.close();
    display.until("close", |seen| {
        matches!(seen.windows.get(&FIRST), Some(Update::Closed)).then_some(())
    })?;
    display.until("exit", |seen| seen.exits.get(&0)?.is_ok().then_some(()))
}

#[test]
#[ignore = "requires Xwayland, GTK3 and PyGObject"]
fn an_x11_menu_opens_over_its_window_and_takes_a_click() -> Result<()> {
    let display = Display::start(&program(
        "x11",
        r#"
menu = Gtk.Menu()
item = Gtk.MenuItem(label="Choose")
item.connect("activate", lambda _: window.set_title("chosen"))
menu.append(item)
menu.show_all()
button = Gtk.MenuButton(label="Menu", popup=menu)
button.set_valign(Gtk.Align.START)
window.add(button)
"#,
    ))?;
    display.frame(FIRST, |f| f.size == (400, 300))?;
    let control = display.compositor.control(FIRST);
    control.input(Input::Focus(true));
    let click = |x, y| {
        control.input(Input::Motion(x, y));
        control.input(Input::Motion(x + 1., y));
        control.input_with_token(Input::Button {
            code: 0x110,
            down: true,
        });
        control.input(Input::Button {
            code: 0x110,
            down: false,
        });
    };
    click(50., 10.);
    let layers = display.frame(FIRST, |f| f.layers.len() == 2)?;
    let menu = &layers[1];
    assert!(menu.origin.1 > 5 && menu.width < 400, "{:?}", menu.origin);
    // Let GTK take the press as a new one rather than part of the first.
    std::thread::sleep(Duration::from_millis(400));
    click(
        (menu.origin.0 + 20) as f64,
        (menu.origin.1 + menu.height as i32 / 2) as f64,
    );
    display.title(FIRST, "chosen")?;
    display.frame(FIRST, |f| f.layers.len() == 1)?;
    Ok(())
}

#[test]
#[ignore = "requires Xwayland, GTK3 and PyGObject"]
fn windows_share_the_screen_and_the_pointer_finds_the_right_one() -> Result<()> {
    let body = r#"
window.add_events(Gdk.EventMask.POINTER_MOTION_MASK)
window.connect("motion-notify-event", lambda w, e: w.set_title(f"at {int(e.x)}"))
"#;
    let argv = program("x11", body);
    let mut display = Display::start(&argv)?;
    display.frame(FIRST, |_| true)?;
    let other = WindowId::first(display.compositor.launch(Launch::new(&argv, (400, 300)))?);
    display.frame(other, |_| true)?;
    for (id, x) in [(FIRST, 20), (other, 40), (FIRST, 60)] {
        let control = display.compositor.control(id);
        control.input(Input::Motion(1., 1.));
        // The X server learns of the window and of the pointer separately.
        std::thread::sleep(Duration::from_millis(100));
        control.input(Input::Motion(x as f64, 50.));
        display.title(id, &format!("at {x}"))?;
        control.input(Input::Leave);
    }
    Ok(())
}

#[test]
#[ignore = "requires Xwayland, GTK3 and PyGObject"]
fn a_script_opens_x11_programs_one_after_another() -> Result<()> {
    let argv = program("x11", "GLib.timeout_add(1500, window.destroy)");
    let script = r#""$@" & wait; exec "$@""#;
    let mut wrapped: Vec<OsString> =
        vec!["/bin/sh".into(), "-c".into(), script.into(), "sh".into()];
    wrapped.extend(argv);
    let display = Display::start(&wrapped)?;
    display.frame(FIRST, |_| true)?;
    display.until("close", |seen| {
        matches!(seen.windows.get(&FIRST), Some(Update::Closed)).then_some(())
    })?;
    // The same process as the script, so the same program.
    let second = WindowId {
        client: 0,
        number: 1,
    };
    display.frame(second, |_| true)?;
    display.until("exit", |seen| seen.exits.get(&0)?.is_ok().then_some(()))
}

#[test]
#[ignore = "requires Xwayland, GTK3 and PyGObject"]
fn an_x11_program_started_by_another_is_its_own() -> Result<()> {
    let body = r#"
if len(sys.argv) == 1:
    window.connect("map", lambda _: subprocess.Popen(
        [sys.executable, "-c", open("/proc/self/cmdline").read().split("\0")[2], "child"]))
else:
    GLib.timeout_add(1000, window.destroy)
"#;
    let display = Display::start(&program("x11", body))?;
    let child = display.until("connect", |seen| {
        let (&client, &opener) = seen.connected.iter().next()?;
        assert_eq!(opener, Some(0));
        Some(WindowId::first(client))
    })?;
    display.frame(child, |_| true)?;
    display.until("exit", |seen| {
        assert!(!seen.exits.contains_key(&0));
        seen.exits.get(&child.client)?.is_ok().then_some(())
    })
}

#[test]
#[ignore = "requires Xwayland, GTK3 and PyGObject"]
fn x11_and_wayland_programs_share_the_clipboard() -> Result<()> {
    // Control and C copies the title. Control and V pastes into it.
    let body = r#"
text = "{name}"
def key(_, event):
    if event.keyval == Gdk.KEY_c:
        clipboard.set_text(text, -1)
        window.set_title("copied")
    elif event.keyval == Gdk.KEY_v:
        clipboard.request_text(lambda _, text: window.set_title(str(text)))
window.connect("key-press-event", key)
"#;
    let x11 = program("x11", &body.replace("{name}", "from X11 é"));
    let wayland = program("wayland", &body.replace("{name}", "from Wayland é"));
    let mut display = Display::start(&x11)?;
    display.frame(FIRST, |_| true)?;
    let other = WindowId::first(
        display
            .compositor
            .launch(Launch::new(&wayland, (400, 300)))?,
    );
    display.frame(other, |_| true)?;
    let press = |display: &Display, id: WindowId, code| {
        display.compositor.control(id).input(Input::Focus(true));
        // The X server learns of the focus and of the keys separately.
        std::thread::sleep(Duration::from_millis(200));
        display.key(id, &[29, code]);
    };
    let (c, v) = (46, 47);
    let copied = |display: &Display, text: &str| {
        display.until(text, |seen| {
            (seen.clipboard.as_deref() == Some(text)).then_some(())
        })
    };

    display.compositor.set_clipboard("from outside é".into());
    press(&display, FIRST, v);
    display.title(FIRST, "from outside é")?;
    // Each paste used to answer the next one with a failure, now and then.
    for n in 0..8 {
        let text = format!("paste {n}");
        display.compositor.set_clipboard(text.as_str().into());
        press(&display, FIRST, v);
        display.title(FIRST, &text)?;
    }

    press(&display, FIRST, c);
    copied(&display, "from X11 é")?;
    press(&display, other, v);
    display.title(other, "from X11 é")?;

    press(&display, other, c);
    copied(&display, "from Wayland é")?;
    press(&display, FIRST, v);
    display.title(FIRST, "from Wayland é")?;

    // What an X11 program copied outlives it.
    press(&display, FIRST, c);
    copied(&display, "from X11 é")?;
    display.compositor.control(FIRST).close();
    display.until("exit", |seen| seen.exits.get(&0).map(|_| ()))?;
    press(&display, other, v);
    display.title(other, "from X11 é")
}
