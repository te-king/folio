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
    let mut c = pair(1600, 620);
    c.state.browser_mut(App::Files(2)).files.view = folio_files::model::View::List;
    c.state
        .install(App::Files(2), crate::state::PANEL.into())
        .unwrap();
    c.state.windows.activate(Content::Window(App::Files(2)));
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-2-note");
    c.send(UiEventData::Paste("Coast".into()));
    c.select_last_char();
    let field = c.node("#files-2-note");
    assert_eq!(c.selected(field), Some("t"));
    let list = c.node("#window-files-2 .collection");
    c.dom.scroll_node_by(list, 0., -64.);
    c.dom.resolve_at_time_origin();
    let offset = c.dom.get_node(list).unwrap().scroll_offset().y;
    assert!(offset > 0.);
    assert!(!c.update(), "an input event is already reflected in Blitz");
    let other = c.node("#window-files");
    c.state.browser_mut(App::FILES).files.zoom = 0;
    assert!(c.update());
    c.dom.resolve_at_time_origin();
    assert_eq!(c.node("#files-2-note"), field);
    assert_eq!(c.dom.get_focussed_node_id(), Some(field));
    assert_eq!(c.selected(field), Some("t"));
    assert_eq!(c.node("#window-files-2 .collection"), list);
    assert_eq!(c.dom.get_node(list).unwrap().scroll_offset().y, offset);
    assert_eq!(c.node("#window-files"), other);
    assert!(!c.update());
    c.send(UiEventData::Paste("tal".into()));
    assert_eq!(note(&c, App::Files(2)), Some("Coastal"));
}

#[test]
fn frame_and_widget_nodes_survive_activation_drag_and_maximization() {
    let mut c = client(1600, 880);
    c.state.windows.launch(["Terminal".into()], true);
    c.update();
    c.dom.resolve_at_time_origin();
    let frame = c.node(".guest");
    let widget = c.node("#wayland-0-0");
    c.click("#window-files h1");
    assert_eq!(c.node(".guest.inactive"), frame);
    c.drag(".guest h1", -60., 16.);
    assert_eq!(c.node(".guest.active"), frame);
    c.click("#window-native-0-0 [data-action=maximize]");
    assert_eq!(c.node("#wayland-0-0"), widget);
    c.click("#window-native-0-0 [data-action=maximize]");
    assert_eq!(c.node("#wayland-0-0"), widget);
    assert_eq!(c.dom.query_selector_all("folio-window").unwrap().len(), 2);
}

#[test]
fn assistant_panel_edits_leave_app_and_unchanged_form_mounted() {
    let mut c = client(1280, 800);
    let browser = c.node(".browser");
    c.state
        .install(App::FILES, crate::state::PANEL.into())
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.node(".browser"), browser);
    c.click("#files-note");
    c.send(UiEventData::Paste("Fern".into()));
    c.select_last_char();
    let field = c.node("#files-note");
    c.state
        .install(
            App::FILES,
            crate::state::PANEL
                .replacen("<label", "<p>Write here</p><label", 1)
                .replace("Revenue", "Income"),
        )
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    assert_eq!(c.node("#files-note"), field);
    assert_eq!(c.selected(field), Some("n"));
    c.click(".panel [data-action=dismiss]");
    assert_eq!(c.node(".browser"), browser);
    assert!(c.dom.get_element_by_id("files-note").is_none());
}

#[test]
fn arriving_thumbnails_keep_list_offset_and_unrelated_rows() {
    let mut state = desktop();
    state.browser_mut(App::FILES).files.view = folio_files::model::View::List;
    let (tx, rx) = std::sync::mpsc::channel();
    state.browser_mut(App::FILES).previews.start(
        crate::state::sample(),
        Box::new(move || {
            let _ = tx.send(());
        }),
    );
    let count = state
        .browser(App::FILES)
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
    let mut c = pair(1600, 880);
    c.state
        .install(App::FILES, crate::state::PANEL.into())
        .unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-note");
    assert_eq!(c.dom.get_focussed_node_id(), Some(c.node("#files-note")));
    let other = c.node("#window-files-2");
    let first = c.node("#window-files");
    c.state.windows.close(Content::Window(App::FILES));
    c.state.windows.activate(Content::Window(App::FILES));
    c.update();
    c.dom.resolve_at_time_origin();
    assert!(c.dom.get_node(first).is_none());
    assert_ne!(c.dom.get_focussed_node_id(), Some(c.node("#files-note")));
    assert_eq!(c.node("#window-files-2"), other);
    assert_eq!(c.dom.query_selector_all("#window-files").unwrap().len(), 1);
    let nodes = c.dom.query_selector_all("folio-window").unwrap();
    assert_eq!(&nodes[..], &[other, c.node("#window-files")]);
}

#[test]
fn incremental_panel_and_layout_changes_match_a_fresh_render() {
    let mut c = pair(1440, 800);
    c.state
        .install(App::Files(2), crate::state::PANEL.into())
        .unwrap();
    c.update();
    c.state.windows.toggle_zoom(Content::Window(App::Files(2)));
    c.state.command(App::Files(2), "filter", "Fern").unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    c.state.windows.toggle_zoom(Content::Window(App::Files(2)));
    c.state.command(App::Files(2), "clear", "").unwrap();
    c.state
        .install(App::Files(2), crate::state::NOTE.into())
        .unwrap();
    c.state
        .install(App::FILES, crate::state::PANEL.into())
        .unwrap();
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
    let mut c = client(1800, 820);
    c.click("[data-action=new-files]");
    let other = App::Files(2);
    assert_eq!(c.state.target(), other);
    for app in [App::FILES, other] {
        c.state.install(app, crate::state::PANEL.into()).unwrap();
    }
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("#files-2-note");
    c.send(UiEventData::Paste("Coast".into()));
    c.click("#files-note");
    c.send(UiEventData::Paste("Fern".into()));
    assert_eq!(note(&c, App::FILES), Some("Fern"));
    assert_eq!(note(&c, other), Some("Coast"));
    c.click("#window-files-2 [data-action=close]");
    assert!(c.state.panels.get(other).is_none());
    assert_eq!(note(&c, App::FILES), Some("Fern"));
}

#[test]
fn number_controls_update_conditions_and_duplicate_outputs() {
    let mut c = client(1280, 800);
    let source = crate::state::PANEL.replace(
        "</aside>",
        "<output data-calc='price'>A</output><output data-calc='price'>A</output></aside>",
    );
    c.state.install(App::FILES, source).unwrap();
    c.update();
    c.dom.resolve_at_time_origin();
    let children = |c: &Client| c.dom.get_node(c.node(".panel")).unwrap().children.len();
    assert_eq!(children(&c), 8);
    assert!(c.dom.query_selector(".panel p").unwrap().is_none());
    c.click("[data-action='decrease:price']");
    assert_eq!(
        c.state.panels.get(App::FILES).unwrap().values.get("price"),
        Some(50)
    );
    assert_eq!(children(&c), 9);
    assert!(c.dom.query_selector(".panel p").unwrap().is_some());
}
