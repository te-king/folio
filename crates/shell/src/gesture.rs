use crate::{Drag, Frame, Placement, Rect, Target, WindowId, Workspace};

/// One pointer gesture. The adapter owns pointer identity and converts input
/// to logical pixels. All deltas are relative to the original press.
pub struct Gesture {
    id: WindowId,
    kind: Drag,
    start: Rect,
    saved: Option<Placement>,
    maximized: bool,
    tiles: Vec<Frame>,
    target: Option<Target>,
    moved: bool,
}

impl Workspace {
    pub fn begin_drag(&mut self, id: WindowId, kind: Drag, x: i32) -> Option<Gesture> {
        let area = self.area();
        let mut start = self.frame(id)?.bounds;
        let maximized = self.maximized(id);
        if !area.desktop() || (maximized && kind != Drag::Move) {
            return None;
        }
        let saved = self.placement(id);
        let minimum = self.stack.iter().find(|w| w.id == id)?.minimum;
        if kind == Drag::Move && (maximized || saved.is_some_and(|f| f.snap.is_some())) {
            let free =
                saved.map_or_else(|| area.cascade(minimum, 0), |f| f.free.fit(minimum, area));
            let offset =
                ((x - start.x) as f64 * free.width as f64 / start.width as f64).round() as i32;
            start = Rect {
                x: x - offset,
                y: start.y,
                ..free
            }
            .fit(minimum, area);
        }
        let tiles = if saved.is_none() && !maximized {
            self.shown()
                .iter()
                .filter_map(|&id| self.frame(id))
                .collect()
        } else {
            vec![]
        };
        self.activate(id);
        Some(Gesture {
            id,
            kind,
            start,
            saved,
            maximized,
            tiles,
            target: None,
            moved: false,
        })
    }
}

impl Gesture {
    pub fn window(&self) -> WindowId {
        self.id
    }
    pub fn target(&self) -> Option<Target> {
        self.target
    }
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Supply the absolute pointer position for snap detection, or None to bypass snapping.
    pub fn motion(&mut self, ws: &mut Workspace, dx: i32, dy: i32, pointer: Option<(i32, i32)>) {
        if ws.active() != Some(self.id) || !ws.area().desktop() {
            return;
        }
        if !self.moved {
            if dx.abs().max(dy.abs()) < 3 {
                return;
            }
            self.moved = true;
            ws.set_maximized(self.id, false);
            if self.saved.is_none() {
                ws.float(&self.tiles);
            }
        }
        let minimum = ws.stack[0].minimum;
        let rect = self.start.drag(minimum, ws.area(), self.kind, dx, dy);
        self.target = pointer
            .filter(|_| self.kind == Drag::Move)
            .and_then(|(x, y)| ws.area().target(minimum, x, y));
        ws.position(self.id, Placement::new(rect));
    }

    pub fn finish(self, ws: &mut Workspace) {
        if let Some(target) = self.target {
            let mut place = self.saved.unwrap_or_else(|| Placement::new(self.start));
            match target {
                Target::Snap(snap) => place.snap = Some(snap),
                Target::Maximize => ws.set_maximized(self.id, true),
            }
            ws.position(self.id, place);
        }
    }

    pub fn cancel(self, ws: &mut Workspace) {
        if !self.moved {
            return;
        }
        ws.set_maximized(self.id, self.maximized);
        if let Some(p) = self.saved {
            ws.position(self.id, p);
        } else {
            ws.reset_placement();
        }
    }
}
