use super::*;
use folio_components::preview;

fn model_reply(app: &mut CalendarApp, result: Result<String>) {
    let reply = Reply {
        id: app.assistant.pending_id().unwrap(),
        result,
    };
    app.message(reply);
}
use crate::sheet::{DISMISS, Feed};
use folio_ui::Point;
fn app() -> CalendarApp {
    CalendarApp::new(BASE, "2026-05-13".parse().unwrap()).unwrap()
}

#[test]
fn full_conversation_preserves_calendar_state() {
    let mut a = app();
    a.patch(FOCUS).unwrap();
    let free = a.data.gaps()[0];
    a.perform(Action::New(free));
    a.perform(Action::Save);
    a.perform(Action::Filter(Group::Personal));
    a.patch(COMPACT).unwrap();
    let panel = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(panel.list(), Some((2, Feed::Gaps)));
    assert!(panel.metric().is_none());
    assert!(a.patch(DISMISS).is_err());
    a.patch(RESTORE).unwrap();
    let panel = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(panel.list(), Some((5, Feed::Gaps)));
    assert_eq!(panel.metric(), Some(("Open blocks", Feed::Gaps)));
    a.patch(DISMISS).unwrap();
    assert_eq!(a.ui.layout, app().ui.layout);
    assert_eq!(a.data.events.last().unwrap().slot, free);
    assert!(!a.data.visible[1]);
    assert!(!a.data.gaps().contains(&free));
}
#[test]
fn schema_checks_are_atomic() {
    let mut a = app();
    a.patch(FOCUS).unwrap();
    let original = a.ui.layers();
    for input in [
        "@layer x { #slots { limit: 999; } }",
        "@layer x { #slots { items: $contacts; } }",
        "@layer x { #bar { actions: [run]; } }",
        "@layer x { @create script#x in #workspace {} }",
        "@layer x { #grid { events: $secrets; } }",
        "@layer x { #grid { unknown: 42; } }",
    ] {
        assert!(a.patch(input).is_err(), "{input}");
        assert_eq!(a.ui.layers(), original);
    }
}
#[test]
fn external_layers_and_transaction_rollback() {
    let mut a = app();
    a.patch(FOCUS).unwrap();
    a.patch("@layer mine { #slots { limit: 3; } #focus {title: \"My time\";} }")
        .unwrap();
    a.patch(COMPACT).unwrap();
    a.perform(Action::Dismiss);
    assert_eq!(a.ui.layers(), "base → focus → mine → compact");
    a.patch(RESTORE).unwrap();
    let panel = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(panel.title, "My time");
    assert_eq!(panel.list(), Some((3, Feed::Gaps)));
}
#[test]
fn no_duplicate_or_hidden_conflicts() {
    let mut d = app().data;
    assert_eq!(d.gaps().len(), 17);
    let busy = Event::new("Busy".into(), Group::Work, d.events[2].slot);
    assert!(!d.visible[2]);
    assert!(d.add(busy).is_err());
    d.query = "no matches".into();
    for slot in d.gaps() {
        d.add(Event::new("Booked".into(), Group::Personal, slot))
            .unwrap()
    }
    assert!(d.gaps().is_empty());
    assert_eq!(d.events.len(), 20);
}
#[test]
fn dates_and_leap_year() {
    let mut d = Calendar::example("2024-01-31".parse().unwrap());
    d.view = View::Month;
    d.navigate(1);
    assert_eq!(d.date.to_string(), "2024-02-29");
    assert_eq!(d.days().len(), 42);
    d.view = View::Day;
    d.navigate(1);
    assert_eq!(d.days()[0].to_string(), "2024-03-01");
    d.view = View::Week;
    assert_eq!(d.days()[0].to_string(), "2024-02-26");
}
#[test]
fn click_and_keyboard_reach_calendar_and_layers() {
    let mut a = app();
    let mut c = Canvas::default();
    preview::draw_preview(&mut a, &mut c, 1280., 800.);
    a.input(Input::Click(Point::new(360., 750.)));
    assert!(matches!(a.overlay, Overlay::Assistant));
    preview::draw_preview(&mut a, &mut c, 1280., 800.);
    a.input(Input::Click(Point::new(346., 559.)));
    assert!(a.ui.layout.panel.is_some());
    a.input(Input::Key(Key::Character("c".into())));
    assert!(a.ui.has("compact"));
    a.input(Input::Key(Key::Named(NamedKey::Escape)));
    assert_eq!(a.ui.layers(), "base");
    a.input(Input::Key(Key::Character("n".into())));
    a.input(Input::Key(Key::Character("Test".into())));
    a.input(Input::Key(Key::Named(NamedKey::Enter)));
    assert_eq!(a.data.events.last().unwrap().title, "Test");
}
#[test]
fn test_responsive_hit_bounds() {
    let mut a = app();
    let mut canvas = Canvas::default();
    a.patch(FOCUS).unwrap();
    for (w, h) in [
        (360., 480.),
        (390., 844.),
        (700., 500.),
        (1024., 768.),
        (1586., 992.),
    ] {
        for v in [View::Day, View::Week, View::Month] {
            a.data.view = v;
            canvas.clear();
            a.draw(&mut canvas, w, h);
            for (b, _) in &a.hits {
                assert!(
                    b.x0 >= 0.
                        && b.y0 >= 0.
                        && b.x1 <= w
                        && b.y1 <= h
                        && b.width() > 0.
                        && b.height() > 0.,
                    "{w}x{h} {v:?} {b:?}"
                );
            }
        }
    }
}

#[test]
fn agenda_is_a_second_consumer_of_the_same_panel_and_list() {
    let mut a = app();
    a.perform(Action::Focus);
    a.perform(Action::Compact);
    a.perform(Action::Agenda);
    assert_eq!(a.ui.layers(), "base → agenda");
    let panel = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(panel.list(), Some((10, Feed::Events)));
    let mut c = Canvas::default();
    a.draw(&mut c, 1280., 800.);
    // Independent event targets in the calendar and agenda.
    assert_eq!(
        a.hits
            .iter()
            .filter(|(_, a)| matches!(a, Action::Inspect(_)))
            .count(),
        4
    );
    a.perform(Action::Filter(Group::Personal));
    c.clear();
    a.draw(&mut c, 1280., 800.);
    assert_eq!(
        a.hits
            .iter()
            .filter(|(_, a)| matches!(a, Action::Inspect(_)))
            .count(),
        2
    );
    a.perform(Action::Dismiss);
    assert_eq!(a.ui.layers(), "base");
}
#[test]
fn custom_panel_uses_declared_data_and_validates_types() {
    let mut a = app();
    a.patch("@layer myList { @create panel#custom in #workspace {title: \"Look ahead\";} @create list#next in #custom {items: $visibleEvents;limit: 1;} }").unwrap();
    let panel = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(panel.list(), Some((1, Feed::Events)));
    assert_eq!(panel.title, "Look ahead");
    assert!(a.patch("@layer try { #next {items: $secret;} }").is_err());
    a.perform(Action::Dismiss);
    assert_eq!(a.ui.layers(), "base");
}
#[test]
fn delayed_agent_cannot_overwrite_a_newer_layout() {
    let mut a = app();
    a.assistant.model = Some("local-demo".to_owned());
    a.overlay = Overlay::Prompt("Show free time".to_owned(), TextEditor::default());
    assert!(matches!(a.perform(Action::Save), Command::Task(_)));
    a.perform(Action::Agenda);
    a.perform(Action::Dismiss);
    model_reply(
        &mut a,
        Ok(
            "@layer assistant { @create panel#info in #workspace { title: \"Stale\"; } }"
                .to_owned(),
        ),
    );
    assert!(a.ui.layout.panel.is_none());
    assert!(a.notice.contains("stale"));
}

#[test]
fn portable_panel_binds_to_visible_items() -> Result<()> {
    let mut a = app();
    a.patch(include_str!("../../../examples/quick-look.fis"))?;
    let panel = a.ui.layout.panel.as_ref().unwrap();
    assert_eq!(panel.metric().as_ref().unwrap().1, Feed::Events);
    assert_eq!(panel.list(), Some((3, Feed::Events)));
    a.patch("@drop quickLook;")?;
    assert_eq!(a.ui.layout, app().ui.layout);
    Ok(())
}

#[test]
fn generated_draft_requires_confirmation_and_normal_conflict_checks() -> Result<()> {
    use NamedKey::*;
    use folio_components::{Target, agent};
    let mut a = app();
    let before = a.data.events.len();
    let plan = sheet::FORM
        .replace("@layer plan", "@layer assistant")
        .replace("panel#planner", "panel#info");
    agent::apply(&mut a.ui, &plan)?;
    let submit =
        a.ui.layout
            .panel
            .as_ref()
            .unwrap()
            .control("actions.go")
            .unwrap();
    a.perform(Action::Control(Target::Control(submit)));
    assert!(a.notice.contains("required"));
    assert_eq!(a.ui.forms.focused_id(), Some("title"));
    a.input(Input::Key(Key::Character("Studio visit".into())));
    for key in [Tab, ArrowRight, Tab, Space, Tab, Tab, Enter] {
        a.input(Input::Key(Key::Named(key)));
    }
    let Overlay::Editor(d) = &a.overlay else {
        panic!("expected a review step")
    };
    assert_eq!(d.title, "Studio visit");
    assert_eq!(d.slot.duration, 2);
    assert_eq!(d.slot.date, a.data.date);
    assert_eq!(d.group, Group::Personal);
    a.input(Input::Key(Key::Named(ArrowDown)));
    assert!(matches!(&a.overlay, Overlay::Editor(d) if d.slot.hour == 10));
    assert_eq!(a.data.events.len(), before);
    a.input(Input::Key(Key::Named(Escape)));
    assert_eq!(a.data.events.len(), before);
    a.perform(Action::Control(Target::Control(submit)));
    let token = a.presentation_token().unwrap();
    a.draw(&mut Canvas::default(), 1200., 800.);
    a.presented(token);
    a.input(Input::Key(Key::Named(Enter)));
    assert_eq!(a.data.events.len(), before + 1);
    a.perform(Action::Control(Target::Control(submit)));
    let token = a.presentation_token().unwrap();
    a.draw(&mut Canvas::default(), 1200., 800.);
    a.presented(token);
    a.input(Input::Key(Key::Named(Enter)));
    assert!(!a.notice.is_empty());
    assert_eq!(a.data.events.len(), before + 1);
    Ok(())
}

#[test]
fn search_draft_lifetime_follows_its_layer() -> Result<()> {
    use folio_components::Answer;
    let mut a = app();
    let search = include_str!("../../../examples/search.fis");
    a.patch(search)?;
    a.input(Input::Key(Key::Named(NamedKey::Tab)));
    a.input(Input::Key(Key::Character("Design👩‍🎨".into())));
    a.input(Input::Key(Key::Named(NamedKey::Backspace)));
    a.patch(include_str!("../../../examples/compact-search.fis"))?;
    assert_eq!(a.ui.forms.focused_id(), Some("lookup.term"));
    a.input(Input::Key(Key::Named(NamedKey::Enter)));
    assert_eq!(a.data.query, "Design");
    a.patch("@drop concise;")?;
    a.patch("@layer hidden { @remove #lookup; }")?;
    assert_eq!(a.ui.answer("lookup.term"), None);
    a.patch("@drop hidden;")?;
    assert_eq!(
        a.ui.answer("lookup.term"),
        Some(Answer::Text("Design".into()))
    );
    a.ui.transaction(&["@drop find;", search])?;
    assert_eq!(
        a.ui.answer("lookup.term"),
        Some(Answer::Text(String::new()))
    );
    assert_eq!(a.data.query, "Design");
    Ok(())
}

#[test]
fn malformed_form_changes_retain_edits_and_focus() -> Result<()> {
    use folio_components::Answer;
    let mut a = app();
    a.perform(Action::Form);
    a.input(Input::Key(Key::Named(NamedKey::Tab)));
    a.input(Input::Key(Key::Character("Review".into())));
    for rule in [
        "#draft {submit:save;}",
        "#draft {submit:filter;}",
        "#actions.go {action:reset;}",
        "#actions.go {action:delete;}",
        "#actions.go {primary:42;}",
        "#actions {gap:48;}",
        "#title {name:group;}",
        "#title {required:yes;}",
        "#group {options:[work,home];}",
        "#group {options:[work,work];}",
        "#long {name:group;} @remove #group;",
        "@remove #title;",
        "@create toggle#other in #draft {name:other; label:\"Extra\";}",
        "@create form#nested in #draft {submit:draft;}",
        "@create button#save in #planner {label:\"Save\";action:submit;}",
        "@create input#orphan in #planner {name:title;label:\"Name\";}",
        "@create text#child in #title {value:\"Extra\";}",
    ] {
        assert!(
            a.patch(&format!("@layer bad {{ {rule} }}")).is_err(),
            "{rule}"
        );
        assert_eq!(a.ui.revision, 1);
        assert_eq!(a.ui.forms.focused_id(), Some("title"));
        assert_eq!(a.ui.answer("title"), Some(Answer::Text("Review".into())));
    }
    Ok(())
}

#[test]
fn calendar_cli_checks_dates_before_opening_a_window() {
    use clap::Parser;
    let valid = Options::try_parse_from(["calendar", "--date", "2024-02-29"]).unwrap();
    assert_eq!(valid.date.unwrap().to_string(), "2024-02-29");
    for date in ["2026-02-29", "0000-01-01", "+10000-01-01", "tomorrow"] {
        assert!(Options::try_parse_from(["calendar", "--date", date]).is_err());
    }
}

#[test]
fn both_calendar_limits_are_navigable_and_renderable() {
    for (day, direction) in [("0001-01-01", -1), ("9999-12-31", 1)] {
        let date = parse_date(day).unwrap();
        let mut app = CalendarApp::new(BASE, date).unwrap();
        let mut c = Canvas::default();
        for view in [View::Day, View::Week, View::Month] {
            app.data.view = view;
            app.data.navigate(direction);
            assert_eq!(app.data.date, date);
            assert!(app.data.days().contains(&date));
            app.draw(&mut c, 900., 640.);
            assert!(app.data.gaps().iter().all(|s| s.date.year() >= 1));
        }
        if direction > 0 {
            assert!(app.data.days().len() < 42);
            assert_eq!(app.data.days().last(), Some(&date));
        }
    }
    for invalid in ["2024-01-01T09:15", "-000001-01-01", "2024-09-30Z"] {
        assert!(parse_date(invalid).is_err());
    }
}

#[test]
fn form_composition_never_leaks_to_a_new_layer_or_submits_early() {
    let mut a = app();
    a.perform(Action::Form);
    a.input(Input::Key(Key::Named(NamedKey::Tab)));
    a.input(Input::Edit(Edit::Preedit("東京".into(), Some((6, 6)))));
    a.input(Input::Key(Key::Named(NamedKey::Enter)));
    assert!(matches!(a.overlay, Overlay::None));
    assert_eq!(
        a.ui.answer("title"),
        Some(folio_components::Answer::Text(String::new()))
    );
    a.patch("@drop plan;").unwrap();
    a.input(Input::Edit(Edit::Insert("東京".into())));
    a.perform(Action::Form);
    assert_eq!(a.ui.forms.focused_id(), None);
    assert_eq!(
        a.ui.answer("title"),
        Some(folio_components::Answer::Text(String::new()))
    );
}

#[test]
fn native_event_editor_separates_caret_and_time_navigation() {
    let mut a = app();
    a.input(Input::Key(Key::Character("n".into())));
    a.input(Input::Edit(Edit::Insert("ABC".into())));
    a.input(Input::Key(Key::Named(NamedKey::ArrowLeft)));
    a.input(Input::Key(Key::Named(NamedKey::Backspace)));
    assert!(matches!(a.overlay, Overlay::Editor(ref d) if d.title=="AC" && d.slot.hour==9));
}

#[test]
fn accessible_controls_follow_layout_and_layer_lifetimes() -> Result<()> {
    use folio_components::Answer;
    use folio_ui::accesskit::{Action as A, ActionData, ActionRequest, Role, TreeId, TreeUpdate};
    let mut a = app();
    a.perform(Action::Form);
    let mut c = Canvas::default();
    let render = |a: &mut CalendarApp, c: &mut Canvas, w, h| {
        c.clear();
        a.draw(c, w, h);
        c.access.tree("Calendar", folio_ui::rect(0., 0., w, h), 1.5)
    };
    let find = |tree: &TreeUpdate, name: &str| {
        tree.nodes
            .iter()
            .find(|(_, node)| node.label() == Some(name))
            .unwrap()
            .0
    };
    let request = |target_node, action, value: Option<&str>| {
        Input::Access(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node,
            data: value.map(|v| ActionData::Value(v.into())),
        })
    };
    let first = render(&mut a, &mut c, 360., 480.);
    let field = find(&first, "Event name");
    let submit = find(&first, "Review event");
    let toggle = find(&first, "Reserve two hours");
    let studio = find(&first, "studio");
    let node = &first.nodes.iter().find(|(id, _)| *id == field).unwrap().1;
    assert_eq!(node.role(), Role::TextInput);
    assert!(node.is_required());
    assert!(node.supports_action(A::SetValue));
    a.input(request(submit, A::Focus, None));
    let next = render(&mut a, &mut c, 360., 480.);
    assert_eq!(next.focus, submit);
    let button = &next.nodes.iter().find(|(id, _)| *id == submit).unwrap().1;
    assert!(button.bounds().is_some());
    a.input(request(submit, A::Click, None));
    assert!(a.notice.contains("required"));
    a.input(request(field, A::SetValue, Some("A visit")));
    let typed = render(&mut a, &mut c, 1200., 800.);
    assert_eq!(typed.focus, field);
    let node = &typed.nodes.iter().find(|(id, _)| *id == field).unwrap().1;
    assert_eq!(node.value(), Some("A visit"));
    assert!(node.text_selection().is_some());
    assert!(!node.children().is_empty());
    a.input(request(studio, A::Focus, None));
    assert_eq!(render(&mut a, &mut c, 1200., 800.).focus, studio);
    assert_eq!(a.ui.answer("group"), Some(Answer::Choice("work".into())));
    a.input(request(studio, A::Click, None));
    a.input(request(toggle, A::Click, None));
    a.input(request(submit, A::Click, None));
    assert!(
        matches!(&a.overlay,Overlay::Editor(d) if d.group==Group::Studio && d.slot.duration==2 && d.title=="A visit")
    );
    let modal = render(&mut a, &mut c, 1200., 800.);
    assert!(
        !modal
            .nodes
            .iter()
            .any(|(id, _)| *id == field || *id == submit)
    );
    assert_eq!(modal.focus, find(&modal, "Event name"));
    a.perform(Action::Cancel);
    a.ui.transaction(&["@drop plan;", sheet::FORM])?;
    a.input(request(field, A::SetValue, Some("stale")));
    a.input(request(toggle, A::Click, None));
    let fresh = render(&mut a, &mut c, 1200., 800.);
    assert_ne!(field, find(&fresh, "Event name"));
    assert_eq!(a.ui.answer("title"), Some(Answer::Text(String::new())));
    assert_eq!(a.ui.answer("long"), Some(Answer::Toggle(false)));
    a.patch("@drop plan;")?;
    let base = render(&mut a, &mut c, 1200., 800.);
    assert_eq!(base.focus, base.tree.unwrap().root);
    assert!(!base.nodes.iter().any(|(_, n)| n.role() == Role::TextInput));
    Ok(())
}

#[test]
fn schema_failure_reports_the_field_and_rolls_back_every_patch() -> Result<()> {
    use folio_components::{Answer, SchemaError};
    let mut a = app();
    a.patch(sheet::FORM)?;
    a.input(Input::Key(Key::Named(NamedKey::Tab)));
    a.input(Input::Key(Key::Character("Keep".into())));
    let result = a.ui.transaction(&[
        "@layer first { #title { label:\"Temporary\"; } }",
        "@layer second { #title { required:maybe; } }",
    ]);
    assert_eq!(
        result.unwrap_err().downcast_ref(),
        Some(&SchemaError::InvalidProperty {
            node: "title".into(),
            property: "required".into(),
            expected: "boolean".into()
        })
    );
    assert_eq!(a.ui.revision, 1);
    assert!(!a.ui.has("first"));
    assert_eq!(a.ui.forms.focused_id(), Some("title"));
    assert_eq!(a.ui.answer("title"), Some(Answer::Text("Keep".into())));
    Ok(())
}

#[test]
fn choice_labels_keep_room_inside_a_narrow_nested_group() -> Result<()> {
    use folio_components::{Answer, Target};
    let mut a = app();
    a.patch(
        r#"@layer options {
      @create panel#options in #workspace {
        title:"New event";
        form#plan {
          submit:draft;
          input#title {name:title; label:"Event name";}
          row#details {
            column#category {
              basis:80;
              choice#group {name:group; label:"Calendar";options:[work,personal,studio];}
            }
            button#review {basis:180;label:"Review event";action:submit;}
          }
        }
      }
    }"#,
    )?;
    let mut c = Canvas::default();
    for w in [640., 360.] {
        c.clear();
        a.draw(&mut c, w, 844.);
        let tree = c
            .access
            .tree("Calendar", folio_ui::rect(0., 0., w, 844.), 1.);
        let mut options = vec![];
        for &(b, act) in &a.hits {
            if let Action::Control(Target::Option(_, i)) = act {
                let name = ["work", "personal", "studio"][i];
                assert!(b.width() >= 44. && b.height() == 36.);
                assert!(tree.nodes.iter().any(
                    |(_, n)| n.label() == Some(name) && n.bounds() == Some(folio_ui::bounds(b))
                ));
                options.push(b);
            }
        }
        assert_eq!(options.len(), 3);
        let button = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Review event"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        if w == 360. {
            assert!(button.y0 > options[2].y1);
        } else {
            assert!(button.x0 > options[2].x1);
        }
        a.input(Input::Click(options[1].center()));
        assert_eq!(
            a.ui.answer("group"),
            Some(Answer::Choice("personal".into()))
        );
    }
    Ok(())
}

#[test]
fn planner_needs_a_visible_review_before_confirmation() {
    let mut a = app();
    let initial = a.data.events.len();
    a.perform(Action::Form);
    let enter = || Input::Key(Key::Named(NamedKey::Enter));
    a.input(Input::Key(Key::Named(NamedKey::Tab)));
    a.input(Input::Key(Key::Character("Design session".into())));
    a.input(enter());
    a.input(enter());
    assert_eq!(a.data.events.len(), initial);
    assert!(matches!(a.overlay, Overlay::Editor(_)));
    let mut c = Canvas::default();
    let token = a.presentation_token().unwrap();
    a.draw(&mut c, 1200., 800.);
    a.input(enter());
    assert_eq!(
        a.data.events.len(),
        initial,
        "a snapshot cannot unlock Save"
    );
    a.presented(token + 1);
    a.input(enter());
    assert_eq!(a.data.events.len(), initial);
    a.presented(token);
    a.input(enter());
    assert_eq!(a.data.events.len(), initial + 1);
    assert_eq!(a.data.events.last().unwrap().title, "Design session");
}

#[test]
fn accessible_event_details_and_review_include_the_slot_and_calendar() {
    use folio_ui::accesskit::{Role, Toggled};
    let mut a = app();
    let mut c = Canvas::default();
    let mut render = |app: &mut CalendarApp| {
        c.clear();
        app.draw(&mut c, 1200., 800.);
        c.access
            .tree("Calendar", folio_ui::rect(0., 0., 1200., 800.), 1.)
    };
    let event_id = a.data.events[0].id;
    a.perform(Action::Inspect(event_id));
    let detail = render(&mut a);
    let event = a.data.event(event_id).unwrap();
    let when = format!(
        "{}   {}",
        event.slot.date.strftime("%a, %b %-d"),
        event.slot.label()
    );
    for value in [event.title.as_str(), when.as_str(), event.group.name()] {
        assert!(
            detail
                .nodes
                .iter()
                .any(|(_, n)| n.value() == Some(value) || n.label() == Some(value)),
            "missing {value}"
        );
    }
    let slot = event.slot;
    a.perform(Action::Cancel);
    a.perform(Action::New(slot));
    let review = render(&mut a);
    assert!(
        review
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some(when.as_str()))
    );
    assert!(
        review
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Dialog && n.label() == Some("New event"))
    );
    let selected = |tree: &folio_ui::accesskit::TreeUpdate| {
        tree.nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::RadioButton && n.toggled() == Some(Toggled::True))
            .map(|(_, n)| n.label().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(selected(&review), ["Work"]);
    let studio = review
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Studio"))
        .unwrap()
        .0;
    a.input(Input::Access(folio_ui::accesskit::ActionRequest {
        target_tree: folio_ui::accesskit::TreeId::ROOT,
        target_node: studio,
        action: folio_ui::accesskit::Action::Click,
        data: None,
    }));
    assert_eq!(selected(&render(&mut a)), ["Studio"]);
}

#[test]
fn studio_and_focus_are_independently_reachable_at_short_heights() {
    let mut c = Canvas::default();
    for w in [699., 700., 1280.] {
        for h in [480., 500., 516., 620.] {
            let mut a = app();
            c.clear();
            a.draw(&mut c, w, h);
            let target =
                |test: fn(Action) -> bool| a.hits.iter().find(|(_, act)| test(*act)).unwrap().0;
            let studio = target(|act| matches!(act, Action::Filter(Group::Studio)));
            let focus = target(|act| matches!(act, Action::Focus));
            assert_eq!(studio.intersect(focus).area(), 0., "{w}×{h}");
            a.input(Input::Click(studio.center()));
            assert!(a.data.visible[Group::Studio as usize], "{w}×{h}");
            assert!(!a.ui.has("focus"));
            c.clear();
            a.draw(&mut c, w, h);
            a.input(Input::Click(focus.center()));
            assert!(a.ui.has("focus"), "{w}×{h}");
        }
    }
}

#[test]
fn title_drag_preserves_calendar_targets_until_redraw() {
    use folio_components::chrome::WindowAction;
    let mut a = app();
    let mut c = Canvas::default();
    a.draw(&mut c, 1280., 800.);
    let previous = a
        .hits
        .iter()
        .find(|(_, act)| matches!(act, Action::Go(-1)))
        .unwrap()
        .0
        .center();
    let bar = a
        .hits
        .iter()
        .find(|(_, act)| matches!(act, Action::Window(WindowAction::Drag)))
        .unwrap()
        .0;
    assert!(matches!(
        a.input(Input::Click(Point::new(bar.x0 + 12., bar.center().y))),
        Command::Drag
    ));
    a.input(Input::Click(previous));
    assert_eq!(a.data.date.to_string(), "2026-05-06");
}

const SEARCH_TASK: &str = include_str!("../../../examples/assistant-search.fis");

#[test]
fn follow_up_resumes_selection_and_never_turns_a_query_into_an_event() -> Result<()> {
    use folio_components::{Answer, agent::apply};
    let mut a = app();
    let events = a.data.events.len();
    a.assistant.model = Some("test".into());
    apply(&mut a.ui, SEARCH_TASK)?;
    a.input(Input::Key(Key::Named(NamedKey::Tab)));
    a.input(Input::Edit(Edit::Insert("Design".into())));
    a.input(Input::Edit(Edit::SelectAll));
    a.perform(Action::Ask);
    a.perform(Action::Prompt);
    a.input(Input::Edit(Edit::Insert("Rename Search to Find".into())));
    assert!(matches!(a.perform(Action::Save), Command::Task(_)));
    a.input(Input::Edit(Edit::Insert("designs".into())));
    a.input(Input::Edit(Edit::Move(NamedKey::ArrowLeft, true)));
    let mut c = Canvas::default();
    let mut render = |a: &mut CalendarApp| {
        c.clear();
        a.draw(&mut c, 390., 844.);
        c.access
            .tree("Calendar", folio_ui::rect(0., 0., 390., 844.), 1.)
    };
    let field = render(&mut a).focus;
    model_reply(&mut a, Ok(SEARCH_TASK.replace("Search", "Find")));
    assert_eq!(a.ui.revision, 2);
    assert_eq!(render(&mut a).focus, field);
    assert_eq!(a.ui.answer("term"), Some(Answer::Text("designs".into())));
    let _ = a.assistant.request(&a.ui, agent::GUIDE, "Plan an event")?;
    a.input(Input::Edit(Edit::Insert("ed".into())));
    let draft = SEARCH_TASK
        .replace("submit: filter", "submit: draft")
        .replace("name: query", "name: title");
    model_reply(&mut a, Ok(draft));
    assert!(a.ui.has_offer());
    assert_eq!(a.ui.revision, 2);
    assert_eq!(render(&mut a).focus, field);
    assert_eq!(a.ui.answer("term"), Some(Answer::Text("designed".into())));
    a.perform(Action::Ask);
    let dialog = render(&mut a);
    assert!(
        dialog
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some("New form action · draft"))
    );
    assert!(dialog.nodes.iter().all(|(id, _)| *id != field));
    let accept = a
        .hits
        .iter()
        .find(|(_, x)| matches!(x, Action::AcceptChange))
        .unwrap()
        .0;
    a.input(Input::Click(accept.center()));
    assert_eq!(a.ui.revision, 3);
    assert_eq!(a.ui.forms.focused_id(), None);
    assert!(render(&mut a).nodes.iter().all(|(id, _)| *id != field));
    assert_eq!(a.ui.answer("term"), Some(Answer::Text(String::new())));
    assert_eq!(a.data.events.len(), events);
    assert!(matches!(a.overlay, Overlay::None));
    Ok(())
}

#[test]
fn trusted_rebinding_cannot_revive_a_masked_query_as_a_title() -> Result<()> {
    use folio_components::{Answer, agent::apply};
    let mut a = app();
    apply(&mut a.ui, SEARCH_TASK)?;
    a.input(Input::Key(Key::Named(NamedKey::Tab)));
    a.input(Input::Edit(Edit::Insert("private".into())));
    a.patch("@layer hide { @remove #lookup; }")?;
    a.ui.transaction(&[
        "@drop hide;",
        "@layer newForm { #lookup { submit: draft; } #term { name: title; } }",
    ])?;
    assert_eq!(a.ui.answer("term"), Some(Answer::Text(String::new())));
    Ok(())
}

#[test]
fn an_event_keeps_its_target_after_another_event_is_removed() {
    use folio_ui::accesskit::{Action as Request, ActionRequest, TreeId};
    let mut a = app();
    let mut c = Canvas::default();
    let removed = a.data.events[0].id;
    let survivor = a.data.events[1].id;
    let mut render = |a: &mut CalendarApp| {
        c.clear();
        a.draw(&mut c, 1280., 800.);
        c.access
            .tree("Calendar", folio_ui::rect(0., 0., 1280., 800.), 1.)
    };
    let first = render(&mut a);
    let event_node = |title: &str| {
        first
            .nodes
            .iter()
            .find(|(_, n)| n.label().is_some_and(|name| name.starts_with(title)))
            .unwrap()
            .0
    };
    let old = event_node("Design review,");
    let live = event_node("Team sync,");
    a.perform(Action::Inspect(removed));
    a.perform(Action::Delete(removed));
    let next = render(&mut a);
    assert!(next.nodes.iter().any(|(id, _)| *id == live));
    let click = |target_node| {
        Input::Access(ActionRequest {
            action: Request::Click,
            target_tree: TreeId::ROOT,
            target_node,
            data: None,
        })
    };
    assert!(matches!(a.input(click(old)), Command::Ignore));
    assert!(matches!(
        a.perform(Action::Delete(removed)),
        Command::Ignore
    ));
    a.input(click(live));
    assert!(matches!(a.overlay, Overlay::Inspect(id) if id==survivor));
    assert!(matches!(a.input(click(live)), Command::Ignore));
}
