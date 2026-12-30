use crate::chrome::{ClientArea, FrameStyle};
use folio_ui::{App, Canvas, Decorations, Rect, accesskit::NodeId, rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum AppId {
    Calendar,
    Files,
}

/// A real client supplies its own controls and actions. A host may grant
/// it a global Ask target, but cannot inspect its drafts or invoke its tools.
pub trait Client: App {
    const ID: AppId;
    fn paint_client(&mut self, canvas: &mut Canvas, area: ClientArea);
    fn assistant_active(&self) -> bool;
    /// Bind the host's entry point to this frame's typed Ask action.
    fn bind_ask(&mut self, id: NodeId, bounds: Rect);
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
