use super::*;
use crate::sheet::Layout;
pub(super) fn header(u: &mut Ui, frame: &Frame, d: &Calendar, layout: &Layout) {
    let r = frame.toolbar;
    let y = r.center().y;
    let compact = frame.compact;
    let mut x = r.x0;
    let mut right = r.x1;
    let step = if compact { 30. } else { 38. };
    let label = if !frame.show_title && r.width() < 488. {
        92.
    } else {
        134.
    };
    u.icon(
        "Previous period",
        rect(x, y - 18., step, 36.),
        BACK,
        18.,
        WHITE,
        Action::Go(-1),
    );
    x += step;
    let date = d
        .date
        .strftime(if !frame.show_title && r.width() < 488. {
            "%b %Y"
        } else {
            "%B %Y"
        })
        .to_string();
    u.centered(
        rect(x, y - 18., label, 36.),
        &date,
        if compact { 16 } else { 19 },
        true,
        WHITE,
    );
    x += label;
    u.icon(
        "Next period",
        rect(x, y - 18., step, 36.),
        NEXT,
        18.,
        WHITE,
        Action::Go(1),
    );
    x += step;
    for tool in layout.tools.iter().rev() {
        match tool {
            Tool::Today => {
                if right - x > 56. {
                    let b = rect(x, y - 17., 56., 34.);
                    u.centered(b, "Today", 14, false, WHITE);
                    u.button(b, "Today", Action::Today)
                }
            }
            Tool::Search => {
                right -= step;
                let b = rect(right, y - 17., step, 34.);
                if !d.query.is_empty() {
                    u.c.fill(b, 10., rgba(WHITE, 60))
                }
                u.icon("Search events", b, SEARCH, 19., WHITE, Action::Search);
            }
            Tool::NewEvent => {
                let size = if !frame.show_title && r.width() < 453. {
                    30.
                } else {
                    82.
                };
                right -= size + 5.;
                let b = rect(right, y - 15., size, 30.);
                u.c.border(b, 10., 1., rgba(WHITE, 205));
                u.centered(b, if size < 50. { "+" } else { "+ Event" }, 14, true, WHITE);
                u.button(
                    b,
                    "New event",
                    Action::New(Slot {
                        date: d.date,
                        hour: 9,
                        duration: 1,
                    }),
                )
            }
        }
    }
}
pub(super) fn nav(u: &mut Ui, r: Rect, d: &Calendar, views: &[View], compact: bool, focus: bool) {
    // Reserve the footer and full-size filters first. Short desktop windows
    // give up the gap above the heading, then tighten the view rows.
    let footer = if compact {
        rect(r.x1 - 36., r.y0, 36., 34.)
    } else {
        rect(r.x0, r.y1 - 38., r.width() - 15., 36.)
    };
    let count = views.len() as f64;
    let filter_height = 34.;
    let filters_y =
        (r.y0 + count * 40. + 56.).min(footer.y0 - 4. - filter_height * Group::ALL.len() as f64);
    let step = ((filters_y - r.y0 - 36.) / count).min(40.);
    for (i, &v) in views.iter().enumerate() {
        let b = if compact {
            rect(r.x0 + i as f64 * 60., r.y0, 59., 34.)
        } else {
            rect(r.x0, r.y0 + step * i as f64, r.width() - 14., step.min(36.))
        };
        if d.view == v {
            u.c.fill(b, 9., rgba(WHITE, 44))
        }
        if compact {
            u.centered(b, v.name(), 13, false, WHITE)
        } else {
            u.c.icon(
                match v {
                    View::Day => CAL,
                    View::Week => "M3 4H21V20H3ZM9 4V20M15 4V20",
                    View::Month => "M3 4H21V20H3ZM3 10H21M3 15H21M9 10V20M15 10V20",
                },
                Point::new(b.x0 + 20., b.center().y),
                18.,
                rgb(WHITE),
            );
            u.text(
                rect(b.x0 + 42., b.y0, 85., b.height()),
                v.name(),
                15,
                false,
                WHITE,
            );
        }
        u.button(b, v.name(), Action::View(v));
    }
    if !compact {
        u.text(
            rect(r.x0 + 10., filters_y - 33., 100., 26.),
            "Calendars",
            14,
            true,
            WHITE,
        );
    }
    for (i, g) in Group::ALL.into_iter().enumerate() {
        let b = if compact {
            rect(r.x1 - 136. + i as f64 * 32., r.y0, 32., filter_height)
        } else {
            rect(
                r.x0,
                filters_y + filter_height * i as f64,
                r.width() - 15.,
                filter_height,
            )
        };
        let ck = rect(
            b.x0 + if compact { 6. } else { 11. },
            b.center().y - 8.,
            16.,
            16.,
        );
        if d.visible[i] {
            u.c.fill(ck, 4., rgb(color(g)));
            u.c.icon(CHECK, ck.center(), 16., rgb(WHITE))
        } else {
            u.c.border(ck, 4., 1.5, rgb(WHITE))
        }
        if !compact {
            u.text(
                rect(b.x0 + 41., b.y0, 94., b.height()),
                g.name(),
                14,
                false,
                WHITE,
            );
        }
        let id = u.c.access.toggle(g.name(), b, d.visible[i]);
        u.hits.bind(id, b, Action::Filter(g));
    }
    let b = footer;
    if focus {
        u.c.fill(b, 9., rgba(WHITE, 42))
    }
    u.c.icon(SPARK, Point::new(b.x0 + 18., b.center().y), 18., rgb(WHITE));
    if !compact {
        u.text(
            rect(b.x0 + 37., b.y0, b.width() - 38., 36.),
            "Focus time",
            14,
            false,
            WHITE,
        )
    }
    u.button(b, "Focus time", Action::Focus)
}
