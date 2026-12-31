use super::*;
use keyboard_types::Modifiers;

impl Client {
    fn node(&self, selector: &str) -> NodeId {
        self.dom
            .query_selector(selector)
            .unwrap()
            .unwrap_or_else(|| panic!("Missing {selector}"))
    }

    fn selected(&self, field: NodeId) -> Option<&str> {
        self.dom
            .get_node(field)?
            .element_data()?
            .text_input_data()?
            .editor
            .selected_text()
    }

    fn select_last_char(&mut self) {
        self.send(UiEventData::KeyDown(BlitzKeyEvent {
            key: Key::Named(NamedKey::ArrowLeft),
            code: Code::ArrowLeft,
            location: Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: KeyState::Pressed,
            modifiers: Modifiers::SHIFT,
            text: None,
        }));
    }
}

#[test]
fn background_update_preserves_selection_and_scroll() {
    let mut c = client(Mode::Both, 1600, 620);
    c.state.browsers.get_mut(&App::Files).unwrap().files.view = folio_files::model::View::List;
    c.state
        .install(App::Files, crate::state::SEARCH.into())
        .unwrap();
    c.state.windows.activate(Content::Builtin(App::Files));
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-query");
    c.send(UiEventData::Paste("Coast".into()));
    c.select_last_char();
    let field = c.node("#files-query");
    assert_eq!(c.selected(field), Some("t"));
    let list = c.node(".collection");
    c.dom.scroll_node_by(list, 0., -64.);
    c.dom.resolve_at_time_origin();
    let offset = c.dom.get_node(list).unwrap().scroll_offset().y;
    assert!(offset > 0.);
    assert!(!c.update(), "an input event is already reflected in Blitz");
    let calendar = c.node("#window-calendar");
    c.state.calendar.navigate(1);
    assert!(c.update());
    c.dom.resolve_at_time_origin();
    assert_eq!(c.node("#files-query"), field);
    assert_eq!(c.dom.get_focussed_node_id(), Some(field));
    assert_eq!(c.selected(field), Some("t"));
    assert_eq!(c.node(".collection"), list);
    assert_eq!(c.dom.get_node(list).unwrap().scroll_offset().y, offset);
    assert_eq!(c.node("#window-calendar"), calendar);
    assert!(!c.update());
    c.send(UiEventData::Paste("tal".into()));
    assert_eq!(
        c.state.layer(App::Files).unwrap().draft.as_deref(),
        Some("Coastal")
    );
}

#[test]
fn frame_and_widget_nodes_survive_activation_drag_and_maximization() {
    let mut c = client(Mode::Calendar, 1600, 880);
    c.state.windows.launch(["Terminal".into()], true);
    c.update();
    c.dom.resolve_at_time_origin();
    let frame = c.node(".guest");
    let widget = c.node("#wayland-0-0");
    c.click("#window-calendar h1");
    assert_eq!(c.node(".guest.inactive"), frame);
    c.drag(".guest h1", -60., 16.);
    assert_eq!(c.node(".guest.active"), frame);
    c.click("[data-action='guest-zoom:0-0']");
    assert_eq!(c.node("#wayland-0-0"), widget);
    c.click("[data-action='guest-zoom:0-0']");
    assert_eq!(c.node("#wayland-0-0"), widget);
    assert_eq!(c.dom.query_selector_all("folio-window").unwrap().len(), 2);
}

#[test]
fn assistant_panel_edits_leave_app_and_unchanged_form_mounted() {
    let mut c = client(Mode::Files, 1280, 800);
    let browser = c.node(".browser");
    c.state
        .install(App::Files, crate::state::SEARCH.into())
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.node(".browser"), browser);
    c.click("#files-query");
    c.send(UiEventData::Paste("Fern".into()));
    c.select_last_char();
    let field = c.node("#files-query");
    c.state
        .install(
            App::Files,
            crate::state::SEARCH
                .replace("<form", "<p>Search here</p><form")
                .replace("Matches", "Results"),
        )
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.node("#files-query"), field);
    assert_eq!(c.selected(field), Some("n"));
    c.click(".panel [data-action=dismiss]");
    assert_eq!(c.node("#files-query"), field);
    c.click(".replace-actions [data-action=cancel]");
    assert_eq!(c.node("#files-query"), field);
    assert_eq!(
        c.state.layer(App::Files).unwrap().draft.as_deref(),
        Some("Fern")
    );
    c.click(".panel [data-action=dismiss]");
    c.click("[data-action=confirm-panel]");
    assert_eq!(c.node(".browser"), browser);
    assert!(c.dom.get_element_by_id("files-query").is_none());
}

#[test]
fn arriving_thumbnails_keep_list_offset_and_unrelated_rows() {
    let mut state = Desktop::new(
        Mode::Files,
        "2026-05-13".parse().unwrap(),
        Source::Demo,
        None,
        false,
    )
    .unwrap();
    state.browsers.get_mut(&App::Files).unwrap().files.view = folio_files::model::View::List;
    let (tx, rx) = std::sync::mpsc::channel();
    state.browsers.get_mut(&App::Files).unwrap().previews =
        folio_files::previews::Previews::background(Source::Demo, move || {
            let _ = tx.send(());
        });
    let count = state
        .browser(App::Files)
        .files
        .entries()
        .iter()
        .filter(|e| e.kind == folio_files::storage::Kind::Image)
        .count();
    assert!(count > 0);
    let mut c = Client::new(state, 1280, 520);
    c.dom.resolve_at_time_origin();
    assert!(c.dom.query_selector(".collection img").unwrap().is_none());
    let list = c.node(".collection");
    let folder = c.node("[title=Assets]");
    c.dom.scroll_node_by(list, 0., -60.);
    c.dom.resolve_at_time_origin();
    let offset = c.dom.get_node(list).unwrap().scroll_offset().y;
    assert!(offset > 0.);
    for _ in 0..count {
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    }
    assert!(c.update());
    c.dom.resolve_at_time_origin();
    assert_eq!(
        c.dom.query_selector_all(".collection img").unwrap().len(),
        count
    );
    assert_eq!(c.node("[title=Assets]"), folder);
    assert_eq!(c.node(".collection"), list);
    assert_eq!(c.dom.get_node(list).unwrap().scroll_offset().y, offset);
    assert!(!c.update());
}

#[test]
fn close_and_reopen_in_one_update_does_not_reuse_a_window() {
    let mut c = client(Mode::Both, 1600, 880);
    c.state
        .install(
            App::Calendar,
            crate::state::SEARCH.replace("entries", "events"),
        )
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#calendar-query");
    assert_eq!(
        c.dom.get_focussed_node_id(),
        Some(c.node("#calendar-query"))
    );
    let files = c.node("#window-files");
    let calendar = c.node("#window-calendar");
    c.state.windows.close(Content::Builtin(App::Calendar));
    c.state.windows.activate(Content::Builtin(App::Calendar));
    c.update();
    c.dom.resolve_at_time_origin();
    assert!(c.dom.get_node(calendar).is_none());
    assert_ne!(
        c.dom.get_focussed_node_id(),
        Some(c.node("#calendar-query"))
    );
    assert_eq!(c.node("#window-files"), files);
    assert_eq!(
        c.dom.query_selector_all("#window-calendar").unwrap().len(),
        1
    );
    let nodes = c.dom.query_selector_all("folio-window").unwrap();
    assert_eq!(&nodes[..], &[files, c.node("#window-calendar")]);
}

#[test]
fn incremental_panel_and_layout_changes_match_a_fresh_render() {
    let mut c = client(Mode::Both, 1440, 800);
    c.state
        .install(App::Files, crate::state::SEARCH.into())
        .unwrap();
    c.update();
    c.state.windows.toggle_zoom(Content::Builtin(App::Files));
    c.state.command(App::Files, "filter", "Fern").unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.state.windows.toggle_zoom(Content::Builtin(App::Files));
    c.state.command(App::Files, "clear", "").unwrap();
    c.state
        .install(App::Files, crate::state::IMAGES.into())
        .unwrap();
    c.state.install(App::Calendar, FOCUS.into()).unwrap();
    c.update();
    let pixels = render(&mut c.dom, 1440, 800);
    let mut fresh = parse(&view::page(&c.state), 1440, 800);
    assert!(
        pixels == render(&mut fresh, 1440, 800),
        "Incremental changes diverged from the export"
    );
}

#[test]
fn two_files_windows_keep_drafts_and_selection_independent() {
    let mut c = client(Mode::Files, 1800, 820);
    c.click("[data-action=new-files]");
    let other = App::FilesWindow(2);
    assert_eq!(c.state.context, other);
    for app in [App::Files, other] {
        c.state.install(app, crate::state::SEARCH.into()).unwrap();
    }
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-2-query");
    c.send(UiEventData::Paste("Coast".into()));
    c.click("#files-query");
    c.send(UiEventData::Paste("Fern".into()));
    c.click("#window-files [data-action=filter]");
    assert_eq!(c.state.browser(App::Files).files.query(), "Fern");
    assert_eq!(c.state.browser(other).files.query(), "");
    assert_eq!(
        c.state.layer(other).unwrap().draft.as_deref(),
        Some("Coast")
    );
    let field = c.node("#files-2-query");
    c.click("#window-files-2 [data-action=close]");
    let text = c.dom.get_node(c.node(".modal")).unwrap().text_content();
    assert!(
        text.contains("Files · 2") && text.contains("query"),
        "{text}"
    );
    assert!(!text.contains("Coast") && !text.contains("Fern"));
    c.enter();
    assert!(c.state.dialog.is_none());
    assert_eq!(c.state.windows.active(), Some(App::Files.owner()));
    assert_eq!(c.node("#files-2-query"), field);
    assert_eq!(
        c.state.layer(other).unwrap().draft.as_deref(),
        Some("Coast")
    );
    c.click("#window-files-2 [data-action=close]");
    c.click(".replace-actions [data-action=confirm-panel]");
    assert!(c.state.layer(other).is_none());
    assert!(c.state.windows.lookup(other.owner()).is_none());
    assert!(!c.state.browsers.contains_key(&other));
    assert_eq!(c.state.browser(App::Files).files.query(), "Fern");
}

#[test]
fn number_controls_rebind_lists_and_duplicate_outputs() {
    let mut c = client(Mode::Files, 1280, 800);
    c.state
        .install(
            App::Files,
            include_str!("../../../../../examples/collection.html").into(),
        )
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(
        c.dom.get_node(c.node(".panel ol")).unwrap().children.len(),
        3
    );
    c.click("[data-action='increase:limit']");
    assert_eq!(
        c.dom.get_node(c.node(".panel ol")).unwrap().children.len(),
        4
    );
    assert!(c.dom.query_selector(".panel p").unwrap().is_none());
    c.state
        .install(
            App::Files,
            include_str!("../../../../../examples/collection.html").replace(
                "</aside>",
                "<output data-calc='limit'>A</output><output data-calc='limit'>A</output></aside>",
            ),
        )
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("[data-action='decrease:limit']");
    assert_eq!(
        c.state.layer(App::Files).unwrap().values.get("limit"),
        Some(3)
    );
    assert_eq!(c.dom.get_node(c.node(".panel")).unwrap().children.len(), 6);
}

#[test]
fn rename_preview_retains_editor_then_reviews_and_undoes() {
    let mut c = client(Mode::Files, 1280, 880);
    c.state
        .install(App::Files, crate::state::RENAME.into())
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-prefix");
    let field = c.node("#files-prefix");
    c.send(UiEventData::Paste("May".into()));
    assert_eq!(field, c.node("#files-prefix"));
    assert_eq!(c.dom.get_focussed_node_id(), Some(field));
    c.click(".name-row");
    c.click("[data-action='increase:start']");
    let b = &c.state.browser(App::Files).files;
    let preview = c.state.layer(App::Files).unwrap().plan_names(b).unwrap();
    assert_eq!(preview.changes(), 3);
    let second = &preview.rows()[1];
    assert!(second.to.as_ref().unwrap().ends_with("-002.jpg"));
    assert_ne!(
        b.entry(second.id).unwrap().name,
        *second.to.as_ref().unwrap()
    );
    c.click("[data-action=review-names]");
    c.click("[data-action=apply-names]");
    assert_eq!(
        &c.state.browser(App::Files).files.entries()[second.id.index].name,
        second.to.as_ref().unwrap()
    );
    c.click("[data-action=undo-names]");
    assert_eq!(
        c.state.browser(App::Files).files.entries()[second.id.index].name,
        second.from
    );
}

#[test]
fn real_root_can_review_but_cannot_apply_names() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("sample.jpg");
    std::fs::write(&file, b"no writes")?;
    let mut d = Desktop::new(
        Mode::Files,
        "2026-05-13".parse()?,
        Source::disk(temp.path())?,
        None,
        false,
    )?;
    d.install(App::Files, crate::state::RENAME.into())?;
    d.command(App::Files, "review-names", "")?;
    assert!(!crate::view::page(&d).contains("apply-names"));
    assert!(d.command(App::Files, "apply-names", "").is_err());
    assert_eq!(std::fs::read(&file)?, b"no writes");
    assert_eq!(std::fs::read_dir(temp.path())?.count(), 1);
    Ok(())
}

#[test]
fn preset_review_keeps_the_editor_and_only_lists_field_keys() -> Result<()> {
    for (width, height) in [(390, 844), (1280, 800)] {
        let mut c = client(Mode::Files, width, height);
        c.state.install(App::Files, crate::state::SEARCH.into())?;
        c.update();
        c.dom.resolve_at_time_origin();
        c.click("#files-query");
        c.send(UiEventData::Paste("Portland".into()));
        let field = c.node("#files-query");
        c.click(".ask");
        c.click(".modal [data-action=largest]");
        let text = c.dom.get_node(c.node(".modal")).unwrap().text_content();
        assert!(text.contains("query") && !text.contains("Portland"));
        let pixels = render(&mut c.dom, width, height);
        let mut fresh = parse(&view::page(&c.state), width, height);
        assert!(pixels == render(&mut fresh, width, height));
        c.click(".modal [data-action=cancel]");
        assert_eq!(c.node("#files-query"), field);
        assert_eq!(
            c.state.layer(App::Files).unwrap().draft.as_deref(),
            Some("Portland")
        );
    }
    Ok(())
}

#[test]
fn model_review_is_inert_and_does_not_replace_an_editor_or_its_draft() -> Result<()> {
    let mut c = client(Mode::Files, 390, 844);
    c.state.install(App::Files, crate::state::SEARCH.into())?;
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-query");
    c.send(UiEventData::Paste("Private draft".into()));
    let field = c.node("#files-query");
    let source = crate::state::SEARCH.replace("Contains", "Find &amp; filter");
    c.click(".ask");
    c.state
        .begin_generation("Edit my form")?
        .complete(Ok(source.clone()));
    assert!(c.state.poll());
    c.update();
    c.dom.resolve_at_time_origin();

    assert!(c.rect(".panel-preview").height > 0.);
    assert!(c.rect(".draft-impact").height > 0.);
    let summary = c
        .dom
        .get_node(c.node(".draft-impact"))
        .unwrap()
        .text_content();
    assert_eq!(summary, "Keep edits to query");
    for selector in [
        "button",
        "input",
        "form",
        "a",
        "[tabindex]",
        "[data-action]",
        "[data-field]",
        "[data-panel]",
        "[data-enter]",
        "[data-app]",
        "[id]",
    ] {
        assert!(
            c.dom
                .query_selector(&format!(".panel-preview {selector}"))
                .unwrap()
                .is_none(),
            "{selector}"
        );
    }
    assert_eq!(c.dom.query_selector_all("#files-query").unwrap().len(), 1);
    c.click(".panel-preview .preview-form");
    assert!(matches!(
        c.state.dialog,
        Some(crate::state::Dialog::Review(_))
    ));
    assert_eq!(c.node("#files-query"), field);
    let expected = render(&mut c.dom, 390, 844);
    let mut export = parse(&view::page(&c.state), 390, 844);
    assert!(expected == render(&mut export, 390, 844));
    c.click("[data-action=view-source]");
    assert!(c.rect(".modal pre").height > 0.);
    assert!(c.dom.query_selector(".panel-preview").unwrap().is_none());
    c.click("[data-action=view-layout]");
    assert!(c.rect(".panel-preview").height > 0.);
    c.click(".modal [data-action=cancel]");
    assert_eq!(c.node("#files-query"), field);
    let original = c.state.layer(App::Files).unwrap();
    assert_eq!(original.source, crate::state::SEARCH);
    assert_eq!(original.draft.as_deref(), Some("Private draft"));
    Ok(())
}
