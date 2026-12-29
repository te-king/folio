//! Translate validated widgets and the current feed snapshot into one Taffy
//! tree. Leaf measurements depend on their allocated width, never on scroll.
use super::*;
use crate::{
    Panel,
    forms::ControlLayout,
    widgets::{Element, Kind, Widget},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Scroll,
    Pages,
    CompactPages,
}

impl Mode {
    pub fn metric_size(self) -> u16 {
        match self {
            Self::Scroll => 13,
            Self::Pages => 14,
            Self::CompactPages => 12,
        }
    }
}

pub(super) enum Item<'a, A> {
    Control(usize),
    Text(&'a str, bool),
    Metric(String),
    Entry(&'a str, &'a str, &'static str, A),
}

fn requests<F: Copy + Eq>(children: &[Element<F>], out: &mut Vec<(F, usize)>) {
    for child in children {
        let (key, limit) = match &child.widget {
            Widget::Group { children, .. } => {
                requests(children, out);
                continue;
            }
            Widget::List { feed, limit } => (*feed, *limit),
            Widget::Metric { feed, .. } => (*feed, 0),
            _ => continue,
        };
        if let Some((_, n)) = out.iter_mut().find(|(f, _)| *f == key) {
            *n = (*n).max(limit);
        } else {
            out.push((key, limit));
        }
    }
}

pub(super) fn feeds<F: Copy + Eq, A>(
    children: &[Element<F>],
    mut resolve: impl FnMut(F, usize) -> FeedData<A>,
) -> Vec<(F, FeedData<A>)> {
    let mut wanted = vec![];
    requests(children, &mut wanted);
    wanted
        .into_iter()
        .map(|(f, n)| (f, resolve(f, n)))
        .collect()
}

struct Builder<'a, F, I, A> {
    panel: &'a Panel<F, I>,
    feeds: &'a [(F, FeedData<A>)],
}
impl<'a, F: Eq, I, A: Copy> Builder<'a, F, I, A> {
    fn get(&self, key: &F) -> &'a FeedData<A> {
        &self
            .feeds
            .iter()
            .find(|(f, _)| f == key)
            .expect("requested feed")
            .1
    }

    fn children(&self, canvas: &mut Canvas, nodes: &'a [Element<F>]) -> Vec<Flex<Item<'a, A>>> {
        nodes
            .iter()
            .map(|element| {
                let node = match &element.widget {
                    Widget::Group { row, gap, children } => {
                        Flex::group(*row, *gap as f32, self.children(canvas, children))
                    }
                    Widget::Control(i) => {
                        let basis = match self.panel.controls[*i].kind {
                            Kind::Button { .. } => 78.,
                            Kind::Field { .. } => 180.,
                        };
                        Flex::leaf(Item::Control(*i), basis)
                            .min_width(ControlLayout::min_width(canvas, &self.panel.controls[*i]))
                    }
                    Widget::Text { value, heading } => Flex::leaf(Item::Text(value, *heading), 95.),
                    Widget::Metric {
                        label,
                        singular,
                        feed,
                    } => {
                        let count = self.get(feed).count;
                        let label = if count == 1 {
                            singular.as_ref().unwrap_or(label)
                        } else {
                            label
                        };
                        Flex::leaf(Item::Metric(format!("{count}  {label}")), 95.)
                    }
                    Widget::List { limit, feed } => {
                        let data = self.get(feed);
                        if data.rows.is_empty() {
                            Flex::leaf(Item::Text("No matches", false), 180.)
                        } else {
                            let entries = data
                                .rows
                                .iter()
                                .take(*limit)
                                .map(|(title, detail, action)| {
                                    Flex::leaf(Item::Entry(title, detail, data.icon, *action), 180.)
                                })
                                .collect();
                            Flex::group(false, 0., entries)
                        }
                    }
                };
                node.sizing(element.basis, element.grow)
            })
            .collect()
    }
}

pub(super) fn measure<'a, F: Eq, I, A: Copy>(
    canvas: &mut Canvas,
    area: Rect,
    mode: Mode,
    panel: &'a Panel<F, I>,
    feeds: &'a [(F, FeedData<A>)],
) -> Measured<Item<'a, A>> {
    let children = Builder { panel, feeds }.children(canvas, &panel.children);
    let gap = if mode == Mode::Scroll { 12. } else { 4. };
    Flex::group(false, gap, children).layout(area, |item, w| match item {
        Item::Control(i) => ControlLayout::height(canvas, &panel.controls[*i], w),
        Item::Text(s, heading) => {
            let (size, min) = if *heading { (15, 24.) } else { (13, 20.) };
            canvas.paragraph_height(s, size, *heading, w).max(min)
        }
        Item::Metric(s) => {
            let (min, padding) = match mode {
                Mode::Scroll => (44., 18.),
                Mode::Pages => (48., 12.),
                Mode::CompactPages => (22., 4.),
            };
            (canvas.paragraph_height(s, mode.metric_size(), true, w - 18.) + padding).max(min)
        }
        Item::Entry(title, ..) => match mode {
            Mode::Scroll => (canvas.paragraph_height(title, 13, true, w - 24.) + 26.).max(46.),
            Mode::CompactPages => 30.,
            Mode::Pages => 55.,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_lists_share_a_single_feed_snapshot_across_measurements() {
        let element = |widget| Element {
            widget,
            basis: None,
            grow: 1,
        };
        let list = |limit| element(Widget::List { feed: 1, limit });
        let panel: Panel<i32, ()> = Panel {
            owner: "example".into(),
            title: "Results".into(),
            controls: vec![],
            forms: vec![],
            children: vec![
                element(Widget::Metric {
                    label: "results".into(),
                    singular: None,
                    feed: 1,
                }),
                element(Widget::Group {
                    row: true,
                    gap: 10,
                    children: vec![list(1), list(3)],
                }),
            ],
        };
        let mut calls = vec![];
        let data = feeds(&panel.children, |feed, limit| {
            calls.push((feed, limit));
            FeedData::new(0..8, limit, NEXT, |n| {
                (
                    format!("Long result title for item number {n}"),
                    String::new(),
                    n,
                )
            })
        });
        let mut canvas = Canvas::default();
        for width in [500., 170.] {
            let result = measure(
                &mut canvas,
                rect(0., 0., width, 100.),
                Mode::Scroll,
                &panel,
                &data,
            );
            let items = result.leaves;
            assert_eq!(items.len(), 5);
            assert!(matches!(&items[0].item,Item::Metric(s) if s.starts_with('8')));
            assert!(matches!(items[4].item, Item::Entry(_, _, _, 2)));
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
}
