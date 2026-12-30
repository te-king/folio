//! Measure a tree once, then clip both painting and hit testing to the panel.
//! A control can be focused before its first paint (e.g. streamed forms).
use super::{
    layout::{Item, Mode},
    *,
};
use crate::forms::Anchor;
use crate::{
    Answer, Panel, Target,
    forms::ControlLayout,
    widgets::{Control, Field, Kind},
};

impl Anchor {
    fn matches<A>(&self, u: &Ui<A>, row: &Item<'_, A>) -> bool {
        matches!(row, Item::Entry(_,_,_,action,list)
            if **list == self.list && u.hits.item(action) == Some(self.item))
    }
}

// Summary panels have at most one metric followed by uniform list rows.
// Keep the metric fixed and move the visible slice as a single block.
// Fall back to scrolling if a wrapped metric leaves too little space.
fn paginate<A: Copy>(
    u: &mut Ui<A>,
    viewport: Rect,
    layout: &mut Measured<Item<'_, A>>,
    forms: &mut crate::FormState,
    turn: fn(i32) -> A,
) -> bool {
    if layout.height <= viewport.height() {
        forms.page = 0;
        return true;
    }
    let items = &mut layout.leaves;
    let Some(first) = items.iter().position(|p| matches!(p.item, Item::Entry(..))) else {
        return false;
    };
    let row = items[first].area;
    let y = row.y0;
    let space = viewport.y1 - y - 22.;
    if space < 24. {
        return false;
    }
    let capacity = (space / row.height()).floor().max(1.) as usize;
    let last = (items.len() - first - 1) / capacity;
    // Keep the same item in view when the number of rows per page changes.
    let page = forms
        .anchor
        .as_ref()
        .and_then(|anchor| {
            items[first..]
                .iter()
                .position(|row| anchor.matches(u, &row.item))
        })
        .map_or(forms.page, |row| row / capacity)
        .min(last);
    forms.page = page;
    if page > 0 {
        u.icon(
            "Previous page",
            rect(viewport.x1 - 58., y, 30., 21.),
            BACK,
            15.,
            INK,
            turn(-1),
        );
    }
    if page < last {
        u.icon(
            "Next page",
            rect(viewport.x1 - 27., y, 30., 21.),
            NEXT,
            15.,
            INK,
            turn(1),
        );
    }
    u.text(
        rect(viewport.x0, y, 88., 21.),
        &format!("{} / {}", page + 1, last + 1),
        12,
        false,
        SOFT,
    );
    let skip = page * capacity;
    items.truncate(first + skip + capacity);
    items.drain(first..first + skip);
    for item in &mut items[first..] {
        item.area =
            (item.area + Vec2::new(0., 22. - skip as f64 * row.height())).intersect(viewport);
    }
    true
}

fn scroll<A: Copy, F, I>(
    u: &mut Ui<A>,
    r: Rect,
    mut viewport: Rect,
    panel: &Panel<F, I>,
    forms: &mut crate::FormState,
    target: fn(Target) -> A,
    layout: &Measured<Item<'_, A>>,
) -> Rect {
    let total = layout.height;
    let overflow = total > viewport.height();
    if overflow {
        viewport.y1 = r.y1 - 40.;
    }
    let max = (total - viewport.height()).max(0.);
    if let Some(anchor) = &forms.anchor
        && let Some(row) = layout
            .leaves
            .iter()
            .find(|row| anchor.matches(u, &row.item))
    {
        // Apply only the geometry delta. Reconstructing an unchanged scroll
        // offset from screen coordinates can move it off an exact end stop.
        let origin = row.area.y0 - viewport.y0;
        if let Some(previous) = anchor.scroll_origin {
            forms.offset += origin - previous;
        } else {
            forms.offset = origin;
        }
    }
    forms.step = (viewport.height() - 48.).max(40.);
    if forms.viewport.replace(r) != Some(r) || forms.reveal {
        for item in &layout.leaves {
            if let Item::Control(i) = item.item
                && forms.focused(&panel.controls[i])
            {
                forms.offset = forms
                    .offset
                    .min(item.area.y0 - viewport.y0)
                    .max(item.area.y1 - viewport.y1);
            }
        }
        forms.reveal = false;
    }
    forms.offset = forms.offset.clamp(0., max);
    if overflow {
        let y = r.y1 - 36.;
        let track = rect(viewport.x0, y + 14., viewport.width() - 86., 3.);
        u.c.fill(track, 2., rgb(LINE));
        let width = track.width() * viewport.height() / total;
        u.c.fill(
            rect(
                track.x0 + forms.offset / max * (track.width() - width),
                track.y0,
                width,
                3.,
            ),
            2.,
            rgb(0x9389ca),
        );
        for (i, (path, enabled, delta)) in [
            ("M5 15L12 8L19 15", forms.offset > 0., -1),
            ("M5 9L12 16L19 9", forms.offset < max, 1),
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
                    target(Target::Scroll(delta)),
                )
            } else {
                u.c.icon(path, b.center(), 17., rgb(0xc1c4d5))
            }
        }
    }

    viewport
}

pub(super) fn draw<A: Copy, F: Copy + Eq, I: Copy>(
    u: &mut Ui<A>,
    r: Rect,
    mode: Mode,
    panel: &Panel<F, I>,
    state: PanelControls<A>,
    resolve: impl FnMut(F, usize) -> FeedData<A>,
) {
    let mut viewport = if mode == Mode::Scroll {
        Rect::new(r.x0 + 14., r.y0, r.x1 - 14., r.y1 - 10.)
    } else {
        r.inflate(-12., 0.)
    };
    let feeds = layout::feeds(&panel.requests, resolve);
    let forms = state.forms;
    state.layout.prepare(u.c, viewport, mode, panel, &feeds);
    forms.reveal |= state.layout.stats().computed;
    let mut measured = state.layout.project(viewport, &feeds);
    if mode == Mode::Scroll || !paginate(u, viewport, &mut measured, forms, state.turn) {
        viewport = scroll(u, r, viewport, panel, forms, state.target, &measured);
    } else {
        forms.viewport = None;
        forms.offset = 0.;
    }
    // Preserve a surviving anchor through a temporary expansion where all
    // items fit. Explicit scrolling and page turns choose a new one.
    let mut next_anchor = None;
    u.c.clip(viewport, 0.);
    for placed in measured.leaves {
        let b = placed.area - Vec2::new(0., forms.offset);
        let visible = b.intersect(viewport);
        match placed.item {
            Item::Control(i) => {
                let c = &panel.controls[i];
                let layout = ControlLayout { area: b, visible };
                if visible.area() > 0. {
                    control(u, layout, c, i, forms, state.target);
                }
                // Offscreen controls remain reachable via accessibility focus.
                forms.expose(&mut u.c.access, c, layout);
            }
            _ if visible.area() <= 0. => continue,
            Item::Text(s, h) => {
                u.c.access.label(s, visible);
                u.c.paragraph(
                    b,
                    s,
                    if h { 15 } else { 13 },
                    h,
                    rgb(if h { INK } else { SOFT }),
                    false,
                );
            }
            Item::Metric(s) => {
                u.c.access.label(s, visible);
                u.c.fill(b, if mode == Mode::Scroll { 9. } else { 7. }, rgb(0xdff3ec));
                u.c.paragraph(
                    b.inflate(-9., 0.),
                    s,
                    mode.metric_size(),
                    true,
                    rgb(0x245c51),
                    false,
                );
            }
            Item::Entry(title, detail, icon, action, list) => {
                entry(u, b, mode, title, detail, icon);
                if let Some(item) = u.hits.item(&action)
                    && (next_anchor.is_none()
                        || forms
                            .anchor
                            .as_ref()
                            .is_some_and(|a| a.item == item && a.list == *list))
                {
                    let scroll_origin = forms.viewport.map(|_| placed.area.y0 - viewport.y0);
                    next_anchor = Some(Anchor {
                        list: list.clone(),
                        item,
                        scroll_origin,
                    });
                }
                let scope = *forms.lists.entry(list.clone()).or_insert_with(node_id);
                u.item_button(visible, &format!("{title}, {detail}"), action, Some(scope));
            }
        }
    }
    forms.anchor = next_anchor;
    u.c.end_clip();
    u.c.clip_editor(viewport);
}

fn entry<A>(u: &mut Ui<A>, b: Rect, mode: Mode, title: &str, detail: &str, icon: &str) {
    if mode == Mode::Scroll {
        u.c.paragraph(
            rect(b.x0, b.y0 + 3., b.width() - 24., b.height() - 26.),
            title,
            13,
            true,
            rgb(INK),
            false,
        );
        u.text(
            rect(b.x0, b.y1 - 24., b.width() - 24., 19.),
            detail,
            12,
            false,
            SOFT,
        );
    } else if mode == Mode::CompactPages || b.height() < 40. {
        u.text(
            rect(b.x0, b.y0, b.width() - 24., b.height()),
            &format!("{title}    {detail}"),
            12,
            true,
            INK,
        );
    } else {
        u.text(
            rect(b.x0, b.y0 + 5., b.width() - 18., 21.),
            title,
            13,
            true,
            INK,
        );
        u.text(
            rect(b.x0, b.y0 + 26., b.width() - 18., 19.),
            detail,
            12,
            false,
            SOFT,
        );
    }
    u.c.icon(
        icon,
        Point::new(b.x1 - 9., b.center().y),
        17.,
        rgb(0x378976),
    );
    u.c.fill(rect(b.x0, b.y1 - 1., b.width(), 1.), 0., rgb(LINE));
}

fn control<A: Copy, I>(
    u: &mut Ui<A>,
    layout: ControlLayout,
    c: &Control<I>,
    i: usize,
    forms: &mut crate::FormState,
    target: fn(Target) -> A,
) {
    let b = layout.area;
    let focused = forms.focused(c);
    let action = target(Target::Control(i));
    let ring = |u: &mut Ui<A>, a: Rect| {
        if focused {
            u.c.border(inset(a, 1.), 8., 1.8, rgb(0x8576ce))
        }
    };

    match &c.kind {
        Kind::Button { primary, .. } => {
            u.chip_background(b, *primary);
            u.c.paragraph(
                b.inflate(-9., 0.),
                &c.label,
                13,
                true,
                rgb(if *primary { WHITE } else { INK }),
                true,
            );
            u.hit(layout.visible, action);
            ring(u, b);
        }
        Kind::Field { field: kind, .. } => {
            let field = layout.field();
            if !matches!(kind, Field::Toggle(_)) {
                u.c.paragraph(layout.label(), &c.label, 13, true, rgb(INK), false);
            }
            match kind {
                Field::Input { placeholder, .. } => {
                    u.c.fill(field, 8., rgb(WHITE));
                    u.c.border(inset(field, 0.5), 8., 1., rgb(0xd9dce9));
                    ring(u, field);
                    let Some(Answer::Text(value)) = forms.value(c) else {
                        unreachable!()
                    };
                    if focused {
                        forms.editor.paint(u.c, inset(field, 9.), &value, rgb(INK))
                    } else if value.is_empty() {
                        u.text(inset(field, 9.), placeholder, 13, false, SOFT)
                    } else {
                        u.text(inset(field, 9.), &value, 14, false, INK)
                    }
                    u.hit(layout.visible, action)
                }
                Field::Choice(opts) => {
                    u.c.fill(field, 8., rgb(0xececf6));
                    let Some(Answer::Choice(current)) = forms.value(c) else {
                        unreachable!()
                    };
                    for (j, s) in opts.iter().enumerate() {
                        let a = layout.option(j, opts.len());
                        let on = s == &current;
                        if on {
                            u.c.fill(inset(a, 3.), 6., rgb(WHITE))
                        }
                        let name = ControlLayout::option_name(s);
                        u.centered(inset(a, 3.), &name, 12, on, if on { INK } else { SOFT });
                        if let Some(hit) = layout.visible_option(j, opts.len()) {
                            u.hit(hit, target(Target::Option(i, j)));
                        }
                    }
                    ring(u, field);
                }
                Field::Toggle(_) => {
                    let on = matches!(forms.value(c), Some(Answer::Toggle(true)));
                    u.c.paragraph(
                        rect(b.x0 + 4., b.y0, b.width() - 55., b.height()),
                        &c.label,
                        13,
                        true,
                        rgb(INK),
                        false,
                    );
                    u.c.fill(
                        rect(b.x1 - 43., b.center().y - 10., 38., 20.),
                        10.,
                        rgb(if on { 0x7165b7 } else { 0xc4c8db }),
                    );
                    u.c.dot(
                        Point::new(b.x1 - if on { 15. } else { 33. }, b.center().y),
                        8.,
                        rgb(WHITE),
                    );
                    u.hit(layout.visible, action);
                    ring(u, b)
                }
            }
        }
    }
}
