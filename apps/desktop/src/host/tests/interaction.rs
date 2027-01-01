use super::*;
use crate::state::{Dialog, interaction::Registrations};
use std::time::{Duration, Instant};

fn wait_for_provider(c: &mut Client) {
    let start = Instant::now();
    while matches!(c.state.open(), Some(Dialog::Waiting(..))) {
        c.read_guest();
        if c.state.poll() {
            c.update();
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "provider stalled"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    c.dom.resolve_at_time_origin();
    assert!(c.state.error.is_none(), "{:?}", c.state.error);
}

fn exercise(program: &str, plugin: &str, key: &str, initial: i64) -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut c = client(1280, 800);
    c.state.windows.launch(["Client".into()], false);
    c.state.plugins.registrations = Registrations::parse(vec![format!("1={plugin}")], None, 1)?;
    c.update();
    c.embed_ready(&[&[root.join(program).into()]])?;
    c.read_guest();
    c.dom.resolve_at_time_origin();
    let owner = App::Guest(FIRST);
    c.click(".ask");
    c.click("[data-action=inspect]");
    wait_for_provider(&mut c);
    assert!(c.state.panels.popup(owner));
    let value = |c: &Client| match c.state.binding(owner).unwrap().snapshot.values()[key] {
        folio_interaction::Value::Integer(n) => n,
        _ => panic!("expected number"),
    };
    assert_eq!(value(&c), initial);
    assert!(c.state.command(owner, "confirm-change", "").is_err());
    c.click(&format!("[data-action='increase:{key}']"));
    assert_eq!(value(&c), initial);
    c.click("[data-action=preview-change]");
    wait_for_provider(&mut c);
    assert!(matches!(c.state.open(), Some(Dialog::Proposal(_))));
    c.click("[data-action=cancel]");
    assert!(c.state.dialog.is_none());
    assert!(c.state.command(owner, "confirm-change", "").is_err());
    // A new read must still observe the original app state.
    c.click("[data-action=inspect]");
    wait_for_provider(&mut c);
    assert_eq!(value(&c), initial);
    c.click(&format!("[data-action='increase:{key}']"));
    c.click("[data-action=preview-change]");
    wait_for_provider(&mut c);
    c.click("[data-action=confirm-change]");
    wait_for_provider(&mut c);
    assert_eq!(value(&c), initial + 1);
    c.click("[data-action=restore-change]");
    wait_for_provider(&mut c);
    c.click("[data-action=confirm-change]");
    wait_for_provider(&mut c);
    assert_eq!(value(&c), initial);
    assert!(c.state.binding(owner).unwrap().undo.is_none());
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_snapshot_waits_for_the_controls() -> Result<()> {
    let mut c = client(1280, 800);
    c.state.windows.launch(["Client".into()], false);
    c.state.plugins.registrations = Registrations::parse(vec!["1=app".into()], Some(1), 1)?;
    let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/print-studio");
    let c = settle(c.state, 1280, 800, &[&[program.into()]], None)?;
    assert!(c.state.dialog.is_none());
    assert!(c.state.panels.popup(App::Guest(FIRST)));
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_direct_gtk_app() -> Result<()> {
    exercise("examples/print-studio", "app", "copies", 12)
}

#[test]
#[ignore = "requires GTK3, PyGObject and an AT-SPI session bus"]
fn interaction_accessible_gtk_app() -> Result<()> {
    let adapter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/atspi.json");
    exercise(
        "examples/print-studio",
        &format!("manifest:{}", adapter.display()),
        "value1",
        12,
    )
}

#[test]
#[ignore = "requires LibreOffice Calc, GTK3 backend and python3-uno"]
fn interaction_calc_selection() -> Result<()> {
    exercise("plugins/folio-calc", "app", "b3", 55)
}

#[test]
#[ignore = "requires GTK3, PyGObject and an AT-SPI session bus"]
fn interaction_accessibility_refuses_ambiguous_windows() -> Result<()> {
    let adapter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/folio-atspi");
    let mut c = client(1280, 800);
    c.state.windows.launch(["Two windows".into()], false);
    c.state.plugins.registrations =
        Registrations::parse(vec![format!("1={}", adapter.display())], None, 1)?;
    c.update();
    let script = r#"import gi
gi.require_version("Gtk","3.0")
from gi.repository import Gtk
windows = [Gtk.Window(title=str(i)) for i in range(2)]
for window in windows:
    window.set_default_size(400, 300)
    window.show_all()
Gtk.main()"#;
    c.embed(&[&["/usr/bin/python3".into(), "-c".into(), script.into()]])?;
    let display = &c.session.as_ref().unwrap().display;
    for number in 0..2 {
        display.wait_for_frame(WindowId { client: 0, number }, Duration::from_secs(6))?;
    }
    let owner = App::Guest(FIRST);
    let error = c.state.inspect_for_export(owner).unwrap_err().to_string();
    assert!(error.contains("Multiple accessible windows"), "{error}");
    assert!(c.state.binding(owner).is_none());
    assert!(!c.state.plugins.connected(App::Guest(WindowId {
        client: 0,
        number: 1
    })));
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_typed_changes_selection_and_named_action() -> Result<()> {
    use crate::state::interaction::ChangeMode;
    use folio_interaction::Value;
    let mut c = client(1400, 1050);
    c.state.windows.launch(["Print Studio".into()], false);
    c.state.plugins.registrations = Registrations::parse(vec!["1=app".into()], None, 1)?;
    c.update();
    let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/print-studio");
    c.embed_ready(&[&[program.into()]])?;
    c.read_guest();
    c.dom.resolve_at_time_origin();
    let app = App::Guest(FIRST);
    c.click(".ask");
    c.click("[data-action=inspect]");
    wait_for_provider(&mut c);
    let original = c.state.binding(app).unwrap().snapshot.values();
    assert!(c.state.panel_command(app, "toggle:copies", "").is_err());
    assert!(c.state.panel_command(app, "pick:paper:4", "").is_err());
    assert!(c.state.panel_command(app, "invoke:print", "").is_err());
    c.click("[data-action='edit-property:job']");
    assert!(matches!(c.state.open(), Some(Dialog::Property { .. })));
    c.click("#editor");
    c.send(UiEventData::Paste("Local".into()));
    c.click("[data-action=save-property]");
    assert!(c.state.dialog.is_none());
    c.click("[data-action='toggle:duplex']");
    c.click("[data-action='pick:paper:1']");
    c.click("[data-action='pick:sections:0']");
    c.click("[data-action='increase:copies']");
    let binding = c.state.binding(app).unwrap();
    let proposed = binding.proposed(c.state.panels.get(app).unwrap());
    assert_eq!(proposed["paper"], Value::Text("A4".into()));
    assert_eq!(proposed["duplex"], Value::Boolean(false));
    assert_eq!(proposed["sections"], Value::Selection(vec!["pages".into()]));
    assert_eq!(proposed["copies"], Value::Integer(13));
    assert!(matches!(&proposed["job"],Value::Text(t) if t.contains("Local")));
    assert_eq!(binding.snapshot.values(), original);
    c.click("[data-action=preview-change]");
    wait_for_provider(&mut c);
    c.click("[data-action=confirm-change]");
    wait_for_provider(&mut c);
    assert_eq!(c.state.binding(app).unwrap().snapshot.values(), proposed);
    c.click("[data-action=restore-change]");
    wait_for_provider(&mut c);
    c.click("[data-action=confirm-change]");
    wait_for_provider(&mut c);
    assert_eq!(c.state.binding(app).unwrap().snapshot.values(), original);
    c.click("[data-action='increase:copies']");
    c.click("[data-action='invoke:proof']");
    wait_for_provider(&mut c);
    let Some(Dialog::Proposal(p)) = c.state.open() else {
        panic!("Missing proposal")
    };
    assert!(matches!(&p.change.mode,ChangeMode::Action(name) if name=="proof"));
    assert_eq!(p.change.values["copies"], Value::Integer(13));
    assert!(p.note.contains("104 sheets"));
    if let Some(path) = std::env::var_os("FOLIO_PROOF_PREVIEW") {
        // Provider responses and Wayland redraws travel independently.
        // Drain any pending repaints before capturing the reviewed draft.
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            c.read_guest();
            if !c
                .session
                .as_ref()
                .unwrap()
                .display
                .wait_for_updates(Duration::from_millis(80))
            {
                break;
            }
        }
        image::save_buffer_with_format(
            path,
            &render(&mut c.dom, 1400, 1050),
            1400,
            1050,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )?;
    }
    c.click("[data-action=cancel]");
    c.click("[data-action=inspect]");
    wait_for_provider(&mut c);
    assert!(
        c.state.binding(app).unwrap().snapshot.collections[1]
            .items
            .is_empty()
    );
    c.click("[data-action='increase:copies']");
    c.click("[data-action='invoke:proof']");
    wait_for_provider(&mut c);
    c.click("[data-action=confirm-change]");
    wait_for_provider(&mut c);
    let binding = c.state.binding(app).unwrap();
    assert_eq!(binding.snapshot.values(), original);
    assert!(binding.undo.is_none());
    let proof = &binding.snapshot.collections[1].items[0];
    assert_eq!(proof.label, "1 · Field notes");
    assert!(proof.detail.as_ref().unwrap().contains("104 sheets"));
    assert!(c.state.command(app, "confirm-change", "").is_err());
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_copied_text_reaches_other_programs_and_outlives_its_own() -> Result<()> {
    use folio_wayland::{Compositor, Input, Launch};
    use std::time::{Duration, Instant};
    const WAIT: Duration = Duration::from_secs(15);
    let dir = tempfile::tempdir()?;
    let program = |action: &str| -> [OsString; 4] {
        let script = format!(
            r#"import gi, sys
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Gdk
def note(text):
    open(sys.argv[1] + "/pasted", "a").write((text or "nothing") + "\n")
clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
window = Gtk.Window()
window.connect("key-press-event", lambda *_: {action})
window.connect("destroy", Gtk.main_quit)
window.show_all()
Gtk.main()"#
        );
        [
            "/usr/bin/python3".into(),
            "-c".into(),
            script.into(),
            dir.path().into(),
        ]
    };
    let copy = program(r#"clipboard.set_text("Grüße", -1)"#);
    let paste = program("clipboard.request_text(lambda _, text: note(text))");
    let display = Compositor::start(
        &[
            Launch::new(&copy, (400, 300)),
            Launch::new(&paste, (400, 300)),
        ],
        || {},
    )?;
    let (first, second) = (WindowId::first(0), WindowId::first(1));
    display.wait_for_frame(first, WAIT)?;
    display.wait_for_frame(second, WAIT)?;
    let press = |id| {
        let control = display.control(id);
        control.input(Input::Focus(true));
        for down in [true, false] {
            control.input(Input::Key { code: 30, down });
        }
    };
    let pasted = |count: usize| {
        let start = Instant::now();
        loop {
            let text = std::fs::read_to_string(dir.path().join("pasted")).unwrap_or_default();
            if text.lines().count() == count {
                assert_eq!(text, "Grüße\n".repeat(count));
                return;
            }
            assert!(start.elapsed() < WAIT, "Nothing was pasted");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    press(first);
    let start = Instant::now();
    while display.take().clipboard.as_deref() != Some("Grüße") {
        assert!(start.elapsed() < WAIT, "Nothing was copied");
        display.wait_for_updates(Duration::from_millis(100));
    }
    press(second);
    pasted(1);
    display.control(first).close();
    while !display.take().exits.contains_key(&0) {
        assert!(start.elapsed() < WAIT, "The program did not close");
        display.wait_for_updates(Duration::from_millis(100));
    }
    press(second);
    pasted(2);
    Ok(())
}
