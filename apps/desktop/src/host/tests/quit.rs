mod modal;

use super::*;
use crate::state::{Dialog, Presentation, SEARCH, TICKETS};
use anyhow::bail;
use folio_wayland::ParentChange;
use keyboard_types::Modifiers;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct CloseRequests(AtomicUsize);
impl blitz_traits::shell::ShellProvider for CloseRequests {
    fn request_window_close(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}
fn track(c: &mut Client) -> Arc<CloseRequests> {
    let requests = Arc::new(CloseRequests::default());
    c.dom.set_shell_provider(requests.clone());
    requests
}

#[test]
fn quit_reviews_each_owner_once_and_keeps_the_editor_and_layout() -> Result<()> {
    let mut c = client(Mode::Both, 1280, 800);
    let closes = track(&mut c);
    let extra = App::FilesWindow(2);
    c.state.command(App::Files, "new-files", "")?;
    c.state.install(extra, TICKETS.into())?;
    c.state.place_panel(extra, Presentation::Window)?;
    c.state.panel_command(extra, "increase:price", "")?;
    c.state.windows.hide(c.state.panel_target(extra));
    c.state.windows.hide(extra.owner());
    c.state.install(App::Files, SEARCH.into())?;
    c.state.place_panel(App::Files, Presentation::Popup)?;
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-query");
    c.send(UiEventData::Paste("Private query".into()));
    let editor = c.dom.get_element_by_id("files-query").unwrap();
    let order = c.state.windows.recent().collect::<Vec<_>>();
    for _ in 0..2 {
        c.request_quit();
        c.dom.resolve_at_time_origin();
        let Some(Dialog::Quit(review)) = &c.state.dialog else {
            bail!("Missing quit review")
        };
        let losses = review.losses().collect::<Vec<_>>();
        assert_eq!(losses.len(), 2);
        assert_eq!(losses[0].0, App::Files);
        assert_eq!(losses[0].1.discarded, ["query"]);
        assert_eq!(losses[1].0, extra);
        assert_eq!(losses[1].1.discarded, ["price"]);
        let node = c.dom.query_selector(".modal").unwrap().unwrap();
        let text = c.dom.get_node(node).unwrap().text_content();
        assert!(
            text.contains("Files · 2") && !text.contains("Private query"),
            "{text}"
        );
        assert_eq!(closes.0.load(Ordering::Relaxed), 0);
    }
    c.enter();
    assert!(c.state.dialog.is_none());
    assert_eq!(c.dom.get_focussed_node_id(), Some(editor));
    assert_eq!(c.state.windows.recent().collect::<Vec<_>>(), order);
    assert_eq!(
        c.state.layer(App::Files).unwrap().draft.as_deref(),
        Some("Private query")
    );
    c.request_quit();
    c.dom.resolve_at_time_origin();
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert_eq!(c.dom.get_focussed_node_id(), Some(editor));
    assert_eq!(closes.0.load(Ordering::Relaxed), 0);
    c.request_quit();
    c.dom.resolve_at_time_origin();
    c.tap("[data-action=confirm-quit]");
    assert_eq!(closes.0.load(Ordering::Relaxed), 1);
    assert!(c.state.command(App::Files, "confirm-quit", "").is_err());
    assert_eq!(c.state.windows.recent().collect::<Vec<_>>(), order);
    Ok(())
}

#[test]
fn quit_native_warning_survives_resize_and_expires_on_arrival_or_exit() -> Result<()> {
    let mut c = client(Mode::Files, 1280, 800);
    let closes = track(&mut c);
    c.state
        .windows
        .launch(["Editor".into(), "Editor".into()], true);
    for id in [FIRST, WindowId::first(1)] {
        let owner = App::Guest(id);
        c.state.install(owner, TICKETS.into())?;
        c.state.panel_command(owner, "increase:price", "")?;
        c.state.windows.hide(owner.owner());
    }
    c.state.windows.activate(App::Files.owner());
    c.state.install(App::Files, SEARCH.into())?;
    c.state.edit(App::Files, "Demo".into());
    c.state.install(App::Local, TICKETS.into())?;
    c.state.panel_command(App::Local, "increase:price", "")?;
    c.state.windows.hide(App::Local.owner());
    c.update();
    c.request_quit();
    for (w, h) in [(1280, 800), (390, 844), (320, 480)] {
        c.dom
            .set_viewport(Viewport::new(w, h, 1., ColorScheme::Light));
        c.resize_desktop();
        let pixels = render(&mut c.dom, w, h);
        let page = view::page(&c.state);
        assert!(page.contains("Editor · 1") && page.contains("Editor · 2"));
        let mut fresh = parse(&page, w, h);
        assert!(pixels == render(&mut fresh, w, h));
        let list = c.rect(".quit-losses");
        if h >= 800 {
            let last = c.rect(".quit-losses .draft-impact:last-child");
            assert!(
                last.y + last.height <= list.y + list.height,
                "{w}: {last:?} {list:?}"
            );
        }
        let modal = c.rect(".modal");
        let close = c.rect(".modal .heading button");
        assert!(close.width >= 44. && close.height >= 44.);
        for button in ["cancel", "confirm-quit"] {
            let rect = c.rect(&format!(".replace-actions [data-action={button}]"));
            assert!(
                rect.width >= 44.
                    && rect.height >= 44.
                    && rect.x >= 0.
                    && rect.x + rect.width <= w as f64
            );
            assert!(
                rect.y >= list.y + list.height
                    && rect.y + rect.height <= modal.y + modal.height
                    && rect.y + rect.height <= h as f64,
                "{w}: {rect:?} {modal:?}"
            );
        }
    }
    let top = c.rect(".quit-owner").y;
    c.key_event(Code::PageDown, Modifiers::empty(), true);
    assert!(c.rect(".quit-owner").y < top);
    c.tap(".replace-actions [data-action=cancel]");
    assert!(c.state.dialog.is_none());
    c.request_quit();
    c.state.guest_exited(FIRST);
    c.update();
    assert!(c.state.dialog.is_none());
    c.request_quit();
    c.state
        .guest_opened(WindowId::first(2), "New window".into());
    c.update();
    assert!(c.state.dialog.is_none());
    assert_eq!(closes.0.load(Ordering::Relaxed), 0);
    Ok(())
}

#[test]
fn quit_does_not_drop_an_open_dialog_or_its_unsubmitted_text() {
    let mut c = client(Mode::Calendar, 1280, 800);
    let closes = track(&mut c);
    c.click("[data-action=new]");
    c.send(UiEventData::Paste("Private event".into()));
    let editor = c.dom.get_element_by_id("editor").unwrap();
    c.request_quit();
    c.dom.resolve_at_time_origin();
    c.click(".toast button");
    assert!(matches!(c.state.dialog, Some(Dialog::Draft(..))));
    assert!(c.state.error.is_none());
    assert_eq!(c.dom.get_element_by_id("editor"), Some(editor));
    c.click(".modal [data-action=save]");
    assert_eq!(
        c.state.calendar.events.last().unwrap().title,
        "Private event"
    );
    c.click("#window-calendar [data-action=close]");
    c.request_quit();
    c.dom.resolve_at_time_origin();
    assert!(matches!(
        &c.state.dialog,
        Some(Dialog::Quit(review)) if review.calendar_changes
    ));
    assert!(!view::page(&c.state).contains("Private event"));
    c.enter();
    assert_eq!(closes.0.load(Ordering::Relaxed), 0);
}

#[test]
fn quit_ends_clean_workspaces_immediately_after_reverting_edits() -> Result<()> {
    let mut c = client(Mode::Files, 390, 844);
    let closes = track(&mut c);
    c.state.install(App::Files, SEARCH.into())?;
    c.state.edit(App::Files, "Draft".into());
    c.state.edit(App::Files, String::new());
    c.request_quit();
    assert!(c.state.dialog.is_none());
    assert_eq!(closes.0.load(Ordering::Relaxed), 1);
    Ok(())
}

#[test]
fn quit_waits_for_the_whole_save_dialog_batch_and_never_closes_new_windows() -> Result<()> {
    let mut c = client(Mode::Files, 1280, 800);
    let d = &mut c.state;
    let second = WindowId::first(1);
    let prompt = WindowId {
        client: 0,
        number: 1,
    };
    d.windows.launch(["Editor".into(), "Terminal".into()], true);
    d.request_quit()?;
    assert!(matches!(
        d.command(d.context, "confirm-quit", "")?,
        CommandEffect::CloseGuest(FIRST)
    ));
    assert!(matches!(
        d.command(d.context, "confirm-quit", "")?,
        CommandEffect::Unchanged
    ));
    assert!(matches!(
        d.after_guest_updates(|_| true)?,
        CommandEffect::Unchanged
    ));
    // Wayland coalesces and orders updates by window ID. The old surface
    // may already be gone when the prompt first presents.
    d.guest_exited(FIRST);
    d.guest_opened(prompt, "Save".into());
    assert!(matches!(
        d.after_guest_updates(|_| true)?,
        CommandEffect::Unchanged
    ));
    assert_eq!(d.quit_window().unwrap().1, prompt);
    d.guest_exited(prompt);
    assert!(
        matches!(d.after_guest_updates(|_| true)?, CommandEffect::CloseGuest(id) if id == second)
    );
    assert!(matches!(
        d.after_guest_updates(|_| true)?,
        CommandEffect::Unchanged
    ));
    d.guest_opened(WindowId::first(2), "Other app".into());
    assert!(d.dialog.is_none());
    d.guest_exited(second);
    assert!(matches!(
        d.after_guest_updates(|_| true)?,
        CommandEffect::Unchanged
    ));
    Ok(())
}

#[test]
fn quit_can_stop_on_a_minimized_client_without_losing_focus_or_edits() -> Result<()> {
    let mut c = client(Mode::Files, 320, 480);
    let closes = track(&mut c);
    let owner = App::Guest(FIRST);
    c.state
        .windows
        .launch(["Editor".into(), "Terminal".into()], true);
    c.state.install(owner, TICKETS.into())?;
    c.state.panel_command(owner, "increase:price", "")?;
    c.state.windows.hide(owner.owner());
    c.state.activate_owner(App::Files);
    let order = c.state.windows.recent().collect::<Vec<_>>();
    let key = c.state.windows.lookup(owner.owner()).unwrap();
    c.update();
    for stop in 0..3 {
        c.request_quit();
        c.dom.resolve_at_time_origin();
        c.tap("[data-action=confirm-quit]");
        assert_eq!(c.keyboard(), folio_shell::Keyboard::Window(key));
        assert!(c.dom.get_element_by_id("wayland-0-0").is_some());
        assert!(c.dom.get_element_by_id("wayland-1-0").is_none());
        assert!(c.dom.query_selector(".modal").unwrap().is_none());
        let cancel = c.rect("#dock button");
        assert!(
            cancel.x >= 0. && cancel.x + cancel.width <= 320. && cancel.y + cancel.height <= 480.,
            "{cancel:?}"
        );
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
        assert_eq!(c.state.windows.active(), Some(App::Files.owner()));
        assert!(
            c.state
                .layer(owner)
                .is_some_and(|layer| layer.values.get("price") == Some(60))
        );
        assert_eq!(closes.0.load(Ordering::Relaxed), 0);
    }
    c.state.guest_exited(FIRST);
    assert!(matches!(
        c.state.after_guest_updates(|_| true)?,
        CommandEffect::Unchanged
    ));
    Ok(())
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
    let mut c = client(Mode::Files, 1280, 800);
    let closes = track(&mut c);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("layout.json");
    let argv: &[&[OsString]] = &[&["/usr/bin/python3".into(), "-c".into(), script.into()]];
    c.state.windows.launch(["Editor".into()], true);
    c.layout = Some(LayoutSession::open(
        path.clone(),
        crate::windows::Launches::new(argv, &[])?,
        true,
        false,
    )?);
    c.update();
    c.embed(argv)?;
    c.session.as_ref().unwrap().snapshot()?;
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
    c.tap("[data-action=confirm-quit]");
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
fn interaction_quit_stops_on_refusal_and_only_retries_with_fresh_consent() -> Result<()> {
    let mut c = client(Mode::Files, 1280, 800);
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
    let launches = || crate::windows::Launches::new(clients, &["one".into(), "two".into()]);
    c.layout = Some(LayoutSession::open(path.clone(), launches()?, true, false)?);
    c.embed(clients)?;
    c.session.as_ref().unwrap().snapshot()?;
    c.commit_layout();
    for (id, key) in [(FIRST, a), (second, b)] {
        c.layout.as_ref().unwrap().flush()?;
        let before = std::fs::read(&path)?;
        c.request_quit();
        c.dom.resolve_at_time_origin();
        c.tap("[data-action=confirm-quit]");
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
        let mut restored = client(Mode::Files, 1280, 800);
        restored
            .state
            .windows
            .launch(["One".into(), "Two".into()], true);
        LayoutSession::open(path.clone(), launches()?, false, false)?
            .restore(&mut restored.state.windows, c.state.windows.shell.area());
        assert!(restored.state.windows.shell.minimized(key));
        if id == second {
            assert!(!restored.state.windows.shell.minimized(a));
        }
    }
    c.request_quit();
    c.dom.resolve_at_time_origin();
    c.tap("[data-action=confirm-quit]");
    wait_until(&mut c, |_| closes.0.load(Ordering::Relaxed) > 0);
    assert_eq!(closes.0.load(Ordering::Relaxed), 1);
    assert!(c.state.windows.names.is_empty());
    Ok(())
}

#[test]
fn quit_reviews_each_document_and_closes_its_existing_dialogs_first() -> Result<()> {
    let mut c = client(Mode::Files, 1280, 800);
    let d = &mut c.state;
    d.windows.launch(["Editor".into()], true);
    let window = |number| WindowId { client: 0, number };
    let (other, nested, dialog) = (window(1), window(2), window(3));
    for id in [other, nested, dialog] {
        d.guest_opened(id, "Document".into());
    }
    // Reparent an older dialog below a newer one. The independent
    // document keeps its own place after the entire first family.
    d.windows.resolve_native_focus(
        None,
        FocusBatch {
            parents: [
                (nested, ParentChange::Set(Some(dialog))),
                (dialog, ParentChange::Set(Some(FIRST))),
            ]
            .into(),
            ..Default::default()
        },
        |_| true,
    );
    d.request_quit()?;
    let mut effect = d.command(d.context, "confirm-quit", "")?;
    for expected in [nested, dialog, FIRST, other] {
        assert!(matches!(effect, CommandEffect::CloseGuest(id) if id == expected));
        assert_eq!(d.quit_window().unwrap().1, expected);
        d.guest_exited(expected);
        effect = d.after_guest_updates(|_| true)?;
    }
    assert!(matches!(effect, CommandEffect::Quit));
    Ok(())
}

#[test]
fn quit_prioritizes_reviewed_modal_dialogs_and_preserves_plain_sibling_order() -> Result<()> {
    let mut c = client(Mode::Files, 1280, 800);
    let d = &mut c.state;
    d.windows.launch(["Editor".into()], true);
    let window = |number| WindowId { client: 0, number };
    let (tools, palette, save) = (window(1), window(2), window(3));
    for id in [tools, palette, save] {
        d.guest_opened(id, "Dialog".into());
    }
    let parents = [tools, palette, save].map(|id| (id, ParentChange::Set(Some(FIRST))));
    d.windows.resolve_native_focus(
        None,
        FocusBatch {
            parents: parents.into(),
            ..Default::default()
        },
        |_| true,
    );
    d.request_quit()?;
    d.windows.resolve_native_focus(
        None,
        FocusBatch {
            modal: [(save, true)].into(),
            ..Default::default()
        },
        |_| true,
    );
    let mut effect = d.command(d.context, "confirm-quit", "")?;
    for expected in [save, tools, palette, FIRST] {
        assert!(matches!(effect, CommandEffect::CloseGuest(id) if id == expected));
        d.guest_exited(expected);
        effect = d.after_guest_updates(|_| true)?;
    }
    assert!(matches!(effect, CommandEffect::Quit));
    Ok(())
}

#[test]
fn quit_follows_nested_prompts_and_stops_before_another_documents_new_dialog() -> Result<()> {
    let mut c = client(Mode::Files, 1280, 800);
    let d = &mut c.state;
    d.windows.launch(["Editor".into()], true);
    let window = |number| WindowId { client: 0, number };
    let (other, dialog, nested, extra) = (window(1), window(2), window(3), window(4));
    d.guest_opened(other, "Other".into());
    d.request_quit()?;
    assert!(matches!(
        d.command(d.context, "confirm-quit", "")?,
        CommandEffect::CloseGuest(FIRST)
    ));
    let mut batch = FocusBatch::default();
    for (id, parent) in [(dialog, FIRST), (nested, dialog), (extra, other)] {
        d.guest_opened(id, "Tools".into());
        batch.parents.insert(id, ParentChange::Set(Some(parent)));
    }
    // Another document's modal prompt has no claim on the reviewed owner.
    batch.modal.insert(extra, true);
    d.windows
        .resolve_native_focus(None, batch, |id| [FIRST, extra].contains(&id));
    // Announcing a toplevel does not make it ready for keyboard input.
    for (mapped, expected) in [
        (vec![FIRST, extra], FIRST),
        (vec![FIRST, extra, dialog], dialog),
        (vec![FIRST, extra, dialog, nested], nested),
    ] {
        assert!(matches!(
            d.after_guest_updates(|id| mapped.contains(&id))?,
            CommandEffect::Unchanged
        ));
        assert_eq!(d.quit_window().unwrap().1, expected);
    }
    d.guest_exited(nested);
    assert!(matches!(
        d.after_guest_updates(|_| true)?,
        CommandEffect::Unchanged
    ));
    assert_eq!(d.quit_window().unwrap().1, dialog);
    d.windows.resolve_native_focus(
        None,
        FocusBatch {
            parents: [(dialog, ParentChange::Set(Some(other)))].into(),
            ..Default::default()
        },
        |_| true,
    );
    assert!(matches!(
        d.after_guest_updates(|_| true)?,
        CommandEffect::Unchanged
    ));
    assert_eq!(d.quit_window().unwrap().1, FIRST);
    d.guest_exited(FIRST);
    assert!(d.after_guest_updates(|_| true).is_err());
    assert!(d.dialog.is_none());
    assert!(matches!(
        d.after_guest_updates(|_| true)?,
        CommandEffect::Unchanged
    ));
    for id in [other, dialog, extra] {
        assert!(d.windows.names.contains_key(&id));
    }
    Ok(())
}
