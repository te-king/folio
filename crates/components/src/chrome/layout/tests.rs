use super::*;

#[test]
fn nested_lists_share_a_single_feed_snapshot_across_measurements() {
    let element = |id: &str, widget| Element {
        key: Identity {
            owner: "example".into(),
            id: id.into(),
        },
        widget,
        basis: None,
        grow: 1,
    };
    let list = |limit| element(&format!("list{limit}"), Widget::List { feed: 1, limit });
    let panel: Panel<i32, ()> = Panel {
        owner: "example".into(),
        title: "Results".into(),
        requests: vec![],
        controls: vec![],
        forms: vec![],
        children: vec![
            element(
                "metric",
                Widget::Metric {
                    label: "results".into(),
                    singular: None,
                    feed: 1,
                },
            ),
            element(
                "row",
                Widget::Group {
                    row: true,
                    gap: 10,
                    children: vec![list(1), list(3)],
                },
            ),
        ],
    };
    let mut calls = vec![];
    let data = feeds(
        &crate::widgets::feed_requests(&panel.children),
        |feed, limit| {
            calls.push((feed, limit));
            FeedData::new(0..8, limit, NEXT, |n| {
                (
                    format!("Long result title for item number {n}"),
                    String::new(),
                    n,
                )
            })
        },
    );
    let mut canvas = Canvas::default();
    let mut cache = PanelLayout::default();
    for width in [500., 170.] {
        let area = rect(0., 0., width, 100.);
        cache.prepare(&mut canvas, area, Mode::Scroll, &panel, &data);
        let result = cache.project(area, &data);
        let items = result.leaves;
        assert_eq!(items.len(), 5);
        assert!(matches!(&items[0].item,Item::Metric(s) if s.starts_with('8')));
        assert!(matches!(items[4].item, Item::Entry(_, _, _, 2, _)));
        if width == 500. {
            assert_eq!(items[1].area.y0, items[2].area.y0);
        } else {
            assert!(items[1].area.height() > 46.);
            assert_eq!(items[1].area.y1 + 10., items[2].area.y0);
        }
        assert_eq!(items[4].area.y1, result.height);
    }
    assert_eq!(calls, [(1, 3)]);
}
#[test]
fn cached_rows_use_current_actions_and_invalidate_only_width_dependent_content() {
    let panel: Panel<(), ()> = Panel {
        owner: "sample".into(),
        title: "List".into(),
        requests: vec![],
        controls: vec![],
        forms: vec![],
        children: vec![Element {
            key: Identity {
                owner: "sample".into(),
                id: "items".into(),
            },
            widget: Widget::List { feed: (), limit: 3 },
            basis: None,
            grow: 1,
        }],
    };
    let mut canvas = Canvas::default();
    let mut cache = PanelLayout::default();
    let mut render = |mode, title: &str, detail: &str, action, rows, x| {
        let data = [(
            (),
            FeedData::new(0..rows, 3, NEXT, |_| (title.into(), detail.into(), action)),
        )];
        let area = rect(x, 150., 150., 240.);
        let mut cold = PanelLayout::default();
        cold.prepare(&mut canvas, area, mode, &panel, &data);
        cache.prepare(&mut canvas, area, mode, &panel, &data);
        let reference = cold.project(area, &data);
        let result = cache.project(area, &data);
        assert_eq!(result.height, reference.height);
        assert!(
            result
                .leaves
                .iter()
                .map(|p| p.area)
                .eq(reference.leaves.iter().map(|p| p.area))
        );
        let first = &result.leaves[0];
        assert_eq!(first.area.x0, x);
        if rows == 0 {
            assert!(matches!(first.item, Item::Text("No matches", false)));
        } else {
            let Item::Entry(name, value, _, id, _) = first.item else {
                panic!("missing entry")
            };
            assert_eq!((name, value, id), (title, detail, action));
        }
        cache.stats()
    };
    let long = "A title with several words that wrap to a new line";
    assert!(render(Mode::Scroll, "A", "small", 1, 1, 0.).computed);
    assert!(!render(Mode::Scroll, "A", "large", 2, 1, 5.).computed);
    assert_eq!(
        render(Mode::Scroll, long, "large", 2, 1, 5.).changed_inputs,
        1
    );
    assert_eq!(render(Mode::Scroll, long, "large", 2, 3, 5.).created, 2);
    assert_eq!(render(Mode::Scroll, long, "large", 2, 0, 5.).removed, 3);
    assert_eq!(render(Mode::Scroll, "A", "small", 1, 2, 0.).created, 2);
    assert!(render(Mode::Pages, long, "large", 3, 2, 0.).computed);
    assert!(!render(Mode::Pages, "B", "small", 4, 2, 0.).computed);
    assert!(render(Mode::CompactPages, "B", "small", 4, 2, 0.).computed);
}
