use super::*;
use anyhow::Result;
use folio_components::{draw_window, preview::draw_preview};
use folio_ui::{
    Decorations, Key, NamedKey, Point,
    accesskit::{Action, ActionRequest, NodeId, TreeId, TreeUpdate},
};

fn desktop() -> Result<Desktop<impl Client, impl Client>> {
    Ok(Desktop::new(
        folio_calendar::demo()?,
        folio_files::demo()?,
        AppId::Calendar,
    ))
}

fn render(app: &mut impl App, c: &mut Canvas, w: f64, h: f64) -> TreeUpdate {
    c.clear();
    app.draw(c, w, h);
    c.access.tree("Test", rect(0., 0., w, h), 1.)
}

fn has(tree: &TreeUpdate, label: &str) -> bool {
    tree.nodes
        .iter()
        .any(|(_, node)| node.label() == Some(label))
}

fn only(tree: &TreeUpdate, label: &str) -> NodeId {
    let mut nodes = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.label() == Some(label));
    let id = nodes.next().unwrap_or_else(|| panic!("missing {label}")).0;
    assert!(nodes.next().is_none(), "duplicate {label}");
    id
}

fn click(id: NodeId) -> Input {
    Input::Access(ActionRequest {
        target_node: id,
        target_tree: TreeId::ROOT,
        action: Action::Click,
        data: None,
    })
}

#[test]
fn same_calendar_accepts_three_frames_at_both_widths() -> Result<()> {
    let mut app = folio_calendar::demo()?;
    let mut c = Canvas::default();
    app.input(Input::Key(Key::Character("r".into())));
    for w in [390., 1280.] {
        let screen = rect(0., 0., w, 844.);
        draw_preview(&mut app, &mut c, w, 844.);
        let study = c.access.tree("Test", screen, 1.);
        only(&study, "Ask Folio");
        let draft = only(&study, "Event name");
        let client = render(&mut app, &mut c, w, 844.);
        assert!(!has(&client, "Ask Folio"));
        only(&client, "Close window");
        assert_eq!(only(&client, "Event name"), draft);
        c.clear();
        draw_window(&mut app, &mut c, w, 844., Decorations::System);
        let system = c.access.tree("Test", screen, 1.);
        assert!(!has(&system, "Close window"));
        assert_eq!(only(&system, "Event name"), draft);
        only(&system, "New event");
        assert!(!matches!(
            app.input(Input::Click(Point::new(1., 12.))),
            Command::Drag
        ));
    }
    Ok(())
}

#[test]
fn one_dock_grants_only_the_active_clients_actions() -> Result<()> {
    let mut app = desktop()?;
    let mut c = Canvas::default();
    let initial = render(&mut app, &mut c, 1800., 960.);
    let ask = only(&initial, "Ask Folio");
    let files = only(&initial, "Show Files");
    only(&initial, "Show Calendar");
    let old_close = only(&initial, "Close window");
    only(&initial, "Search events");
    assert!(!has(&initial, "Search files"));

    app.input(click(ask));
    // A delayed switch must not get through while the dialog is opening.
    app.input(click(files));
    let menu = render(&mut app, &mut c, 1800., 960.);
    only(&menu, "Plan an event");
    assert!(!has(&menu, "Highlight images"));
    assert!(!has(&menu, "Show Files"));
    app.input(click(files));
    assert_eq!(app.active, AppId::Calendar);
    app.input(click(only(&menu, "Close assistant")));
    let restored = render(&mut app, &mut c, 1800., 960.);
    assert!(
        app.input(click(only(&restored, "Show Files")))
            .requests_redraw()
    );
    assert!(matches!(app.input(click(ask)), Command::Ignore));
    let next = render(&mut app, &mut c, 1800., 960.);
    only(&next, "Search files");
    assert!(!has(&next, "Search events"));
    assert_ne!(old_close, only(&next, "Close window"));
    assert!(matches!(app.input(click(old_close)), Command::Ignore));
    assert!(matches!(app.input(click(ask)), Command::Ignore));
    app.input(click(only(&next, "Ask Folio")));
    let menu = render(&mut app, &mut c, 1800., 960.);
    only(&menu, "Highlight images");
    assert!(!has(&menu, "Plan an event"));
    Ok(())
}

#[test]
fn touch_changes_focus_and_drafts_survive_the_single_window_layout() -> Result<()> {
    let mut app = desktop()?;
    let mut c = Canvas::default();
    render(&mut app, &mut c, 1800., 960.);
    app.input(Input::Key(Key::Character("r".into())));
    app.input(Input::Key(Key::Named(NamedKey::Tab)));
    app.input(Input::Key(Key::Character("Workshop".into())));
    let draft = render(&mut app, &mut c, 1800., 960.);
    let field = only(&draft, "Event name");
    assert_eq!(draft.focus, field);
    let inactive = app.frame.back.unwrap().center();
    app.input(Input::Touch(inactive));
    let files = render(&mut app, &mut c, 1800., 960.);
    assert_eq!(app.active, AppId::Files);
    assert!(!has(&files, "Event name"));
    assert_ne!(files.focus, field);
    let small = render(&mut app, &mut c, 360., 480.);
    assert!(app.frame.back.is_none());
    app.input(click(only(&small, "Show Calendar")));
    let restored = render(&mut app, &mut c, 390., 844.);
    assert_eq!(restored.focus, field);
    assert_eq!(only(&restored, "Event name"), field);
    // The draft still submits, and a snapshot can't authorize saving.
    app.input(Input::Key(Key::Named(NamedKey::Enter)));
    let token = app.presentation_token().unwrap();
    render(&mut app, &mut c, 390., 844.);
    assert_eq!(app.presentation_token(), Some(token));
    app.presented(token);
    assert_eq!(app.presentation_token(), None);
    Ok(())
}

#[test]
fn window_buttons_only_affect_the_active_client() -> Result<()> {
    let mut app = desktop()?;
    let mut c = Canvas::default();
    let mut frame = |app: &mut Desktop<_, _>| render(app, &mut c, 1800., 960.);
    let both = frame(&mut app);
    let initial = app.frame.front;
    app.input(click(only(&both, "Maximize window")));
    let large = frame(&mut app);
    assert!(app.frame.front.width() > initial.width() && app.frame.back.is_none());
    app.input(click(only(&large, "Maximize window")));
    let both = frame(&mut app);
    assert_eq!(app.frame.front, initial);
    app.input(click(only(&both, "Minimize window")));
    let files = frame(&mut app);
    assert!(app.frame.back.is_none());
    only(&files, "Search files");
    app.input(click(only(&files, "Show Calendar")));
    let both = frame(&mut app);
    assert!(app.frame.back.is_some());
    assert!(
        app.input(click(only(&both, "Close window")))
            .requests_redraw()
    );
    let last = frame(&mut app);
    assert!(!has(&last, "Show Calendar"));
    only(&last, "Search files");
    assert!(matches!(
        app.input(click(only(&last, "Close window"))),
        Command::Close
    ));
    Ok(())
}
