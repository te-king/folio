use super::*;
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
        let r = self.rect(selector);
        assert!(r.width > 0. && r.height > 0., "No bounds for {selector}");
        let (x, y) = ((r.x + r.width / 2.) as f32, (r.y + r.height / 2.) as f32);
        let mut e = BlitzPointerEvent {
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
            button: MouseEventButton::Main,
            buttons: MouseEventButtons::None,
            mods: Default::default(),
            details: Default::default(),
            element: Point { x, y },
            active_pointers: Default::default(),
        };
        self.send(UiEventData::PointerMove(e.clone()));
        e.buttons = MouseEventButtons::Primary;
        self.send(UiEventData::PointerDown(e.clone()));
        e.buttons = MouseEventButtons::None;
        self.send(UiEventData::PointerUp(e));
    }
    fn send(&mut self, data: UiEventData) {
        self.handle_ui_event(UiEvent::untimed(data));
        self.dom.resolve_at_time_origin();
    }
    fn enter(&mut self) {
        self.send(UiEventData::KeyDown(BlitzKeyEvent {
            key: Key::Named(NamedKey::Enter),
            code: Code::Enter,
            location: Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: KeyState::Pressed,
            modifiers: Default::default(),
            text: Some("\r".into()),
        }));
    }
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
    assert_eq!(c.state.active, App::Files);
    c.click("[data-action=search]");
    c.send(UiEventData::Paste("Fern".into()));
    c.enter();
    assert_eq!(c.state.files.visible().len(), 1);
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
    assert_eq!(c.state.files.query(), "Brief");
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
    assert_eq!(c.state.files.query(), "Coast");
    assert_eq!(c.state.files.visible().len(), 1);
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
    let mut d = Desktop::new(
        Mode::Files,
        "2026-05-13".parse().unwrap(),
        Source::disk(&root).unwrap(),
        None,
        false,
    )
    .unwrap();
    let page = view::page(&mut d);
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
        c.state.embed("A <script> & B".into(), true);
        c.update();
        c.dom.resolve_at_time_origin();
        assert!(c.dom.query_selector("script").unwrap().is_none());
        assert!(c.rect("folio-surface#wayland").height > 300.);
        let dock = c.rect("#dock nav");
        assert!(dock.x >= 0. && dock.x + dock.width <= w as f64, "{dock:?}");
        c.click("[data-action=guest-hide]");
        assert!(c.dom.get_element_by_id("wayland").is_none());
        c.click("[data-action=guest-show]");
        assert!(c.state.guest_active());
        c.click(".ask");
        assert!(c.state.dialog.is_some());
        assert!(!c.state.guest_active());
        c.click("[data-action=cancel]");
        c.state.guest_exited();
        c.update();
        assert!(c.dom.get_element_by_id("wayland").is_none());
        assert!(
            c.dom
                .query_selector("[data-app=calendar]")
                .unwrap()
                .is_some()
        );
    }
}

// The test drives the same Blitz event path and Vello paint as the native host.
// Counting ink away from the cursor avoids false positives from cursor blinking.
#[test]
#[ignore = "requires weston-terminal on PATH"]
fn embedded_terminal_keeps_typed_text_after_relayout() -> Result<()> {
    use std::time::{Duration, Instant};
    const W: u32 = 1440;
    const H: u32 = 860;
    fn ink(c: &mut Client) -> usize {
        let pixels = render(&mut c.dom, W, H);
        let r = c.rect("#wayland");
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
    fn wait_until(c: &mut Client, mut predicate: impl FnMut(&mut Client) -> bool) {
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
    let mut c = client(Mode::Calendar, W, H);
    c.state.embed("Terminal".into(), true);
    c.update();
    c.embed(&["weston-terminal".into(), "--shell=/bin/cat".into()])?;
    c.session.as_ref().unwrap().snapshot()?;
    let original = c.session.as_ref().unwrap().dimensions().unwrap();
    let blank = ink(&mut c);
    assert!(blank < 50, "Unexpected terminal background: {blank}");
    c.click("#wayland");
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
    c.click("[data-action=guest-zoom]");
    let _ = ink(&mut c);
    let bounds = c.rect("#wayland");
    assert!(bounds.width > original.0 as f64);
    wait_until(&mut c, |c| {
        c.session
            .as_ref()
            .unwrap()
            .dimensions()
            .is_some_and(|(w, h)| {
                (w as f64 - bounds.width).abs() < 2. && (h as f64 - bounds.height).abs() < 2.
            })
    });
    c.click("[data-action='show:files']");
    assert!(c.dom.get_element_by_id("wayland").is_none());
    c.click("[data-action=guest-show]");
    let _ = ink(&mut c);
    wait_until(&mut c, |c| ink(c) > blank + 100);
    c.click("[data-action=guest-close]");
    wait_until(&mut c, |c| c.session.is_none());
    assert!(c.state.guest.is_none());
    Ok(())
}
