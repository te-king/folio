//! Withdraw and restore the same toplevel while the desktop is busy.
//! Observe the actual seat events on both sides of the mapping change.
use super::*;
use std::time::{Duration, Instant};

#[test]
#[ignore = "requires a private Wayland display"]
fn embedded_input_remap_ends_held_keys_buttons_and_drag_requests() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return run_editor(Scenario::Reattach);
    }
    for press_again in [false, true] {
        check_remap(press_again)?;
    }
    Ok(())
}

fn check_remap(press_again: bool) -> Result<()> {
    let mut c = client(1440, 900);
    start_editor(
        &mut c,
        "embedded_input_remap_ends_held_keys_buttons_and_drag_requests",
    )?;
    wait_until(&mut c, |c| c.session.as_ref().unwrap().mapped(FIRST));
    c.dom.resolve_at_time_origin();
    let r = c.rect("#wayland-0-0");
    let mut p = Client::pointer(
        (r.x + r.width / 2.) as f32,
        (r.y + r.height / 2.) as f32,
        MouseEventButton::Main,
    );
    p.id = BlitzPointerId::finger(1);
    c.key_event(Code::ControlLeft, Modifiers::CONTROL, true);
    p.buttons = MouseEventButtons::Primary;
    c.send(UiEventData::PointerDown(p.clone()));
    assert!(c.session.as_ref().unwrap().grabbed());

    let mut other = p.clone();
    other.id = BlitzPointerId::finger(2);
    other.buttons = MouseEventButtons::None;
    c.send(UiEventData::PointerUp(other.clone()));
    c.send(UiEventData::PointerCancel(other));
    assert!(
        c.session.as_ref().unwrap().grabbed(),
        "a second finger ended the grab"
    );

    // Wait for the *next buffer* before draining any other updates. The
    // mailbox replaces the intervening unmap with the remapped frame.
    let display = &c.session.as_ref().unwrap().display;
    let frame = display.wait_for_frame(FIRST, Duration::from_secs(5))?;
    let mut changes = display.take();
    changes.windows.insert(FIRST, Update::Present(Some(frame)));
    if press_again {
        // A new press on the same button may already own the pointer
        // by the time the desktop sees the previous cancellation.
        p.buttons = MouseEventButtons::None;
        c.send(UiEventData::PointerUp(p.clone()));
        p.buttons = MouseEventButtons::Primary;
        c.send(UiEventData::PointerDown(p.clone()));
    }
    c.apply_guest_updates(changes);
    assert!(c.grab.is_none(), "old drag crossed a remap");
    let session = c.session.as_ref().unwrap();
    assert_eq!(session.grabbed(), press_again);
    assert_eq!(session.focused, Some(FIRST));

    p.buttons = MouseEventButtons::None;
    c.send(UiEventData::PointerUp(p));
    c.key_event(Code::ControlLeft, Modifiers::empty(), false);
    if !press_again {
        c.click("#wayland-0-0");
    }
    c.enter();

    // Wait for the child assertion result, not just the vanished surface.
    let display = &c.session.as_ref().unwrap().display;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(display.wait_for_updates(deadline.saturating_duration_since(Instant::now())));
        if let Some(exit) = display.take().exits.remove(&FIRST.client) {
            return exit.map_err(anyhow::Error::msg);
        }
    }
}

#[derive(Debug, PartialEq)]
enum Event {
    Enter,
    Control(bool),
    Button(bool),
}

#[derive(Default)]
pub(super) struct Trace {
    events: Vec<Event>,
    serial: Option<u32>,
    depressed: u32,
    inherited: bool,
}

impl Trace {
    pub(super) fn key(&mut self, event: &wl_keyboard::Event) {
        match event {
            wl_keyboard::Event::Enter { keys, .. } => {
                self.inherited |= !keys.is_empty();
                self.events.push(Event::Enter);
            }
            wl_keyboard::Event::Key { key: 29, state, .. } => {
                self.events.push(Event::Control(
                    *state == WEnum::Value(wl_keyboard::KeyState::Pressed),
                ));
            }
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => {
                self.depressed = *mods_depressed
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Editor {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Button {
            serial,
            state: button,
            ..
        } = event
        {
            let down = button == WEnum::Value(wl_pointer::ButtonState::Pressed);
            let input = &mut state.input;
            input.events.push(Event::Button(down));
            if down {
                input.serial = Some(serial);
            }
        }
    }
}

pub(super) fn reattach(
    mut editor: Editor,
    mut queue: wayland_client::EventQueue<Editor>,
    surface: &wl_surface::WlSurface,
    top: &xdg_toplevel::XdgToplevel,
    seat: &wl_seat::WlSeat,
) -> Result<()> {
    use Event::*;
    while editor.input.serial.is_none() {
        queue.blocking_dispatch(&mut editor)?;
    }
    assert_ne!(editor.input.depressed, 0);
    top._move(seat, editor.input.serial.unwrap());
    queue.roundtrip(&mut editor)?;
    let size = *editor.sizes.last().unwrap();
    assert!(size.0 > 0 && size.1 > 0);
    editor.sizes.clear();
    surface.attach(None, 0, 0);
    surface.commit();
    queue.roundtrip(&mut editor)?;
    assert_eq!(editor.sizes, [], "configured before it opened again");
    editor.mapped.clear();
    surface.commit();
    queue.roundtrip(&mut editor)?;
    assert_eq!(editor.sizes.first(), Some(&size));
    editor.enter(&mut queue, surface)?;
    assert_eq!(editor.input.depressed, 0);
    assert!(!editor.input.inherited);
    assert_eq!(
        editor.input.events,
        [
            Enter,
            Control(true),
            Button(true),
            Control(false),
            Button(false),
            Enter,
            Button(true),
            Button(false),
        ]
    );
    Ok(())
}
