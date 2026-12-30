//! Logical desktop coordinates. Every motion uses the original rectangle, so
//! reversing direction after hitting a limit doesn't accumulate rounding error.
use super::{Drag, Window};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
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
