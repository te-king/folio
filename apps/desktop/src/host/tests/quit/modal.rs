//! Exercise actual xdg-dialog requests, including changes with no commit.
//! Run the client in a child process so it receives the same private
//! WAYLAND_SOCKET as an installed application.
use super::*;
use std::os::fd::AsFd;
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer, wl_compositor, wl_keyboard, wl_registry, wl_seat, wl_shm, wl_shm_pool,
        wl_surface,
    },
};
use wayland_protocols::xdg::{
    dialog::v1::client::{xdg_dialog_v1, xdg_wm_dialog_v1},
    shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

#[test]
#[ignore = "requires a private Wayland display"]
fn embedded_modal_prompt_precedes_newer_tool_until_hint_is_cleared() -> Result<()> {
    const CHILD: &str = "FOLIO_TEST_DIALOG_CLIENT";
    if std::env::var_os(CHILD).is_some() {
        return run_editor();
    }
    let mut c = client(Mode::Files, 390, 844);
    let closes = track(&mut c);
    c.state.windows.launch(["Editor".into()], true);
    c.update();
    c.embed(&[&[
        "env".into(),
        format!("{CHILD}=1").into(),
        std::env::current_exe()?.into_os_string(),
        "--ignored".into(),
        "embedded_modal_prompt_precedes_newer_tool_until_hint_is_cleared".into(),
    ]])?;
    c.session.as_ref().unwrap().snapshot()?;
    c.request_quit();
    c.dom.resolve_at_time_origin();
    c.tap("[data-action=confirm-quit]");

    // The first role on the prompt's surface was discarded before mapping.
    let window = |number| WindowId { client: 0, number };
    let (prompt, tool) = (window(2), window(3));
    wait_until(&mut c, |c| {
        let session = c.session.as_ref().unwrap();
        session.mapped(prompt) && session.mapped(tool)
    });
    // An unattached hint on the document changes no visible state.
    for down in [true, false] {
        c.key_event(Code::Enter, Modifiers::empty(), down);
    }
    let display = &c.session.as_ref().unwrap().display;
    assert!(display.wait_for_updates(std::time::Duration::from_secs(10)));
    assert!(!c.read_guest(), "unrelated hint requested a redraw");

    // Enter unsets, sets, then destroys the dialog object. Neither
    // toplevel repaints or disappears while the hint changes.
    for expected in [prompt, tool, prompt, tool, FIRST] {
        assert_eq!(c.state.quit_window().unwrap().1, expected);
        assert_eq!(c.session.as_ref().unwrap().focused, Some(expected));
        assert!(
            c.dom
                .get_element_by_id(&format!("wayland-{expected}"))
                .is_some()
        );
        c.enter();
        wait_until(&mut c, |c| {
            if expected == FIRST {
                closes.0.load(Ordering::Relaxed) > 0
            } else {
                c.session.as_ref().unwrap().focused != Some(expected)
            }
        });
    }
    assert_eq!(closes.0.load(Ordering::Relaxed), 1);
    assert!(c.state.error.is_none(), "{:?}", c.state.error);
    Ok(())
}

#[derive(Default)]
struct Editor {
    close: bool,
    mapped: Vec<wl_surface::WlSurface>,
    focus: Option<wl_surface::WlSurface>,
    pressed: Option<wl_surface::WlSurface>,
}

fn run_editor() -> Result<()> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Editor>(&connection)?;
    let qh = &queue.handle();
    let compositor: wl_compositor::WlCompositor = globals.bind(qh, 1..=1, ())?;
    let shell: xdg_wm_base::XdgWmBase = globals.bind(qh, 1..=1, ())?;
    let dialogs: xdg_wm_dialog_v1::XdgWmDialogV1 = globals.bind(qh, 1..=1, ())?;
    let shm: wl_shm::WlShm = globals.bind(qh, 1..=1, ())?;
    let seat: wl_seat::WlSeat = globals.bind(qh, 1..=1, ())?;
    let _keyboard = seat.get_keyboard(qh, ());
    let file = tempfile::tempfile()?;
    file.set_len(4)?;
    let pool = shm.create_pool(file.as_fd(), 4, qh, ());
    let role = |surface: &wl_surface::WlSurface| {
        let buffer = pool.create_buffer(0, 1, 1, 4, wl_shm::Format::Xrgb8888, qh, ());
        let xdg = shell.get_xdg_surface(surface, qh, (surface.clone(), buffer));
        let top = xdg.get_toplevel(qh, ());
        (xdg, top)
    };
    let mut editor = Editor::default();
    let editor_surface = compositor.create_surface(qh, ());
    let (_, document) = role(&editor_surface);
    editor_surface.commit();
    while !editor.close {
        queue.blocking_dispatch(&mut editor)?;
    }
    let save = compositor.create_surface(qh, ());
    let (retired, old) = role(&save);
    let inert = dialogs.get_xdg_dialog(&old, qh, ());
    old.destroy();
    retired.destroy();
    let (_, prompt) = role(&save);
    prompt.set_parent(Some(&document));
    let dialog = dialogs.get_xdg_dialog(&prompt, qh, ());
    // The old dialog must neither mask the new hint nor clear it on destroy.
    inert.set_modal();
    dialog.set_modal();
    inert.destroy();
    save.commit();
    let tool = compositor.create_surface(qh, ());
    let (_, palette) = role(&tool);
    palette.set_parent(Some(&document));
    tool.commit();
    let mut enter = |target| -> Result<()> {
        while editor.pressed.is_none() {
            queue.blocking_dispatch(&mut editor)?;
        }
        assert_eq!(editor.pressed.take().as_ref(), Some(target));
        Ok(())
    };
    enter(&save)?;
    let root = dialogs.get_xdg_dialog(&document, qh, ());
    root.set_modal();
    enter(&save)?;
    dialog.unset_modal();
    enter(&tool)?;
    dialog.set_modal();
    enter(&save)?;
    dialog.destroy();
    enter(&tool)?;
    // Return to the document only once all prompt keys arrived correctly.
    prompt.destroy();
    palette.destroy();
    enter(&editor_surface)
}

impl Dispatch<xdg_surface::XdgSurface, (wl_surface::WlSurface, wl_buffer::WlBuffer)> for Editor {
    fn event(
        state: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        (surface, buffer): &(wl_surface::WlSurface, wl_buffer::WlBuffer),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            if !state.mapped.contains(surface) {
                state.mapped.push(surface.clone());
                surface.attach(Some(buffer), 0, 0);
                surface.commit();
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Editor {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = event {
            assert!(!state.close, "No secondary window was reviewed");
            state.close = true;
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Editor {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_keyboard::Event;
        match event {
            Event::Enter { surface, .. } => state.focus = Some(surface),
            Event::Leave { .. } => state.focus = None,
            Event::Key {
                key: 28,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => state.pressed = state.focus.clone(),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Editor {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Editor: ignore wl_shm::WlShm);
delegate_noop!(Editor: ignore wl_buffer::WlBuffer);
delegate_noop!(Editor: ignore wl_seat::WlSeat);
delegate_noop!(Editor: ignore wl_surface::WlSurface);
delegate_noop!(Editor: ignore xdg_wm_base::XdgWmBase);
delegate_noop!(Editor: wl_compositor::WlCompositor);
delegate_noop!(Editor: wl_shm_pool::WlShmPool);
delegate_noop!(Editor: xdg_wm_dialog_v1::XdgWmDialogV1);
delegate_noop!(Editor: xdg_dialog_v1::XdgDialogV1);
