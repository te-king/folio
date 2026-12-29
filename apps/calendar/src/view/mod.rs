use super::{Action, Calendar, CalendarApp, Group, Overlay, Slot, View};
use crate::sheet::{Feed, Panel, Tool};
use chrono::Datelike;
use folio_ui::*;
mod grid;
mod overlay;
mod shell;

const INK: u32 = 0x202644;
const SOFT: u32 = 0x606883;
const LINE: u32 = 0xe3e6f1;
const WHITE: u32 = 0xffffff;
const CORAL: u32 = 0xff7466;
const BACK: &str = "M15 5 L8 12 L15 19";
const NEXT: &str = "M9 5 L16 12 L9 19";
const CLOSE: &str = "M5 5 L19 19 M5 19 L19 5";
const CAL: &str = "M5 5H19Q22 5 22 8V19Q22 22 19 22H5Q2 22 2 19V8Q2 5 5 5M2 10H22M7 2V7M17 2V7";
const CHECK: &str = "M5 12 L10 17 L19 7";
fn color(g: Group) -> u32 {
    [0xff947e, 0xaa88fa, 0x71b9d9][g as usize]
}
fn inset(r: Rect, n: f64) -> Rect {
    r.inflate(-n, -n)
}

struct Ui<'a> {
    c: &'a mut Canvas,
    hits: &'a mut Vec<(Rect, Action)>,
}
impl Ui<'_> {
    fn hit(&mut self, r: Rect, a: Action) {
        self.hits.push((r, a))
    }
    fn text(&mut self, r: Rect, s: &str, pt: u16, bold: bool, col: u32) {
        self.c.text(r, s, pt, bold, rgb(col), false)
    }
    fn centered(&mut self, r: Rect, s: &str, pt: u16, bold: bool, col: u32) {
        self.c.text(r, s, pt, bold, rgb(col), true)
    }
    fn icon(&mut self, r: Rect, path: &str, size: f64, col: u32, a: Action) {
        self.c.icon(path, r.center(), size, rgb(col));
        self.hit(r, a)
    }
    fn chip(&mut self, r: Rect, s: &str, primary: bool, a: Action) {
        self.c
            .fill(r, 9., rgb(if primary { INK } else { 0xf0f1f8 }));
        self.centered(r, s, 13, true, if primary { WHITE } else { INK });
        self.hit(r, a);
    }
}
pub fn draw(app: &mut CalendarApp, c: &mut Canvas, w: f64, h: f64) {
    app.hits.clear();
    let mut u = Ui {
        c,
        hits: &mut app.hits,
    };
    let screen = rect(0., 0., w, h);
    let desktop = app.desktop;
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
    shell::background(&mut u, screen, window, desktop);
    let focus = app.ui.has("focus");

    if desktop {
        shell::dock(&mut u, screen, focus)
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
    let layout = &app.ui.layout;
    let data = &app.data;
    shell::header(&mut u, parts[0], data, layout, mobile, desktop);
    shell::nav(&mut u, boxes[0], data, &layout.views, mobile, focus);
    u.c.shadow(paper + Vec2::new(0., 4.), 13., 8., rgba(0x342854, 30));
    u.c.fill(paper, 13., rgb(WHITE));
    u.c.clip(paper, 13.);
    let stacked = paper.width() < 665.;
    let blocks = if layout.highlight || layout.panel.is_some() {
        data.gaps()
    } else {
        Vec::new()
    };
    let grid = if let Some(panel) = &layout.panel {
        let (grid, pane) = if stacked {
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
        overlay::panel(
            &mut u,
            pane,
            panel,
            &blocks,
            stacked,
            overlay::PanelState {
                page: &mut app.page,
                compact: app.ui.has("compact"),
                data,
            },
        );
        grid
    } else {
        paper
    };
    grid::paint(
        &mut u,
        grid,
        data,
        if layout.highlight { &blocks } else { &[] },
    );
    u.c.end_clip();
    if matches!(app.overlay, Overlay::Assistant) {
        overlay::assistant(
            &mut u,
            screen,
            &app.ui,
            app.model.is_some() && app.pending.is_none(),
        )
    } else if !matches!(app.overlay, Overlay::None) {
        overlay::modal(&mut u, screen, &app.overlay, data)
    }
    if app.pending.is_some() {
        let b = rect(w / 2. - 112., 10., 224., 33.);
        u.c.fill(b, 16., rgb(INK));
        u.centered(b, "Waiting for local model…", 13, true, WHITE)
    }
    if !app.notice.is_empty() {
        let notice = rect(w * 0.08, 10., w * 0.84, 40.);
        u.c.fill(notice, 10., rgb(0x8e354b));
        u.centered(inset(notice, 5.), &app.notice, 14, true, WHITE)
    }
}
