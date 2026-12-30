//! Logical desktop coordinates. Every motion uses the original rectangle, so
//! reversing direction after hitting a limit doesn't accumulate rounding error.
use super::{Drag, Window};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    width: i32,
    height: i32,
}

impl Area {
    pub fn new(width: i32, height: i32) -> Self {
        // Match the dock's height and bottom offset in desktop.css.
        let dock = if height <= 670 { 50 } else { 60 };
        Self {
            width: width.max(1),
            height: (height - dock - (height * 22 + 999) / 1000 - 8).max(1),
        }
    }

    pub fn desktop(self) -> bool {
        self.width > 720
    }

    pub fn cascade(self, window: Window, index: usize) -> Rect {
        // Mobile hides manual geometry. Give new windows a desktop-sized
        // starting rectangle without overwriting restored snaps on rotation.
        if !self.desktop() {
            return Self::new(1280, 800).cascade(window, index);
        }
        let i = (index % 8) as i32;
        let width = self.width * 56 / 100;
        let height = self.height * 80 / 100;
        let x = if i % 2 == 0 { 5 } else { 39 };
        let y = if i % 2 == 0 { 15 } else { 5 };
        Rect {
            x: self.width * x / 100 + i / 2 * 32,
            y: self.height * y / 100 + i / 2 * 32,
            width,
            height,
        }
        .fit(window, self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Saved snaps are relative to the work area. The free rectangle stays intact
/// until the user moves or resizes the window again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Snap {
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Snap(Snap),
    Maximize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub free: Rect,
    pub snap: Option<Snap>,
}

impl Placement {
    pub fn new(free: Rect) -> Self {
        Self { free, snap: None }
    }
    pub fn bounds(self, window: Window, area: Area) -> Rect {
        self.snap
            .map(|snap| snap.bounds(area))
            .unwrap_or(self.free)
            .fit(window, area)
    }
}

impl Snap {
    fn bounds(self, area: Area) -> Rect {
        use Snap::*;
        let half = (area.width - 32) / 2;
        let row = (area.height - 32) / 2;
        let right = matches!(self, Right | TopRight | BottomRight);
        let bottom = matches!(self, BottomLeft | BottomRight);
        let x = if right { 22 + half } else { 10 };
        let y = if bottom { 22 + row } else { 10 };
        Rect {
            x,
            y,
            width: if right { area.width - x - 10 } else { half },
            height: if matches!(self, TopLeft | TopRight) {
                row
            } else {
                area.height - y - 10
            },
        }
    }
}

impl Target {
    pub fn preview(self, area: Area) -> Rect {
        match self {
            Self::Maximize => Rect {
                x: 10,
                y: 10,
                width: area.width - 20,
                height: area.height - 20,
            },
            Self::Snap(s) => s.bounds(area),
        }
    }
}

impl Area {
    pub fn target(self, window: Window, x: i32, y: i32) -> Option<Target> {
        use Snap::*;
        const EDGE: i32 = 18;
        const CORNER: i32 = 60;
        if !self.desktop() {
            return None;
        }
        let left = x < CORNER;
        let right = x >= self.width - CORNER;
        let top = y < CORNER;
        let bottom = y >= self.height - CORNER;
        let side = x < EDGE || x >= self.width - EDGE;
        let across = y < EDGE || y >= self.height - EDGE;
        let (min_w, min_h) = window.minimum(self);
        if (side || (across && (left || right))) && (self.width - 32) / 2 >= min_w {
            let quarters = (self.height - 32) / 2 >= min_h;
            let snap = match (left, quarters && top, quarters && bottom) {
                (true, true, _) => TopLeft,
                (false, true, _) => TopRight,
                (true, _, true) => BottomLeft,
                (false, _, true) => BottomRight,
                (true, _, _) => Left,
                _ => Right,
            };
            return Some(Target::Snap(snap));
        }
        (y < EDGE).then_some(Target::Maximize)
    }
}

pub const HANDLES: [(&str, Drag); 8] = [
    ("n", Drag::Top),
    ("s", Drag::Bottom),
    ("e", Drag::Right),
    ("w", Drag::Left),
    ("ne", Drag::TopRight),
    ("nw", Drag::TopLeft),
    ("se", Drag::BottomRight),
    ("sw", Drag::BottomLeft),
];

impl Window {
    fn minimum(self, area: Area) -> (i32, i32) {
        let (w, h) = match self {
            Self::Builtin(_) => (540, 280),
            Self::Native(_) => (240, 160),
        };
        (w.min(area.width), h.min(area.height))
    }
}

impl Rect {
    pub fn fit(self, window: Window, area: Area) -> Self {
        let (w, h) = window.minimum(area);
        let width = self.width.clamp(w, area.width);
        let height = self.height.clamp(h, area.height);
        Self {
            x: self.x.clamp(0, area.width - width),
            y: self.y.clamp(0, area.height - height),
            width,
            height,
        }
    }

    pub fn drag(self, window: Window, area: Area, kind: Drag, dx: i32, dy: i32) -> Self {
        use Drag::*;
        let start = self.fit(window, area);
        let (w, h) = window.minimum(area);
        let mut left = start.x;
        let mut top = start.y;
        if kind == Move {
            return Self {
                x: left + dx,
                y: top + dy,
                ..start
            }
            .fit(window, area);
        }
        let mut right = left + start.width;
        let mut bottom = top + start.height;
        if matches!(kind, Left | TopLeft | BottomLeft) {
            left = (left + dx).clamp(0, right - w);
        }
        if matches!(kind, Right | TopRight | BottomRight) {
            right = (right + dx).clamp(left + w, area.width);
        }
        if matches!(kind, Top | TopLeft | TopRight) {
            top = (top + dy).clamp(0, bottom - h);
        }
        if matches!(kind, Bottom | BottomRight | BottomLeft) {
            bottom = (bottom + dy).clamp(top + h, area.height);
        }
        Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;

    #[test]
    fn every_edge_anchors_its_opposite_and_stays_above_the_dock() {
        let area = Area::new(1300, 800);
        let win = Window::Builtin(App::Files);
        let r = Rect {
            x: 80,
            y: 90,
            width: 800,
            height: 500,
        };
        for (name, kind) in HANDLES {
            let d = r.drag(win, area, kind, 20, -10);
            assert_eq!(d.x, r.x + 20 * i32::from(name.contains('w')));
            assert_eq!(d.y, r.y - 10 * i32::from(name.contains('n')));
            assert_eq!(d.x + d.width, 880 + 20 * i32::from(name.contains('e')));
            assert_eq!(d.y + d.height, 590 - 10 * i32::from(name.contains('s')));
            for delta in [5000, -5000] {
                let d = r.drag(win, area, kind, delta, delta);
                assert_eq!(d, d.fit(win, area));
                assert!(d.y + d.height <= 714);
            }
        }
    }
}
