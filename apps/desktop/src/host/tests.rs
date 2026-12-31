use super::*;
const FIRST: WindowId = WindowId::first(0);
use crate::{Mode, state::FOCUS};
use blitz_traits::events::*;
use folio_calendar::View;
use folio_files::storage::Source;
use keyboard_types::{Code, Location};

fn client(mode: Mode, w: u32, h: u32) -> Client {
    let d = Desktop::new(
        mode,
        "2026-05-13".parse().unwrap(),
        Source::Demo,
        None,
        false,
    )
    .unwrap();
    let mut client = Client::new(d, w, h);
    client.dom.resolve_at_time_origin();
    client
}
impl Client {
    fn rect(&self, selector: &str) -> blitz_dom::BoundingRect {
        let id = self
            .dom
            .query_selector(selector)
            .unwrap()
            .unwrap_or_else(|| panic!("Missing {selector}"));
        self.dom.get_client_bounding_rect(id).unwrap()
    }
    fn click(&mut self, selector: &str) {
        self.click_button(selector, MouseEventButton::Main)
    }
    fn tap(&mut self, selector: &str) {
        let r = self.rect(selector);
        assert!(
            r.width >= 44. && r.height >= 44.,
            "Small target {selector} {r:?}"
        );
        let mut p = self.pointer_at(selector, MouseEventButton::Main);
        p.id = BlitzPointerId::finger(1);
        p.buttons = MouseEventButtons::Primary;
        self.send(UiEventData::PointerMove(p.clone()));
        self.send(UiEventData::PointerDown(p.clone()));
        p.buttons = MouseEventButtons::None;
        self.send(UiEventData::PointerMove(p.clone()));
        self.send(UiEventData::PointerUp(p.clone()));
        self.send(UiEventData::PointerLeave(p));
    }
    fn pointer_at(&self, selector: &str, button: MouseEventButton) -> BlitzPointerEvent {
        let r = self.rect(selector);
        assert!(r.width > 0. && r.height > 0., "No bounds for {selector}");
        let (x, y) = ((r.x + r.width / 2.) as f32, (r.y + r.height / 2.) as f32);
        Self::pointer(x, y, button)
    }
    fn press_control(&mut self, selector: &str, button: MouseEventButton) -> BlitzPointerEvent {
        let mut e = self.pointer_at(selector, button);
        self.send(UiEventData::PointerMove(e.clone()));
        e.buttons = MouseEventButtons::Primary;
        self.send(UiEventData::PointerDown(e.clone()));
        e.buttons = MouseEventButtons::None;
        e
    }
    fn click_button(&mut self, selector: &str, button: MouseEventButton) {
        let release = self.press_control(selector, button);
        self.send(UiEventData::PointerUp(release));
    }
    fn pointer(x: f32, y: f32, button: MouseEventButton) -> BlitzPointerEvent {
        BlitzPointerEvent {
            id: BlitzPointerId::MOUSE,
            is_primary: true,
            coords: PointerCoords {
                client_x: x,
                client_y: y,
                page_x: x,
                page_y: y,
                screen_x: x,
                screen_y: y,
            },
            button,
            buttons: MouseEventButtons::None,
            mods: Default::default(),
            details: Default::default(),
            element: Point { x, y },
            active_pointers: Default::default(),
        }
    }
    fn begin_drag(&mut self, selector: &str) -> (f32, f32) {
        let r = self.rect(selector);
        assert!(
            r.width > 0. && r.height > 0.,
            "Missing drag handle: {selector}"
        );
        let x = (r.x + r.width / 2.) as f32;
        let y = (r.y + r.height / 2.) as f32;
        let mut p = Self::pointer(x, y, MouseEventButton::Main);
        self.send(UiEventData::PointerMove(p.clone()));
        p.buttons = MouseEventButtons::Primary;
        self.send(UiEventData::PointerDown(p));
        assert!(self.grab.is_some(), "Missed handle: {selector} {x} {y}");
        (x, y)
    }
    fn drag(&mut self, selector: &str, dx: f32, dy: f32) {
        let (x, y) = self.begin_drag(selector);
        let mut p = Self::pointer(x + dx, y + dy, MouseEventButton::Main);
        p.buttons = MouseEventButtons::Primary;
        self.send(UiEventData::PointerMove(p.clone()));
        p.buttons = MouseEventButtons::None;
        self.send(UiEventData::PointerUp(p));
        assert!(self.grab.is_none());
    }
    fn window_at(&self, x: f32, y: f32) -> Option<&str> {
        let mut node = self.dom.element_from_point(x, y)?;
        loop {
            let current = self.dom.get_node(node)?;
            if let Some(el) = current.element_data()
                && &*el.name.local == "folio-window"
            {
                return el.attr(blitz_dom::local_name!("id"));
            }
            node = current.parent?;
        }
    }
    fn send(&mut self, data: UiEventData) {
        self.handle_ui_event(UiEvent::untimed(data));
        self.dom.resolve_at_time_origin();
        if let Some(session) = &mut self.session {
            session.sync_layout(&self.dom);
        }
    }
    fn enter(&mut self) {
        self.enter_key(false);
    }
    fn enter_key(&mut self, is_auto_repeating: bool) {
        self.send(UiEventData::KeyDown(BlitzKeyEvent {
            key: Key::Named(NamedKey::Enter),
            code: Code::Enter,
            location: Location::Standard,
            is_auto_repeating,
            is_composing: false,
            state: KeyState::Pressed,
            modifiers: Default::default(),
            text: Some("\r".into()),
        }));
    }
}
#[test]
fn html_press_requires_a_matching_pointer_and_control() {
    use MouseEventButton::Main;
    use UiEventData::*;
    let mut c = client(Mode::Calendar, 1280, 800);
    let month = "[data-action=month]";
    let release = c.pointer_at(month, Main);
    c.send(PointerUp(release.clone()));
    assert_eq!(c.state.calendar.view, View::Week);
    let day = c.press_control("[data-action=day]", Main);
    c.send(PointerUp(release));
    c.send(PointerUp(day));
    assert_eq!(c.state.calendar.view, View::Week);

    let release = c.press_control(month, Main);
    let mut other = release.clone();
    other.id = BlitzPointerId::finger(2);
    c.send(PointerUp(other.clone()));
    c.send(PointerCancel(other));
    assert_eq!(c.state.calendar.view, View::Week);
    c.send(PointerUp(release));
    assert_eq!(c.state.calendar.view, View::Month);
}

#[test]
fn html_press_ends_on_cancel_leave_or_blur() {
    use UiEventData::*;
    let mut c = client(Mode::Calendar, 390, 844);
    let menu = "[data-action=windows]";
    for cancel in [PointerCancel, PointerLeave, |_| WindowBlur] {
        let mut touch = c.pointer_at(menu, MouseEventButton::Main);
        touch.id = BlitzPointerId::finger(1);
        touch.buttons = MouseEventButtons::Primary;
        c.send(PointerDown(touch.clone()));
        c.send(cancel(touch.clone()));
        if !c.focused {
            c.send(WindowFocus);
        }
        touch.buttons = MouseEventButtons::None;
        c.send(PointerUp(touch));
        assert!(c.state.dialog.is_none());
    }
    c.tap(menu);
    assert!(matches!(
        c.state.dialog,
        Some(crate::state::Dialog::Windows(_))
    ));
}

#[test]
fn html_press_cannot_cancel_a_reopened_dialog() {
    let mut c = client(Mode::Calendar, 1280, 800);
    c.click(".ask");
    let cancel = ".modal [data-action=cancel]";
    let release = c.press_control(cancel, MouseEventButton::Main);
    c.key_event(Code::Escape, keyboard_types::Modifiers::empty(), true);
    assert!(c.state.dialog.is_none());
    let ask = c.dom.query_selector(".ask").unwrap().unwrap();
    c.dom.set_focus_to(ask);
    c.enter();
    c.send(UiEventData::PointerUp(release));
    assert!(matches!(c.state.dialog, Some(crate::state::Dialog::Ask)));
    c.click(cancel);
    assert!(c.state.dialog.is_none());
}

#[test]
fn html_press_belongs_to_the_button_across_an_unrelated_update() {
    let mut c = client(Mode::Calendar, 1280, 800);
    let button = "[data-action=month]";
    let mut release = c.press_control("[data-action=month] span", MouseEventButton::Main);
    c.state.error = Some("Unrelated notice".into());
    c.update();
    c.dom.resolve_at_time_origin();
    // Release in the padding, outside the label but inside the same button.
    let x = c.rect(button).x as f32 + 5.;
    release.coords.client_x = x;
    release.coords.page_x = x;
    release.coords.screen_x = x;
    c.send(UiEventData::PointerUp(release));
    assert_eq!(c.state.calendar.view, View::Month);
}

#[test]
fn calendar_clicks_and_draft() {
    let mut c = client(Mode::Calendar, 1280, 800);
    c.click("[data-action=month]");
    assert_eq!(c.state.calendar.view, View::Month);
    c.click("[data-action=week]");
    assert_eq!(c.state.calendar.view, View::Week);
    c.click("[data-action=focus]");
    assert!(c.state.layer(App::Calendar).is_some());
    c.click(".panel li button");
    c.click("[data-action=save]");
    assert_eq!(c.state.calendar.events.len(), 4);
    c.click("[data-action=dismiss]");
    assert!(c.state.layer(App::Calendar).is_none());
    assert_eq!(c.state.calendar.events[3].title, "Focus time");
}
#[test]
fn dock_files_and_keyboard() {
    let mut c = client(Mode::Both, 1440, 860);
    c.click("[data-action='show:files']");
    assert_eq!(c.state.context, App::Files);
    c.click("[data-action=search]");
    c.send(UiEventData::Paste("Fern".into()));
    c.enter();
    assert_eq!(c.state.browser(App::Files).files.visible().len(), 1);
    c.click(".item");
    assert!(matches!(
        c.state.dialog,
        Some(crate::state::Dialog::File(..))
    ));
    c.click("[data-action=cancel]");
    c.click("[data-action=clear]");
    c.click(".ask");
    c.click("[data-action=refine]");
    c.click("#files-query");
    c.send(UiEventData::Paste("Brief".into()));
    c.click(".panel .primary");
    assert_eq!(c.state.browser(App::Files).files.query(), "Brief");
}
#[test]
fn surface_inset_and_responsive_dock() {
    for (w, h) in [(320, 600), (390, 844), (720, 780), (1024, 768), (1280, 800)] {
        let mut c = client(Mode::Calendar, w, h);
        c.state.install(App::Calendar, FOCUS.into()).unwrap();
        c.update();
        c.dom.resolve_at_time_origin();
        let frame = c.rect("folio-window");
        let panel = c.rect("folio-surface");
        let week = c.rect(".week");
        let dock = c.rect("#dock nav");
        assert!(panel.x > frame.x && panel.x + panel.width < frame.x + frame.width - 5.);
        assert!(panel.y + panel.height < frame.y + frame.height - 5.);
        assert!(week.width > 260. && week.height > 170., "{w} {week:?}");
        assert!(dock.x >= 0. && dock.x + dock.width <= w as f64 && dock.y > frame.y + frame.height);
        c.click("[data-action=dismiss]");
        assert!(c.state.layer(App::Calendar).is_none());
    }
}
#[test]
fn user_input_survives_html_replacement_and_window_switch() {
    let mut c = client(Mode::Files, 1280, 800);
    c.state
        .install(App::Files, crate::state::SEARCH.into())
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-query");
    c.send(UiEventData::Paste("Coast".into()));
    c.state
        .install(
            App::Files,
            crate::state::SEARCH.replace(">Search<", ">Find<"),
        )
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("[data-action='show:calendar']");
    c.click("[data-action='show:files']");
    c.click(".panel .primary");
    assert_eq!(c.state.browser(App::Files).files.query(), "Coast");
    assert_eq!(c.state.browser(App::Files).files.visible().len(), 1);
}
#[test]
fn generated_draft_requires_a_second_action_to_save() {
    let mut c = client(Mode::Calendar, 1280, 800);
    c.state
        .install(
            App::Calendar,
            include_str!("../../../../examples/plan.html").into(),
        )
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#calendar-title");
    c.send(UiEventData::Paste("A <script> & B".into()));
    c.enter();
    assert_eq!(c.state.calendar.events.len(), 3);
    assert!(c.dom.query_selector("script").unwrap().is_none());
    c.click("[data-action=save]");
    assert_eq!(c.state.calendar.events[3].title, "A <script> & B");
    assert!(c.dom.query_selector("script").unwrap().is_none());
}
#[test]
fn a_file_name_is_always_text_and_cannot_be_a_button() {
    let root = std::env::temp_dir().join(format!("folio-html-name-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("<button data-action=remove>"), "").unwrap();
    let d = Desktop::new(
        Mode::Files,
        "2026-05-13".parse().unwrap(),
        Source::disk(&root).unwrap(),
        None,
        false,
    )
    .unwrap();
    let page = view::page(&d);
    std::fs::remove_dir_all(&root).unwrap();
    assert!(page.contains("&lt;button data-action=remove&gt;"));
    let dom = parse(&page, 1280, 800);
    assert!(
        dom.query_selector("[data-action=remove]")
            .unwrap()
            .is_none()
    );
}

#[test]
fn guest_survives_remount_and_stays_out_of_model_dialogs() {
    for (w, h) in [(320, 600), (390, 844), (1440, 860)] {
        let mut c = client(Mode::Calendar, w, h);
        c.state.windows.launch(["A <script> & B".into()], true);
        c.update();
        c.dom.resolve_at_time_origin();
        assert!(c.dom.query_selector("script").unwrap().is_none());
        assert!(c.rect("folio-surface#wayland-0-0").height > 300.);
        let dock = c.rect("#dock nav");
        assert!(dock.x >= 0. && dock.x + dock.width <= w as f64, "{dock:?}");
        c.click("[data-action='guest-hide:0-0']");
        assert!(c.dom.get_element_by_id("wayland-0-0").is_none());
        c.click("[data-action='guest-show:0-0']");
        assert!(c.state.windows.guest().is_some());
        c.click(".ask");
        assert!(c.state.dialog.is_some());
        assert_eq!(c.keyboard(), folio_shell::Keyboard::Dialog);
        assert_eq!(c.state.windows.guest(), Some(FIRST));
        c.click("[data-action=cancel]");
        assert_eq!(
            c.keyboard(),
            folio_shell::Keyboard::Window(c.state.windows.shell.active().unwrap())
        );
        c.state.guest_exited(FIRST);
        c.update();
        assert!(c.dom.get_element_by_id("wayland-0-0").is_none());
        assert!(
            c.dom
                .query_selector("[data-app=calendar]")
                .unwrap()
                .is_some()
        );
    }
}

// A real client declines the first xdg_toplevel.close and minimizes
// instead. Its minimize request synchronizes the test with that decision.
const DECLINING_EDITOR: &str = r#"import gi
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

fn wait_until(c: &mut Client, mut predicate: impl FnMut(&mut Client) -> bool) {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if c.read_guest() && predicate(c) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "No client update: {:?}",
            c.state.error
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

// The test drives the same Blitz event path and Vello paint as the native host.
// Counting ink away from the cursor avoids false positives from cursor blinking.
#[test]
#[ignore = "requires weston-terminal on PATH"]
fn embedded_terminal_keeps_typed_text_after_relayout() -> Result<()> {
    const W: u32 = 1440;
    const H: u32 = 860;
    fn ink(c: &mut Client) -> usize {
        let pixels = render(&mut c.dom, W, H);
        let r = c.rect("#wayland-0-0");
        let x = r.x.round() as usize + 32;
        let y = r.y.round() as usize + 29;
        pixels
            .chunks_exact(W as usize * 4)
            .skip(y)
            .take(60)
            .map(|row| {
                row[x * 4..(x + 200) * 4]
                    .chunks_exact(4)
                    .filter(|p| p[0] > 90)
                    .count()
            })
            .sum()
    }
    let mut c = client(Mode::Calendar, W, H);
    c.state.windows.launch(["Terminal".into()], true);
    c.update();
    c.embed_ready(&[&["weston-terminal".into(), "--shell=/bin/cat".into()]])?;
    let surface = c.dom.get_element_by_id("wayland-0-0").unwrap();
    c.state.calendar.navigate(1);
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.dom.get_element_by_id("wayland-0-0"), Some(surface));
    let original = c.session.as_ref().unwrap().dimensions(FIRST).unwrap();
    let blank = ink(&mut c);
    assert!(blank < 50, "Unexpected terminal background: {blank}");
    c.click("#wayland-0-0");
    for _ in 0..16 {
        let key = BlitzKeyEvent {
            key: Key::Character("m".into()),
            code: Code::KeyM,
            location: Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: KeyState::Pressed,
            modifiers: Default::default(),
            text: Some("m".into()),
        };
        c.send(UiEventData::KeyDown(key.clone()));
        c.send(UiEventData::KeyUp(BlitzKeyEvent {
            state: KeyState::Released,
            ..key
        }));
    }
    wait_until(&mut c, |c| ink(c) > blank + 100);
    c.click("[data-action='guest-zoom:0-0']");
    assert_eq!(c.dom.get_element_by_id("wayland-0-0"), Some(surface));
    let _ = ink(&mut c);
    let bounds = c.rect("#wayland-0-0");
    assert!(bounds.width > original.0 as f64);
    wait_until(&mut c, |c| {
        c.session
            .as_ref()
            .unwrap()
            .dimensions(FIRST)
            .is_some_and(|(w, h)| {
                (w as f64 - bounds.width).abs() < 2. && (h as f64 - bounds.height).abs() < 2.
            })
    });
    c.click("[data-action='show:files']");
    assert!(c.dom.get_element_by_id("wayland-0-0").is_none());
    c.click("[data-action='guest-show:0-0']");
    assert_ne!(c.dom.get_element_by_id("wayland-0-0"), Some(surface));
    let _ = ink(&mut c);
    wait_until(&mut c, |c| ink(c) > blank + 100);
    assert!(c.state.windows.expanded());
    assert_eq!(c.rect("#wayland-0-0").width, bounds.width);
    c.click("[data-action='guest-zoom:0-0']");
    let before = c.rect("#wayland-0-0");
    assert!(before.width < bounds.width);
    c.drag(".guest h1", -75., 26.);
    let moved = c.rect(".guest");
    let old = c.rect("#wayland-0-0");
    assert_eq!(old.width, before.width.round());
    assert_eq!(old.height, before.height.round());
    c.drag(".guest [data-edge=se]", -130., -80.);
    let resized = c.rect("#wayland-0-0");
    assert_eq!(c.rect(".guest").x, moved.x);
    assert_eq!(resized.width, old.width - 130.);
    assert_eq!(resized.height, old.height - 80.);
    wait_until(&mut c, |c| {
        c.session.as_ref().unwrap().dimensions(FIRST)
            == Some((resized.width as i32, resized.height as i32))
            && ink(c) > blank + 100
    });
    c.click("[data-action='guest-close:0-0']");
    wait_until(&mut c, |c| c.state.windows.names.is_empty());
    assert!(c.state.windows.guest().is_none());
    Ok(())
}

#[test]
fn multiple_dock_entries_and_four_window_grid_fit() {
    for (w, h) in [(320, 600), (390, 844), (1440, 900)] {
        let mut c = client(Mode::Both, w, h);
        c.state
            .windows
            .launch(["Viewer".into(), "Editor".into()], true);
        c.update();
        c.dom.resolve_at_time_origin();
        let dock = c.rect("#dock nav");
        for selector in [
            "[data-action='guest-show:0-0']",
            "[data-action='guest-show:1-0']",
        ] {
            let r = c.rect(selector);
            assert!(
                r.x >= dock.x && r.x + r.width <= dock.x + dock.width,
                "{w} {r:?} {dock:?}"
            );
        }

        let two = c.rect("#wayland-1-0");
        assert!(two.width > 250. && two.height > 150.);
        if w > 1180 {
            let one = c.rect("#wayland-0-0");
            assert!(one.width > 250. && one.x + one.width < two.x);
        } else {
            assert!(c.dom.get_element_by_id("wayland-0-0").is_none());
        }
        c.click("[data-action='guest-show:0-0']");
        assert_eq!(c.state.windows.guest(), Some(FIRST));
        c.click("[data-action='guest-show:1-0']");
        assert_eq!(c.state.windows.guest(), Some(WindowId::first(1)));
    }
}

#[test]
#[ignore = "requires Weston clients on PATH"]
fn embedded_windows_transfer_focus_and_dismiss_popup() -> Result<()> {
    use std::time::{Duration, Instant};
    let second = WindowId::first(1);
    let mut c = client(Mode::Calendar, 1600, 880);
    c.state
        .windows
        .launch(["Weston Image".into(), "Weston Terminal".into()], false);
    c.update();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../files/assets/Hills.jpg");
    c.embed_ready(&[
        &["weston-image".into(), path.into_os_string()],
        &["weston-terminal".into(), "--shell=/bin/cat".into()],
    ])?;
    c.dom.resolve_at_time_origin();
    c.drag("#window-native-1-0 h1", -245., 36.);
    assert_eq!(c.window_at(690., 315.), Some("window-native-1-0"));
    c.click("#wayland-0-0");
    assert_eq!(c.window_at(690., 315.), Some("window-native-0-0"));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.click_button("#wayland-1-0", MouseEventButton::Secondary);
    assert_eq!(c.window_at(690., 315.), Some("window-native-1-0"));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(second));
    let deadline = Instant::now() + Duration::from_secs(8);
    while c.session.as_ref().unwrap().layer_count(second) < 2 {
        assert!(Instant::now() < deadline, "Terminal didn't open a menu");
        std::thread::sleep(Duration::from_millis(10));
        c.read_guest();
    }
    let pixels = render(&mut c.dom, 1600, 880);
    // Check that the light context menu reached Vello's output, not just
    // the compositor's frame count. The terminal background here is black.
    let r = c.rect("#wayland-1-0");
    let x = (r.x + r.width / 2.) as usize;
    let y = (r.y + r.height / 2.) as usize;
    let menu_ink = pixels
        .chunks_exact(1600 * 4)
        .skip(y)
        .take(120)
        .map(|row| {
            row[x * 4..(x + 200) * 4]
                .chunks_exact(4)
                .filter(|p| p[0] > 100)
                .count()
        })
        .sum::<usize>();
    assert!(menu_ink > 1000, "Expected the popup above the terminal");
    c.click("#wayland-0-0");
    let deadline = Instant::now() + Duration::from_secs(8);
    while c.session.as_ref().unwrap().layer_count(second) > 1 {
        assert!(Instant::now() < deadline, "Popup survived focus transfer");
        std::thread::sleep(Duration::from_millis(10));
        c.read_guest();
    }
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.click(".ask");
    assert!(c.state.dialog.is_some());
    assert!(c.session.as_ref().unwrap().focused.is_none());
    Ok(())
}

#[test]
fn moving_and_raising_changes_hit_testing_without_moving_siblings() {
    let mut c = client(Mode::Both, 1600, 880);
    let calendar = c.rect("#window-calendar");
    let files = c.rect("#window-files");
    c.drag("#window-calendar h1", 380., 65.);
    let moved = c.rect("#window-calendar");
    assert_eq!(
        (moved.x, moved.y),
        (calendar.x.round() + 380., calendar.y.round() + 65.)
    );
    assert_eq!(c.rect("#window-files").x, files.x.round());
    assert_eq!(c.window_at(935., 310.), Some("window-calendar"));
    c.click("#window-files h1");
    assert_eq!(c.state.context, App::Files);
    assert_eq!(c.window_at(935., 310.), Some("window-files"));
    c.click("[data-action='show:calendar']");
    assert_eq!(c.window_at(935., 310.), Some("window-calendar"));
    c.click("#window-calendar [data-action=maximize]");
    assert!(c.state.windows.expanded());
    c.click("#window-calendar [data-action=maximize]");
    assert_eq!(c.rect("#window-calendar").x, moved.x);
    c.click("#window-calendar [data-action=minimize]");
    assert_eq!(c.state.context, App::Files);
    assert_eq!(c.window_at(935., 310.), Some("window-files"));
    c.click("[data-action='show:calendar']");
    assert_eq!(c.rect("#window-calendar").x, moved.x);
    c.click("[data-action=split]");
    assert!(!c.state.windows.shell.floating());
    assert_eq!(c.rect("#window-calendar").x, calendar.x);
}

#[test]
fn resizing_tracks_pointer_outside_handle_and_escape_restores_frame() {
    let mut c = client(Mode::Calendar, 1280, 800);
    let r = c.rect("folio-window");
    c.drag("[data-edge=nw]", 100., 80.);
    let moved = c.rect("folio-window");
    assert_eq!(moved.width, r.width.round() - 100.);
    assert_eq!(moved.height, r.height.round() - 80.);
    assert_eq!(moved.x, r.x.round() + 100.);
    assert_eq!(moved.y, r.y.round() + 80.);
    let (x, y) = c.begin_drag("[data-edge=se]");
    c.send(UiEventData::PointerMove(Client::pointer(
        x - 120.,
        y - 75.,
        MouseEventButton::Main,
    )));
    assert_eq!(c.rect("folio-window").width, moved.width - 120.);
    c.send(UiEventData::KeyDown(BlitzKeyEvent {
        key: Key::Named(NamedKey::Escape),
        code: Code::Escape,
        location: Location::Standard,
        is_auto_repeating: false,
        is_composing: false,
        state: KeyState::Pressed,
        modifiers: Default::default(),
        text: None,
    }));
    assert!(c.grab.is_none());
    assert_eq!(c.rect("folio-window").width, moved.width);
    c.drag("[data-edge=se]", 2048., 2048.);
    let big = c.rect("folio-window");
    assert_eq!(big.x + big.width, 1280.);
    assert!(big.y + big.height < c.rect("#dock nav").y);
    c.drag("[data-edge=e]", -2048., 0.);
    let small = c.rect("folio-window");
    assert_eq!(small.width, 540.);
    let close = c.rect("[data-action=close]");
    assert!(close.x + close.width <= small.x + small.width);
    c.click("[data-action=new]");
    assert!(c.state.dialog.is_some());
    assert!(c.window_at(470., 300.).is_none());
}

#[test]
fn floating_geometry_survives_hidpi_and_phone_layouts() {
    let mut c = client(Mode::Both, 1600, 880);
    c.drag("#window-calendar h1", 690., 50.);
    let r = c.rect("#window-calendar");
    for (w, h, scale) in [(1600, 1200, 2.), (390, 844, 1.), (1600, 880, 1.)] {
        c.dom
            .set_viewport(Viewport::new(w, h, scale, ColorScheme::Light));
        c.resize_desktop();
        c.dom.resolve_at_time_origin();
        let frame = c.rect("#window-calendar");
        assert!(
            frame.x + frame.width <= w as f64 / scale as f64 + 0.1,
            "{frame:?}"
        );
        assert!(frame.y + frame.height < c.rect("#dock nav").y);
        if w == 390 {
            assert!(c.dom.get_element_by_id("window-files").is_none());
            assert_eq!(c.rect(".grip").width, 0.);
        }
    }
    assert_eq!(c.rect("#window-calendar").x, r.x);
}

// Like weston_menu, this probes toolkit-specific chrome outside the generic CI set.
#[test]
#[ignore = "requires Weston 14 client-side title bars"]
fn weston_title_bar_transfers_the_pointer_grab() -> Result<()> {
    use std::time::{Duration, Instant};
    let mut c = client(Mode::Calendar, 1400, 840);
    c.state.windows.launch(["Terminal".into()], false);
    c.update();
    c.embed_ready(&[&["weston-terminal".into(), "--shell=/bin/cat".into()]])?;
    c.dom.resolve_at_time_origin();
    // Weston compares the first click time with zero for double-click detection.
    std::thread::sleep(Duration::from_millis(550));
    let terminal = c.rect("#wayland-0-0");
    let frame = c.rect(".guest");
    let x = (terminal.x + terminal.width / 2.) as f32;
    let y = terminal.y as f32 + 12.;
    let mut p = Client::pointer(x, y, MouseEventButton::Main);
    c.send(UiEventData::PointerMove(p.clone()));
    p.buttons = MouseEventButtons::Primary;
    c.send(UiEventData::PointerDown(p));
    let deadline = Instant::now() + Duration::from_secs(4);
    while c.grab.is_none() {
        assert!(Instant::now() < deadline, "Missing client move request");
        std::thread::sleep(Duration::from_millis(10));
        c.read_guest();
    }
    assert!(!c.session.as_ref().unwrap().grabbed());
    c.send(UiEventData::PointerUp(Client::pointer(
        x + 60.,
        y + 30.,
        MouseEventButton::Main,
    )));
    assert_eq!(c.rect(".guest").x, frame.x.round() + 60.);
    assert_eq!(c.rect(".guest").y, frame.y.round() + 30.);
    Ok(())
}

#[test]
fn cancelled_detachment_restores_tiles_and_only_the_initiating_pointer_moves() {
    let mut c = client(Mode::Both, 1600, 880);
    let (x, y) = c.begin_drag("#window-files h1");
    let mut p = Client::pointer(x - 360., y, MouseEventButton::Main);
    p.id = BlitzPointerId::PEN;
    c.send(UiEventData::PointerMove(p.clone()));
    c.send(UiEventData::PointerUp(p.clone()));
    assert!(!c.state.windows.shell.floating());
    assert!(c.grab.is_some());
    p.id = BlitzPointerId::MOUSE;
    c.send(UiEventData::PointerMove(p.clone()));
    assert!(c.state.windows.shell.floating());
    assert!(c.poll(None));
    c.send(UiEventData::PointerCancel(p));
    assert!(!c.state.windows.shell.floating());
    assert!(c.grab.is_none());
    c.drag("#window-files h1", -360., 0.);
    assert_eq!(c.window_at(550., 270.), Some("window-files"));
    c.click("#window-calendar [data-action=month]");
    assert_eq!(c.state.calendar.view, View::Month);
    assert_eq!(c.window_at(550., 270.), Some("window-calendar"));
    c.begin_drag("#window-calendar h1");
    c.send(UiEventData::WindowBlur);
    assert!(c.grab.is_none());
}

#[test]
fn cascade_can_raise_and_reopen_a_fifth_independent_window() {
    let mut c = client(Mode::Both, 1600, 880);
    c.state
        .windows
        .launch(["One".into(), "Two".into(), "Three".into()], true);
    c.state.windows.shell.float(&[]);
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.state.windows.shown().len(), 5);
    let last = WindowId::first(2);
    let previous = WindowId::first(1);
    c.click("[data-action='guest-hide:2-0']");
    assert_eq!(c.state.windows.guest(), Some(previous));
    c.click("[data-action='guest-show:2-0']");
    assert_eq!(c.state.windows.guest(), Some(last));
    c.state.guest_exited(last);
    assert_eq!(c.state.windows.guest(), Some(previous));
    assert!(c.state.windows.lookup(Content::Native(last)).is_none());
}

mod interaction;
mod navigation;
mod quit;
mod rendering;
mod wayland;
mod window_menu;
