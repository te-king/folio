//! GTK programs with several documents and nested dialogs.
use super::*;
use std::time::{Duration, Instant};

fn dialog_client(width: u32, height: u32, include_files: bool, setup: &str) -> Result<Client> {
    let script = format!(
        r#"import gi
gi.require_version("Gtk","3.0")
from gi.repository import Gtk, Gdk
def window(title, parent=None):
    w = Gtk.Window(title=title, transient_for=parent)
    w.set_default_size(360, 210)
    w.add(Gtk.Button(label=title))
    return w
editor = window("Editor")
{setup}
Gtk.main()"#
    );
    let mut c = client(width, height);
    c.state.windows.launch(["Editor".into()], include_files);
    c.update();
    c.embed_ready(&[&["/usr/bin/python3".into(), "-c".into(), script.into()]])?;
    Ok(c)
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_native_dialog_tracks_its_document_and_live_parent_changes() -> Result<()> {
    let setup = r#"
other = window("Other document")
background = window("Other tools", other)
dialog = window("Save", editor)
nested = window("Choose folder", dialog)
def open_tool(button):
    if background.get_visible():
        dialog.show_all()
    else:
        background.show_all()
editor.get_child().connect("clicked", open_tool)
dialog.get_child().connect("clicked", lambda button: nested.show_all())
def change_parent(button):
    if dialog.get_visible():
        dialog.hide()
    elif nested.get_transient_for() != other:
        nested.set_transient_for(other)
    else:
        nested.destroy()
def acknowledge(window, event):
    if event.keyval == Gdk.KEY_Return:
        background.destroy()
    return True
other.connect("key-press-event", acknowledge)
nested.get_child().connect("clicked", change_parent)
editor.show_all()
other.show_all()
"#;
    let mut c = dialog_client(390, 844, false, setup)?;
    let window = |number| WindowId { client: 0, number };
    let (other, background, dialog, nested) = (window(1), window(2), window(3), window(4));
    let mapped = |c: &mut Client, id| {
        wait_until(c, |c| c.session.as_ref().unwrap().dimensions(id).is_some());
        c.dom.resolve_at_time_origin();
    };
    mapped(&mut c, other);
    c.state.windows.activate(App::Guest(FIRST).owner());
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#wayland-0-0");
    mapped(&mut c, background);
    assert_eq!(c.state.windows.native.depth(other, background), Some(1));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    c.click("#wayland-0-0");
    mapped(&mut c, dialog);
    assert_eq!(c.session.as_ref().unwrap().focused, Some(dialog));
    c.click("#wayland-0-3");
    mapped(&mut c, nested);
    assert_eq!(c.state.windows.native.depth(FIRST, nested), Some(2));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(nested));
    // A parent-only dispatch may have no paint work. Wait for the link
    // itself, including implicit adoption when the middle window unmaps.
    for parent in [FIRST, other] {
        c.click("#wayland-0-4");
        let start = Instant::now();
        while c.state.windows.native.depth(parent, nested) != Some(1) {
            let remaining = Duration::from_secs(10).saturating_sub(start.elapsed());
            assert!(
                !remaining.is_zero()
                    && c.session
                        .as_ref()
                        .unwrap()
                        .display
                        .wait_for_updates(remaining),
                "No reparent to {parent}"
            );
            c.read_guest();
        }
        c.dom.resolve_at_time_origin();
        assert_eq!(c.session.as_ref().unwrap().focused, Some(nested));
    }
    assert_eq!(c.state.windows.native.depth(FIRST, nested), None);

    // Return to the dialog via a different document. Its current parent
    // must win over the shell's most recent window when the dialog closes.
    for id in [FIRST, nested] {
        c.state.windows.activate(App::Guest(id).owner());
        c.update();
    }
    c.dom.resolve_at_time_origin();
    c.click("#wayland-0-4");
    wait_until(&mut c, |c| !c.state.windows.names.contains_key(&nested));
    assert_eq!(c.state.windows.guest(), Some(other));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(other));
    assert_eq!(c.state.target(), App::Guest(other));
    c.enter();
    wait_until(&mut c, |c| !c.state.windows.names.contains_key(&background));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(other));
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_native_dialog_skips_minimized_ancestors_and_respects_a_switch() -> Result<()> {
    let setup = r#"
save = window("Save", editor)
folder = window("Choose folder", save)
editor.get_child().connect("clicked", lambda _: save.show_all())
save.get_child().connect("clicked", lambda _: folder.show_all())
folder.get_child().connect("clicked", lambda _: folder.destroy())
editor.show_all()
"#;
    let mut c = dialog_client(1280, 800, true, setup)?;
    let save = WindowId {
        client: 0,
        number: 1,
    };
    let folder = WindowId {
        client: 0,
        number: 2,
    };
    // A third tile resizes the client. Drive the same configure and
    // buffer exchange as the live host before clicking the new centre.
    let settle = |c: &mut Client| {
        c.dom.resolve_at_time_origin();
        if !c.session.as_mut().unwrap().sync_layout(&c.dom) {
            wait_until(c, |c| c.session.as_mut().unwrap().sync_layout(&c.dom));
        }
    };
    for (button, id) in [("#wayland-0-0", save), ("#wayland-0-1", folder)] {
        settle(&mut c);
        c.click(button);
        wait_until(&mut c, |c| c.session.as_ref().unwrap().focused == Some(id));
    }

    c.state.windows.hide(Content::Window(App::Guest(save)));
    c.state.windows.activate(App::FILES.owner());
    c.state.windows.activate(App::Guest(folder).owner());
    c.update();
    settle(&mut c);
    c.click("#wayland-0-2");
    wait_until(&mut c, |c| !c.state.windows.names.contains_key(&folder));
    let key = c
        .state
        .windows
        .lookup(Content::Window(App::Guest(save)))
        .unwrap();
    assert!(c.state.windows.shell.minimized(key));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));

    // The minimized intermediate dialog still belongs to the editor,
    // but closing it in the background cannot displace Files.
    c.state.windows.activate(App::FILES.owner());
    c.update();
    c.session.as_ref().unwrap().display.control(save).close();
    wait_until(&mut c, |c| !c.state.windows.names.contains_key(&save));
    assert_eq!(c.state.windows.active(), Some(App::FILES.owner()));
    assert!(c.session.as_ref().unwrap().focused.is_none());
    Ok(())
}

#[test]
#[ignore = "requires GTK3 and PyGObject"]
fn interaction_native_dialog_replacement_keeps_input_with_its_document() -> Result<()> {
    let setup = r#"
other = window("Other document")
save = window("Save", editor)
overwrite = window("Replace file?", editor)
background = window("Other tools", other)
def replace(button):
    overwrite.show_all()
    background.show_all()
    save.destroy()
def confirm(window, event):
    if event.keyval == Gdk.KEY_Return:
        overwrite.destroy()
    return True
editor.get_child().connect("clicked", lambda _: save.show_all())
save.get_child().connect("clicked", replace)
overwrite.connect("key-press-event", confirm)
editor.show_all()
other.show_all()
"#;
    let mut c = dialog_client(390, 844, false, setup)?;
    let window = |number| WindowId { client: 0, number };
    let (other, save, overwrite, background) = (window(1), window(2), window(3), window(4));
    wait_until(&mut c, |c| c.session.as_ref().unwrap().mapped(other));
    c.state.windows.activate(App::Guest(FIRST).owner());
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#wayland-0-0");
    wait_until(&mut c, |c| {
        c.session.as_ref().unwrap().focused == Some(save)
    });
    c.dom.resolve_at_time_origin();
    c.click("#wayland-0-2");
    wait_until(&mut c, |c| {
        let session = c.session.as_ref().unwrap();
        !c.state.windows.names.contains_key(&save)
            && session.mapped(overwrite)
            && session.mapped(background)
    });
    assert_eq!(c.state.windows.native.depth(FIRST, overwrite), Some(1));
    assert_eq!(c.state.windows.native.depth(other, background), Some(1));
    assert_eq!(c.state.windows.guest(), Some(overwrite));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(overwrite));
    c.enter();
    wait_until(&mut c, |c| !c.state.windows.names.contains_key(&overwrite));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(FIRST));
    Ok(())
}
