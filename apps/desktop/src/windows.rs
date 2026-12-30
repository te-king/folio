//! Shell layout and focus. The last built-in app remains the target of Ask
//! Folio even while a native window has keyboard focus.
mod geometry;
use crate::{App, Mode};
pub use folio_wayland::WindowDrag as Drag;
use folio_wayland::WindowId;
pub use geometry::{Area, HANDLES, Rect};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Window {
    Builtin(App),
    Native(WindowId),
}
use Window::*;

impl Window {
    pub fn element(self) -> String {
        match self {
            Builtin(app) => format!("window-{}", crate::name(app)),
            Native(id) => format!("window-native-{id}"),
        }
    }
}

/// Keep stacking independent of document order and retain minimized frames.
/// A missing desktop means responsive tiles are still placing the windows.
struct Floating {
    area: Area,
    // Retain the decoration sizing the tiles used before detaching.
    original_count: usize,
    stack: Vec<(Window, Rect)>,
}
impl Floating {
    fn place(&mut self, window: Window) {
        if self.stack.iter().all(|&(w, _)| w != window) {
            let rect = self.area.cascade(window, self.stack.len());
            self.stack.push((window, rect));
        }
    }

    fn raise(&mut self, window: Window) {
        if let Some(i) = self.stack.iter().position(|&(w, _)| w == window) {
            let item = self.stack.remove(i);
            self.stack.push(item);
        }
    }
}

pub struct Workspace {
    pub names: BTreeMap<WindowId, String>,
    pub active: Option<Window>,
    visible: Vec<Window>,
    pub expanded: bool,
    floating: Option<Floating>,
}
impl Workspace {
    pub fn new(mode: Mode, app: App) -> Self {
        Self {
            names: BTreeMap::new(),
            active: Some(Builtin(app)),
            visible: if mode == Mode::Both {
                vec![Builtin(App::Calendar), Builtin(App::Files)]
            } else {
                vec![Builtin(app)]
            },
            expanded: false,
            floating: None,
        }
    }
    pub fn float(&mut self, area: Area, stack: Vec<(Window, Rect)>) {
        let mut layout = Floating {
            area,
            original_count: self.shown().len(),
            stack,
        };
        for &window in &self.visible {
            layout.place(window);
        }
        if let Some(active) = self.active {
            layout.raise(active);
        }
        self.floating = Some(layout);
    }

    pub fn frame_count(&self) -> usize {
        if !self.expanded
            && let Some(layout) = &self.floating
        {
            return layout.original_count;
        }
        self.shown().len()
    }

    pub fn reset_placement(&mut self) {
        self.floating = None;
    }

    pub fn floating(&self) -> bool {
        self.floating.is_some() && !self.expanded
    }

    pub fn set_area(&mut self, area: Area) -> bool {
        if let Some(layout) = &mut self.floating
            && area.desktop()
            && layout.area != area
        {
            if !layout.area.desktop() {
                for (i, (window, rect)) in layout.stack.iter_mut().enumerate() {
                    *rect = area.cascade(*window, i);
                }
            }
            layout.area = area;
            return true;
        }
        false
    }

    pub fn placement(&self, target: Window) -> Option<(Rect, usize)> {
        let layout = self.floating.as_ref()?;
        let (z, (_, rect)) = layout
            .stack
            .iter()
            .enumerate()
            .find(|(_, (w, _))| *w == target)?;
        Some((rect.fit(target, layout.area), z + 1))
    }

    pub fn position(&mut self, target: Window, rect: Rect) {
        if let Some(layout) = &mut self.floating
            && let Some((_, bounds)) = layout.stack.iter_mut().find(|(w, _)| *w == target)
        {
            *bounds = rect;
        }
    }

    pub fn shown(&self) -> &[Window] {
        if self.expanded {
            return self.active.as_slice();
        }
        if self.floating() {
            return &self.visible;
        }
        // Keep the active tile in view even when there are more than four clients.
        let page = self
            .visible
            .iter()
            .position(|&w| Some(w) == self.active)
            .unwrap_or(0)
            / 4;
        let start = page * 4;
        &self.visible[start..self.visible.len().min(start + 4)]
    }
    pub fn guest(&self) -> Option<WindowId> {
        match self.active {
            Some(Native(id)) => Some(id),
            _ => None,
        }
    }
    pub fn launch(&mut self, titles: impl IntoIterator<Item = String>, include_app: bool) {
        if !include_app {
            self.visible.clear();
        }
        for (index, title) in titles.into_iter().enumerate() {
            self.open(WindowId::first(index), title, true);
        }
    }
    pub fn open(&mut self, id: WindowId, title: String, activate: bool) {
        self.names.insert(id, title);
        self.visible.push(Native(id));
        if let Some(layout) = &mut self.floating {
            layout.place(Native(id));
            if let Some(active) = self.active {
                layout.raise(active);
            }
        }
        if activate || self.active.is_none() {
            self.activate(Native(id));
            self.expanded = false;
        }
    }
    pub fn activate(&mut self, window: Window) {
        if !self.visible.contains(&window) {
            self.visible.push(window);
        }
        if let Some(layout) = &mut self.floating {
            layout.place(window);
            layout.raise(window);
        }
        self.active = Some(window);
    }
    pub fn show(&mut self, window: Window) {
        if self.floating.is_none() {
            self.visible.clear();
        }
        self.activate(window);
        self.expanded = false;
    }
    pub fn toggle_zoom(&mut self, window: Window) {
        self.activate(window);
        self.expanded = !self.expanded;
    }
    pub fn tile(&mut self, app: App) {
        self.reset_placement();
        self.expanded = false;
        if self.names.is_empty() {
            self.visible = vec![Builtin(App::Calendar), Builtin(App::Files)];
        } else {
            self.visible = vec![Builtin(app)];
            self.visible.extend(self.names.keys().copied().map(Native));
        }
        if !self.active.is_some_and(|w| self.visible.contains(&w)) {
            self.active = Some(Builtin(app));
        }
    }
    pub fn hide(&mut self, window: Window) {
        let Some(index) = self.visible.iter().position(|&w| w == window) else {
            return;
        };
        self.visible.remove(index);
        if self.active == Some(window) {
            self.expanded = false;
            self.active = if let Some(layout) = &self.floating {
                layout
                    .stack
                    .iter()
                    .rev()
                    .map(|&(w, _)| w)
                    .find(|w| self.visible.contains(w))
            } else {
                self.visible
                    .get(index)
                    .or_else(|| self.visible.last())
                    .copied()
            };
        }
    }
    pub fn closed(&mut self, id: WindowId, app: App) {
        if self.names.remove(&id).is_none() {
            return;
        }
        self.hide(Native(id));
        if let Some(layout) = &mut self.floating {
            layout.stack.retain(|&(window, _)| window != Native(id));
        }
        if self.active.is_none() {
            self.show(Builtin(app));
        }
    }
    pub fn id(&self, key: &str) -> Option<WindowId> {
        self.names.keys().copied().find(|id| id.to_string() == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independently_minimize_zoom_close_and_restore() {
        let mut w = Workspace::new(Mode::Calendar, App::Calendar);
        w.launch(["Terminal".into(), "Terminal".into()], true);
        let (a, b) = (WindowId::first(0), WindowId::first(1));
        assert_eq!(w.shown(), [Builtin(App::Calendar), Native(a), Native(b)]);
        w.toggle_zoom(Native(a));
        assert_eq!(w.shown(), [Native(a)]);
        w.toggle_zoom(Native(a));
        assert_eq!(w.shown().len(), 3);
        w.hide(Native(a));
        assert_eq!(w.guest(), Some(b));
        w.closed(b, App::Calendar);
        assert_eq!(w.active, Some(Builtin(App::Calendar)));
        w.tile(App::Calendar);
        assert_eq!(w.shown(), [Builtin(App::Calendar), Native(a)]);
        assert_eq!(w.id("1-0"), None);
    }
}
