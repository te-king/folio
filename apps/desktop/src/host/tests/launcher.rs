//! The list of installed programs, driven through the real document.
use super::*;
use crate::programs::Catalog;
use keyboard_types::Modifiers;
use std::{fs, path::Path};

fn install(dir: &Path, id: &str, name: &str, exec: &str) {
    let text = format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n");
    fs::write(dir.join(format!("{id}.desktop")), text).unwrap();
}
fn with_programs(dir: &Path, w: u32, h: u32) -> Client {
    let mut d = desktop();
    d.programs = Catalog::in_dirs([dir.to_owned()]);
    open(d, w, h)
}
fn selected(c: &Client) -> String {
    let id = c
        .dom
        .query_selector("#programs .selected span")
        .unwrap()
        .unwrap();
    c.dom.get_node(id).unwrap().text_content()
}
fn open_list(c: &mut Client) {
    c.key_event(Code::Space, Modifiers::CONTROL | Modifiers::ALT, true);
    assert!(c.state.launcher().is_some());
}

#[test]
fn typing_and_arrows_choose_a_program_and_failures_are_reported() {
    let temp = tempfile::tempdir().unwrap();
    for n in 10..40 {
        let name = format!("Program {n}");
        install(temp.path(), &name, &name, "/nonexistent/folio-test");
    }
    let mut c = with_programs(temp.path(), 1280, 800);
    open_list(&mut c);
    assert_eq!(selected(&c), "Program 10");
    let field = c.dom.get_focussed_node_id().unwrap();

    // The selected row stays in view in both directions.
    let list = c.rect("#programs");
    for (steps, code) in [
        (1, Code::ArrowUp),
        (20, Code::ArrowUp),
        (15, Code::ArrowDown),
    ] {
        for _ in 0..steps {
            c.key_event(code, Modifiers::empty(), true);
        }
        c.dom.resolve_at_time_origin();
        let row = c.rect("#programs .selected");
        assert!(
            row.y >= list.y - 0.5 && row.y + row.height <= list.y + list.height + 0.5,
            "{row:?} outside {list:?}"
        );
    }

    c.send(UiEventData::Paste("program 2".into()));
    assert_eq!(c.dom.get_focussed_node_id(), Some(field));
    assert_eq!(selected(&c), "Program 20");
    c.key_event(Code::ArrowDown, Modifiers::empty(), true);
    assert_eq!(selected(&c), "Program 21");
    c.enter();
    assert!(c.state.dialog.is_none());
    assert!(c.state.error.as_ref().unwrap().contains("folio-test"));
    assert!(c.state.windows.names.is_empty());

    // Enter without a match does nothing. Escape closes the list.
    open_list(&mut c);
    c.send(UiEventData::Paste("missing".into()));
    c.enter();
    assert!(c.state.launcher().is_some());
    c.key_event(Code::Escape, Modifiers::empty(), true);
    assert!(c.state.dialog.is_none());
}

#[test]
#[ignore = "requires weston-terminal on PATH"]
fn embedded_programs_start_from_the_list_and_return_to_their_place() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let apps = temp.path().join("apps");
    fs::create_dir(&apps)?;
    install(
        &apps,
        "term",
        "Terminal",
        "weston-terminal --shell=/bin/cat",
    );
    let mut c = with_programs(&apps, 1280, 800);
    let file = temp.path().join("layout.json");
    c.layout = Some(LayoutSession::open(file, &[], true, false)?);
    let start = |c: &mut Client, client| {
        c.click("[data-action=programs]");
        c.click("#programs .choice");
        let id = WindowId::first(client);
        assert_eq!(c.state.windows.guest(), Some(id));
        wait_until(c, |c| c.session.as_ref().unwrap().mapped(id));
        assert_eq!(c.session.as_ref().unwrap().focused, Some(id));
        c.dom.resolve_at_time_origin();
        id
    };
    let first = start(&mut c, 0);
    let header = format!("#window-native-{first} header");
    c.drag(&header, 90., 70.);
    let placed = c.rect(&format!("#window-native-{first}"));
    let second = start(&mut c, 1);
    assert_ne!(c.rect(&format!("#window-native-{second}")).x, placed.x);

    c.session.as_ref().unwrap().display.control(first).close();
    wait_until(&mut c, |c| !c.state.windows.names.contains_key(&first));
    c.dom.resolve_at_time_origin();
    assert!(c.state.error.is_none());
    let third = start(&mut c, 2);
    let back = c.rect(&format!("#window-native-{third}"));
    assert_eq!((back.x, back.y), (placed.x, placed.y));
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal and weston-simple-shm on PATH"]
fn embedded_program_opened_from_a_terminal_comes_forward_with_its_title() -> Result<()> {
    let mut c = client(1280, 800);
    let program = |shell: &str| crate::programs::Program {
        id: "terminal".into(),
        title: "Terminal".into(),
        argv: vec!["weston-terminal".into(), format!("--shell={shell}").into()],
        dir: None,
    };
    c.finish(Ok(Effect::Launch(program("/usr/bin/weston-simple-shm"))));
    let opened = WindowId::first(1);
    wait_until(&mut c, |c| {
        c.session.as_ref().unwrap().mapped(opened) && c.state.windows.names[&opened] == "simple-shm"
    });
    assert_eq!(c.state.windows.guest(), Some(opened));
    assert_eq!(c.session.as_ref().unwrap().focused, Some(opened));
    c.dom.resolve_at_time_origin();
    c.click("[data-action='show:guest-0-0']");
    assert_eq!(c.state.windows.guest(), Some(FIRST));
    Ok(())
}
