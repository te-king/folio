use super::{Action, Calendar, CalendarApp, Group, Overlay, Slot, View};
use crate::sheet::{Feed, Panel, Tool};
use folio_ui::*;
mod grid;
mod overlay;
mod shell;

use folio_components::chrome::{self, *};
type Ui<'a> = chrome::Ui<'a, Action>;
const CHECK: &str = "M5 12 L10 17 L19 7";
fn color(g: Group) -> u32 {
    [0xff947e, 0xaa88fa, 0x71b9d9][g as usize]
}
pub fn draw(app: &mut CalendarApp, c: &mut Canvas, w: f64, h: f64) {
    let mut u = Ui {
        c,
        hits: &mut app.hits,
    };

    let (runtime, forms, panel_layout) = app.ui.render_parts();
    let layout = &runtime.layout;
    let data = &app.data;
    let focus = runtime.has("focus");
    let frame = Frame::paint(
        &mut u,
        w,
        h,
        Chrome {
            title: &layout.title,
            icon: CAL,
            desktop: app.desktop,
            assistant_active: focus,
            ask: Action::Ask,
            window: Action::Window,
        },
    );
    let screen = frame.screen;
    shell::header(&mut u, &frame, data, layout);
    shell::nav(
        &mut u,
        frame.sidebar,
        data,
        &layout.sidebar,
        frame.mobile,
        focus,
    );
    let (grid, side) = frame.workspace(&mut u, layout.panel.as_ref());
    // The grid and the gaps feed share this frame's availability calculation.
    let blocks = std::cell::LazyCell::new(|| data.gaps());

    if let (Some(panel), Some((pane, stacked))) = (&layout.panel, side) {
        overlay::panel(
            &mut u,
            pane,
            panel,
            || &blocks,
            stacked,
            overlay::PanelState {
                compact: runtime.has("compact"),
                forms,
                layout: panel_layout,
                data,
            },
        );
    }
    grid::paint(
        &mut u,
        grid,
        data,
        if layout.body.highlight { &blocks } else { &[] },
    );
    u.c.end_clip();
    if matches!(app.overlay, Overlay::Review) {
        chrome::review(
            &mut u,
            screen,
            &app.ui,
            Action::Cancel,
            Action::AcceptChange,
        );
    } else if matches!(app.overlay, Overlay::Assistant) {
        overlay::assistant(&mut u, screen, &app.ui, app.assistant.ready())
    } else if !matches!(app.overlay, Overlay::None) {
        overlay::modal(&mut u, screen, &mut app.overlay, data)
    }

    if app.ui.has_offer() && matches!(app.overlay, Overlay::None) && app.notice.is_empty() {
        chrome::review_banner(&mut u, screen, Action::Ask);
    }
    chrome::status(
        &mut u,
        screen,
        app.assistant
            .pending()
            .then_some("Waiting for local model…"),
        &app.notice,
    );
}
