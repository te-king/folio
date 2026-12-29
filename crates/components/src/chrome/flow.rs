//! Measure a tree once, then clip both painting and hit testing to the panel.
//! A control can be focused before its first paint (e.g. streamed forms).
use super::*;
use crate::{
    Answer, Panel, Target,
    forms::ControlLayout,
    widgets::{Field, Kind, Widget},
};

enum Item<'a, A> {
    Control(usize),
    Text(&'a str, bool),
    Metric(&'a str, usize),
    Entry(&'a str, &'a str, &'static str, A),
}
struct Placed<'a, A> {
    area: Rect,
    item: Item<'a, A>,
}

fn requests<F: Copy + Eq>(nodes: &[Widget<F>], out: &mut Vec<(F, usize)>) {
    for node in nodes {
        let (feed, limit) = match node {
            Widget::Group { children, .. } => {
                requests(children, out);
                continue;
            }
            Widget::List { feed, limit } => (*feed, *limit),
            Widget::Metric { feed, .. } => (*feed, 0),
            _ => continue,
        };
        if let Some((_, n)) = out.iter_mut().find(|(f, _)| *f == feed) {
            *n = (*n).max(limit)
        } else {
            out.push((feed, limit))
        }
    }
}

struct Flow<'a, F, I, A> {
    panel: &'a Panel<F, I>,
    feeds: &'a [(F, FeedData<A>)],
    placed: Vec<Placed<'a, A>>,
}
impl<'a, F: Copy + Eq, I, A: Copy> Flow<'a, F, I, A> {
    fn stack(&mut self, nodes: &'a [Widget<F>], r: Rect, row: bool, gap: f64) -> f64 {
        if nodes.is_empty() {
            return 0.;
        }
        let count = nodes.len() as f64;
        let width = (r.width() - gap * (count - 1.)) / count;
        let row = row
            && nodes.iter().all(|n| {
                width
                    >= match n {
                        Widget::Control(i)
                            if matches!(self.panel.controls[*i].kind, Kind::Button { .. }) =>
                        {
                            78.
                        }
                        Widget::Text { .. } | Widget::Metric { .. } => 95.,
                        _ => 180.,
                    }
            });
        let mut height: f64 = 0.;
        for (i, n) in nodes.iter().enumerate() {
            let area = if row {
                rect(r.x0 + i as f64 * (width + gap), r.y0, width, 0.)
            } else {
                rect(r.x0, r.y0 + height, r.width(), 0.)
            };
            let h = self.widget(n, area);
            height = if row { height.max(h) } else { height + h + gap };
        }
        if row { height } else { (height - gap).max(0.) }
    }
    fn widget(&mut self, n: &'a Widget<F>, r: Rect) -> f64 {
        let get = |key: &F| {
            &self
                .feeds
                .iter()
                .find(|(f, _)| f == key)
                .expect("registered feed")
                .1
        };
        let (h, item) = match n {
            Widget::Group { row, gap, children } => {
                return self.stack(children, r, *row, *gap as f64);
            }
            Widget::Control(i) => {
                let h = match self.panel.controls[*i].kind {
                    Kind::Field {
                        field: Field::Toggle(_),
                        ..
                    } => 32.,
                    Kind::Field { .. } => 60.,
                    Kind::Button { .. } => 36.,
                };
                (h, Item::Control(*i))
            }
            Widget::Text { value, heading } => (
                if *heading { 24. } else { 20. },
                Item::Text(value, *heading),
            ),
            Widget::Metric {
                label,
                singular,
                feed,
            } => {
                let count = get(feed).count;
                let title = if count == 1 {
                    singular.as_deref().unwrap_or(label)
                } else {
                    label
                };
                (44., Item::Metric(title, count))
            }
            Widget::List { feed, limit } => {
                let data = get(feed);
                if !data.rows.is_empty() {
                    for (i, (label, detail, a)) in data.rows.iter().take(*limit).enumerate() {
                        self.placed.push(Placed {
                            area: rect(r.x0, r.y0 + i as f64 * 46., r.width(), 46.),
                            item: Item::Entry(label, detail, data.icon, *a),
                        });
                    }
                    return 46. * data.rows.len().min(*limit) as f64;
                }
                (24., Item::Text("No matches", false))
            }
        };
        self.placed.push(Placed {
            area: rect(r.x0, r.y0, r.width(), h),
            item,
        });
        h
    }
}

pub(super) fn draw<A: Copy, F: Copy + Eq, I: Copy>(
    u: &mut Ui<A>,
    r: Rect,
    panel: &Panel<F, I>,
    state: PanelControls<A>,
    mut resolve: impl FnMut(F, usize) -> FeedData<A>,
) {
    let mut wanted = Vec::new();
    requests(&panel.children, &mut wanted);
    let feeds: Vec<_> = wanted
        .into_iter()
        .map(|(f, n)| (f, resolve(f, n)))
        .collect();
    let mut flow = Flow {
        panel,
        feeds: &feeds,
        placed: vec![],
    };
    let mut viewport = Rect::new(r.x0 + 14., r.y0, r.x1 - 14., r.y1 - 10.);
    let total = flow.stack(&panel.children, viewport, false, 12.);
    let state_ref = &mut *state.forms;
    let overflow = total > viewport.height();
    if overflow {
        viewport.y1 -= 30.;
    }
    let max = (total - viewport.height()).max(0.);
    state_ref.step = (viewport.height() - 48.).max(40.);
    if state_ref.viewport.replace(r) != Some(r) || state_ref.reveal {
        for item in &flow.placed {
            if let Item::Control(i) = item.item
                && state_ref.focused(&panel.controls[i])
            {
                state_ref.offset = state_ref
                    .offset
                    .min(item.area.y0 - viewport.y0)
                    .max(item.area.y1 - viewport.y1);
            }
        }
        state_ref.reveal = false;
    }
    state_ref.offset = state_ref.offset.clamp(0., max);
    if overflow {
        let y = r.y1 - 36.;
        let track = rect(viewport.x0, y + 14., viewport.width() - 86., 3.);
        u.c.fill(track, 2., rgb(LINE));
        let width = track.width() * viewport.height() / total;
        u.c.fill(
            rect(
                track.x0 + state_ref.offset / max * (track.width() - width),
                track.y0,
                width,
                3.,
            ),
            2.,
            rgb(0x9389ca),
        );
        for (i, (path, enabled, delta)) in [
            ("M5 15L12 8L19 15", state_ref.offset > 0., -1),
            ("M5 9L12 16L19 9", state_ref.offset < max, 1),
        ]
        .into_iter()
        .enumerate()
        {
            let b = rect(viewport.x1 - 74. + 38. * i as f64, y, 34., 30.);
            if enabled {
                u.icon(
                    if delta < 0 {
                        "Scroll up"
                    } else {
                        "Scroll down"
                    },
                    b,
                    path,
                    17.,
                    INK,
                    (state.target)(Target::Scroll(delta)),
                )
            } else {
                u.c.icon(path, b.center(), 17., rgb(0xc1c4d5))
            }
        }
    }
    let start = u.hits.len();
    u.c.clip(viewport, 0.);
    for placed in flow.placed {
        let b = placed.area - Vec2::new(0., state_ref.offset);
        if b.y0 >= viewport.y1 || b.y1 <= viewport.y0 {
            if let Item::Control(i) = placed.item {
                state_ref.expose(
                    &mut u.c.access,
                    &panel.controls[i],
                    ControlLayout(b),
                    viewport,
                );
            }
            continue;
        }
        match placed.item {
            Item::Text(s, h) => {
                u.c.access.label(s, b.intersect(viewport));
                u.text(b, s, if h { 15 } else { 13 }, h, if h { INK } else { SOFT })
            }
            Item::Metric(s, count) => {
                u.c.access
                    .label(&format!("{count} {s}"), b.intersect(viewport));
                u.c.fill(b, 9., rgb(0xdff3ec));
                u.text(inset(b, 9.), &format!("{count}  {s}"), 13, true, 0x245c51);
            }
            Item::Entry(title, detail, icon, action) => {
                u.text(
                    rect(b.x0, b.y0 + 3., b.width() - 24., 20.),
                    title,
                    13,
                    true,
                    INK,
                );
                u.text(
                    rect(b.x0, b.y0 + 22., b.width() - 24., 19.),
                    detail,
                    12,
                    false,
                    SOFT,
                );
                u.c.icon(
                    icon,
                    Point::new(b.x1 - 9., b.center().y),
                    17.,
                    rgb(0x378976),
                );
                u.c.fill(rect(b.x0, b.y1 - 1., b.width(), 1.), 0., rgb(LINE));
                u.c.access
                    .button(&format!("{title}, {detail}"), b.intersect(viewport));
                u.hit(b, action);
            }
            Item::Control(i) => {
                let c = &panel.controls[i];
                let focused = state_ref.focused(c);
                let action = (state.target)(Target::Control(i));
                let ring = |u: &mut Ui<A>, a: Rect| {
                    if focused {
                        u.c.border(inset(a, 1.), 8., 1.8, rgb(0x8576ce))
                    }
                };
                let label = rect(b.x0, b.y0, b.width(), 21.);
                let layout = ControlLayout(b);
                let field = layout.field();
                match &c.kind {
                    Kind::Button { primary, .. } => {
                        u.draw_chip(b, &c.label, *primary, action);
                        ring(u, b);
                    }
                    Kind::Field { field: kind, .. } => match kind {
                        Field::Input { placeholder, .. } => {
                            u.text(label, &c.label, 13, true, INK);
                            u.c.fill(field, 8., rgb(WHITE));
                            u.c.border(inset(field, 0.5), 8., 1., rgb(0xd9dce9));
                            ring(u, field);
                            let Some(Answer::Text(value)) = state_ref.value(c) else {
                                unreachable!()
                            };
                            if focused {
                                state_ref
                                    .editor
                                    .paint(u.c, inset(field, 9.), &value, rgb(INK))
                            } else if value.is_empty() {
                                u.text(inset(field, 9.), placeholder, 13, false, SOFT)
                            } else {
                                u.text(inset(field, 9.), &value, 14, false, INK)
                            }
                            u.hit(b, action)
                        }
                        Field::Choice(opts) => {
                            u.text(label, &c.label, 13, true, INK);
                            u.c.fill(field, 8., rgb(0xececf6));
                            let Some(Answer::Choice(current)) = state_ref.value(c) else {
                                unreachable!()
                            };
                            for (j, s) in opts.iter().enumerate() {
                                let a = layout.option(j, opts.len());
                                let on = s == &current;
                                if on {
                                    u.c.fill(inset(a, 3.), 6., rgb(WHITE))
                                }
                                let mut name = s.clone();
                                name[0..1].make_ascii_uppercase();
                                u.centered(
                                    inset(a, 3.),
                                    &name,
                                    12,
                                    on,
                                    if on { INK } else { SOFT },
                                );
                                u.hit(a, (state.target)(Target::Option(i, j)));
                            }
                            ring(u, field);
                        }
                        Field::Toggle(_) => {
                            let on = matches!(state_ref.value(c), Some(Answer::Toggle(true)));
                            u.text(
                                rect(b.x0 + 4., b.y0, b.width() - 55., b.height()),
                                &c.label,
                                13,
                                true,
                                INK,
                            );
                            u.c.fill(
                                rect(b.x1 - 43., b.y0 + 6., 38., 20.),
                                10.,
                                rgb(if on { 0x7165b7 } else { 0xc4c8db }),
                            );
                            u.c.dot(
                                Point::new(b.x1 - if on { 15. } else { 33. }, b.center().y),
                                8.,
                                rgb(WHITE),
                            );
                            u.hit(b, action);
                            ring(u, b)
                        }
                    },
                }
                state_ref.expose(&mut u.c.access, c, layout, viewport);
            }
        }
    }
    u.c.end_clip();
    u.c.clip_editor(viewport);
    // A label can be in view while all of its choice targets are clipped.
    let mut index = start;
    while index < u.hits.len() {
        let hit = &mut u.hits[index].0;
        *hit = hit.intersect(viewport);
        if hit.width() > 0. && hit.height() > 0. {
            index += 1;
        } else {
            u.hits.remove(index);
        }
    }
}
