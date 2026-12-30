use super::*;
mod collection;
mod icons;
mod shell;
use crate::{
    sheet::{FilesSchema, Tool},
    storage::Entry,
};
use collection::collection;
use folio_components::{
    Layout,
    chrome::{self, *},
};
use folio_ui::{Point, Vec2, rect, rgb, rgba};
use icons::thumbnail;
use shell::{header, sidebar};
type Ui<'a> = chrome::Ui<'a, Action>;
const GRID: &str = "M3 3H10V10H3ZM14 3H21V10H14ZM3 14H10V21H3ZM14 14H21V21H14Z";
const LIST: &str = "M3 5H4M8 5H21M3 12H4M8 12H21M3 19H4M8 19H21";
const HOME: &str = "M2 11L12 3L22 11M5 9V21H10V14H14V21H19V9";
const FILE: &str = "M5 2H14L20 8V22H5ZM14 2V8H20";
const PHOTO: &str = "M2 4H22V20H2ZM2 18L8 12L13 17L18 10L22 14M7 8H8";
const UP: &str = "M5 12L12 5L19 12M12 5V20";
const SELECTED: u32 = 0xeee9ff;
const MUTED: u32 = 0x8486bf;
fn overlay(u: &mut Ui, screen: Rect, app: &mut Files) {
    match &app.overlay {
        Overlay::None | Overlay::Search(_) => return,
        Overlay::Review => {
            chrome::review(u, screen, &app.ui, Action::Cancel, Action::AcceptChange);
            return;
        }
        Overlay::Assistant => {
            let mut opts = vec![(
                if app.ui.has("refine") {
                    "Dismiss filters"
                } else {
                    "Refine files"
                },
                Action::Form,
            )];
            if app.ui.has_offer() {
                opts.push(("Review panel change", Action::Ask));
            } else if app.assistant.ready() {
                opts.push(("Ask your Ollama model…", Action::Prompt))
            }
            if app.ui.has("images") {
                opts.push((
                    if app.ui.has("compact") {
                        "Restore image list"
                    } else {
                        "Show only two images"
                    },
                    Action::Compact,
                ));
                opts.push(("Dismiss images", Action::Dismiss));
            } else {
                opts.push(("Highlight images", Action::Images));
                opts.push((
                    if app.ui.has("largest") {
                        "Dismiss largest files"
                    } else {
                        "Find the largest files"
                    },
                    Action::Largest,
                ));
            }
            opts.push(("Search this folder", Action::Search));
            chrome::assistant(u, screen, &app.ui.layers(), &opts, Action::Cancel);
            return;
        }
        _ => {}
    }
    u.c.fill(screen, 0., rgba(INK, 74));
    let w = (screen.width() - 36.).min(500.);
    let h = if matches!(app.overlay, Overlay::Prompt(..)) {
        180.
    } else {
        (screen.height() - 64.).min(426.)
    };
    let b = rect(screen.center().x - w / 2., screen.center().y - h / 2., w, h);
    let name = match &app.overlay {
        Overlay::Inspect { id, .. } => &app.data.entry(*id).expect("live preview").name,
        _ => "Ask your Ollama model",
    };
    u.begin_dialog(name, b);
    u.hit(screen, Action::Cancel);
    u.c.shadow(b, 16., 24., rgba(INK, 48));
    u.c.fill(b, 16., rgb(WHITE));
    let x = b.x0 + 20.;
    let y = b.y0 + 14.;
    let title = rect(x, y, w - 76., 30.);
    u.icon(
        "Close",
        rect(b.x1 - 47., y, 34., 32.),
        CLOSE,
        17.,
        SOFT,
        Action::Cancel,
    );
    match &mut app.overlay {
        Overlay::Prompt(t, editor) => {
            u.text(title, "Ask your Ollama model", 18, true, INK);
            let field = rect(x, y + 43., w - 40., 40.);
            u.c.border(field, 8., 1.5, rgb(0xaaa7df));
            if t.is_empty() && !editor.composing() {
                u.text(
                    inset(field, 8.),
                    "Show the three largest files",
                    14,
                    false,
                    SOFT,
                )
            }
            editor.native(u.c, inset(field, 8.), "Ask Folio", t, rgb(INK));
            u.chip(
                rect(b.x1 - 128., b.y1 - 58., 108., 36.),
                "Ask Folio",
                true,
                Action::Submit,
            );
        }
        Overlay::Inspect { id, text } => {
            let e = app.data.entry(*id).expect("live preview");
            u.text(title, &e.name, 18, true, INK);
            let area = rect(x, y + 46., w - 40., h - 117.);
            u.c.fill(area, 10., rgb(0xf5f6fb));
            if let Some(body) = text {
                for (i, line) in body
                    .lines()
                    .take(((area.height() - 24.) / 22.) as usize)
                    .enumerate()
                {
                    let line: String = line.chars().filter(|c| !c.is_control()).take(160).collect();
                    let row = rect(
                        x + 14.,
                        area.y0 + 12. + i as f64 * 22.,
                        area.width() - 28.,
                        22.,
                    );
                    if !line.is_empty() {
                        u.c.access.label(&line, row);
                        u.text(row, &line, 14, i == 0, INK);
                    }
                }
            } else {
                thumbnail(
                    u.c,
                    inset(area, 12.),
                    e,
                    &app.data.source,
                    &mut app.previews,
                    false,
                );
            }
            let info = format!("{}   ·   {}   ·   {}", e.kind.label(), e.size(), e.date());
            let footer = rect(x, b.y1 - 48., w - 40., 38.);
            u.c.access.label(&info, footer);
            u.text(footer, &info, 13, false, SOFT);
        }
        _ => {}
    }
}
pub fn paint(app: &mut Files, c: &mut Canvas, w: f64, h: f64) {
    let mut hits = std::mem::take(&mut app.hits);
    let mut u = Ui { c, hits: &mut hits };
    let (runtime, forms, panel_layout) = app.ui.render_parts();
    let layout = &runtime.layout;
    let d = &app.data;
    let frame = Frame::paint(
        &mut u,
        w,
        h,
        Chrome {
            title: &layout.title,
            icon: FOLDER,
            desktop: app.desktop,
            assistant_active: layout.panel.is_some(),
            ask: Action::Ask,
            window: Action::Window,
        },
    );
    header(&mut u, &frame, d, layout);
    sidebar(&mut u, &frame, d, &layout.sidebar, layout.panel.is_some());
    let (body, pane) = frame.workspace(&mut u, layout.panel.as_ref());
    if let (Some(p), Some((area, stacked))) = (&layout.panel, pane) {
        chrome::panel(
            &mut u,
            area,
            stacked,
            p,
            PanelControls {
                compact: (p.owner == "images").then_some((runtime.has("compact"), Action::Compact)),
                dismiss: Action::Dismiss,
                forms,
                layout: panel_layout,
                target: Action::Control,
                turn: Action::Page,
            },
            |feed, limit| {
                let rows = d.feed(feed, limit);
                FeedData::from_rows(
                    rows.count,
                    NEXT,
                    rows.ids.iter().map(|&id| {
                        let e = &d.entries()[id];
                        (e.name.clone(), e.size(), Action::Open(d.id(id)))
                    }),
                )
            },
        );
    }
    collection(
        &mut u,
        body,
        d,
        &mut app.viewport,
        &mut app.previews,
        layout.body,
        match &mut app.overlay {
            Overlay::Search(editor) => Some(editor),
            _ => None,
        },
    );
    u.c.end_clip();
    overlay(&mut u, frame.screen, app);
    if app.ui.has_offer() && matches!(app.overlay, Overlay::None) && app.notice.is_empty() {
        chrome::review_banner(&mut u, frame.screen, Action::Ask);
    }
    let activity = if app.assistant.pending() {
        Some("Waiting for local model…")
    } else if app.reads.busy() && !app.ui.has_offer() {
        match app.overlay {
            Overlay::Inspect { .. } => Some("Reading preview…"),
            Overlay::None | Overlay::Search(_) => Some("Reading folder…"),
            _ => None,
        }
    } else {
        None
    };
    chrome::status(&mut u, frame.screen, activity, &app.notice);
    app.hits = hits;
}
