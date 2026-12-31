use super::*;

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_native_close_reviews_drafts_from_frame_and_phone() -> Result<()> {
    let mut c = inspect_client("examples/print-studio", &[], "app")?;
    let owner = App::Guest(FIRST);
    c.state.windows.names.insert(FIRST, "Print Studio".into());
    c.update();
    c.dom.resolve_at_time_origin();
    let surface = c.dom.get_element_by_id("wayland-0-0").unwrap();
    let initial = c.state.binding(owner).unwrap().snapshot.values();
    c.click("[data-action='edit-property:job']");
    c.click("#editor");
    c.send(UiEventData::Paste("Private".into()));
    c.click("[data-action=save-property]");
    c.click("[data-action='increase:copies']");
    c.click("[data-action='toggle:duplex']");
    c.click("[data-action='pick:sections:0']");
    let draft = c
        .state
        .binding(owner)
        .unwrap()
        .proposed(c.state.layer(owner).unwrap());
    c.click("[data-action='guest-close:0-0']");
    assert!(matches!(c.state.dialog, Some(Dialog::PanelReview(_))));
    let modal = c.dom.query_selector(".modal").unwrap().unwrap();
    let text = c.dom.get_node(modal).unwrap().text_content();
    for key in [
        "Close Print Studio?",
        "copies",
        "duplex",
        "job",
        "sections",
        "Ask to close",
    ] {
        assert!(text.contains(key), "{text}");
    }
    for private in ["Private", "13", "Cover", "pages", "Field notes", "A5"] {
        assert!(!text.contains(private), "{private}");
    }
    for (width, height) in [(1280, 800), (390, 844), (320, 480)] {
        c.dom
            .set_viewport(Viewport::new(width, height, 1., ColorScheme::Light));
        c.resize_desktop();
        let pixels = render(&mut c.dom, width, height);
        assert_guest_render(&c, pixels, width, height);
        assert_eq!(c.dom.get_element_by_id("wayland-0-0"), Some(surface));
        let impact = c.rect(".draft-impact");
        for action in ["cancel", "confirm-panel"] {
            let r = c.rect(&format!(".replace-actions [data-action={action}]"));
            assert!(r.width >= 44. && r.height >= 44.);
            assert!(r.x >= 0. && r.x + r.width <= width as f64);
            assert!(r.y >= impact.y + impact.height && r.y + r.height <= height as f64);
        }
    }
    c.enter();
    assert!(c.state.dialog.is_none());
    let binding = c.state.binding(owner).unwrap();
    assert_eq!(binding.snapshot.values(), initial);
    assert_eq!(binding.proposed(c.state.layer(owner).unwrap()), draft);
    assert_eq!(c.focused_popup(), Some(owner));
    assert!(c.session.as_ref().unwrap().focused.is_none());

    c.tap("[data-action=windows]");
    c.tap("[data-action='window:close:0']");
    assert!(matches!(c.state.dialog, Some(Dialog::PanelReview(_))));
    c.tap(".replace-actions [data-action=confirm-panel]");
    wait_until(&mut c, |c| c.state.windows.names.is_empty());
    assert!(c.state.dialog.is_none());
    assert!(c.state.layer(owner).is_none() && !c.state.plugins.contains_key(&owner));
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_native_close_can_be_declined_and_retried() -> Result<()> {
    // A real client declines the first xdg_toplevel.close and minimizes
    // instead. Its minimize request synchronizes the test with that decision.
    let script = r#"import gi
gi.require_version("Gtk","3.0")
from gi.repository import Gtk
window = Gtk.Window(title="Editor")
window.set_default_size(480, 300)
def decline_once(window, event):
    window.disconnect(handler)
    window.iconify()
    return True
handler = window.connect("delete-event", decline_once)
window.connect("destroy", Gtk.main_quit)
window.show_all()
Gtk.main()"#;
    let mut c = client(Mode::Calendar, 1280, 800);
    let owner = App::Guest(FIRST);
    c.state.windows.launch(["Editor".into()], false);
    let id = c.state.windows.lookup(owner.owner()).unwrap();
    c.state.install(owner, crate::state::PRINT.into())?;
    c.update();
    c.embed(&[&["/usr/bin/python3".into(), "-c".into(), script.into()]])?;
    c.session.as_ref().unwrap().snapshot()?;
    c.dom.resolve_at_time_origin();
    c.click("[data-action='increase:copies']");
    c.click("[data-action='guest-close:0-0']");
    c.click("[data-action=confirm-panel]");
    wait_until(&mut c, |c| c.state.windows.shell.minimized(id));
    assert_eq!(c.state.windows.lookup(owner.owner()), Some(id));
    c.dom.resolve_at_time_origin();
    c.click("[data-action='guest-show:0-0']");
    assert_eq!(c.state.layer(owner).unwrap().values.get("copies"), Some(5));
    c.click("[data-action='guest-close:0-0']");
    assert!(matches!(c.state.dialog, Some(Dialog::PanelReview(_))));
    c.click("[data-action=confirm-panel]");
    wait_until(&mut c, |c| c.state.windows.names.is_empty());
    assert!(c.state.layer(owner).is_none());
    Ok(())
}
