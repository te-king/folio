use super::*;
use crate::state::{Dialog, Presentation, SEARCH};
use keyboard_types::Modifiers;

#[test]
fn phone_windows_minimize_restore_and_close() {
    for (w, h) in [(320, 480), (390, 844), (720, 800)] {
        let mut c = client(Mode::Files, w, h);
        let files = App::Files.owner();
        let id = c.state.windows.lookup(files).unwrap();
        c.tap("[data-action=windows]");
        assert!(c.state.dialog.is_some());
        c.tap("[data-action='window:hide:0']");
        assert!(c.state.windows.shell.minimized(id));
        assert!(c.state.dialog.is_none());
        c.tap("[data-action=windows]");
        c.tap("[data-action='window:show:0']");
        assert_eq!(c.state.windows.active(), Some(files));
        c.tap("[data-action=windows]");
        c.tap("[data-action='window:close:0']");
        assert!(c.state.windows.lookup(files).is_none());
        c.tap("[data-action=windows]");
        c.tap(".modal [data-action=cancel]");
        c.click("[data-action='show:files']");
        assert_ne!(c.state.windows.lookup(files).unwrap(), id);
        c.tap("[data-action=windows]");
        c.tap(".modal [data-action=split]");
        assert!(c.state.dialog.is_none());
        assert!(c.state.windows.lookup(App::Calendar.owner()).is_some());
        assert!(!c.state.windows.shell.solo());
    }
}

#[test]
fn phone_menu_protects_edits_and_returns_focus() -> Result<()> {
    let mut c = client(Mode::Files, 390, 844);
    c.state.install(App::Files, SEARCH.into())?;
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-query");
    c.send(UiEventData::Paste("Fern".into()));
    let editor = c.dom.get_element_by_id("files-query").unwrap();
    c.tap("[data-action=windows]");
    assert_eq!(
        c.dom.get_focussed_node_id(),
        c.dom.query_selector(".modal [data-action=cancel]").unwrap()
    );
    c.key_event(Code::Tab, Modifiers::SHIFT, true);
    assert_eq!(
        c.dom.get_focussed_node_id(),
        c.dom.query_selector(".modal [data-action=split]").unwrap()
    );
    c.key_event(Code::Tab, Modifiers::empty(), true);
    c.enter();
    assert!(c.state.dialog.is_none());
    assert_eq!(c.dom.get_focussed_node_id(), Some(editor));
    for confirm in [false, true] {
        c.tap("[data-action=windows]");
        c.tap("[data-action='window:close:0']");
        assert!(matches!(c.state.dialog, Some(Dialog::PanelReview(_))));
        assert_eq!(
            c.state.layer(App::Files).unwrap().draft.as_deref(),
            Some("Fern")
        );
        if confirm {
            c.click(".replace-actions [data-action=confirm-panel]");
        } else {
            c.key_event(Code::Escape, Modifiers::empty(), true);
            assert_eq!(c.dom.get_focussed_node_id(), Some(editor));
        }
    }
    assert!(c.state.browsers.is_empty());
    Ok(())
}

#[test]
fn paged_menu_fits_and_keeps_its_targets_after_resize() -> Result<()> {
    for (w, h) in [(320, 480), (390, 844)] {
        let mut c = client(Mode::Both, w, h);
        c.state
            .windows
            .launch(["Terminal".into(), "Editor".into(), "Editor".into()], true);
        c.state.windows.activate(App::Calendar.owner());
        c.state.windows.hide(Content::Native(FIRST));
        c.update();
        c.dom.resolve_at_time_origin();
        let last = c.state.windows.recent().nth(4).unwrap();
        c.tap("[data-action=windows]");
        let pixels = render(&mut c.dom, w, h);
        let page = view::page(&c.state);
        assert!(page.contains("Close Editor · 1") && page.contains("Close Editor · 2"));
        let mut fresh = parse(&page, w, h);
        assert!(pixels == render(&mut fresh, w, h));
        for node in c.dom.query_selector_all(".window-menu button").unwrap() {
            let r = c.dom.get_client_bounding_rect(node).unwrap();
            assert!(
                r.width >= 44.
                    && r.height >= 44.
                    && r.x >= 0.
                    && r.y >= 0.
                    && r.x + r.width <= w as f64
                    && r.y + r.height <= h as f64,
                "{w} {r:?}"
            );
        }
        c.tap("[data-action='window:next']");
        assert!(
            c.state
                .command(c.state.context, "window:close:0", "")
                .is_err()
        );
        c.tap("[data-action='window:prev']");
        c.tap("[data-action='window:next']");
        c.dom
            .set_viewport(Viewport::new(721, 800, 1., ColorScheme::Light));
        c.resize_desktop();
        c.dom.resolve_at_time_origin();
        assert!(
            c.dom
                .query_selector("#dock [data-action=windows]")
                .unwrap()
                .is_none()
        );
        assert!(
            c.dom
                .query_selector("#dock [data-action=split]")
                .unwrap()
                .is_some()
        );
        c.tap("[data-action='window:show:4']");
        assert_eq!(c.state.windows.active(), Some(last));
    }
    Ok(())
}

#[test]
fn closing_a_background_tool_keeps_the_front_window() -> Result<()> {
    let mut c = client(Mode::Both, 390, 844);
    c.state.install(App::Files, SEARCH.into())?;
    c.state.place_panel(App::Files, Presentation::Window)?;
    c.state.edit(App::Files, "Coast".into());
    c.state.windows.hide(App::Files.owner());
    c.state.windows.activate(App::Calendar.owner());
    c.update();
    c.dom.resolve_at_time_origin();
    c.tap("[data-action=windows]");
    c.tap("[data-action='window:close:1']");
    assert!(matches!(c.state.dialog, Some(Dialog::PanelReview(_))));
    assert_eq!(c.state.context, App::Files);
    c.click(".replace-actions [data-action=confirm-panel]");
    assert!(c.state.layer(App::Files).is_none());
    let owner = c.state.windows.lookup(App::Files.owner()).unwrap();
    assert!(c.state.windows.shell.minimized(owner));
    assert_eq!(c.state.windows.active(), Some(App::Calendar.owner()));
    Ok(())
}

#[test]
fn departed_windows_cannot_redirect_menu_commands() -> Result<()> {
    let mut c = client(Mode::Calendar, 390, 844);
    let other = WindowId::first(1);
    c.state
        .windows
        .launch(["Viewer".into(), "Viewer".into()], true);
    c.update();
    c.dom.resolve_at_time_origin();
    c.tap("[data-action=windows]");
    let d = &mut c.state;
    assert!(matches!(
        d.command(d.context, "guest-close:0-0", "")?,
        CommandEffect::Unchanged
    ));
    d.guest_exited(other);
    d.windows.open(other, "Replacement".into(), false);
    assert!(matches!(d.dialog, Some(Dialog::Windows(_))));
    assert!(d.command(d.context, "window:close:0", "").is_err());
    assert!(d.command(d.context, "window:show:0", "").is_err());
    assert!(matches!(
        d.command(d.context, "window:close:1", "")?,
        CommandEffect::CloseGuest(FIRST)
    ));
    assert!(d.dialog.is_none());
    assert!(d.command(d.context, "window:close:1", "").is_err());
    assert!(matches!(
        d.command(d.context, "guest-close:0-0", "")?,
        CommandEffect::CloseGuest(FIRST)
    ));
    assert!(d.windows.names.contains_key(&FIRST));
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal on PATH"]
fn embedded_phone_menu_releases_and_restores_the_seat_and_requests_native_close() -> Result<()> {
    let mut c = client(Mode::Calendar, 390, 844);
    c.state.windows.launch(["Terminal".into()], true);
    c.update();
    c.embed(&[&["weston-terminal".into(), "--shell=/bin/cat".into()]])?;
    c.session.as_ref().unwrap().snapshot()?;
    c.dom.resolve_at_time_origin();
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.tap("[data-action=windows]");
    assert!(c.session.as_ref().unwrap().focused.is_none());
    c.tap(".modal [data-action=cancel]");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.click(".ask");
    c.click("[data-action=tickets]");
    c.tap("[data-action=windows]");
    c.tap(".modal [data-action=cancel]");
    assert_eq!(c.focused_popup(), Some(App::Guest(FIRST)));
    assert!(c.session.as_ref().unwrap().focused.is_none());
    c.tap("[data-action=windows]");
    c.tap("[data-action='window:show:0']");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.tap("[data-action=windows]");
    c.tap("[data-action='window:close:0']");
    wait_until(&mut c, |c| c.state.windows.names.is_empty());
    assert_eq!(c.state.windows.active(), Some(App::Calendar.owner()));
    Ok(())
}

#[test]
fn narrow_menu_handles_many_untrusted_titles() {
    let mut c = client(Mode::Both, 320, 480);
    c.state.windows.launch(
        (0..8).map(|i| format!("Client {i} <button id=extra>very long title</button>")),
        true,
    );
    c.update();
    c.dom.resolve_at_time_origin();
    c.tap("[data-action=windows]");
    assert!(c.dom.get_element_by_id("extra").is_none());
    c.tap("[data-action='window:next']");
    c.tap("[data-action='window:next']");
    c.tap("[data-action='window:prev']");
    c.tap("[data-action='window:prev']");
    c.tap("[data-action='window:show:1']");
    assert_eq!(c.state.windows.guest(), Some(WindowId::first(6)));
}

#[test]
fn cancelling_a_shell_dialog_returns_to_the_focused_popup() -> Result<()> {
    let mut c = client(Mode::Files, 390, 844);
    c.state.install(App::Files, SEARCH.into())?;
    c.state.place_panel(App::Files, Presentation::Popup)?;
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-query");
    let field = c.dom.get_element_by_id("files-query").unwrap();
    assert_eq!(c.focused_popup(), Some(App::Files));
    c.tap("[data-action=windows]");
    c.tap(".modal [data-action=cancel]");
    assert_eq!(c.focused_popup(), Some(App::Files));
    assert_eq!(c.dom.get_focussed_node_id(), Some(field));
    c.send(UiEventData::Paste("Coast".into()));
    assert_eq!(
        c.state.layer(App::Files).unwrap().draft.as_deref(),
        Some("Coast")
    );
    c.tap("[data-action=windows]");
    c.tap("[data-action='window:show:0']");
    assert_eq!(c.focused_popup(), None);
    assert_ne!(c.dom.get_focussed_node_id(), Some(field));

    c.dom
        .set_viewport(Viewport::new(1280, 800, 1., ColorScheme::Light));
    c.resize_desktop();
    c.dom.resolve_at_time_origin();
    c.click("#files-query");
    c.click("#window-files [data-action=close]");
    assert!(matches!(c.state.dialog, Some(Dialog::PanelReview(_))));
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert_eq!(c.focused_popup(), Some(App::Files));
    assert_eq!(c.dom.get_focussed_node_id(), Some(field));
    assert_eq!(
        c.state.layer(App::Files).unwrap().draft.as_deref(),
        Some("Coast")
    );
    // Buttons in the client extension of the title bar still belong to Files.
    c.click("#window-files [data-action=list]");
    assert_eq!(c.focused_popup(), None);
    assert_ne!(c.dom.get_focussed_node_id(), Some(field));
    Ok(())
}
