mod flow;
mod layout;
use folio_ui::*;
pub use layout::PanelLayout;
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
    pub hits: &'a mut crate::HitMap<A>,
}
impl<A> Ui<'_, A> {
    pub fn begin_dialog(&mut self, label: &str, bounds: Rect) {
        self.hits.clear();
        self.c.begin_dialog(label, bounds);
    }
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
        self.item_button(r, label, a, None);
    }
    fn item_button(
        &mut self,
        r: Rect,
        label: &str,
        action: A,
        list: Option<&crate::widgets::Identity>,
    ) {
        let id = if let Some(crate::ItemId(generation, item)) = self.hits.item(&action) {
            let key = match list {
                Some(k) => format!("list/{}/{}/{generation}/{item}", k.owner, k.id),
                None => format!("main/{generation}/{item}"),
            };
            self.c.access.item_button(key, label, r)
        } else {
            self.c.access.button(label, r)
        };
        self.hits.bind(id, r, action);
    }
    pub fn icon(&mut self, label: &str, r: Rect, path: &str, size: f64, col: u32, a: A) {
        self.c.icon(path, r.center(), size, rgb(col));
        self.button(r, label, a);
    }
    pub fn chip(&mut self, r: Rect, s: &str, primary: bool, a: A) {
        let id = self.c.access.button(s, r);
        self.paint_chip(r, s, primary, id, a);
    }
    pub fn choices<const N: usize>(&mut self, label: &str, choices: [(Rect, &str, bool, A); N]) {
        let ids = self.c.access.radio_group(
            label,
            &choices.each_ref().map(|&(r, s, active, _)| (r, s, active)),
        );
        for ((r, s, active, action), id) in choices.into_iter().zip(ids) {
            self.paint_chip(r, s, active, id, action);
        }
    }
    fn paint_chip(&mut self, r: Rect, s: &str, primary: bool, id: accesskit::NodeId, a: A) {
        self.chip_background(r, primary);
        self.centered(r, s, 13, true, if primary { WHITE } else { INK });
        self.hits.bind(id, r, a);
    }
    fn chip_background(&mut self, r: Rect, primary: bool) {
        self.c
            .fill(r, 9., rgb(if primary { INK } else { 0xf0f1f8 }));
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
        let extent = match (stacked, panel.is_flow()) {
            // Reserve space for the host's search strip, one row and footer.
            (true, true) => (paper.height() * 0.57).min(410.).min(paper.height() - 138.),
            (false, true) => (paper.width() * 0.38).clamp(272., 355.),
            (true, false) => (paper.height() * 0.35).clamp(124., 182.),
            (false, false) => (paper.width() * 0.27).clamp(195., 255.),
        };
        let parts = split(paper, stacked, &[None, Some(extent)]);
        (parts[0], Some((parts[1], stacked)))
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
    u.button(ask, "Ask Folio", ask_action);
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
        Self::from_rows(items.len(), icon, items.take(limit).map(make_row))
    }
    /// A host that has already selected a prefix can supply the full metric
    /// count without allocating or formatting all the remaining rows.
    pub fn from_rows(
        count: usize,
        icon: &'static str,
        rows: impl Iterator<Item = (String, String, A)>,
    ) -> Self {
        Self {
            count,
            rows: rows.collect(),
            icon,
        }
    }
}
pub struct PanelControls<'a, A> {
    pub compact: Option<(bool, A)>,
    pub dismiss: A,
    pub turn: fn(i32) -> A,
    pub forms: &'a mut crate::FormState,
    pub layout: &'a mut PanelLayout,
    pub target: fn(crate::Target) -> A,
}
pub fn panel<A: Copy, F: Copy + Eq, I: Copy>(
    u: &mut Ui<A>,
    r: Rect,
    stacked: bool,
    panel: &crate::Panel<F, I>,
    state: PanelControls<A>,
    resolve: impl FnMut(F, usize) -> FeedData<A>,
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
    let mode = if panel.is_flow() {
        layout::Mode::Scroll
    } else if stacked {
        layout::Mode::CompactPages
    } else {
        layout::Mode::Pages
    };
    flow::draw(
        u,
        Rect::new(r.x0, r.y0 + hi, r.x1, r.y1),
        mode,
        panel,
        state,
        resolve,
    );
}

pub fn assistant<A: Copy>(
    u: &mut Ui<A>,
    screen: Rect,
    layers: &str,
    options: &[(&str, A)],
    cancel: A,
) {
    let w = (screen.width() - 32.).min(430.);
    let x = (screen.center().x - 350.).max(16.);
    let extra = (options.len() as f64 - 3.) * 44.;
    let y = screen.y1 - 342. - extra;
    let b = rect(x, y, w, 258. + extra);
    u.begin_dialog("Ask Folio", b);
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
        u.button(r, label, a)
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

/// A late destructive reply must not take keyboard or IME focus.
pub fn review_banner<A>(u: &mut Ui<A>, screen: Rect, open: A) {
    let area = rect(screen.center().x - 121., 8., 242., 36.);
    u.c.access.status("Panel change ready for review", area);
    u.chip(area, "Review proposed panel change", true, open);
}

/// Describe the validated operation using host text. The model cannot
/// supply the confirmation labels or approve a destructive change.
pub fn review<A: Copy, S: crate::Schema>(
    u: &mut Ui<A>,
    screen: Rect,
    ui: &crate::Interface<S>,
    keep: A,
    accept: A,
) {
    let Some(offer) = &ui.offer else { return };
    let next = offer.transition.next.layout.panel.as_ref();
    let (title, detail, confirm) = match next {
        Some(panel) => {
            let detail = match panel.forms.as_slice() {
                [] => "The new panel has no forms.".into(),
                [form] => format!("New form action · {}", form.name),
                forms => format!("The new panel has {} forms.", forms.len()),
            };
            ("Replace this panel?", detail, "Discard draft and replace")
        }
        None => (
            "Close this panel?",
            "Folio proposed closing this panel.".into(),
            "Discard draft and close",
        ),
    };
    let w = (screen.width() - 32.).min(370.);
    let area = rect(
        screen.center().x - w / 2.,
        screen.center().y - 109.,
        w,
        218.,
    );
    u.begin_dialog(title, area);
    u.hit(screen, keep);
    u.c.fill(screen, 0., rgba(INK, 64));
    u.c.shadow(area + Vec2::new(0., 6.), 18., 16., rgba(INK, 48));
    u.c.fill(area, 16., rgb(WHITE));
    let row = |top, height| rect(area.x0 + 18., area.y0 + top, w - 36., height);
    u.text(row(12., 30.), title, 18, true, INK);
    let summary = row(43., 24.);
    u.c.access.label(&detail, summary);
    u.text(summary, &detail, 13, false, SOFT);
    let warning = row(66., 24.);
    let message = "Your current draft would be lost.";
    u.c.access.label(message, warning);
    u.text(warning, message, 13, false, INK);
    u.chip(row(104., 44.), "Keep editing", true, keep);
    u.chip(row(156., 44.), confirm, false, accept);
}
