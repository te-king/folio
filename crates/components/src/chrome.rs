mod flow;
use folio_ui::*;
pub const INK: u32 = 0x202644;
pub const SOFT: u32 = 0x606883;
pub const LINE: u32 = 0xe3e6f1;
pub const WHITE: u32 = 0xffffff;
pub const CORAL: u32 = 0xff7466;
pub const BACK: &str = "M15 5 L8 12 L15 19";
pub const NEXT: &str = "M9 5 L16 12 L9 19";
pub const CLOSE: &str = "M5 5 L19 19 M5 19 L19 5";
pub const CAL: &str = "M5 5H19Q22 5 22 8V19Q22 22 19 22H5Q2 22 2 19V8Q2 5 5 5M2 10H22M7 2V7M17 2V7";

pub const FOLDER: &str = "M2 5H9L12 8H22V20H2ZM2 11H22";
pub const SEARCH: &str = "M17 17L22 22 M19 10.5 A8 8 0 1 1 3 10.5 A8 8 0 1 1 19 10.5";
pub const SPARK: &str = "M12 2Q13 11 22 12Q13 13 12 22Q11 13 2 12Q11 11 12 2Z";
pub fn inset(r: Rect, n: f64) -> Rect {
    r.inflate(-n, -n)
}

pub struct Ui<'a, A> {
    pub c: &'a mut Canvas,
    pub hits: &'a mut Vec<(Rect, A)>,
}
impl<A> Ui<'_, A> {
    pub fn hit(&mut self, r: Rect, a: A) {
        self.hits.push((r, a))
    }
    pub fn text(&mut self, r: Rect, s: &str, pt: u16, bold: bool, col: u32) {
        self.c.text(r, s, pt, bold, rgb(col), false)
    }
    pub fn centered(&mut self, r: Rect, s: &str, pt: u16, bold: bool, col: u32) {
        self.c.text(r, s, pt, bold, rgb(col), true)
    }
    pub fn button(&mut self, r: Rect, label: &str, a: A) {
        self.c.access.button(label, r);
        self.hit(r, a);
    }
    pub fn icon(&mut self, label: &str, r: Rect, path: &str, size: f64, col: u32, a: A) {
        self.c.access.button(label, r);
        self.c.icon(path, r.center(), size, rgb(col));
        self.hit(r, a)
    }
    pub fn chip(&mut self, r: Rect, s: &str, primary: bool, a: A) {
        self.c.access.button(s, r);
        self.draw_chip(r, s, primary, a);
    }
    fn draw_chip(&mut self, r: Rect, s: &str, primary: bool, a: A) {
        self.c
            .fill(r, 9., rgb(if primary { INK } else { 0xf0f1f8 }));
        self.centered(r, s, 13, true, if primary { WHITE } else { INK });
        self.hit(r, a);
    }
}

#[derive(Clone, Copy)]
pub enum WindowAction {
    Drag,
    Close,
    Maximize,
    Minimize,
}
impl WindowAction {
    pub fn command(self) -> Command {
        match self {
            Self::Drag => Command::Drag,
            Self::Close => Command::Close,
            Self::Maximize => Command::Maximize,
            Self::Minimize => Command::Minimize,
        }
    }
}

/// App content is confined to the slot between the title and window controls.
pub struct Frame {
    pub screen: Rect,
    pub toolbar: Rect,
    pub sidebar: Rect,
    pub paper: Rect,
    pub mobile: bool,
    pub show_title: bool,
}
pub struct Chrome<'a, A> {
    pub title: &'a str,
    pub icon: &'a str,
    pub desktop: bool,
    pub assistant_active: bool,
    pub ask: A,
    pub window: fn(WindowAction) -> A,
}
impl Frame {
    pub fn paint<A>(u: &mut Ui<A>, w: f64, h: f64, chrome: Chrome<A>) -> Self {
        u.hits.clear();
        u.c.begin_frame();
        let desktop = chrome.desktop;
        let screen = rect(0., 0., w, h);

        let mobile = w < 700.;
        let dock_h = if desktop {
            if mobile { 68. } else { 94. }
        } else {
            0.
        };
        let gap = if !desktop {
            0.
        } else if mobile {
            8.
        } else if w < 1050. {
            22.
        } else {
            (w * 0.095).min(170.)
        };
        let vgap = if desktop && h < 620. {
            10.
        } else if desktop {
            ((h - dock_h) * 0.08).clamp(10., 88.)
        } else {
            0.
        };
        let window = Rect::new(gap, vgap, w - gap, h - dock_h - vgap);
        background(u, screen, window, desktop);

        if desktop {
            dock(u, screen, chrome.assistant_active, chrome.icon, chrome.ask)
        }
        let pad = if mobile { 8. } else { 16. };
        let top = if mobile { 54. } else { 70. };
        let parts = split(window, true, &[Some(top), None]);
        let sidebar = if mobile {
            48.
        } else {
            (window.width() * 0.185).clamp(148., 205.)
        };
        let body = Rect::new(
            window.x0 + pad,
            parts[1].y0,
            window.x1 - pad,
            window.y1 - pad,
        );
        let boxes = split(body, mobile, &[Some(sidebar), None]);
        let paper = boxes[1];

        let r = parts[0];
        let y = r.center().y;
        u.hit(r, (chrome.window)(WindowAction::Drag));
        let show_title = r.width() > 795.;
        let mut x = r.x0 + if mobile { 6. } else { 16. };
        if show_title {
            u.c.icon(chrome.icon, Point::new(x + 12., y), 22., rgb(WHITE));
            u.text(
                rect(x + 33., y - 18., 124., 36.),
                chrome.title,
                18,
                true,
                WHITE,
            );
            x += (r.width() * 0.185).clamp(148., 205.);
        }
        let mut right = r.x1 - if mobile { 6. } else { 14. };
        if !mobile {
            for (path, a) in [
                (CLOSE, WindowAction::Close),
                ("M4 4H20V20H4Z", WindowAction::Maximize),
                ("M4 12H20", WindowAction::Minimize),
            ] {
                right -= 38.;
                u.icon(
                    match a {
                        WindowAction::Close => "Close window",
                        WindowAction::Maximize => "Maximize window",
                        WindowAction::Minimize => "Minimize window",
                        WindowAction::Drag => unreachable!(),
                    },
                    rect(right, y - 17., 38., 34.),
                    path,
                    17.,
                    WHITE,
                    (chrome.window)(a),
                )
            }
            right -= 10.;
            u.c.fill(rect(right, y - 11., 1., 22.), 0., rgba(WHITE, 110));
            right -= 10.;
        } else if !desktop {
            right -= 28.;
            u.icon(
                "Close window",
                rect(right, y - 18., 28., 36.),
                CLOSE,
                17.,
                WHITE,
                (chrome.window)(WindowAction::Close),
            )
        }

        Self {
            screen,
            sidebar: boxes[0],
            paper,
            toolbar: Rect::new(x, r.y0, right, r.y1),
            mobile,
            show_title,
        }
    }
    /// Draw the paper and return the main and optional auxiliary regions.
    pub fn workspace<A, F: Copy, I: Copy>(
        &self,
        u: &mut Ui<A>,
        panel: Option<&crate::Panel<F, I>>,
    ) -> (Rect, Option<(Rect, bool)>) {
        let paper = self.paper;
        u.c.shadow(paper + Vec2::new(0., 4.), 13., 8., rgba(0x342854, 30));
        u.c.fill(paper, 13., rgb(WHITE));
        u.c.clip(paper, 13.);
        let stacked = paper.width() < 665.;

        let Some(panel) = panel else {
            return (paper, None);
        };
        let (grid, pane) = if panel.is_flow() {
            let extent = if stacked {
                // Reserve space for the host's search strip, one row and footer.
                (paper.height() * 0.57).min(410.).min(paper.height() - 138.)
            } else {
                (paper.width() * 0.38).clamp(272., 355.)
            };
            let parts = split(paper, stacked, &[None, Some(extent)]);
            (parts[0], parts[1])
        } else if stacked {
            let parts = split(
                paper,
                true,
                &[None, Some((paper.height() * 0.35).clamp(124., 182.))],
            );
            (parts[0], parts[1])
        } else {
            let parts = split(
                paper,
                false,
                &[None, Some((paper.width() * 0.27).clamp(195., 255.))],
            );
            (parts[0], parts[1])
        };

        (grid, Some((pane, stacked)))
    }
}
fn background<A>(u: &mut Ui<A>, screen: Rect, window: Rect, desktop: bool) {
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

fn dock<A>(u: &mut Ui<A>, s: Rect, active: bool, icon: &str, ask_action: A) {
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
    u.c.access.button("Ask Folio", ask);
    u.hit(ask, ask_action);
    let end = if small { r.x1 - 83. } else { r.x1 - 257. };
    for xx in [ask.x1, end] {
        u.c.fill(rect(xx, y - 12., 1., 24.), 0., rgba(INK, 65))
    }
    let icons = [
        FOLDER,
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
        if *path == icon {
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

/// A feed can have many items. Count all of them, but format only rows
/// requested by the visible list. Each action stays in the host's type.
pub struct FeedData<A> {
    count: usize,
    rows: Vec<(String, String, A)>,
    icon: &'static str,
}
impl<A> FeedData<A> {
    pub fn new<T>(
        items: impl ExactSizeIterator<Item = T>,
        limit: usize,
        icon: &'static str,
        make_row: impl FnMut(T) -> (String, String, A),
    ) -> Self {
        Self {
            count: items.len(),
            rows: items.take(limit).map(make_row).collect(),
            icon,
        }
    }
}
pub struct PanelControls<'a, A> {
    pub compact: Option<(bool, A)>,
    pub dismiss: A,
    pub page: &'a mut usize,
    pub turn: fn(i32) -> A,
    pub forms: &'a mut crate::FormState,
    pub target: fn(crate::Target) -> A,
}
pub fn panel<A: Copy, F: Copy + Eq, I: Copy>(
    u: &mut Ui<A>,
    r: Rect,
    stacked: bool,
    panel: &crate::Panel<F, I>,
    state: PanelControls<A>,
    mut resolve: impl FnMut(F, usize) -> FeedData<A>,
) {
    u.c.fill(r, 0., rgb(0xf8f9fd));
    u.c.border(r, 0., 1., rgb(LINE));
    let left = r.x0 + 12.;
    let hi = if stacked { 35. } else { 54. };
    u.text(
        rect(left, r.y0, r.width() - 85., hi),
        &panel.title,
        if stacked { 14 } else { 17 },
        true,
        INK,
    );
    u.c.access
        .label(&panel.title, rect(left, r.y0, r.width() - 85., hi));

    if let Some((compact, toggle)) = state.compact {
        u.icon(
            if compact {
                "Expand panel"
            } else {
                "Compact panel"
            },
            rect(r.x1 - 74., r.y0, 35., hi),
            if compact {
                "M9 3H4V8M15 3H20V8M9 21H4V16M15 21H20V16"
            } else {
                "M4 8H9V3M20 8H15V3M4 16H9V21M20 16H15V21"
            },
            17.,
            SOFT,
            toggle,
        );
    }
    u.icon(
        "Dismiss panel",
        rect(r.x1 - 38., r.y0, 34., hi),
        CLOSE,
        16.,
        SOFT,
        state.dismiss,
    );
    if panel.is_flow() {
        return flow::draw(
            u,
            Rect::new(r.x0, r.y0 + hi, r.x1, r.y1),
            panel,
            state,
            resolve,
        );
    }
    let list = panel
        .list()
        .map(|(limit, feed)| (feed, resolve(feed, limit)));
    let metric = panel.metric().map(|(_, feed)| match &list {
        Some((f, data)) if *f == feed => data.count,
        _ => resolve(feed, 0).count,
    });
    let (row_icon, rows) = list
        .map(|(_, data)| (data.icon, data.rows))
        .unwrap_or_default();
    let mut y = r.y0 + hi;
    if let (Some((label, _)), Some(count)) = (panel.metric(), metric) {
        let label = if count == 1 {
            panel.singular().unwrap_or(label)
        } else {
            label
        };
        let h = if stacked { 22. } else { 48. };
        u.c.fill(rect(left, y, r.width() - 24., h), 7., rgb(0xdff3ec));
        u.text(
            rect(left + 9., y, r.width() - 42., h),
            &format!("{}  {}", count, label),
            if stacked { 12 } else { 14 },
            true,
            0x245c51,
        );
        y += h + 4.;
    }
    let space = r.y1 - y;
    let line = if stacked { 30. } else { 55. };
    let paged = space < line * rows.len() as f64;
    let capacity = ((space - if paged { 23. } else { 0. }) / line)
        .floor()
        .max(1.) as usize;
    let last = rows.len().saturating_sub(1) / capacity;
    let page = (*state.page).min(last);
    *state.page = page;
    if paged {
        u.icon(
            "Previous page",
            rect(r.x1 - 70., y, 30., 21.),
            BACK,
            15.,
            INK,
            (state.turn)(-1),
        );
        if page < last {
            u.icon(
                "Next page",
                rect(r.x1 - 39., y, 30., 21.),
                NEXT,
                15.,
                INK,
                (state.turn)(1),
            )
        }
        u.text(
            rect(left, y, 88., 21.),
            &format!("{} / {}", page + 1, last + 1),
            12,
            false,
            SOFT,
        );
        y += 22.;
    }
    if rows.is_empty() && panel.list().is_some() {
        u.text(
            rect(left, y, r.width() - 20., 30.),
            "No matches",
            13,
            false,
            SOFT,
        )
    }
    for (title, detail, action) in rows.iter().skip(page * capacity).take(capacity) {
        let b = rect(left, y, r.width() - 24., line.min(r.y1 - y));

        if stacked || b.height() < 40. {
            u.text(
                rect(left, y, b.width() - 24., b.height()),
                &format!("{title}    {detail}"),
                12,
                true,
                INK,
            )
        } else {
            u.text(
                rect(left, y + 5., b.width() - 18., 21.),
                title,
                13,
                true,
                INK,
            );
            u.text(
                rect(left, y + 26., b.width() - 18., 19.),
                detail,
                12,
                false,
                SOFT,
            )
        }
        u.c.icon(
            row_icon,
            Point::new(b.x1 - 9., b.center().y),
            17.,
            rgb(0x378976),
        );
        u.c.fill(rect(left, b.y1 - 1., b.width(), 1.), 0., rgb(LINE));
        u.c.access.button(&format!("{title}, {detail}"), b);
        u.hit(b, *action);
        y += line;
    }
}

pub fn assistant<A: Copy>(
    u: &mut Ui<A>,
    screen: Rect,
    layers: &str,
    options: &[(&str, A)],
    cancel: A,
) {
    u.hits.clear();
    u.c.begin_modal();
    let w = (screen.width() - 32.).min(430.);
    let x = (screen.center().x - 350.).max(16.);
    let extra = (options.len() as f64 - 3.) * 44.;
    let y = screen.y1 - 342. - extra;
    let b = rect(x, y, w, 258. + extra);
    u.hit(screen, cancel);
    u.c.shadow(b + Vec2::new(0., 8.), 18., 18., rgba(INK, 65));
    u.c.fill(b, 18., rgba(0xf9f9ff, 251));
    u.c.border(b, 18., 1., rgb(WHITE));
    u.c.icon(SPARK, Point::new(x + 28., y + 28.), 22., rgb(CORAL));
    u.text(
        rect(x + 51., y + 8., w - 110., 40.),
        "Ask Folio",
        18,
        true,
        INK,
    );
    u.icon(
        "Close assistant",
        rect(b.x1 - 47., y + 9., 38., 38.),
        CLOSE,
        18.,
        SOFT,
        cancel,
    );
    u.text(
        rect(x + 20., y + 48., w - 40., 29.),
        "Local FIS actions",
        13,
        false,
        SOFT,
    );
    for (i, (label, a)) in options.iter().copied().enumerate() {
        let r = rect(x + 14., y + 81. + i as f64 * 44., w - 28., 38.);
        u.c.fill(r, 10., rgb(if i == 0 { 0xeae7fb } else { 0xffffff }));
        u.text(
            rect(r.x0 + 13., r.y0, r.width() - 40., 38.),
            label,
            14,
            true,
            INK,
        );
        u.c.icon(NEXT, Point::new(r.x1 - 19., r.center().y), 15., rgb(SOFT));
        u.c.access.button(label, r);
        u.hit(r, a)
    }
    u.text(
        rect(x + 19., y + 216. + extra, w - 38., 29.),
        &format!("Layers   {}", layers),
        12,
        false,
        SOFT,
    )
}

pub fn status<A>(u: &mut Ui<A>, screen: Rect, pending: bool, notice: &str) {
    let w = screen.width();
    if pending {
        let b = rect(w / 2. - 112., 10., 224., 33.);
        u.c.access.status("Waiting for local model", b);
        u.c.fill(b, 16., rgb(INK));
        u.centered(b, "Waiting for local model…", 13, true, WHITE)
    }
    if !notice.is_empty() {
        let banner = rect(w * 0.08, 10., w * 0.84, 40.);
        u.c.access.status(notice, banner);
        u.c.fill(banner, 10., rgb(0x8e354b));
        u.centered(inset(banner, 5.), notice, 14, true, WHITE)
    }
}
