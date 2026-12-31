mod close;
use super::*;
use crate::state::{Dialog, interaction::Registrations};
use std::time::{Duration, Instant};

const LIVE_ATSPI: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../plugins/folio-atspi-live"
);

fn wait_for_provider(c: &mut Client) {
    let start = Instant::now();
    while c.state.generating() || matches!(c.state.dialog, Some(Dialog::Waiting(..))) {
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

fn inspect_client(program: &str, args: &[&str], plugin: &str) -> Result<Client> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut c = client(Mode::Calendar, 1280, 800);
    c.state.windows.launch(["Client".into()], false);
    c.state.registrations = Registrations::new(vec![format!("1={plugin}").parse()?], None, 1)?;
    c.update();
    let mut command = vec![root.join(program).into_os_string()];
    command.extend(args.iter().map(std::ffi::OsString::from));
    c.embed_ready(&[&command])?;
    c.read_guest();
    c.dom.resolve_at_time_origin();
    let owner = App::Guest(FIRST);
    c.click(".ask");
    c.click("[data-action=inspect]");
    wait_for_provider(&mut c);
    assert!(c.state.popup(owner));
    Ok(c)
}

fn assert_guest_render(c: &Client, pixels: Vec<u8>, width: u32, height: u32) {
    // Compare both DOMs against the same guest buffer, even if GTK
    // has queued a later frame on the compositor thread.
    let mut fresh = parse(&view::page(&c.state), width, height);
    c.session.as_ref().unwrap().bind(&mut fresh, FIRST);
    assert!(
        pixels == render(&mut fresh, width, height),
        "Panel diverged at {width}"
    );
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_panel_changes_protect_drafts_on_desktop_and_phone() -> Result<()> {
    let mut c = inspect_client("examples/print-studio", &[], "app")?;
    let owner = App::Guest(FIRST);
    let surface = c.dom.get_element_by_id("wayland-0-0").unwrap();
    c.click("[data-action='increase:copies']");
    c.click("[data-action='toggle:duplex']");
    c.click("[data-action='pick:sections:0']");
    let proposed = |c: &Client| {
        c.state
            .binding(owner)
            .unwrap()
            .proposed(c.state.layer(owner).unwrap())
    };
    let draft = proposed(&c);
    c.click(".ask");
    c.click(".modal [data-action=inspect]");
    assert!(matches!(c.state.dialog, Some(Dialog::PanelReview(_))));
    let modal = c.dom.query_selector(".modal").unwrap().unwrap();
    let text = c.dom.get_node(modal).unwrap().text_content();
    assert!(text.contains("copies, duplex, sections"), "{text}");
    for private in ["13", "Cover", "pages", "Field notes", "A5"] {
        assert!(!text.contains(private), "{private}");
    }
    for (width, height) in [(390, 844), (1280, 800)] {
        c.dom
            .set_viewport(Viewport::new(width, height, 1., ColorScheme::Light));
        c.resize_desktop();
        let pixels = render(&mut c.dom, width, height);
        let impact = c.rect(".draft-impact");
        for action in ["cancel", "confirm-panel"] {
            let button = c.rect(&format!(".replace-actions [data-action={action}]"));
            assert!(button.width > 0. && button.x >= 0. && button.x + button.width <= width as f64);
            assert!(
                button.height > 0.
                    && impact.y + impact.height <= button.y
                    && button.y + button.height <= height as f64
            );
        }
        assert_eq!(c.dom.get_element_by_id("wayland-0-0"), Some(surface));
        assert_guest_render(&c, pixels, width, height);
    }
    // The initial keyboard destination must be safe.
    c.enter();
    assert!(c.state.dialog.is_none());
    assert_eq!(proposed(&c), draft);

    c.click("[data-action=dismiss]");
    c.enter();
    assert!(c.state.dialog.is_none());
    assert_eq!(proposed(&c), draft);

    c.click(".ask");
    c.click(".modal [data-action=print-estimate]");
    let modal = c.dom.query_selector(".modal").unwrap().unwrap();
    let text = c.dom.get_node(modal).unwrap().text_content();
    assert!(text.contains("give up access") && text.contains("copies, duplex, sections"));
    assert!(!text.contains("13") && !text.contains("pages"));
    c.click(".modal [data-action=confirm-panel]");
    assert!(c.state.binding(owner).is_none());
    assert_eq!(c.state.layer(owner).unwrap().values.get("copies"), Some(4));
    assert_eq!(c.dom.get_element_by_id("wayland-0-0"), Some(surface));
    Ok(())
}

fn exercise(program: &str, plugin: &str, key: &str, initial: i64) -> Result<()> {
    let mut c = inspect_client(program, &[], plugin)?;
    let owner = App::Guest(FIRST);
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
    assert!(matches!(c.state.dialog, Some(Dialog::Proposal(_))));
    c.click("[data-action=cancel]");
    assert!(c.state.dialog.is_none());
    assert!(c.state.command(owner, "confirm-change", "").is_err());
    // A new read must still observe the original app state.
    c.click("[data-action=inspect]");
    assert!(matches!(c.state.dialog, Some(Dialog::PanelReview(_))));
    c.click("[data-action=confirm-panel]");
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
fn interaction_direct_gtk_app() -> Result<()> {
    exercise("examples/print-studio", "app", "copies", 12)
}

#[test]
#[ignore = "requires GTK3, PyGObject and an AT-SPI session bus"]
fn interaction_accessible_gtk_app() -> Result<()> {
    let adapter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/folio-atspi");
    exercise(
        "examples/print-studio",
        adapter.to_str().unwrap(),
        "value1",
        12,
    )
}

#[test]
#[ignore = "requires GTK3, PyGObject and an AT-SPI session bus"]
fn interaction_accessible_live_gtk_app() -> Result<()> {
    exercise("examples/print-studio", LIVE_ATSPI, "value1", 12)
}

#[test]
#[ignore = "requires LibreOffice Calc, GTK3 backend and python3-uno"]
fn interaction_calc_selection() -> Result<()> {
    exercise("plugins/folio-calc", "app", "b3", 55)
}

#[test]
#[ignore = "requires LibreOffice Calc, GTK3 backend and python3-uno"]
fn interaction_calc_live_selection_requires_reinspection() -> Result<()> {
    let mut c = inspect_client("plugins/folio-calc", &["--live"], "app")?;
    let owner = App::Guest(FIRST);
    let snapshot = &c.state.binding(owner).unwrap().snapshot;
    assert!(snapshot.live);
    assert_eq!(snapshot.context, "Launch.B2:B3");
    c.click("[data-action='increase:b3']");
    c.click("[data-action=preview-change]");
    wait_for_provider(&mut c);
    c.click("[data-action=confirm-change]");
    wait_for_provider(&mut c);
    assert!(c.state.binding(owner).unwrap().undo.is_some());

    // A native click in the grid moves the selection outside the inspected cells.
    c.click("#wayland-0-0");
    reinspect_after_revocation(&mut c);
    let next = &c.state.binding(owner).unwrap().snapshot;
    assert!(next.live);
    assert_ne!(next.context, "Launch.B2:B3");
    Ok(())
}

fn reinspect_after_revocation(c: &mut Client) {
    let owner = App::Guest(FIRST);
    let start = Instant::now();
    while c.state.binding(owner).is_some() {
        c.read_guest();
        if c.state.poll() {
            c.update();
        }
        assert!(
            start.elapsed() < Duration::from_secs(6),
            "No control revocation"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        c.state
            .error
            .as_deref()
            .is_some_and(|error| error.contains("Inspect the app again")),
        "{:?}",
        c.state.error
    );
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    assert!(c.state.plugins.contains_key(&owner));
    c.click(".ask");
    c.click("[data-action=inspect]");
    wait_for_provider(c);
}

#[test]
#[ignore = "requires GTK3, PyGObject and an AT-SPI session bus"]
fn interaction_accessible_permission_loss_requires_reinspection() -> Result<()> {
    let script = r#"import gi
gi.require_version("Gtk","3.0")
from gi.repository import Gtk
window = Gtk.Window(title="Settings")
window.set_default_size(620, 400)
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, valign=Gtk.Align.START)
window.add(box)
zoom = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 1, 10, 1)
zoom.get_accessible().set_name("Zoom")
box.add(zoom)
lock = Gtk.CheckButton(label="_Lock", use_underline=True)
def revoke(*_):
    zoom.set_sensitive(False)
    zoom.set_sensitive(True)
lock.connect("toggled", revoke)
box.add(lock)
window.show_all()
Gtk.main()"#;
    let mut c = inspect_client("/usr/bin/python3", &["-c", script], LIVE_ATSPI)?;
    let owner = App::Guest(FIRST);
    let old = c.state.binding(owner).unwrap().snapshot.revision.clone();
    c.click("#wayland-0-0");
    // Alt+L briefly disables and then restores the same GTK control.
    let control = c.session.as_ref().unwrap().display.control(FIRST);
    for (code, down) in [(56, true), (38, true), (38, false), (56, false)] {
        control.input(folio_wayland::Input::Key { code, down });
    }
    reinspect_after_revocation(&mut c);
    let snapshot = &c.state.binding(owner).unwrap().snapshot;
    assert!(snapshot.live);
    assert_ne!(old, snapshot.revision);
    assert_eq!(
        snapshot.values()["value1"],
        folio_interaction::Value::Integer(1)
    );
    Ok(())
}

#[test]
#[ignore = "requires GTK3, PyGObject and an AT-SPI session bus"]
fn interaction_accessibility_refuses_ambiguous_windows() -> Result<()> {
    let adapter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/folio-atspi");
    let mut c = client(Mode::Calendar, 1280, 800);
    c.state.windows.launch(["Two windows".into()], false);
    c.state.registrations =
        Registrations::new(vec![format!("1={}", adapter.display()).parse()?], None, 1)?;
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
    assert!(!c.state.plugins.contains_key(&App::Guest(WindowId {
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
    let mut c = client(Mode::Calendar, 1400, 1050);
    c.state.windows.launch(["Print Studio".into()], false);
    c.state.registrations = Registrations::new(vec!["1=app".parse()?], None, 1)?;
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
    assert!(matches!(c.state.dialog, Some(Dialog::Property { .. })));
    c.click("#editor");
    c.send(UiEventData::Paste("Local".into()));
    c.click("[data-action=save-property]");
    assert!(c.state.dialog.is_none());
    c.click("[data-action='toggle:duplex']");
    c.click("[data-action='pick:paper:1']");
    c.click("[data-action='pick:sections:0']");
    c.click("[data-action='increase:copies']");
    let binding = c.state.binding(app).unwrap();
    let proposed = binding.proposed(c.state.layer(app).unwrap());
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
    let Some(Dialog::Proposal(p)) = &c.state.dialog else {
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
    c.click("[data-action=confirm-panel]");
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
    assert!(binding.notice.is_none());
    let proof = &binding.snapshot.collections[1].items[0];
    assert_eq!(proof.label, "1 · Field notes");
    assert!(proof.detail.as_ref().unwrap().contains("104 sheets"));
    assert!(c.state.command(app, "confirm-change", "").is_err());
    Ok(())
}

#[test]
#[ignore = "requires GTK3, PyGObject and a local loopback listener"]
fn interaction_model_refines_print_preview_before_applying() -> Result<()> {
    use crate::state::model_server::{Server, respond};
    let mut c = inspect_client("examples/print-studio", &[], "app")?;
    let owner = App::Guest(FIRST);
    let server = Server::start(&mut c.state, 3)?;
    let original = c.state.layer(owner).unwrap().source.clone();
    c.click("[data-action='increase:copies']");
    c.click(".ask");
    c.send(UiEventData::Paste("Show all controls".into()));
    c.enter();
    let (all, request) = server.request()?;
    respond(all, &original)?;
    wait_for_provider(&mut c);

    c.dom
        .set_viewport(Viewport::new(320, 600, 1., ColorScheme::Light));
    c.resize_desktop();
    c.dom.resolve_at_time_origin();
    let visible = |c: &Client, selector: &str| {
        let modal = c.rect(".modal");
        let target = c.rect(selector);
        assert!(
            target.y >= modal.y && target.y + target.height <= modal.y + modal.height,
            "{selector} {target:?} outside {modal:?}"
        );
    };
    visible(&c, "[data-action=refine-preview]");
    c.tap("[data-action=refine-preview]");
    visible(&c, "#editor");
    visible(&c, "[data-action=generate]");
    c.send(UiEventData::Paste("Show only the sections".into()));
    c.enter();
    let (first, _) = server.request()?;
    let suggestion = r#"<aside aria-label="Booklet"><ol data-bind="sections"></ol></aside>"#;
    respond(first, suggestion)?;
    wait_for_provider(&mut c);
    let impact = |c: &Client| {
        let node = c.dom.query_selector(".draft-impact").unwrap().unwrap();
        c.dom.get_node(node).unwrap().text_content()
    };
    assert_eq!(impact(&c), "Discard edits to copies");

    c.dom
        .set_viewport(Viewport::new(390, 844, 1., ColorScheme::Light));
    c.resize_desktop();
    c.dom.resolve_at_time_origin();
    c.tap("[data-action=refine-preview]");
    assert_eq!(
        c.dom.get_focussed_node_id(),
        c.dom.get_element_by_id("editor")
    );
    c.send(UiEventData::Paste("Add copies too".into()));
    c.tap("[data-action=generate]");
    let (second, follow_up) = server.request()?;
    assert!(request["system"].as_str().unwrap().contains("sections"));
    assert_eq!(follow_up["system"], request["system"]);
    assert_eq!(
        follow_up["prompt"],
        format!("Current panel definition: {suggestion}\nRequest: Add copies too")
    );
    assert!(
        c.dom
            .query_selector("[data-action=accept]")
            .unwrap()
            .is_none()
    );
    let revised = r#"<aside aria-label="Booklet"><ol data-bind="sections"></ol><input data-bind="copies"></aside>"#;
    respond(second, revised)?;
    wait_for_provider(&mut c);
    assert_eq!(impact(&c), "Keep edits to copies");
    assert_eq!(c.state.layer(owner).unwrap().source, original);
    c.tap("[data-action=accept]");
    let installed = c.state.layer(owner).unwrap();
    assert_eq!(installed.source, revised);
    assert_eq!(installed.values.get("copies"), Some(13));
    assert_eq!(
        c.state.binding(owner).unwrap().snapshot.values()["copies"],
        folio_interaction::Value::Integer(12)
    );
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_press_cannot_approve_a_replacement_proof() -> Result<()> {
    let mut c = inspect_client("examples/print-studio", &[], "app")?;
    let owner = App::Guest(FIRST);
    let proof = "[data-action='invoke:proof']";
    let confirm = "[data-action=confirm-change]";
    c.click(proof);
    wait_for_provider(&mut c);
    let release = c.press_control(confirm, MouseEventButton::Main);
    // Cancel with the keyboard and prepare an identical second proposal
    // without releasing the mouse. Its review occupies the same pixels.
    c.key_event(Code::Escape, keyboard_types::Modifiers::empty(), true);
    assert!(c.state.dialog.is_none());
    let button = c.dom.query_selector(proof).unwrap().unwrap();
    c.dom.set_focus_to(button);
    c.enter();
    wait_for_provider(&mut c);
    assert!(matches!(c.state.dialog, Some(Dialog::Proposal(_))));
    c.send(UiEventData::PointerUp(release));
    assert!(
        matches!(c.state.dialog, Some(Dialog::Proposal(_))),
        "old release approved a different proposal"
    );
    c.click(confirm);
    wait_for_provider(&mut c);
    assert_eq!(
        c.state.binding(owner).unwrap().snapshot.collections[1]
            .items
            .len(),
        1
    );
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_press_expires_on_live_refresh_of_a_retained_control() -> Result<()> {
    use folio_interaction::Value;
    let mut c = inspect_client("examples/print-studio", &[], "app")?;
    let owner = App::Guest(FIRST);
    let copies = "[data-action='increase:copies']";
    let button = c.dom.query_selector(copies).unwrap().unwrap();
    c.click("#wayland-0-0");
    // Queue GTK's Cover change, but don't drain the subscription until
    // after pressing the still-visible control for the old selection.
    let old = send_native_keys(&c, &COVER);
    let release = c.press_control(copies, MouseEventButton::Main);
    wait_for_change(
        &mut c,
        &old,
        "sections",
        Value::Selection(vec!["pages".into()]),
    );
    c.dom.resolve_at_time_origin();
    assert_eq!(c.dom.query_selector(copies).unwrap(), Some(button));
    assert!(c.dom.get_mousedown_node_id().is_some());
    c.send(UiEventData::PointerUp(release));
    assert_eq!(c.state.layer(owner).unwrap().values.get("copies"), Some(12));
    c.click(copies);
    assert_eq!(c.state.layer(owner).unwrap().values.get("copies"), Some(13));
    Ok(())
}

// Alt+C activates GTK's Cover mnemonic through the native Wayland seat.
const COVER: [(u32, bool); 4] = [(56, true), (46, true), (46, false), (56, false)];

fn send_native_keys(c: &Client, keys: &[(u32, bool)]) -> String {
    let app = App::Guest(FIRST);
    let snapshot = &c.state.binding(app).unwrap().snapshot;
    assert!(snapshot.live);
    let old = snapshot.revision.clone();
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    let control = c.session.as_ref().unwrap().display.control(FIRST);
    for &(code, down) in keys {
        control.input(folio_wayland::Input::Key { code, down });
    }
    old
}

fn wait_for_change(c: &mut Client, old: &str, field: &str, expected: folio_interaction::Value) {
    let app = App::Guest(FIRST);
    let start = Instant::now();
    loop {
        c.read_guest();
        if c.state.poll() {
            c.update();
        }
        assert!(c.state.error.is_none(), "{:?}", c.state.error);
        let b = c.state.binding(app).unwrap();
        if b.snapshot.revision != old {
            assert_eq!(b.snapshot.values()[field], expected);
            assert!(b.undo.is_none() && !b.stale);
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(6),
            "No live GTK update"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(c.state.dialog.is_none());
}

fn native_change(
    c: &mut Client,
    keys: &[(u32, bool)],
    field: &str,
    expected: folio_interaction::Value,
) {
    let old = send_native_keys(c, keys);
    wait_for_change(c, &old, field, expected);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_native_selection_updates_without_moving_focus() -> Result<()> {
    use folio_interaction::Value;
    let mut c = inspect_client("examples/print-studio", &[], "app")?;
    let surface = c.dom.get_element_by_id("wayland-0-0").unwrap();
    c.click("[data-action='increase:copies']");
    c.click("#wayland-0-0");
    assert!(
        c.dom.get_hover_node_id().is_none(),
        "Wayland took the pointer but the panel is still hovered"
    );
    for expected in [vec!["pages"], vec!["cover", "pages"]] {
        native_change(
            &mut c,
            &COVER,
            "sections",
            Value::Selection(expected.into_iter().map(String::from).collect()),
        );
    }
    let notice = c.dom.query_selector(".refresh-notice").unwrap().unwrap();
    let text = c.dom.get_node(notice).unwrap().text_content();
    assert!(text.contains("Cleared edits to copies."));
    for private in ["13", "Cover", "pages", "Field notes"] {
        assert!(!text.contains(private));
    }
    for (width, height) in [(390, 844), (1280, 800)] {
        c.dom
            .set_viewport(Viewport::new(width, height, 1., ColorScheme::Light));
        c.resize_desktop();
        let pixels = render(&mut c.dom, width, height);
        let bounds = c.rect(".refresh-notice");
        assert!(bounds.height > 0. && bounds.x >= 0. && bounds.x + bounds.width <= width as f64);
        assert_eq!(c.dom.get_element_by_id("wayland-0-0"), Some(surface));
        assert_guest_render(&c, pixels, width, height);
    }
    c.click("[data-action=dismiss-update]");
    assert!(c.dom.query_selector(".refresh-notice").unwrap().is_none());
    assert!(c.state.popup(App::Guest(FIRST)));
    assert_eq!(c.dom.get_element_by_id("wayland-0-0"), Some(surface));
    Ok(())
}

#[test]
#[ignore = "requires GTK3, PyGObject and an AT-SPI session bus"]
fn interaction_accessible_slider_updates_without_moving_focus() -> Result<()> {
    use folio_interaction::Value;
    let mut c = inspect_client("examples/print-studio", &[], LIVE_ATSPI)?;
    // The native change will match this draft through the AT-SPI adapter.
    c.click("[data-action='increase:value1']");
    assert!(
        c.dom
            .query_selector("[data-action=preview-change]")
            .unwrap()
            .is_some()
    );
    c.click("#wayland-0-0");
    // Alt+O focuses Copies, then the arrow keys edit the native GTK slider.
    native_change(
        &mut c,
        &[
            (56, true),
            (24, true),
            (24, false),
            (56, false),
            (106, true),
            (106, false),
        ],
        "value1",
        Value::Integer(13),
    );
    assert!(c.dom.query_selector(".refresh-notice").unwrap().is_none());
    assert!(
        c.dom
            .query_selector("[data-action=preview-change]")
            .unwrap()
            .is_none()
    );
    native_change(
        &mut c,
        &[(105, true), (105, false)],
        "value1",
        Value::Integer(12),
    );
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_native_selection_invalidates_generation_and_allows_retry() -> Result<()> {
    use folio_interaction::Value;
    let mut c = inspect_client("examples/print-studio", &[], "app")?;
    let owner = App::Guest(FIRST);
    c.click("#wayland-0-0");
    c.state.command(owner, "ask", "")?;
    let old = c.state.begin_generation("Only show the sections")?;
    // Queue a real native selection change on the focused seat just before
    // the next frame gives the modal keyboard focus.
    let previous = send_native_keys(&c, &COVER);
    c.update();
    let deadline = Instant::now() + Duration::from_secs(6);
    while c.state.binding(owner).unwrap().snapshot.revision == previous {
        c.read_guest();
        if c.state.poll() {
            c.update();
        }
        assert!(Instant::now() < deadline, "No selection change");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!c.state.generating() && c.state.dialog.is_none());
    let proposed = |c: &Client| {
        c.state
            .binding(owner)
            .unwrap()
            .proposed(c.state.layer(owner).unwrap())
    };
    let unchanged = proposed(&c);
    assert_eq!(
        unchanged["sections"],
        Value::Selection(vec!["pages".into()])
    );
    c.dom.resolve_at_time_origin();
    c.click("[data-action='pick:sections:0']");
    c.click("[data-action='increase:copies']");
    let edits = proposed(&c);
    assert_eq!(
        edits["sections"],
        Value::Selection(vec!["cover".into(), "pages".into()])
    );
    assert_eq!(edits["copies"], Value::Integer(13));
    c.click(".ask");
    let fresh = c.state.begin_generation("Only show the sections")?;
    assert_eq!(old.request, fresh.request);
    old.complete(Ok("<aside hidden></aside>".into()));
    if c.state.poll() {
        c.update();
    }
    assert!(c.state.generating() && matches!(c.state.dialog, Some(Dialog::Ask)));
    let source = r#"<aside aria-label="Booklet"><ol data-bind="sections"></ol></aside>"#;
    fresh.complete(Ok(source.into()));
    assert!(c.state.poll());
    c.update();
    c.dom.resolve_at_time_origin();
    assert!(matches!(c.state.dialog, Some(Dialog::Review(_))));
    let surface = c.dom.get_element_by_id("wayland-0-0").unwrap();
    for (width, height) in [(390, 844), (1280, 800)] {
        c.dom
            .set_viewport(Viewport::new(width, height, 1., ColorScheme::Light));
        c.resize_desktop();
        c.dom.resolve_at_time_origin();
        let preview = c.rect(".panel-preview");
        assert!(preview.width > 0. && preview.x >= 0. && preview.x + preview.width <= width as f64);
        assert!(
            c.dom
                .query_selector(".panel-preview button, .panel-preview input")
                .unwrap()
                .is_none()
        );
        let summary = c.dom.query_selector(".draft-impact").unwrap().unwrap();
        let text = c.dom.get_node(summary).unwrap().text_content();
        assert!(text.contains("Discard edits to copies"));
        assert!(text.contains("Keep edits to sections"));
        for private in ["13", "Cover", "cover", "pages", "Field notes", "A5"] {
            assert!(!text.contains(private), "{private}");
        }
        let impact = c.rect(".draft-impact");
        assert!(impact.height > 0. && impact.y + impact.height <= preview.y);
        c.click("[data-action=view-source]");
        assert!(c.rect(".modal pre").height > 0.);
        assert!(c.rect(".draft-impact").height > 0.);
        assert!(c.rect(".modal > small").height > 0.);
        c.click("[data-action=view-layout]");
        assert_eq!(proposed(&c), edits);
        let notice = c.rect(".modal > small");
        let apply = c.rect("[data-action=accept]");
        assert!(notice.height > 0. && notice.x >= 0. && notice.x + notice.width <= width as f64);
        assert!(notice.y + notice.height <= apply.y && apply.y + apply.height <= height as f64);
        assert_eq!(c.dom.get_element_by_id("wayland-0-0"), Some(surface));
    }
    c.click("[data-action=accept]");
    assert_eq!(c.state.layer(owner).unwrap().source, source);
    let mut expected = unchanged.clone();
    expected.insert("sections".into(), edits["sections"].clone());
    assert_eq!(proposed(&c), expected);
    assert_eq!(c.state.binding(owner).unwrap().snapshot.values(), unchanged);
    Ok(())
}
