//! The simulated desktop. A native client only receives its rectangle and
//! an optional global Ask target. The host owns placement, focus and status.
use crate::chrome::{self, CAL, CORAL, ClientArea, FOLDER, FrameStyle, INK, Ui, WHITE};
use crate::{AppId, Client, HitMap};
use accesskit::NodeId;
use folio_ui::*;

/// Start a single shared scene, even when several clients are visible.
pub fn begin_desktop(c: &mut Canvas, screen: Rect) {
    c.begin_frame();
    chrome::backdrop(c, screen);
}

/// The inactive client contributes only pixels. In particular it cannot take
/// IME focus, erase a foreground dialog, or publish accessible actions.
pub fn background(client: &mut impl Client, c: &mut Canvas, bounds: Rect) {
    shadow(c, bounds);
    c.decorative(|c| {
        client.paint_client(
            c,
            ClientArea {
                bounds,
                overlays: bounds,
                frame: FrameStyle::Floating,
            },
        );
    });
    c.fill(bounds, 16., rgba(0x777bc6, 35));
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
    begin_desktop(c, screen);
    foreground(client, c, window, screen, Dock::Study);
}

fn shadow(c: &mut Canvas, window: Rect) {
    c.shadow(window + Vec2::new(0., 15.), 16., 20., rgba(0x372450, 65));
    c.shadow(window + Vec2::new(0., 6.), 16., 7., rgba(0x372450, 35));
}

pub enum Dock<'a> {
    /// The original illustrative icons for single-client previews.
    Study,
    Running {
        apps: &'a [AppId],
        switches: &'a mut HitMap<AppId>,
    },
}

/// Only the foreground client gets the global Ask target.
pub fn foreground<C: Client>(
    client: &mut C,
    c: &mut Canvas,
    bounds: Rect,
    screen: Rect,
    tasks: Dock<'_>,
) {
    let mut empty = HitMap::default();
    let (running, hits) = match tasks {
        Dock::Study => (None, &mut empty),
        Dock::Running { apps, switches } => (Some(apps), switches),
    };
    hits.clear();
    shadow(c, bounds);
    let ask = dock(
        &mut Ui { c, hits },
        screen,
        client.assistant_active(),
        C::ID,
        running,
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
    running: Option<&[AppId]>,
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
    let files = (FOLDER, Some((AppId::Files, "Show Files")));
    let calendar = (CAL, Some((AppId::Calendar, "Show Calendar")));
    let study = [
        files,
        (
            "M22 12A10 10 0 1 0 2 12A10 10 0 1 0 22 12M2 12H22M12 2Q3 12 12 22Q21 12 12 2",
            None,
        ),
        ("M4 3H20V16L15 21H4ZM15 21V16H20M8 8H16M8 12H12", None),
        calendar,
        ("M4 5L11 12L4 19M13 19H21", None),
    ];
    let count = running.map_or(study.len(), <[AppId]>::len);
    for i in 0..count {
        let (path, app) = match running {
            Some(apps) => match apps[i] {
                AppId::Files => files,
                AppId::Calendar => calendar,
            },
            None => study[i],
        };
        let px = ask.x1 + (end - ask.x1) * (i + 1) as f64 / (count + 1) as f64;
        u.c.icon(
            path,
            Point::new(px, y),
            if small { 15. } else { 22. },
            rgb(INK),
        );
        let Some((id, label)) = app else { continue };
        if running.is_some() {
            let size = if small { 40. } else { 58. };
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
