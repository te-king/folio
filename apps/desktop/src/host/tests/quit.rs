use super::*;
use crate::state::TICKETS;
use folio_wayland::ParentChange;
use keyboard_types::Modifiers;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Default)]
pub(super) struct CloseRequests(pub(super) AtomicUsize);
impl blitz_traits::shell::ShellProvider for CloseRequests {
    fn request_window_close(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}
pub(super) fn track(c: &mut Client) -> Arc<CloseRequests> {
    let requests = Arc::new(CloseRequests::default());
    c.dom.set_shell_provider(requests.clone());
    requests
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_quit_routes_pointer_and_keyboard_to_a_native_save_prompt_before_host_exit()
-> Result<()> {
    let script = r#"import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Gdk
editor = Gtk.Window(title="Editor")
editor.set_default_size(480, 300)
other = Gtk.Window(title="Other document")
background = Gtk.Window(title="Other tools", transient_for=other)
prompt = Gtk.Window(title="Save", transient_for=editor, modal=True)
prompt.set_default_size(240, 150)
button = Gtk.Button(label="Save")
prompt.add(button)
def ask(window, event):
    prompt.show_all()
    background.show_all()
    return True
def confirm(window, event):
    if event.keyval == Gdk.KEY_Return and button.get_label() == "Ready":
        background.destroy()
        prompt.destroy()
        editor.destroy()
    return True
editor.connect("delete-event", ask)
prompt.connect("key-press-event", confirm)
button.connect("clicked", lambda button: button.set_label("Ready"))
other.connect("destroy", Gtk.main_quit)
editor.show_all()
other.show_all()
Gtk.main()"#;
    let mut c = client(1280, 800);
    let closes = track(&mut c);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let argv: &[&[OsString]] = &[&["/usr/bin/python3".into(), "-c".into(), script.into()]];
    c.state.windows.launch(["Editor".into()], true);
    c.layout = Some(LayoutSession::open(path.clone(), argv, true, false)?);
    c.update();
    c.embed_ready(argv)?;
    let other = WindowId {
        client: 0,
        number: 1,
    };
    wait_until(&mut c, |c| {
        c.session.as_ref().unwrap().dimensions(other).is_some()
    });
    c.state.windows.hide(App::Guest(FIRST).owner());
    c.update();
    c.commit_layout();
    c.layout.as_ref().unwrap().flush()?;
    let before = std::fs::read(&path)?;
    c.request_quit();
    c.dom.resolve_at_time_origin();
    let prompt = WindowId {
        client: 0,
        number: 2,
    };
    let background = WindowId {
        client: 0,
        number: 3,
    };
    wait_until(&mut c, |c| {
        let session = c.session.as_ref().unwrap();
        session.dimensions(prompt).is_some() && session.dimensions(background).is_some()
    });
    assert_eq!(c.state.windows.native.depth(FIRST, prompt), Some(1));
    assert_eq!(c.state.windows.native.depth(other, background), Some(1));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(prompt));
    assert!(c.dom.get_element_by_id("wayland-0-3").is_none());
    assert_eq!(closes.0.load(Ordering::Relaxed), 0);
    assert!(c.dom.get_element_by_id("wayland-0-0").is_none());
    c.dom.resolve_at_time_origin();
    c.click("#wayland-0-2");
    c.enter();
    wait_until(&mut c, |_| closes.0.load(Ordering::Relaxed) > 0);
    assert_eq!(closes.0.load(Ordering::Relaxed), 1);
    assert!(c.state.windows.names.is_empty());
    assert!(c.layout.is_none());
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_quit_stops_on_refusal_and_can_be_retried() -> Result<()> {
    let mut c = client(1280, 800);
    let closes = track(&mut c);
    let second = WindowId::first(1);
    c.state.windows.launch(["One".into(), "Two".into()], true);
    let key = |id| c.state.windows.lookup(App::Guest(id).owner()).unwrap();
    let (a, b) = (key(FIRST), key(second));
    c.update();
    let editor = [
        "/usr/bin/python3".into(),
        "-c".into(),
        DECLINING_EDITOR.into(),
    ];
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let clients: &[&[OsString]] = &[&editor, &editor];
    c.layout = Some(LayoutSession::open(path.clone(), clients, true, false)?);
    c.embed_ready(clients)?;
    c.commit_layout();
    for (id, key) in [(FIRST, a), (second, b)] {
        c.layout.as_ref().unwrap().flush()?;
        let before = std::fs::read(&path)?;
        c.request_quit();
        c.dom.resolve_at_time_origin();
        wait_until(&mut c, |c| c.state.windows.shell.minimized(key));
        assert_eq!(c.session.as_ref().unwrap().focused, Some(id));
        assert_eq!(closes.0.load(Ordering::Relaxed), 0);
        assert_eq!(c.state.windows.names.contains_key(&FIRST), id == FIRST);
        assert!(c.state.windows.names.contains_key(&second));
        c.layout.as_ref().unwrap().flush()?;
        assert_eq!(std::fs::read(&path)?, before);
        c.dom.resolve_at_time_origin();
        c.tap("#dock button");
        assert!(c.state.dialog.is_none());
        c.layout.as_ref().unwrap().flush()?;
        let mut restored = client(1280, 800);
        restored
            .state
            .windows
            .launch(["One".into(), "Two".into()], true);
        LayoutSession::open(path.clone(), clients, false, false)?
            .restore(&mut restored.state.windows);
        assert!(restored.state.windows.shell.minimized(key));
        if id == second {
            assert!(!restored.state.windows.shell.minimized(a));
        }
    }
    c.request_quit();
    c.dom.resolve_at_time_origin();
    wait_until(&mut c, |_| closes.0.load(Ordering::Relaxed) > 0);
    assert_eq!(closes.0.load(Ordering::Relaxed), 1);
    assert!(c.state.windows.names.is_empty());
    Ok(())
}

const fn window(number: u32) -> WindowId {
    WindowId { client: 0, number }
}
/// Apply parent links, as a compositor update would.
fn link(d: &mut Desktop, links: impl IntoIterator<Item = (WindowId, WindowId)>) {
    let batch = FocusBatch {
        parents: links
            .into_iter()
            .map(|(child, parent)| (child, ParentChange::Set(Some(parent))))
            .collect(),
        ..Default::default()
    };
    d.windows.resolve_native_focus(None, batch, |_| true);
}
/// Close every window at once when asked, and check the order.
fn closes_in_order(d: &mut Desktop, order: impl IntoIterator<Item = WindowId>) -> Result<()> {
    let mut effect = d.request_quit()?;
    for expected in order {
        assert_eq!(effect, Effect::CloseClient(expected));
        assert_eq!(d.quit_window(), Some(expected));
        d.guest_exited(expected);
        effect = d.continue_quit(|_| true);
    }
    assert_eq!(effect, Effect::Quit);
    Ok(())
}

#[test]
fn quit_closes_dialogs_before_their_document() -> Result<()> {
    let d = &mut client(1280, 800).state;
    d.windows.launch(["Editor".into()], true);
    let (other, nested, dialog) = (window(1), window(2), window(3));
    for id in [other, nested, dialog] {
        d.guest_opened(id, "Document".into());
    }
    link(d, [(nested, dialog), (dialog, FIRST)]);
    closes_in_order(d, [nested, dialog, FIRST, other])
}

#[test]
fn quit_closes_modal_dialogs_first_and_others_in_order() -> Result<()> {
    let d = &mut client(1280, 800).state;
    d.windows.launch(["Editor".into()], true);
    let (tools, palette, save) = (window(1), window(2), window(3));
    for id in [tools, palette, save] {
        d.guest_opened(id, "Dialog".into());
    }
    link(d, [tools, palette, save].map(|id| (id, FIRST)));
    let batch = FocusBatch {
        modal: [(save, true)].into(),
        ..Default::default()
    };
    d.windows.resolve_native_focus(None, batch, |_| true);
    closes_in_order(d, [save, tools, palette, FIRST])
}

#[test]
fn quit_waits_for_a_save_prompt_and_covers_programs_that_open_meanwhile() -> Result<()> {
    let d = &mut client(1280, 800).state;
    let (second, third, prompt) = (WindowId::first(1), WindowId::first(2), window(1));
    d.windows.launch(["Editor".into(), "Terminal".into()], true);
    assert_eq!(d.request_quit()?, Effect::CloseClient(FIRST));
    assert_eq!(d.continue_quit(|_| true), Effect::None);
    // Updates arrive in window order, so the document may already be gone
    // when its prompt first paints.
    d.guest_exited(FIRST);
    d.guest_opened(prompt, "Save".into());
    assert_eq!(d.continue_quit(|_| true), Effect::None);
    assert_eq!(d.quit_window(), Some(prompt));
    d.guest_exited(prompt);
    assert_eq!(d.continue_quit(|_| true), Effect::CloseClient(second));
    d.guest_opened(third, "Other app".into());
    assert_eq!(d.continue_quit(|_| true), Effect::None);
    d.guest_exited(second);
    assert_eq!(d.continue_quit(|_| true), Effect::CloseClient(third));
    d.guest_exited(third);
    assert_eq!(d.continue_quit(|_| true), Effect::Quit);
    Ok(())
}

#[test]
fn quit_follows_nested_prompts_of_the_closing_document_only() -> Result<()> {
    let d = &mut client(1280, 800).state;
    d.windows.launch(["Editor".into()], true);
    let (other, dialog, nested, extra) = (window(1), window(2), window(3), window(4));
    d.guest_opened(other, "Other".into());
    assert_eq!(d.request_quit()?, Effect::CloseClient(FIRST));
    for id in [dialog, nested, extra] {
        d.guest_opened(id, "Tools".into());
    }
    link(d, [(dialog, FIRST), (nested, dialog), (extra, other)]);
    let batch = FocusBatch {
        modal: [(extra, true)].into(),
        ..Default::default()
    };
    d.windows.resolve_native_focus(None, batch, |_| true);
    // A window cannot take input until it has painted.
    for (mapped, expected) in [
        (vec![FIRST, extra], FIRST),
        (vec![FIRST, extra, dialog], dialog),
        (vec![FIRST, extra, dialog, nested], nested),
    ] {
        assert_eq!(d.continue_quit(|id| mapped.contains(&id)), Effect::None);
        assert_eq!(d.quit_window(), Some(expected));
    }
    d.guest_exited(nested);
    assert_eq!(d.continue_quit(|_| true), Effect::None);
    assert_eq!(d.quit_window(), Some(dialog));
    link(d, [(dialog, other)]);
    assert_eq!(d.continue_quit(|_| true), Effect::None);
    assert_eq!(d.quit_window(), Some(FIRST));
    // The other document's dialogs now close in turn, like any other window.
    d.guest_exited(FIRST);
    assert_eq!(d.continue_quit(|_| true), Effect::CloseClient(extra));
    Ok(())
}

#[test]
fn quit_is_immediate_without_programs_and_can_skip_a_stuck_one() {
    let mut c = client(1280, 800);
    let closes = track(&mut c);
    c.click(".ask");
    c.request_quit();
    assert_eq!(closes.0.load(Ordering::Relaxed), 1);

    c.state.windows.launch(["Stuck".into()], true);
    c.update();
    c.request_quit();
    c.dom.resolve_at_time_origin();
    assert_eq!(closes.0.load(Ordering::Relaxed), 1);
    c.tap("#dock [data-action=quit-now]");
    assert_eq!(closes.0.load(Ordering::Relaxed), 2);
}

#[test]
fn quit_can_stop_on_a_minimized_client_without_losing_focus_or_edits() -> Result<()> {
    let mut c = client(320, 480);
    let closes = track(&mut c);
    let owner = App::Guest(FIRST);
    c.state
        .windows
        .launch(["Editor".into(), "Terminal".into()], true);
    c.state.install(owner, TICKETS.into())?;
    c.state.panel_command(owner, "increase:price", "")?;
    c.state.windows.hide(owner.owner());
    c.state.windows.activate(App::FILES.owner());
    let order = c.state.windows.recent().collect::<Vec<_>>();
    let key = c.state.windows.lookup(owner.owner()).unwrap();
    c.update();
    for stop in 0..3 {
        c.request_quit();
        c.dom.resolve_at_time_origin();
        assert_eq!(c.keyboard(), folio_shell::Keyboard::Window(key));
        assert!(c.dom.get_element_by_id("wayland-0-0").is_some());
        assert!(c.dom.get_element_by_id("wayland-1-0").is_none());
        assert!(c.dom.query_selector(".modal").unwrap().is_none());
        for button in ["cancel", "quit-now"] {
            let r = c.rect(&format!("#dock [data-action={button}]"));
            assert!(
                r.x >= 0. && r.x + r.width <= 320. && r.y + r.height <= 480.,
                "{r:?}"
            );
        }
        if stop == 0 {
            let pixels = render(&mut c.dom, 320, 480);
            let mut fresh = parse(&view::page(&c.state), 320, 480);
            assert!(pixels == render(&mut fresh, 320, 480));
        }
        match stop {
            0 => c.tap("#dock button"),
            1 => c.key_event(Code::Escape, Modifiers::empty(), true),
            _ => c.request_quit(),
        }
        assert!(c.state.dialog.is_none());
        assert!(c.state.windows.shell.minimized(key));
        assert_eq!(c.state.windows.recent().collect::<Vec<_>>(), order);
        assert_eq!(c.state.windows.active(), Some(App::FILES.owner()));
        assert!(
            c.state
                .panels
                .get(owner)
                .is_some_and(|layer| layer.values.get("price") == Some(60))
        );
        assert_eq!(closes.0.load(Ordering::Relaxed), 0);
    }
    c.state.guest_exited(FIRST);
    assert_eq!(c.state.continue_quit(|_| true), Effect::None);
    Ok(())
}
