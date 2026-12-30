//! The simulated desktop. A native client only receives its rectangle and
//! an optional global Ask target. The host owns placement, focus and status.
use crate::HitMap;
use crate::chrome::{self, CAL, CORAL, ClientArea, FOLDER, FrameStyle, INK, Ui, WHITE};
use accesskit::NodeId;
use folio_ui::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppId {
    Calendar,
    Files,
}

pub trait Client: App {
    const ID: AppId;
    fn paint_client(&mut self, canvas: &mut Canvas, area: ClientArea);
    fn assistant_active(&self) -> bool;
    fn bind_ask(&mut self, id: NodeId, bounds: Rect);
}

/// In a single-client study, the outer surface also hosts modal overlays.
pub fn draw_preview(client: &mut impl Client, c: &mut Canvas, w: f64, h: f64) {
    let screen = rect(0., 0., w, h);
    let narrow = w < 700.;
    let dock_h = if narrow { 68. } else { 94. };
    let gap = if narrow {
        8.
    } else if w < 1050. {
        22.
    } else {
        (w * 0.095).min(170.)
    };
    let vgap = if h < 620. {
        10.
    } else {
        ((h - dock_h) * 0.08).clamp(10., 88.)
    };
    let window = Rect::new(gap, vgap, w - gap, h - dock_h - vgap);
    c.begin_frame();
    chrome::backdrop(c, screen);
    foreground(client, c, window, screen, &mut HitMap::default(), false);
}

pub fn draw_window(
    client: &mut impl Client,
    c: &mut Canvas,
    w: f64,
    h: f64,
    decorations: Decorations,
) {
    let bounds = rect(0., 0., w, h);
    c.begin_frame();
    let frame = match decorations {
        Decorations::Client => FrameStyle::Client,
        Decorations::System => FrameStyle::System,
    };
    client.paint_client(
        c,
        ClientArea {
            bounds,
            overlays: bounds,
            frame,
        },
    );
}

fn shadow(c: &mut Canvas, window: Rect) {
    c.shadow(window + Vec2::new(0., 15.), 16., 20., rgba(0x372450, 65));
    c.shadow(window + Vec2::new(0., 6.), 16., 7., rgba(0x372450, 35));
}

fn foreground<C: Client>(
    client: &mut C,
    c: &mut Canvas,
    bounds: Rect,
    screen: Rect,
    hits: &mut HitMap<AppId>,
    switching: bool,
) {
    shadow(c, bounds);
    let ask = dock(
        &mut Ui { c, hits },
        screen,
        client.assistant_active(),
        C::ID,
        switching,
    );
    client.paint_client(
        c,
        ClientArea {
            bounds,
            overlays: screen,
            frame: FrameStyle::Floating,
        },
    );
    if c.access.has_dialog() {
        hits.clear();
    } else {
        client.bind_ask(ask.0, ask.1);
    }
}

fn dock(
    u: &mut Ui<AppId>,
    s: Rect,
    active: bool,
    current: AppId,
    switching: bool,
) -> (NodeId, Rect) {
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
    let ask_id = u.c.access.button("Ask Folio", ask);
    let end = if small { r.x1 - 83. } else { r.x1 - 257. };
    for xx in [ask.x1, end] {
        u.c.fill(rect(xx, y - 12., 1., 24.), 0., rgba(INK, 65))
    }
    let icons = [
        (FOLDER, Some((AppId::Files, "Show Files"))),
        (
            "M22 12A10 10 0 1 0 2 12A10 10 0 1 0 22 12M2 12H22M12 2Q3 12 12 22Q21 12 12 2",
            None,
        ),
        ("M4 3H20V16L15 21H4ZM15 21V16H20M8 8H16M8 12H12", None),
        (CAL, Some((AppId::Calendar, "Show Calendar"))),
        ("M4 5L11 12L4 19M13 19H21", None),
    ];
    for (i, (path, app)) in icons.into_iter().enumerate() {
        let px = ask.x1 + (end - ask.x1) * (i + 1) as f64 / 6.;
        u.c.icon(
            path,
            Point::new(px, y),
            if small { 15. } else { 22. },
            rgb(INK),
        );
        let Some((id, label)) = app else { continue };
        if switching {
            let size = if small { 24. } else { 44. };
            u.button(rect(px - size / 2., r.y0, size, r.height()), label, id);
        }
        if id == current {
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
    (ask_id, ask)
}
