use super::*;
use crate::state::{Dialog, Presentation, SEARCH, TICKETS};
use anyhow::bail;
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
