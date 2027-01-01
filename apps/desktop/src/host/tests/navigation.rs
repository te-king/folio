use super::*;
use keyboard_types::Modifiers;

impl Client {
    fn drag_to(&mut self, selector: &str, x: f32, y: f32, mods: Modifiers) {
        self.begin_drag(selector);
        let mut p = Self::pointer(x, y, MouseEventButton::Main);
        p.mods = mods;
        p.buttons = MouseEventButtons::Primary;
        self.send(UiEventData::PointerMove(p.clone()));
        p.buttons = MouseEventButtons::None;
        self.send(UiEventData::PointerUp(p));
    }

    pub(super) fn key_event(&mut self, code: Code, mods: Modifiers, down: bool) {
        let key = match code {
            Code::AltLeft => Key::Named(NamedKey::Alt),
            Code::ControlLeft => Key::Named(NamedKey::Control),
            Code::Tab => Key::Named(NamedKey::Tab),
            Code::Enter => Key::Named(NamedKey::Enter),
            Code::Escape => Key::Named(NamedKey::Escape),
            Code::ArrowUp => Key::Named(NamedKey::ArrowUp),
            Code::ArrowDown => Key::Named(NamedKey::ArrowDown),
            Code::Space => Key::Character(" ".into()),
            Code::Backquote => Key::Character("`".into()),
            _ => unreachable!(),
        };
        let k = BlitzKeyEvent {
            key,
            code,
            location: Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: if down {
                KeyState::Pressed
            } else {
                KeyState::Released
            },
            modifiers: mods,
            text: None,
        };
        self.send(if down {
            UiEventData::KeyDown(k)
        } else {
            UiEventData::KeyUp(k)
        });
    }

    fn tab(&mut self, back: bool) {
        self.key_event(
            Code::Tab,
            if back {
                Modifiers::ALT | Modifiers::SHIFT
            } else {
                Modifiers::ALT
            },
            true,
        );
    }

    fn alt_up(&mut self) {
        self.key_event(Code::AltLeft, Modifiers::empty(), false);
    }
}

#[test]
fn snap_preview_commits_on_release_and_dragging_away_restores_width() {
    let mut c = pair(1600, 880);
    let before = c.rect("#window-files");
    c.begin_drag("#window-files h1");
    let mut p = Client::pointer(4., 370., MouseEventButton::Main);
    p.buttons = MouseEventButtons::Primary;
    c.send(UiEventData::PointerMove(p.clone()));
    let preview = c.rect("#snap-preview");
    assert_eq!(preview.width, 784.);
    assert_eq!(c.rect("#window-files").width, before.width.round());
    p.buttons = MouseEventButtons::None;
    c.send(UiEventData::PointerUp(p));
    assert_eq!(c.rect("#snap-preview").width, 0.);
    let left = c.rect("#window-files");
    assert_eq!(
        (left.x, left.y, left.width, left.height),
        (preview.x, preview.y, preview.width, preview.height)
    );
    c.drag_to("#window-files-2 h1", 1597., 300., Modifiers::empty());
    let right = c.rect("#window-files-2");
    assert_eq!(right.x - left.x - left.width, 12.);
    assert_eq!(right.width, left.width);
    assert!(right.y + right.height < c.rect("#dock nav").y);
    c.drag("#window-files h1", 160., 80.);
    let detached = c.rect("#window-files");
    assert_eq!(detached.width, before.width.round());
    assert_eq!(detached.height, before.height.round());
}

#[test]
fn corners_scale_with_the_viewport_and_shift_bypasses_snapping() {
    let mut c = client(1440, 860);
    c.drag_to("h1", 1438., 850., Modifiers::empty());
    let corner = c.rect("folio-window");
    assert_eq!(corner.x + corner.width, 1430.);
    assert!(corner.y > 370.);
    c.dom
        .set_viewport(Viewport::new(1300, 780, 1., ColorScheme::Light));
    c.resize_desktop();
    c.dom.resolve_at_time_origin();
    let scaled = c.rect("folio-window");
    assert_eq!(scaled.x + scaled.width, 1290.);
    assert!(scaled.height < corner.height);
    c.begin_drag("h1");
    c.send(UiEventData::PointerMove(Client::pointer(
        2.,
        2.,
        MouseEventButton::Main,
    )));
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert_eq!(c.rect("folio-window").x, scaled.x);
    assert_eq!(c.rect("#snap-preview").width, 0.);
    c.drag_to("h1", 5., 300., Modifiers::SHIFT);
    assert_eq!(c.rect("folio-window").x, 0.);
    assert!(c.rect("folio-window").width > 800.);
    c.drag_to("h1", 600., 2., Modifiers::empty());
    assert!(c.state.windows.expanded());
    c.drag("h1", 40., 60.);
    assert!(!c.state.windows.expanded());
    assert!(c.rect("folio-window").y > 50.);
}

#[test]
fn switcher_defers_focus_honours_mru_and_restores_minimized_windows() {
    let mut c = pair(1600, 880);
    c.state.windows.launch(["Terminal".into()], true);
    c.update();
    c.dom.resolve_at_time_origin();
    c.tab(false);
    assert_eq!(c.state.windows.guest(), Some(FIRST));
    assert!(c.rect(".chooser").width > 250.);
    assert!(
        c.dom
            .query_selector(".choice.selected[data-switch='1']")
            .unwrap()
            .is_some()
    );
    c.tab(false);
    c.alt_up();
    assert_eq!(
        c.state.windows.active(),
        Some(Content::Window(App::Files(2)))
    );
    c.tab(false);
    c.alt_up();
    assert_eq!(c.state.windows.guest(), Some(FIRST));
    c.tab(true);
    c.alt_up();
    assert_eq!(c.state.windows.active(), Some(Content::Window(App::FILES)));
    c.click("#window-files [data-action=minimize]");
    assert_eq!(c.state.windows.guest(), Some(FIRST));
    c.tab(false);
    c.alt_up();
    assert_eq!(c.state.windows.active(), Some(Content::Window(App::FILES)));
    assert!(c.rect("#window-files").width > 0.);
}

#[test]
fn switcher_excludes_closed_windows_and_does_not_dismiss_dialogs() {
    let mut c = pair(1600, 880);
    c.tab(false);
    c.key_event(Code::Escape, Modifiers::empty(), true);
    c.alt_up();
    assert_eq!(c.state.target(), App::FILES);
    c.tab(false);
    c.send(UiEventData::WindowBlur);
    assert!(c.switcher.is_none());
    c.send(UiEventData::WindowFocus);
    c.key_event(Code::Backquote, Modifiers::CONTROL, true);
    c.key_event(Code::ControlLeft, Modifiers::empty(), false);
    assert_eq!(c.state.target(), App::Files(2));
    c.click(".ask");
    c.tab(false);
    assert!(c.switcher.is_none());
    assert!(c.state.dialog.is_some());
    c.click("[data-action=cancel]");
    c.click("#window-files-2 [data-action=close]");
    c.tab(false);
    assert!(c.switcher.is_none());
    assert_eq!(c.state.target(), App::FILES);
}

#[test]
fn persisted_snap_uses_new_screen_and_an_interrupted_drag_never_replaces_it() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("session.json");
    let mut c = pair(1600, 880);
    c.layout = Some(LayoutSession::open(path.clone(), &[], true, false)?);
    c.drag_to("#window-files-2 h1", 1599., 400., Modifiers::empty());
    c.layout.as_ref().unwrap().flush()?;
    let saved = std::fs::read(&path)?;
    c.begin_drag("#window-files-2 h1");
    c.send(UiEventData::PointerMove(Client::pointer(
        500.,
        140.,
        MouseEventButton::Main,
    )));
    c.layout.as_ref().unwrap().flush()?;
    assert_eq!(std::fs::read(&path)?, saved);
    c.key_event(Code::Escape, Modifiers::empty(), true);
    c.layout.as_ref().unwrap().flush()?;
    assert_eq!(std::fs::read(&path)?, saved);
    let mut next = pair(1320, 820);
    let layout = LayoutSession::open(path.clone(), &[], false, false)?;
    layout.restore(&mut next.state.windows);
    next.update();
    next.dom.resolve_at_time_origin();
    let r = next.rect("#window-files-2");
    assert_eq!(r.x + r.width, 1310.);
    assert_eq!(r.width, 644.);
    assert_eq!(
        next.state.windows.active(),
        Some(Content::Window(App::Files(2)))
    );
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal and weston-image on PATH"]
fn embedded_switching_releases_the_old_seat_and_snaps_the_new_client() -> Result<()> {
    use std::time::{Duration, Instant};
    let mut c = client(1600, 880);
    c.state
        .windows
        .launch(["Weston Image".into(), "Weston Terminal".into()], false);
    c.update();
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/launch/Coast.jpg");
    c.embed_ready(&[
        &["weston-image".into(), path.into_os_string()],
        &["weston-terminal".into(), "--shell=/bin/cat".into()],
    ])?;
    c.dom.resolve_at_time_origin();
    let second = WindowId::first(1);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(second));
    c.click(".ask");
    assert!(c.session.as_ref().unwrap().focused.is_none());
    assert_eq!(c.state.windows.guest(), Some(second));
    c.click("[data-action=cancel]");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(second));
    c.send(UiEventData::WindowBlur);
    assert!(c.session.as_ref().unwrap().focused.is_none());
    c.send(UiEventData::WindowFocus);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(second));
    c.key_event(Code::AltLeft, Modifiers::ALT, true);
    c.tab(false);
    assert!(c.session.as_ref().unwrap().focused.is_none());
    c.alt_up();
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.drag_to("#window-native-0-0 h1", 2., 240., Modifiers::empty());
    c.tab(false);
    c.alt_up();
    assert_eq!(c.session.as_ref().unwrap().focused, Some(second));
    c.drag_to("#window-native-1-0 h1", 1598., 240., Modifiers::empty());
    let end = Instant::now() + Duration::from_secs(8);
    let bounds = c.rect("#wayland-1-0");
    while c.session.as_ref().unwrap().dimensions(second)
        != Some((bounds.width as i32, bounds.height as i32))
    {
        assert!(
            Instant::now() < end,
            "Terminal didn't receive the snapped size"
        );
        std::thread::sleep(Duration::from_millis(10));
        c.read_guest();
    }
    c.tab(false);
    c.key_event(Code::Escape, Modifiers::ALT, true);
    c.alt_up();
    assert_eq!(c.session.as_ref().unwrap().focused, Some(second));
    Ok(())
}

#[test]
fn snapped_frames_match_a_fresh_render_of_the_saved_workspace() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("split.json");
    let mut c = pair(1600, 880);
    c.layout = Some(LayoutSession::open(path.clone(), &[], true, false)?);
    c.drag_to("#window-files h1", 2., 230., Modifiers::empty());
    c.drag_to("#window-files-2 h1", 1598., 270., Modifiers::empty());
    c.layout.as_ref().unwrap().flush()?;
    let pixels = render(&mut c.dom, 1600, 880);

    let mut next = pair(1600, 880);
    let file = LayoutSession::open(path, &[], false, false)?;
    file.restore(&mut next.state.windows);
    let html = view::page(&next.state);
    let restored = render(&mut parse(&html, 1600, 880), 1600, 880);
    assert!(pixels == restored, "Reload changed the visible desktop");
    Ok(())
}

#[test]
fn alt_tab_routes_text_to_the_current_window_only() {
    let mut c = pair(1600, 880);
    c.state
        .install(App::Files(2), crate::state::SEARCH.into())
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#window-files-2 h1");
    c.click("#files-2-query");
    c.send(UiEventData::Paste("before".into()));
    c.tab(false);
    c.alt_up();
    assert_eq!(c.state.windows.active(), Some(Content::Window(App::FILES)));
    let key = BlitzKeyEvent {
        key: Key::Character("x".into()),
        code: Code::KeyX,
        location: Location::Standard,
        is_auto_repeating: false,
        is_composing: false,
        state: KeyState::Pressed,
        modifiers: Modifiers::empty(),
        text: Some("x".into()),
    };
    c.send(UiEventData::KeyDown(key));
    c.send(UiEventData::Paste("AFTER".into()));
    c.enter();
    assert!(c.state.browser(App::Files(2)).files.query().is_empty());
    assert_eq!(c.state.windows.active(), Some(Content::Window(App::FILES)));
    let draft = c.state.panels.get(App::Files(2)).unwrap().draft.as_deref();
    assert_eq!(
        draft,
        Some("before"),
        "The first window is active but the second received the input"
    );
}

#[test]
fn cancel_ask_preserves_native_window_set_and_focus() {
    let mut c = client(1600, 880);
    c.state.windows.launch(["Terminal".into()], false);
    c.update();
    c.dom.resolve_at_time_origin();
    let shown = c.state.windows.shown();
    c.click(".ask");
    c.click("[data-action=cancel]");
    assert_eq!(c.state.windows.shown(), shown);
    assert_eq!(c.state.windows.guest(), Some(FIRST));
}

#[test]
fn maximization_survives_switching_away_and_back() {
    let mut c = pair(1600, 880);
    c.click("#window-files [data-action=maximize]");
    assert!(c.state.windows.expanded());
    for _ in 0..2 {
        c.tab(false);
        c.alt_up();
    }
    assert_eq!(c.state.windows.active(), Some(Content::Window(App::FILES)));
    assert!(c.state.windows.expanded());
}

#[test]
fn both_snapped_windows_are_visible_when_they_fit() {
    let mut c = pair(1600, 880);
    c.drag_to("#window-files h1", 2., 230., Modifiers::empty());
    c.drag_to("#window-files-2 h1", 1598., 270., Modifiers::empty());
    c.dom
        .set_viewport(Viewport::new(1160, 800, 1., ColorScheme::Light));
    c.resize_desktop();
    c.dom.resolve_at_time_origin();
    for selector in ["#window-files", "#window-files-2"] {
        assert_eq!(c.rect(selector).width, 564., "{selector} disappeared");
    }
}

#[test]
fn editor_ownership_survives_blur_modal_and_switcher_cancellation() {
    let mut c = pair(1600, 880);
    c.state
        .install(App::Files(2), crate::state::SEARCH.into())
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-2-query");
    c.send(UiEventData::Paste("Coast".into()));
    c.send(UiEventData::WindowBlur);
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Unfocused);
    c.send(UiEventData::Paste("ignored".into()));
    c.enter();
    c.send(UiEventData::WindowFocus);
    assert_eq!(
        c.dom.get_focussed_node_id(),
        c.dom.get_element_by_id("files-2-query")
    );
    c.tab(false);
    c.send(UiEventData::Paste("ignored".into()));
    c.key_event(Code::Escape, Modifiers::empty(), true);
    c.alt_up();
    c.click(".ask");
    c.send(UiEventData::Paste("ignored".into()));
    c.key_event(Code::Tab, Modifiers::SHIFT, true);
    c.click("[data-action=cancel]");
    assert_eq!(
        c.dom.get_focussed_node_id(),
        c.dom.get_element_by_id("files-2-query")
    );
    assert_eq!(
        c.state.panels.get(App::Files(2)).unwrap().draft.as_deref(),
        Some("Coast")
    );
    assert!(c.state.browser(App::Files(2)).files.query().is_empty());
    c.enter();
    assert_eq!(c.state.browser(App::Files(2)).files.query(), "Coast");
}

#[test]
fn a_modal_returns_to_the_surviving_window_when_its_owner_exits() {
    let mut c = client(1600, 880);
    c.state.windows.launch(["Terminal".into()], true);
    c.update();
    c.dom.resolve_at_time_origin();
    c.click(".ask");
    c.state.guest_exited(FIRST);
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Dialog);
    c.click("[data-action=cancel]");
    let files = c.state.windows.lookup(Content::Window(App::FILES)).unwrap();
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Window(files));
}

#[test]
fn shell_and_blitz_agree_at_the_phone_and_snap_boundaries() {
    let mut c = pair(1600, 880);
    c.drag_to("#window-files h1", 2., 230., Modifiers::empty());
    c.drag_to("#window-files-2 h1", 1598., 270., Modifiers::empty());
    for (width, scale) in [
        (1181, 1.),
        (1180, 1.),
        (1111, 1.),
        (721, 1.),
        (720, 1.),
        (1390, 1.25),
        (1600, 1.),
    ] {
        let height = (800. * scale) as u32;
        c.dom
            .set_viewport(Viewport::new(width, height, scale, ColorScheme::Light));
        c.resize_desktop();
        c.dom.resolve_at_time_origin();
        let windows = &c.state.windows;
        let expected = if width as f32 / scale < 1112. { 1 } else { 2 };
        assert_eq!(windows.shell.shown().len(), expected);
        for id in windows.shell.recent() {
            let name = windows.content(id).element();
            let Some(frame) = windows.shell.frame(id) else {
                assert!(c.dom.get_element_by_id(&name).is_none());
                assert!(!windows.shell.minimized(id));
                continue;
            };
            let rect = c.rect(&format!("#{name}"));
            let bounds = frame.bounds;
            assert_eq!(
                (rect.x, rect.y, rect.width, rect.height),
                (
                    bounds.x as f64,
                    bounds.y as f64,
                    bounds.width as f64,
                    bounds.height as f64
                ),
                "{width} at {scale}x"
            );
            assert!(rect.y + rect.height < c.rect("#dock nav").y);
        }
    }
}

#[test]
fn rendering_resize_and_tentative_switches_do_not_publish_layouts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("state.json");
    let mut c = pair(1600, 880);
    c.layout = Some(LayoutSession::open(path.clone(), &[], true, false)?);
    c.update();
    c.dom
        .set_viewport(Viewport::new(1440, 860, 1., ColorScheme::Light));
    c.resize_desktop();
    c.dom.resolve_at_time_origin();
    c.tab(false);
    c.key_event(Code::Escape, Modifiers::ALT, true);
    c.alt_up();
    c.layout.as_ref().unwrap().flush()?;
    assert!(!path.exists());
    c.tab(false);
    c.alt_up();
    c.layout.as_ref().unwrap().flush()?;
    let mut next = pair(1440, 860);
    LayoutSession::open(path, &[], false, false)?.restore(&mut next.state.windows);
    assert_eq!(
        next.state.windows.active(),
        Some(Content::Window(App::Files(2)))
    );
    Ok(())
}

#[test]
fn a_sibling_arriving_during_a_cancelled_drag_is_saved_without_the_preview() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("guest.json");
    let terminal: &[OsString] = &["terminal".into()];
    let mut c = client(1600, 880);
    c.state.windows.launch(["Terminal".into()], true);
    c.layout = Some(LayoutSession::open(path.clone(), &[terminal], true, false)?);
    c.update();
    c.dom.resolve_at_time_origin();
    c.begin_drag("#window-files h1");
    c.send(UiEventData::PointerMove(Client::pointer(
        2.,
        300.,
        MouseEventButton::Main,
    )));
    assert!(c.state.windows.shell.floating());
    let late = WindowId {
        client: 0,
        number: 1,
    };
    c.state.windows.open(late, "Extra".into(), false);
    c.commit_layout();
    c.layout.as_ref().unwrap().flush()?;
    assert!(!path.exists());
    c.key_event(Code::Escape, Modifiers::empty(), true);
    drop(c);

    let mut next = client(1600, 880);
    next.state.windows.launch(["Terminal".into()], true);
    let store = LayoutSession::open(path, &[terminal], false, false)?;
    store.restore(&mut next.state.windows);
    next.state.windows.open(late, "Extra".into(), false);
    store.place(&mut next.state.windows, Content::Window(App::Guest(late)));
    assert!(!next.state.windows.shell.floating());
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal on PATH"]
fn embedded_terminals_reopen_where_they_were() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("terminals.json");
    let open = || -> Result<Client> {
        let mut c = client(1600, 880);
        c.state.windows.launch(["One".into(), "Two".into()], false);
        let command: &[OsString] = &["weston-terminal".into(), "--shell=/bin/cat".into()];
        let clients = [command, command];
        let layout = LayoutSession::open(path.clone(), &clients, true, false)?;
        layout.restore(&mut c.state.windows);
        c.layout = Some(layout);
        c.update();
        c.embed_ready(&clients)?;
        c.dom.resolve_at_time_origin();
        Ok(c)
    };
    let mut first = open()?;
    first.drag_to("#window-native-1-0 h1", 1598., 300., Modifiers::empty());
    first.drag_to("#window-native-0-0 h1", 2., 300., Modifiers::empty());
    drop(first);
    let next = open()?;
    assert_eq!(
        next.session.as_ref().unwrap().focused,
        Some(WindowId::first(0))
    );
    assert_eq!(next.rect("#window-native-0-0").x, 10.);
    assert_eq!(next.rect("#window-native-1-0").x, 806.);
    Ok(())
}

#[test]
fn popup_tracks_its_owner_and_detached_controls_return_intact() -> Result<()> {
    let mut c = client(1440, 880);
    c.state.install(App::FILES, crate::state::SEARCH.into())?;
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-query");
    c.send(UiEventData::Paste("Fern".into()));
    c.click("[data-action=popup]");
    let popup = c.rect(".popup");
    let owner = c.rect("#window-files");
    assert!(popup.x > owner.x + owner.width / 2.);
    c.click("[data-action=corner]");
    assert!(c.rect(".popup").y > popup.y);
    c.click("[data-action=detach]");
    assert_eq!(c.state.windows.active(), Some(Content::Tool(App::FILES)));
    c.click("#tool-files [data-action=filter]");
    assert_eq!(c.state.browser(App::FILES).files.query(), "Fern");
    c.click("#window-files [data-action=list]");
    assert_eq!(c.state.windows.active(), Some(Content::Window(App::FILES)));
    c.click("[data-panel][data-action='show:files']");
    c.click("#tool-files [data-action=minimize]");
    c.click("[data-panel][data-action='show:files']");
    c.click("#tool-files [data-action=popup]");
    assert!(c.dom.get_element_by_id("tool-files").is_none());
    assert!(c.state.panels.popup(App::FILES));
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert!(c.state.panels.get(App::FILES).is_none());
    assert_eq!(c.state.browser(App::FILES).files.query(), "Fern");
    Ok(())
}

#[test]
fn popup_moves_and_resizes_with_its_own_frame() -> Result<()> {
    let mut c = client(1440, 880);
    c.state.install(App::FILES, crate::state::TICKETS.into())?;
    c.state
        .place_panel(App::FILES, crate::state::Presentation::Popup)?;
    c.update();
    c.dom.resolve_at_time_origin();
    let frame = c.rect("#window-files");
    let client_top = c.rect("#window-files header").height + frame.y;
    let popup = c.rect(".popup");
    c.drag("#window-files h1", 45., 22.);
    let moved = c.rect("#window-files");
    let new = c.rect(".popup");
    assert!((new.x - popup.x - (moved.x - frame.x)).abs() < 2.);
    // Floating frames use a more compact title bar. The top anchor follows the content.
    let moved_top = c.rect("#window-files header").height + moved.y;
    assert!((new.y - popup.y - (moved_top - client_top)).abs() < 2.);
    c.drag("#window-files [data-edge=e]", -90., 0.);
    let resized = c.rect("#window-files");
    assert!((c.rect(".popup").x - new.x - (resized.width - moved.width)).abs() < 2.);
    c.click("[data-action=inline]");
    assert!(
        c.dom
            .query_selector(".surface-body .panel")
            .unwrap()
            .is_some()
    );
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal on PATH"]
fn embedded_popup_uses_blitz_then_returns_keyboard_to_the_same_guest() -> Result<()> {
    let mut c = client(1280, 800);
    c.state.windows.launch(["Terminal".into()], false);
    c.update();
    c.embed_ready(&[&["weston-terminal".into(), "--shell=/bin/cat".into()]])?;
    c.read_guest();
    c.dom.resolve_at_time_origin();
    let owner = App::Guest(FIRST);
    let node = c.dom.get_element_by_id("wayland-0-0").unwrap();
    let before = c.rect("#wayland-0-0");
    assert!(c.state.install(owner, crate::state::SEARCH.into()).is_err());
    c.click(".ask");
    c.click("[data-action=tickets]");
    assert!(c.state.panels.popup(owner));
    assert_eq!(c.session.as_ref().unwrap().focused, None);
    let after = c.rect("#wayland-0-0");
    assert_eq!((before.width, before.height), (after.width, after.height));
    c.click("[data-action='increase:price']");
    assert_eq!(
        c.state.panels.get(owner).unwrap().values.get("price"),
        Some(60)
    );
    c.key_event(Code::Tab, Modifiers::empty(), true);
    assert!(c.within(c.dom.get_focussed_node_id().unwrap(), "panel-guest-0-0"));
    c.click("#wayland-0-0");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.click("[data-action='decrease:price']");
    assert_eq!(c.session.as_ref().unwrap().focused, None);
    assert_eq!(
        c.state.panels.get(owner).unwrap().values.get("price"),
        Some(55)
    );
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    assert_eq!(c.dom.get_element_by_id("wayland-0-0"), Some(node));
    assert!(c.state.panels.get(owner).is_none());
    Ok(())
}

#[test]
fn standalone_calculator_has_no_implicit_provider_or_parent() -> Result<()> {
    let mut c = client(1280, 800);
    c.state.windows.launch([], false);
    c.state.install(App::Local, crate::state::TICKETS.into())?;
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.state.windows.shown(), [Content::Tool(App::Local)]);
    c.click("[data-action='increase:guests']");
    assert_eq!(
        c.state.panels.get(App::Local).unwrap().values.get("guests"),
        Some(390)
    );
    assert!(
        c.state
            .install(App::Local, crate::state::IMAGES.into())
            .is_err()
    );
    c.click("[data-action=dismiss]");
    assert!(c.state.windows.shown().is_empty());
    c.click("[data-action='show:files']");
    assert_eq!(c.state.windows.shown(), [Content::Window(App::FILES)]);
    Ok(())
}

#[test]
fn waiting_guest_keeps_the_dock_and_its_local_popup_keyboard_accessible() -> Result<()> {
    let mut c = client(390, 844);
    c.state.windows.launch(["Editor".into()], false);
    c.state.windows.sync_navigation(|_| false);
    c.update();
    c.dom.resolve_at_time_origin();
    let key = c.state.windows.shell.active().unwrap();
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Desktop);
    c.key_event(Code::Tab, Modifiers::empty(), true);
    assert!(c.within(c.dom.get_focussed_node_id().unwrap(), "dock"));

    c.state
        .install(App::Guest(FIRST), crate::state::TICKETS.into())?;
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Window(key));
    c.key_event(Code::Tab, Modifiers::empty(), true);
    assert!(c.within(c.dom.get_focussed_node_id().unwrap(), "panel-guest-0-0"));
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Desktop);

    c.state.windows.sync_navigation(|_| true);
    c.update();
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Window(key));
    Ok(())
}
