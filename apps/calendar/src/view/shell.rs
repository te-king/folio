use super::*;
use crate::sheet::Layout;
pub(super) fn background(u: &mut Ui, screen: Rect, window: Rect, desktop: bool) {
    let w = screen.width();
    let h = screen.height();
    u.c.gradient(
        screen,
        0.,
        Point::ZERO,
        Point::new(w, h * 0.33),
        &[rgb(0xb07bc0), rgb(0x7580d6), rgb(0x4d9ad9)],
    );
    u.c.gradient(
        screen,
        0.,
        Point::new(w * 0.55, 0.),
        Point::new(w * 0.35, h),
        &[rgba(0xfbb2c1, 0), rgba(0xe490cd, 135), rgb(0xf0b5c6)],
    );
    u.c.gradient(
        screen,
        0.,
        Point::new(w * 0.3, h * 0.22),
        Point::new(w * 0.92, h),
        &[rgba(0xb6b6fa, 0), rgba(0xabbafa, 145), rgb(0xcaceff)],
    );
    let radius = if desktop { 16. } else { 0. };
    if desktop {
        u.c.shadow(window + Vec2::new(0., 15.), radius, 20., rgba(0x372450, 65));
        u.c.shadow(window + Vec2::new(0., 6.), radius, 7., rgba(0x372450, 35));
    }
    u.c.gradient(
        window,
        radius,
        window.origin(),
        Point::new(window.x1, window.y1),
        &[
            rgba(0x67528f, 128),
            rgba(0x4764ae, 125),
            rgba(0x7977bb, 135),
        ],
    );
    if desktop {
        u.c.border(window, radius, 1., rgba(WHITE, 205))
    }
}

pub(super) fn header(
    u: &mut Ui,
    r: Rect,
    d: &Calendar,
    layout: &Layout,
    mobile: bool,
    desktop: bool,
) {
    let y = r.center().y;
    u.hit(r, Action::Drag);
    let show_title = r.width() > 795.;
    let mut x = r.x0 + if mobile { 6. } else { 16. };
    if show_title {
        u.c.icon(CAL, Point::new(x + 12., y), 22., rgb(WHITE));
        u.text(
            rect(x + 33., y - 18., 124., 36.),
            &layout.title,
            18,
            true,
            WHITE,
        );
        x += (r.width() * 0.185).clamp(148., 205.);
    }
    let step = if mobile { 30. } else { 38. };
    let label = if r.width() < 500. { 92. } else { 134. };
    u.icon(
        rect(x, y - 18., step, 36.),
        BACK,
        18.,
        WHITE,
        Action::Go(-1),
    );
    x += step;
    let date = d
        .date
        .format(if r.width() < 500. { "%b %Y" } else { "%B %Y" })
        .to_string();
    u.centered(
        rect(x, y - 18., label, 36.),
        &date,
        if mobile { 16 } else { 19 },
        true,
        WHITE,
    );
    x += label;
    u.icon(rect(x, y - 18., step, 36.), NEXT, 18., WHITE, Action::Go(1));
    x += step;
    let mut right = r.x1 - if mobile { 6. } else { 14. };
    if !mobile {
        for (path, a) in [
            (CLOSE, Action::Close),
            ("M4 4H20V20H4Z", Action::Maximize),
            ("M4 12H20", Action::Minimize),
        ] {
            right -= 38.;
            u.icon(rect(right, y - 17., 38., 34.), path, 17., WHITE, a)
        }
        right -= 10.;
        u.c.fill(rect(right, y - 11., 1., 22.), 0., rgba(WHITE, 110));
        right -= 10.;
    } else if !desktop {
        right -= 28.;
        u.icon(
            rect(right, y - 18., 28., 36.),
            CLOSE,
            17.,
            WHITE,
            Action::Close,
        )
    }
    for tool in layout.tools.iter().rev() {
        match tool {
            Tool::Today => {
                if right - x > 56. {
                    let b = rect(x, y - 17., 56., 34.);
                    u.centered(b, "Today", 14, false, WHITE);
                    u.hit(b, Action::Today)
                }
            }
            Tool::Search => {
                right -= step;
                let b = rect(right, y - 17., step, 34.);
                if !d.query.is_empty() {
                    u.c.fill(b, 10., rgba(WHITE, 60))
                }
                u.icon(
                    b,
                    "M17 17L22 22 M19 10.5 A8 8 0 1 1 3 10.5 A8 8 0 1 1 19 10.5",
                    19.,
                    WHITE,
                    Action::Search,
                );
            }
            Tool::NewEvent => {
                let size = if r.width() < 465. { 30. } else { 82. };
                right -= size + 5.;
                let b = rect(right, y - 15., size, 30.);
                u.c.border(b, 10., 1., rgba(WHITE, 205));
                u.centered(b, if size < 50. { "+" } else { "+ Event" }, 14, true, WHITE);
                u.hit(
                    b,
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
pub(super) fn nav(u: &mut Ui, r: Rect, d: &Calendar, views: &[View], mobile: bool, focus: bool) {
    let mut y = r.y0;
    for (i, &v) in views.iter().enumerate() {
        let b = if mobile {
            rect(r.x0 + i as f64 * 60., y, 59., 34.)
        } else {
            rect(r.x0, y, r.width() - 14., 36.)
        };
        if d.view == v {
            u.c.fill(b, 9., rgba(WHITE, 44))
        }
        if mobile {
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
            u.text(rect(b.x0 + 42., y, 85., 36.), v.name(), 15, false, WHITE);
            y += 40.;
        }
        u.hit(b, Action::View(v));
    }
    if !mobile {
        y += 23.;
        u.text(rect(r.x0 + 10., y, 100., 26.), "Calendars", 14, true, WHITE);
        y += 33.
    }
    for (i, g) in Group::ALL.into_iter().enumerate() {
        let b = if mobile {
            rect(r.x1 - 136. + i as f64 * 32., y, 32., 34.)
        } else {
            rect(r.x0, y, r.width() - 15., 34.)
        };
        let ck = rect(
            b.x0 + if mobile { 6. } else { 11. },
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
        if !mobile {
            u.text(rect(b.x0 + 41., y, 94., 34.), g.name(), 14, false, WHITE);
            y += 34.
        }
        u.hit(b, Action::Filter(g));
    }
    let b = if mobile {
        rect(r.x1 - 36., r.y0, 36., 34.)
    } else {
        rect(r.x0, r.y1 - 38., r.width() - 15., 36.)
    };
    if focus {
        u.c.fill(b, 9., rgba(WHITE, 42))
    }
    u.c.icon(
        "M12 2Q13 11 22 12Q13 13 12 22Q11 13 2 12Q11 11 12 2Z",
        Point::new(b.x0 + 18., b.center().y),
        18.,
        rgb(WHITE),
    );
    if !mobile {
        u.text(
            rect(b.x0 + 37., b.y0, b.width() - 38., 36.),
            "Focus time",
            14,
            false,
            WHITE,
        )
    }
    u.hit(b, Action::Focus)
}
pub(super) fn dock(u: &mut Ui, s: Rect, active: bool) {
    let w = (s.width() - 22.).min(720.);
    let small = w < 610.;
    let r = rect(
        (s.width() - w) * 0.5,
        s.y1 - if small { 60. } else { 76. },
        w,
        if small { 48. } else { 58. },
    );
    let y = r.center().y;
    u.c.shadow(r + Vec2::new(0., 7.), 30., 10., rgba(0x584379, 52));
    u.c.fill(r, 30., rgba(0xf7f4ff, 181));
    u.c.border(r, 30., 1., rgba(WHITE, 220));
    let x = r.x0 + if small { 15. } else { 34. };
    let coral = rgb(CORAL);
    u.c.path(
        &[
            (x, y - 10.),
            (x + 10., y - 7.),
            (x + 14., y - 2.),
            (x + 19., y - 6.),
            (x + 25., y - 2.),
            (x + 20., y - 2.),
            (x + 15., y + 6.),
            (x + 5., y + 11.),
            (x + 9., y + 3.),
        ],
        0.,
        coral,
    );
    let ask = rect(r.x0, r.y0, if small { 116. } else { 185. }, r.height());
    u.text(
        rect(x + 32., r.y0, 76., r.height()),
        "Ask Folio",
        if small { 13 } else { 15 },
        true,
        INK,
    );
    if !small {
        u.c.icon(
            "M5 8L12 15L19 8",
            Point::new(ask.x1 - 33., y),
            17.,
            rgb(INK),
        )
    }
    u.hit(ask, Action::Ask);
    let end = if small { r.x1 - 83. } else { r.x1 - 257. };
    for xx in [ask.x1, end] {
        u.c.fill(rect(xx, y - 12., 1., 24.), 0., rgba(INK, 65))
    }
    let icons = [
        "M2 5H9L12 8H22V20H2ZM2 11H22",
        "M22 12A10 10 0 1 0 2 12A10 10 0 1 0 22 12M2 12H22M12 2Q3 12 12 22Q21 12 12 2",
        "M4 3H20V16L15 21H4ZM15 21V16H20M8 8H16M8 12H12",
        CAL,
        "M4 5L11 12L4 19M13 19H21",
    ];
    for (i, path) in icons.iter().enumerate() {
        let px = ask.x1 + (end - ask.x1) * (i + 1) as f64 / 6.;
        u.c.icon(
            path,
            Point::new(px, y),
            if small { 15. } else { 22. },
            rgb(INK),
        );
        if i == 3 {
            u.c.dot(Point::new(px, y + if small { 13. } else { 18. }), 3., coral)
        }
    }
    if active {
        u.c.dot(Point::new(x + 12., y + 16.), 2.5, coral)
    }
    if !small {
        for (i, path) in [
            "M2 8Q12 0 22 8M6 12Q12 7 18 12M9 16Q12 13 15 16M12 20V19",
            "M3 9H7L12 5V19L7 15H3ZM16 8Q20 12 16 16M19 5Q26 12 19 19",
            "M2 6H20V18H2ZM23 10V14M5 10H17M5 13H17",
        ]
        .iter()
        .enumerate()
        {
            u.c.icon(
                path,
                Point::new(end + 37. + 42. * i as f64, y),
                21.,
                rgb(INK),
            )
        }
    }
    u.centered(
        rect(
            end + if small { 0. } else { 138. },
            r.y0,
            if small { 78. } else { 100. },
            r.height(),
        ),
        "Wed 9:41",
        if small { 12 } else { 14 },
        true,
        INK,
    );
}
