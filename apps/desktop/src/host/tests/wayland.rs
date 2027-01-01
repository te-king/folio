//! A private Wayland client for input, window lifecycle and xdg-dialog tests.
//! Run the client in a child process so it receives the same private
//! WAYLAND_SOCKET as an installed application.
mod input;

use super::{quit::track, *};
use keyboard_types::Modifiers;
use std::{os::fd::AsFd, sync::atomic::Ordering};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
        wl_shm_pool, wl_surface,
    },
};
use wayland_protocols::xdg::{
    dialog::v1::client::{xdg_dialog_v1, xdg_wm_dialog_v1},
    shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

const CHILD: &str = "FOLIO_TEST_WAYLAND_CLIENT";
// The first role on the prompt's surface was discarded before mapping.
const PROMPT: WindowId = WindowId {
    client: 0,
    number: 2,
};
const TOOL: WindowId = WindowId {
    client: 0,
    number: 3,
};

fn start_editor(c: &mut Client, test: &str) -> Result<()> {
    c.state.windows.launch(["Editor".into()], true);
    c.update();
    c.embed(&[&[
        "env".into(),
        format!("{CHILD}=1").into(),
        std::env::current_exe()?.into_os_string(),
        "--ignored".into(),
        test.into(),
    ]])?;
    assert_eq!(c.session.as_ref().unwrap().focused, None);
    Ok(())
}

fn open_save_prompt(c: &mut Client) -> Result<()> {
    start_editor(
        c,
        "embedded_modal_prompt_precedes_newer_tool_until_hint_is_cleared",
    )?;
    wait_until(c, |c| c.session.as_ref().unwrap().mapped(FIRST));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.request_quit();
    c.dom.resolve_at_time_origin();

    wait_until(c, |c| {
        let session = c.session.as_ref().unwrap();
        session.mapped(PROMPT) && session.mapped(TOOL)
    });
    Ok(())
}

#[test]
#[ignore = "requires a private Wayland display"]
fn embedded_modal_prompt_precedes_newer_tool_until_hint_is_cleared() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return run_editor(Scenario::Save);
    }
    let mut c = client(390, 844);
    let closes = track(&mut c);
    open_save_prompt(&mut c)?;
    // An unattached hint on the document changes no visible state.
    send_enter(&mut c);
    assert!(!c.read_guest(), "unrelated hint requested a redraw");

    // Enter unsets, sets, then destroys the dialog object. Neither
    // toplevel repaints or disappears while the hint changes.
    for expected in [PROMPT, TOOL, PROMPT, TOOL, FIRST] {
        assert_eq!(c.state.quit_window(), Some(expected));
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

#[test]
#[ignore = "requires a private Wayland display"]
fn embedded_modal_navigation_after_cancelling_quit() -> Result<()> {
    let mut c = client(1440, 900);
    open_save_prompt(&mut c)?;
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert!(c.state.dialog.is_none());
    let document = "[data-action='show:guest-0-0']";
    let palette = "[data-action='show:guest-0-3']";
    let files = "[data-action='show:files']";
    // Quit temporarily borrowed the seat. The document is still ahead
    // of Save in the stack when Files gives up focus.
    assert_eq!(c.state.windows.guest(), Some(FIRST));
    c.click(files);
    c.click("#window-files [data-action=minimize]");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(PROMPT));
    assert_eq!(c.state.target(), App::Guest(PROMPT));
    assert_eq!(
        c.state.windows.recent().nth(1),
        Some(Content::Window(App::FILES))
    );

    // A direct press can still reach the document. Closing Files must
    // follow the same route as minimizing it, including in solo mode.
    c.click("[data-action=split]");
    c.click("#wayland-0-0");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.click(files);
    c.click("#window-files [data-action=close]");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(PROMPT));
    assert!(c.state.windows.lookup(App::FILES.owner()).is_none());
    c.click(files);
    c.click(palette);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(TOOL));
    c.click(document);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(PROMPT));
    assert_eq!(c.state.target(), App::Guest(PROMPT));
    assert_eq!(
        c.state.windows.recent().nth(1),
        Some(Content::Window(App::Guest(TOOL)))
    );

    // Only one entry for the document and its blocker. A second
    // switch must take us away from the prompt, then back to it.
    for expected in [TOOL, PROMPT] {
        c.key_event(Code::Tab, Modifiers::ALT, true);
        assert_eq!(c.dom.query_selector_all(".choice").unwrap().len(), 3);
        c.key_event(Code::AltLeft, Modifiers::empty(), false);
        assert_eq!(c.session.as_ref().unwrap().focused, Some(expected));
    }
    // Explicitly minimizing a prompt opts it out until it is restored.
    c.click("#window-native-0-2 [data-action=minimize]");
    c.click(document);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    let prompt_key = c
        .state
        .windows
        .lookup(Content::Window(App::Guest(PROMPT)))
        .unwrap();
    assert!(c.state.windows.shell.minimized(prompt_key));
    c.click("[data-action='show:guest-0-2']");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(PROMPT));

    c.dom
        .set_viewport(Viewport::new(390, 844, 1., ColorScheme::Light));
    c.resize_desktop();
    c.dom.resolve_at_time_origin();
    let show = |c: &mut Client, id| {
        // A command from the dock also handles queued updates first.
        c.read_guest();
        c.state.windows.show(Content::Window(App::Guest(id)));
        c.update();
        c.dom.resolve_at_time_origin();
    };
    show(&mut c, TOOL);
    show(&mut c, FIRST);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(PROMPT));

    // The first key changes only the root's unattached hint. The others
    // clear, set and finally destroy the prompt's live dialog object.
    send_enter(&mut c);
    c.key_event(Code::Tab, Modifiers::ALT, true);
    c.read_guest();
    assert!(c.switcher.is_some());
    c.key_event(Code::Escape, Modifiers::empty(), true);
    send_enter(&mut c);
    c.key_event(Code::Tab, Modifiers::ALT, true);
    assert!(c.switcher.is_some());
    c.read_guest();
    assert!(
        c.switcher.is_none(),
        "released hint left a stale chooser open"
    );
    assert_eq!(c.session.as_ref().unwrap().focused, Some(PROMPT));
    show(&mut c, FIRST);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));

    // A new hint can also be waiting in the mailbox on modifier release.
    show(&mut c, TOOL);
    send_enter(&mut c);
    c.key_event(Code::Tab, Modifiers::ALT, true);
    c.key_event(Code::AltLeft, Modifiers::empty(), false);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(TOOL));
    show(&mut c, FIRST);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(PROMPT));
    send_enter(&mut c);
    show(&mut c, FIRST);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));

    show(&mut c, TOOL);
    c.enter();
    wait_until(&mut c, |c| !c.state.windows.names.contains_key(&TOOL));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.enter();
    wait_until(&mut c, |c| c.state.windows.names.is_empty());
    assert!(c.state.error.is_none(), "{:?}", c.state.error);
    Ok(())
}

// Leave the resulting hint in the mailbox so tests can drive the same
// relative orderings as input and compositor wakeups in the event loop.
fn send_enter(c: &mut Client) {
    for down in [true, false] {
        c.key_event(Code::Enter, Modifiers::empty(), down);
    }
    let display = &c.session.as_ref().unwrap().display;
    assert!(display.wait_for_updates(std::time::Duration::from_secs(10)));
}

#[derive(Default)]
struct Editor {
    close: bool,
    /// From every configure.
    sizes: Vec<(i32, i32)>,
    mapped: Vec<wl_surface::WlSurface>,
    focus: Option<wl_surface::WlSurface>,
    pressed: Option<wl_surface::WlSurface>,
    input: input::Trace,
}

#[test]
#[ignore = "requires a private Wayland display"]
fn embedded_fallback_skips_unpainted_and_unmapped_documents() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return run_editor(Scenario::Remap);
    }
    let mut c = client(1440, 900);
    start_editor(
        &mut c,
        "embedded_fallback_skips_unpainted_and_unmapped_documents",
    )?;
    let other = WindowId {
        client: 0,
        number: 1,
    };
    let show = "[data-action='show:guest-0-1']";
    let files = "[data-action='show:files']";
    wait_until(&mut c, |c| {
        c.session.as_ref().unwrap().mapped(FIRST) && c.state.windows.names.contains_key(&other)
    });
    c.dom.resolve_at_time_origin();
    let key = c
        .state
        .windows
        .lookup(Content::Window(App::Guest(other)))
        .unwrap();
    c.click(show);
    c.click(files);
    c.click("#window-files [data-action=minimize]");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    assert!(!c.state.windows.shell.minimized(key));

    // The client commits its second document only after receiving Enter
    // on the first. A second Enter unmaps it without destroying its role.
    c.enter();
    wait_until(&mut c, |c| c.session.as_ref().unwrap().mapped(other));
    assert_eq!(
        c.session.as_ref().unwrap().focused,
        Some(FIRST),
        "a dismissed waiting window stole focus on its first frame"
    );
    c.dom.resolve_at_time_origin();
    c.click(show);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(other));
    c.enter();
    wait_until(&mut c, |c| !c.session.as_ref().unwrap().mapped(other));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    assert_eq!(
        c.state.windows.lookup(Content::Window(App::Guest(other))),
        Some(key)
    );
    assert!(!c.state.windows.shell.minimized(key));

    // An explicit selection can wait for the app, but cannot send it
    // keys. Leaving it before the remap must cancel any claim on focus.
    c.dom.resolve_at_time_origin();
    c.click(show);
    assert_eq!(c.state.windows.guest(), Some(other));
    assert_eq!(c.session.as_ref().unwrap().focused, None);
    assert_eq!(c.keyboard(), folio_shell::Keyboard::Desktop);
    c.key_event(Code::Tab, Modifiers::empty(), true);
    assert!(c.within(c.dom.get_focussed_node_id().unwrap(), "dock"));
    c.click(files);
    c.click("#window-files [data-action=close]");
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.enter();
    wait_until(&mut c, |c| c.session.as_ref().unwrap().mapped(other));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    assert_eq!(
        c.state.windows.lookup(Content::Window(App::Guest(other))),
        Some(key)
    );
    c.enter();
    wait_until(&mut c, |c| c.state.windows.names.is_empty());
    assert!(c.state.error.is_none(), "{:?}", c.state.error);
    Ok(())
}

impl Editor {
    fn enter(
        &mut self,
        queue: &mut wayland_client::EventQueue<Self>,
        target: &wl_surface::WlSurface,
    ) -> Result<()> {
        while self.pressed.is_none() {
            queue.blocking_dispatch(self)?;
        }
        assert_eq!(self.pressed.take().as_ref(), Some(target));
        Ok(())
    }
}

enum Scenario {
    Reattach,
    Save,
    Remap,
}

fn run_editor(scenario: Scenario) -> Result<()> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Editor>(&connection)?;
    let qh = &queue.handle();
    let compositor: wl_compositor::WlCompositor = globals.bind(qh, 1..=1, ())?;
    let shell: xdg_wm_base::XdgWmBase = globals.bind(qh, 1..=1, ())?;
    let dialogs: xdg_wm_dialog_v1::XdgWmDialogV1 = globals.bind(qh, 1..=1, ())?;
    let shm: wl_shm::WlShm = globals.bind(qh, 1..=1, ())?;
    let seat: wl_seat::WlSeat = globals.bind(qh, 1..=1, ())?;
    let _keyboard = seat.get_keyboard(qh, ());
    if let Scenario::Reattach = scenario {
        seat.get_pointer(qh, ());
    }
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
    if let Scenario::Reattach = scenario {
        return input::reattach(editor, queue, &editor_surface, &document, &seat);
    }
    if let Scenario::Remap = scenario {
        let other = compositor.create_surface(qh, ());
        let _role = role(&other);
        editor.enter(&mut queue, &editor_surface)?;
        other.commit();
        editor.enter(&mut queue, &other)?;
        other.attach(None, 0, 0);
        other.commit();
        editor.enter(&mut queue, &editor_surface)?;
        editor.mapped.retain(|surface| surface != &other);
        other.commit();
        return editor.enter(&mut queue, &editor_surface);
    }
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
    let mut enter = |target| editor.enter(&mut queue, target);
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
        match event {
            xdg_toplevel::Event::Close => {
                assert!(!state.close, "No secondary window was reviewed");
                state.close = true;
            }
            xdg_toplevel::Event::Configure { width, height, .. } => {
                state.sizes.push((width, height));
            }
            _ => {}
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
        state.input.key(&event);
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
