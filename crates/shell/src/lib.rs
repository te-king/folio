//! Window policy in logical pixels. The host owns content, input devices and storage.
mod geometry;
mod gesture;
mod navigation;
mod switcher;
pub use geometry::{Area, Drag, HANDLES, Minimum, Placement, Rect, Snap, Target};
pub use gesture::Gesture;
pub use navigation::Navigation;
pub use switcher::Switcher;

/// Unique for the life of a workspace, including across close and reopen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keyboard {
    Unfocused,
    Switcher,
    Dialog,
    Window(WindowId),
    Desktop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Compact,
    Maximized,
    Tiled,
    Floating,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub id: WindowId,
    pub bounds: Rect,
    pub z: usize,
}

#[derive(Clone, Copy, Debug)]
struct Window {
    id: WindowId,
    minimum: Minimum,
    placement: Option<Placement>,
    maximized: bool,
}

/// The host translates saved identities to live IDs before restoring policy.
#[derive(Clone, Copy, Debug)]
pub struct Saved {
    pub id: WindowId,
    pub minimized: bool,
    pub placement: Option<Placement>,
    pub maximized: bool,
}

pub struct Workspace {
    next: u64,
    area: Area,
    floating: bool,
    solo: bool,
    // Front to back. A minimized window remains in the switch order.
    stack: Vec<Window>,
    // Stable tile order, independent of the current page and compact presentation.
    tiles: Vec<WindowId>,
    active: Option<WindowId>,
    navigation: std::collections::BTreeMap<WindowId, Navigation>,
}

impl Workspace {
    pub fn new(area: Area) -> Self {
        Self {
            next: 0,
            area,
            floating: false,
            solo: false,
            stack: vec![],
            tiles: vec![],
            active: None,
            navigation: Default::default(),
        }
    }

    pub fn area(&self) -> Area {
        self.area
    }

    pub fn resize(&mut self, area: Area) {
        self.area = area;
    }

    pub fn open(&mut self, minimum: Minimum, activate: bool) -> WindowId {
        let id = WindowId(self.next);
        self.next += 1;
        let placement = self
            .floating
            .then(|| Placement::new(self.area.cascade(minimum, self.stack.len())));
        self.stack.push(Window {
            id,
            minimum,
            placement,
            maximized: false,
        });
        self.tiles.push(id);
        if activate || self.active.is_none() {
            self.activate(id);
        }
        id
    }

    pub fn active(&self) -> Option<WindowId> {
        self.active
    }
    pub fn recent(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.stack.iter().map(|w| w.id)
    }

    pub fn keyboard(&self, focused: bool, dialog: bool, switching: bool) -> Keyboard {
        if !focused {
            Keyboard::Unfocused
        } else if dialog {
            Keyboard::Dialog
        } else if switching {
            Keyboard::Switcher
        } else {
            self.active
                .filter(|&id| !self.waiting(id))
                .map_or(Keyboard::Desktop, Keyboard::Window)
        }
    }

    pub fn activate(&mut self, id: WindowId) {
        let Some(index) = self.stack.iter().position(|w| w.id == id) else {
            return;
        };
        if !self.tiles.contains(&id) {
            self.tiles.push(id);
        }
        self.stack[..=index].rotate_right(1);
        self.active = Some(id);
    }

    /// A dock selection in tiled mode presents one window without minimizing its siblings.
    pub fn show(&mut self, id: WindowId) {
        if self.navigate(id) {
            self.solo = !self.floating;
        }
    }

    pub fn hide(&mut self, id: WindowId) {
        self.hide_where(|w| w == id);
    }

    /// Apply one batch before choosing a successor. Otherwise a window
    /// about to be minimized can take a turn at the front of the stack.
    /// Returns whether any window actually left the tile order.
    pub fn hide_where(&mut self, hidden: impl Fn(WindowId) -> bool) -> bool {
        let previous = self.tiles.len();
        let mut needs_focus = false;
        self.tiles.retain(|&id| {
            let remove = hidden(id);
            needs_focus |= remove && self.active == Some(id);
            !remove
        });
        if needs_focus {
            self.fallback();
        }
        self.tiles.len() != previous
    }

    fn front_visible(&self) -> Option<WindowId> {
        self.recent().find(|id| self.tiles.contains(id))
    }

    /// Prefer a window that can take input. If all remaining tiles are
    /// waiting, keep one presented so it can finish configuring.
    pub fn fallback(&mut self) -> bool {
        let previous = self.active;
        let next = self
            .recent()
            .find(|&id| !self.waiting(id) && !self.minimized(id))
            .or_else(|| self.front_visible());
        if let Some(id) = next {
            self.navigate(id);
        } else {
            self.active = None;
        }
        self.active != previous
    }

    pub fn close(&mut self, id: WindowId) {
        self.hide(id);
        self.stack.retain(|w| w.id != id);
        self.navigation
            .retain(|&child, rule| child != id && *rule != Navigation::Modal(id));
    }

    pub fn minimized(&self, id: WindowId) -> bool {
        !self.tiles.contains(&id)
    }
    pub fn maximized(&self, id: WindowId) -> bool {
        self.stack.iter().any(|w| w.id == id && w.maximized)
    }
    pub fn set_maximized(&mut self, id: WindowId, value: bool) {
        if let Some(w) = self.stack.iter_mut().find(|w| w.id == id) {
            w.maximized = value;
        }
    }
    pub fn toggle_maximize(&mut self, id: WindowId) {
        self.activate(id);
        self.set_maximized(id, !self.maximized(id));
    }

    pub fn layout(&self) -> Layout {
        if !self.area.desktop() {
            Layout::Compact
        } else if self.active.is_some_and(|id| self.maximized(id)) {
            Layout::Maximized
        } else if self.floating {
            Layout::Floating
        } else {
            Layout::Tiled
        }
    }

    pub fn floating(&self) -> bool {
        self.floating
    }

    pub fn shown(&self) -> &[WindowId] {
        match self.layout() {
            Layout::Compact | Layout::Maximized => self.active.as_slice(),
            // A pair of saved snaps becomes a single temporary presentation
            // when the active half no longer fits. Keep both snap records.
            Layout::Floating
                if self
                    .stack
                    .iter()
                    .find(|w| Some(w.id) == self.active)
                    .is_some_and(|w| {
                        w.placement.is_some_and(|p| p.snap.is_some())
                            && !self.area.fits_halves(w.minimum)
                    }) =>
            {
                self.active.as_slice()
            }
            Layout::Floating => &self.tiles,
            Layout::Tiled if self.solo || self.area.single_tile() => self.active.as_slice(),
            Layout::Tiled => {
                let page = self
                    .tiles
                    .iter()
                    .position(|w| Some(*w) == self.active)
                    .unwrap_or(0)
                    / 4;
                let start = page * 4;
                &self.tiles[start..self.tiles.len().min(start + 4)]
            }
        }
    }

    pub fn frame(&self, id: WindowId) -> Option<Frame> {
        let shown = self.shown();
        let index = shown.iter().position(|&w| w == id)?;
        let rank = self.stack.iter().position(|w| w.id == id)?;
        let window = self.stack[rank];
        let bounds = match self.layout() {
            Layout::Compact | Layout::Tiled => self.area.tile(index, shown.len()),
            Layout::Maximized => Target::Maximize.preview(self.area),
            Layout::Floating if window.maximized => Target::Maximize.preview(self.area),
            Layout::Floating => window.placement?.bounds(window.minimum, self.area),
        };
        Some(Frame {
            id,
            bounds,
            z: self.stack.len() - rank,
        })
    }

    pub fn placement(&self, id: WindowId) -> Option<Placement> {
        self.stack.iter().find(|w| w.id == id)?.placement
    }

    pub fn position(&mut self, id: WindowId, placement: Placement) {
        if self.floating
            && let Some(w) = self.stack.iter_mut().find(|w| w.id == id)
        {
            w.placement = Some(placement);
        }
    }

    /// A drag starts with the responsive tile rectangles. An explicit cascade
    /// starts from defaults. Neither changes the order of existing windows.
    pub fn float(&mut self, tiles: &[Frame]) {
        self.floating = true;
        for (i, w) in self.stack.iter_mut().enumerate() {
            let rect = tiles
                .iter()
                .find(|f| f.id == w.id)
                .map(|f| f.bounds)
                .unwrap_or_else(|| {
                    self.area.cascade(
                        w.minimum,
                        self.tiles.iter().position(|&id| id == w.id).unwrap_or(i),
                    )
                });
            w.placement = Some(Placement::new(rect));
        }
    }

    fn reset_placement(&mut self) {
        self.floating = false;
        for window in &mut self.stack {
            window.placement = None;
        }
    }

    fn tile(&mut self) {
        self.reset_placement();
        self.solo = false;
        for w in &mut self.stack {
            w.maximized = false;
        }
    }

    pub fn tile_all(&mut self) {
        self.tile();
        self.tiles = self.recent().collect();
        self.tiles.sort_unstable();
        self.fallback();
    }

    /// Every window, front to back.
    pub fn saved(&self) -> impl Iterator<Item = Saved> + '_ {
        self.stack.iter().map(|w| Saved {
            id: w.id,
            minimized: self.minimized(w.id),
            placement: w.placement,
            maximized: w.maximized,
        })
    }

    /// Apply saved state front to back. Windows without a record go behind.
    pub fn restore(&mut self, saved: &[Saved], floating: bool) {
        if floating {
            self.float(&[]);
        } else {
            self.tile();
        }
        for s in saved {
            self.place(s.id, s.placement, s.maximized);
        }
        self.stack.sort_by_key(|w| {
            saved
                .iter()
                .position(|s| s.id == w.id)
                .unwrap_or(usize::MAX)
        });
        self.tiles
            .retain(|&id| !saved.iter().any(|s| s.id == id && s.minimized));
        self.active = self.front_visible();
    }

    /// Put a window where it was last time, without changing focus.
    pub fn place(&mut self, id: WindowId, placement: Option<Placement>, maximized: bool) {
        if let Some(placement) = placement {
            self.position(id, placement);
        }
        self.set_maximized(id, maximized);
    }
}

#[cfg(test)]
mod tests;
