use super::*;
use crate::windows::Area;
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
            Code::PageUp => Key::Named(NamedKey::PageUp),
            Code::PageDown => Key::Named(NamedKey::PageDown),
            Code::Tab => Key::Named(NamedKey::Tab),
            Code::Enter => Key::Named(NamedKey::Enter),
            Code::Escape => Key::Named(NamedKey::Escape),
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
    let mut c = client(Mode::Both, 1600, 880);
    let before = c.rect("#window-calendar");
    c.begin_drag("#window-calendar h1");
    let mut p = Client::pointer(4., 370., MouseEventButton::Main);
    p.buttons = MouseEventButtons::Primary;
    c.send(UiEventData::PointerMove(p.clone()));
    let preview = c.rect("#snap-preview");
    assert_eq!(preview.width, 784.);
    assert_eq!(c.rect("#window-calendar").width, before.width.round());
    p.buttons = MouseEventButtons::None;
    c.send(UiEventData::PointerUp(p));
    assert_eq!(c.rect("#snap-preview").width, 0.);
    let left = c.rect("#window-calendar");
    assert_eq!(
        (left.x, left.y, left.width, left.height),
        (preview.x, preview.y, preview.width, preview.height)
    );
    c.drag_to("#window-files h1", 1597., 300., Modifiers::empty());
    let right = c.rect("#window-files");
    assert_eq!(right.x - left.x - left.width, 12.);
    assert_eq!(right.width, left.width);
    assert!(right.y + right.height < c.rect("#dock nav").y);
    c.drag("#window-calendar h1", 160., 80.);
    let detached = c.rect("#window-calendar");
    assert_eq!(detached.width, before.width.round());
    assert_eq!(detached.height, before.height.round());
}

#[test]
fn corners_scale_with_the_viewport_and_shift_bypasses_snapping() {
    let mut c = client(Mode::Calendar, 1440, 860);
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
    let mut c = client(Mode::Both, 1600, 880);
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
    assert_eq!(c.state.windows.active(), Some(Content::Builtin(App::Files)));
    c.tab(false);
    c.alt_up();
    assert_eq!(c.state.windows.guest(), Some(FIRST));
    c.tab(true);
    c.alt_up();
    assert_eq!(
        c.state.windows.active(),
        Some(Content::Builtin(App::Calendar))
    );
    c.click("#window-calendar [data-action=minimize]");
    assert_eq!(c.state.windows.guest(), Some(FIRST));
    c.tab(false);
    c.alt_up();
    assert_eq!(
        c.state.windows.active(),
        Some(Content::Builtin(App::Calendar))
    );
    assert!(c.rect("#window-calendar").width > 0.);
}

#[test]
fn switcher_excludes_closed_windows_and_does_not_dismiss_dialogs() {
    let mut c = client(Mode::Both, 1600, 880);
    c.tab(false);
    c.key_event(Code::Escape, Modifiers::empty(), true);
    c.alt_up();
    assert_eq!(c.state.context, App::Calendar);
    c.tab(false);
    c.send(UiEventData::WindowBlur);
    assert!(c.switcher.is_none());
    c.send(UiEventData::WindowFocus);
    c.key_event(Code::Backquote, Modifiers::CONTROL, true);
    c.key_event(Code::ControlLeft, Modifiers::empty(), false);
    assert_eq!(c.state.context, App::Files);
    c.click(".ask");
    c.tab(false);
    assert!(c.switcher.is_none());
    assert!(c.state.dialog.is_some());
    c.click("[data-action=cancel]");
    c.click("#window-files [data-action=close]");
    c.tab(false);
    assert!(c.switcher.is_none());
    assert_eq!(c.state.context, App::Calendar);
}

#[test]
fn window_close_commits_only_after_approval_and_survives_resize() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("layout.json");
    let mut c = client(Mode::Files, 1280, 800);
    let app = App::Files;
    let original = c.state.windows.lookup(app.owner()).unwrap();
    c.state.install(app, crate::state::SEARCH.into())?;
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-query");
    c.send(UiEventData::Paste("Portland".into()));
    let editor = c.dom.get_element_by_id("files-query").unwrap();
    c.layout = Some(LayoutSession::open(
        path.clone(),
        Default::default(),
        true,
        false,
    )?);
    c.click("#window-files [data-action=close]");
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert!(c.state.dialog.is_none());
    assert_eq!(c.dom.get_focussed_node_id(), Some(editor));
    assert_eq!(
        c.state.layer(app).unwrap().draft.as_deref(),
        Some("Portland")
    );
    c.click("#window-files [data-action=close]");
    for (w, h) in [(1280, 800), (390, 844)] {
        c.dom
            .set_viewport(Viewport::new(w, h, 1., ColorScheme::Light));
        c.resize_desktop();
        let pixels = render(&mut c.dom, w, h);
        let mut fresh = parse(&view::page(&c.state), w, h);
        assert!(pixels == render(&mut fresh, w, h));
        let confirm = c.rect(".replace-actions [data-action=confirm-panel]");
        assert!(confirm.x >= 0. && confirm.x + confirm.width <= w as f64);
        assert!(confirm.y > 0. && confirm.y + confirm.height <= h as f64);
        assert_eq!(c.state.windows.lookup(app.owner()), Some(original));
    }
    c.layout.as_ref().unwrap().flush()?;
    assert!(!path.exists());
    c.click(".replace-actions [data-action=confirm-panel]");
    assert!(c.state.windows.active().is_none() && c.state.browsers.is_empty());
    c.layout.as_ref().unwrap().flush()?;
    let mut restored = crate::windows::WindowBindings::new(Mode::Both, App::Calendar);
    LayoutSession::open(path.clone(), Default::default(), false, false)?
        .restore(&mut restored, Area::new(1280, 800));
    assert!(restored.lookup(app.owner()).is_none());
    assert!(!std::fs::read_to_string(path)?.contains("Portland"));
    c.click("[data-action='show:files']");
    assert_ne!(c.state.windows.lookup(app.owner()).unwrap(), original);
    assert!(c.state.layer(app).is_none() && c.state.browser(app).files.query().is_empty());
    Ok(())
}

#[test]
fn persisted_snap_uses_new_screen_and_an_interrupted_drag_never_replaces_it() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("session.json");
    let mut c = client(Mode::Both, 1600, 880);
    c.layout = Some(LayoutSession::open(
        path.clone(),
        Default::default(),
        true,
        false,
    )?);
    c.drag_to("#window-files h1", 1599., 400., Modifiers::empty());
    c.layout.as_ref().unwrap().flush()?;
    let saved = std::fs::read(&path)?;
    c.begin_drag("#window-files h1");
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
    let mut next = client(Mode::Both, 1320, 820);
    let mut layout = LayoutSession::open(path.clone(), Default::default(), false, false)?;
    layout.restore(&mut next.state.windows, Area::new(1320, 820));
    next.update();
    next.dom.resolve_at_time_origin();
    let r = next.rect("#window-files");
    assert_eq!(r.x + r.width, 1310.);
    assert_eq!(r.width, 644.);
    assert_eq!(
        next.state.windows.active(),
        Some(Content::Builtin(App::Files))
    );
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal and weston-image on PATH"]
fn embedded_switching_releases_the_old_seat_and_snaps_the_new_client() -> Result<()> {
    use std::time::{Duration, Instant};
    let mut c = client(Mode::Calendar, 1600, 880);
    c.state
        .windows
        .launch(["Weston Image".into(), "Weston Terminal".into()], false);
    c.update();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../files/assets/Coast.jpg");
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
    let mut c = client(Mode::Both, 1600, 880);
    c.layout = Some(LayoutSession::open(
        path.clone(),
        Default::default(),
        true,
        false,
    )?);
    c.drag_to("#window-calendar h1", 2., 230., Modifiers::empty());
    c.drag_to("#window-files h1", 1598., 270., Modifiers::empty());
    c.layout.as_ref().unwrap().flush()?;
    let pixels = render(&mut c.dom, 1600, 880);

    let mut next = client(Mode::Both, 1600, 880);
    let mut file = LayoutSession::open(path, Default::default(), false, false)?;
    file.restore(&mut next.state.windows, Area::new(1600, 880));
    next.state.context = App::Files;
    let html = view::page(&next.state);
    let restored = render(&mut parse(&html, 1600, 880), 1600, 880);
    assert!(pixels == restored, "Reload changed the visible desktop");
    Ok(())
}

#[test]
fn alt_tab_routes_text_to_the_current_window_only() {
    let mut c = client(Mode::Both, 1600, 880);
    c.state
        .install(App::Files, crate::state::SEARCH.into())
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#window-files h1");
    c.click("#files-query");
    c.send(UiEventData::Paste("before".into()));
    c.tab(false);
    c.alt_up();
    assert_eq!(
        c.state.windows.active(),
        Some(Content::Builtin(App::Calendar))
    );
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
    assert!(c.state.browser(App::Files).files.query().is_empty());
    assert_eq!(
        c.state.windows.active(),
        Some(Content::Builtin(App::Calendar))
    );
    let draft = c.state.layer(App::Files).unwrap().draft.as_deref();
    assert_eq!(
        draft,
        Some("before"),
        "Calendar is active but Files received the input"
    );
}

#[test]
fn cancel_ask_preserves_native_window_set_and_focus() {
    let mut c = client(Mode::Calendar, 1600, 880);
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
    let mut c = client(Mode::Both, 1600, 880);
    c.click("#window-calendar [data-action=maximize]");
    assert!(c.state.windows.expanded());
    for _ in 0..2 {
        c.tab(false);
        c.alt_up();
    }
    assert_eq!(
        c.state.windows.active(),
        Some(Content::Builtin(App::Calendar))
    );
    assert!(c.state.windows.expanded());
}

#[test]
fn both_snapped_windows_are_visible_when_they_fit() {
    let mut c = client(Mode::Both, 1600, 880);
    c.drag_to("#window-calendar h1", 2., 230., Modifiers::empty());
    c.drag_to("#window-files h1", 1598., 270., Modifiers::empty());
    c.dom
        .set_viewport(Viewport::new(1160, 800, 1., ColorScheme::Light));
    c.resize_desktop();
    c.dom.resolve_at_time_origin();
    for selector in ["#window-calendar", "#window-files"] {
        assert_eq!(c.rect(selector).width, 564., "{selector} disappeared");
    }
}

#[test]
fn editor_ownership_survives_blur_modal_and_switcher_cancellation() {
    let mut c = client(Mode::Both, 1600, 880);
    c.state
        .install(App::Files, crate::state::SEARCH.into())
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-query");
    c.send(UiEventData::Paste("Coast".into()));
    c.send(UiEventData::WindowBlur);
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Unfocused);
    c.send(UiEventData::Paste("ignored".into()));
    c.enter();
    c.send(UiEventData::WindowFocus);
    assert_eq!(
        c.dom.get_focussed_node_id(),
        c.dom.get_element_by_id("files-query")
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
        c.dom.get_element_by_id("files-query")
    );
    assert_eq!(
        c.state.layer(App::Files).unwrap().draft.as_deref(),
        Some("Coast")
    );
    assert!(c.state.browser(App::Files).files.query().is_empty());
    c.enter();
    assert_eq!(c.state.browser(App::Files).files.query(), "Coast");
}

#[test]
fn a_modal_returns_to_the_surviving_window_when_its_owner_exits() {
    let mut c = client(Mode::Calendar, 1600, 880);
    c.state.windows.launch(["Terminal".into()], true);
    c.update();
    c.dom.resolve_at_time_origin();
    c.click(".ask");
    c.state.guest_exited(FIRST);
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Dialog);
    c.click("[data-action=cancel]");
    let calendar = c
        .state
        .windows
        .lookup(Content::Builtin(App::Calendar))
        .unwrap();
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Window(calendar));
}

#[test]
fn shell_and_blitz_agree_at_the_phone_and_snap_boundaries() {
    let mut c = client(Mode::Both, 1600, 880);
    c.drag_to("#window-calendar h1", 2., 230., Modifiers::empty());
    c.drag_to("#window-files h1", 1598., 270., Modifiers::empty());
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
    let mut c = client(Mode::Both, 1600, 880);
    c.layout = Some(LayoutSession::open(
        path.clone(),
        Default::default(),
        true,
        false,
    )?);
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
    let mut next = client(Mode::Both, 1440, 860);
    LayoutSession::open(path, Default::default(), false, false)?
        .restore(&mut next.state.windows, Area::new(1440, 860));
    assert_eq!(
        next.state.windows.active(),
        Some(Content::Builtin(App::Files))
    );
    Ok(())
}

#[test]
fn a_sibling_arriving_during_a_cancelled_drag_is_saved_without_the_preview() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("guest.json");
    let launches = || crate::windows::Launches::new(&[&["terminal".into()]], &[]);
    let mut c = client(Mode::Calendar, 1600, 880);
    c.state.windows.launch(["Terminal".into()], true);
    c.layout = Some(LayoutSession::open(path.clone(), launches()?, true, false)?);
    c.update();
    c.dom.resolve_at_time_origin();
    c.begin_drag("#window-calendar h1");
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

    let mut next = client(Mode::Calendar, 1600, 880);
    next.state.windows.launch(["Terminal".into()], true);
    let mut store = LayoutSession::open(path, launches()?, false, false)?;
    store.restore(&mut next.state.windows, Area::new(1600, 880));
    next.state.windows.open(late, "Extra".into(), false);
    assert!(store.restore_arrival(&mut next.state.windows, Content::Native(late)));
    assert!(!next.state.windows.shell.floating());
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal on PATH"]
fn embedded_named_terminals_reopen_in_reverse_launch_order() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("terminals.json");
    let open = |labels: [&str; 2]| -> Result<Client> {
        let mut c = client(Mode::Calendar, 1600, 880);
        c.state.windows.launch(labels.map(String::from), false);
        let command: &[OsString] = &["weston-terminal".into(), "--shell=/bin/cat".into()];
        let clients = [command, command];
        let keys = crate::windows::Launches::new(&clients, &labels.map(String::from))?;
        let mut layout = LayoutSession::open(path.clone(), keys, true, false)?;
        layout.restore(&mut c.state.windows, Area::new(1600, 880));
        c.layout = Some(layout);
        c.update();
        c.embed_ready(&clients)?;
        c.dom.resolve_at_time_origin();
        Ok(c)
    };
    let mut first = open(["work", "notes"])?;
    first.drag_to("#window-native-1-0 h1", 1598., 300., Modifiers::empty());
    first.drag_to("#window-native-0-0 h1", 2., 300., Modifiers::empty());
    drop(first);
    let next = open(["notes", "work"])?;
    assert_eq!(
        next.session.as_ref().unwrap().focused,
        Some(WindowId::first(1))
    );
    assert_eq!(next.rect("#window-native-1-0").x, 10.);
    assert_eq!(next.rect("#window-native-0-0").x, 806.);
    Ok(())
}

#[test]
fn popup_tracks_its_owner_and_detached_controls_return_intact() -> Result<()> {
    let mut c = client(Mode::Files, 1440, 880);
    c.state.install(App::Files, crate::state::SEARCH.into())?;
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
    assert_eq!(c.state.windows.active(), Some(Content::Tool(App::Files)));
    c.click("#tool-files [data-action=filter]");
    assert_eq!(c.state.browser(App::Files).files.query(), "Fern");
    c.click("#window-files [data-action=list]");
    assert_eq!(c.state.windows.active(), Some(Content::Builtin(App::Files)));
    c.click("[data-action=tool-show]");
    c.click("[data-action=tool-hide]");
    c.click("[data-action=tool-show]");
    c.click("#tool-files [data-action=popup]");
    assert!(c.dom.get_element_by_id("tool-files").is_none());
    assert!(c.state.popup(App::Files));
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert!(c.state.layer(App::Files).is_none());
    assert_eq!(c.state.browser(App::Files).files.query(), "Fern");
    Ok(())
}

#[test]
fn popup_moves_and_resizes_with_its_own_frame() -> Result<()> {
    let mut c = client(Mode::Calendar, 1440, 880);
    c.state
        .install(App::Calendar, crate::state::TICKETS.into())?;
    c.state
        .place_panel(App::Calendar, crate::state::Presentation::Popup)?;
    c.update();
    c.dom.resolve_at_time_origin();
    let frame = c.rect("#window-calendar");
    let client_top = c.rect("#window-calendar header").height + frame.y;
    let popup = c.rect(".popup");
    c.drag("#window-calendar h1", 45., 22.);
    let moved = c.rect("#window-calendar");
    let new = c.rect(".popup");
    assert!((new.x - popup.x - (moved.x - frame.x)).abs() < 2.);
    // Floating frames use a more compact title bar. The top anchor follows the content.
    let moved_top = c.rect("#window-calendar header").height + moved.y;
    assert!((new.y - popup.y - (moved_top - client_top)).abs() < 2.);
    c.drag("#window-calendar [data-edge=e]", -90., 0.);
    let resized = c.rect("#window-calendar");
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
    let mut c = client(Mode::Calendar, 1280, 800);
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
    assert!(c.state.popup(owner));
    assert_eq!(c.session.as_ref().unwrap().focused, None);
    let after = c.rect("#wayland-0-0");
    assert_eq!((before.width, before.height), (after.width, after.height));
    c.click("[data-action='increase:price']");
    assert_eq!(c.state.layer(owner).unwrap().values.get("price"), Some(60));
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert!(matches!(
        c.state.dialog,
        Some(crate::state::Dialog::PanelReview(_))
    ));
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert!(c.state.dialog.is_none() && c.state.popup(owner));
    assert_eq!(c.state.layer(owner).unwrap().values.get("price"), Some(60));
    c.key_event(Code::Tab, Modifiers::empty(), true);
    assert!(c.within(c.dom.get_focussed_node_id().unwrap(), "panel-guest-0-0"));
    c.click("#wayland-0-0");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.click("[data-action='decrease:price']");
    assert_eq!(c.session.as_ref().unwrap().focused, None);
    assert_eq!(c.state.layer(owner).unwrap().values.get("price"), Some(55));
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    assert_eq!(c.dom.get_element_by_id("wayland-0-0"), Some(node));
    assert!(c.state.layer(owner).is_none());
    Ok(())
}

#[test]
fn waiting_guest_keeps_the_dock_and_its_local_popup_keyboard_accessible() -> Result<()> {
    let mut c = client(Mode::Calendar, 390, 844);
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

#[test]
fn standalone_calculator_has_no_implicit_provider_or_parent() -> Result<()> {
    let mut c = client(Mode::Both, 1280, 800);
    c.state.windows.launch([], false);
    c.state.context = App::Local;
    c.state.install(App::Local, crate::state::TICKETS.into())?;
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.state.windows.shown(), [Content::Tool(App::Local)]);
    c.click("[data-action='increase:guests']");
    assert_eq!(
        c.state.layer(App::Local).unwrap().values.get("guests"),
        Some(390)
    );
    assert!(
        c.state
            .install(App::Local, crate::state::AGENDA.into())
            .is_err()
    );
    c.click("#tool-local [aria-label='Close panel']");
    assert!(matches!(
        c.state.dialog,
        Some(crate::state::Dialog::PanelReview(_))
    ));
    assert_eq!(c.state.windows.shown(), [Content::Tool(App::Local)]);
    c.click("[data-action=confirm-panel]");
    assert!(c.state.windows.shown().is_empty());
    c.click("[data-action='show:calendar']");
    assert_eq!(c.state.windows.shown(), [Content::Builtin(App::Calendar)]);
    Ok(())
}

#[test]
fn model_review_keeps_keyboard_navigation_outside_a_long_proposal() -> Result<()> {
    let mut c = client(Mode::Calendar, 390, 844);
    let source = format!(
        r#"<aside aria-label="Event report">{}</aside>"#,
        r#"<output data-calc="events * 2">Potential seats</output>"#.repeat(16)
    );
    c.click(".ask");
    c.state
        .begin_generation("Add outputs")?
        .complete(Ok(source.clone()));
    assert!(c.state.poll());
    c.update();
    c.dom.resolve_at_time_origin();
    let toggle = |c: &Client| c.dom.get_element_by_id("review-toggle").unwrap();
    c.key_event(Code::Tab, Modifiers::empty(), true);
    assert_eq!(c.dom.get_focussed_node_id(), Some(toggle(&c)));
    for selector in [".modal pre", ".panel-preview"] {
        c.enter();
        assert!(c.rect(selector).height > 0.);
        let region = c
            .dom
            .query_selector(".modal .scroll-region")
            .unwrap()
            .unwrap();
        c.key_event(Code::PageDown, Modifiers::empty(), true);
        assert!(c.dom.get_node(region).unwrap().scroll_offset().y > 0.);
        c.key_event(Code::PageUp, Modifiers::empty(), true);
        assert_eq!(c.dom.get_node(region).unwrap().scroll_offset().y, 0.);
        assert_eq!(c.dom.get_focussed_node_id(), Some(toggle(&c)));
        let apply = c.rect("[data-action=accept]");
        assert!(apply.y + apply.height <= 844.);
    }
    c.key_event(Code::Tab, Modifiers::empty(), true);
    assert_eq!(
        c.dom.get_focussed_node_id(),
        c.dom.query_selector("[data-action=accept]").unwrap()
    );
    c.enter_key(true);
    assert!(matches!(
        c.state.dialog,
        Some(crate::state::Dialog::Review(_))
    ));
    c.enter();
    assert_eq!(c.state.layer(App::Calendar).unwrap().source, source);
    Ok(())
}
