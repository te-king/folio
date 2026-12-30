//! Shell layout and focus. The last built-in app remains the target of Ask
//! Folio even while a native window has keyboard focus.
mod geometry;
mod layout;
use crate::{App, Mode};
pub use folio_wayland::WindowDrag as Drag;
use folio_wayland::WindowId;
pub use geometry::{Area, HANDLES, Placement, Rect, Target};
pub use layout::LayoutFile;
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

/// A single most-recent-first list drives keyboard switching, stacking and
/// focus fallback. Minimizing removes a window only from the visible list.
#[derive(Clone, Copy)]
struct Frame {
    window: Window,
    placement: Option<Placement>,
}

struct Floating {
    area: Area,
    original_count: usize,
}

pub struct Workspace {
    pub names: BTreeMap<WindowId, String>,
    pub active: Option<Window>,
    visible: Vec<Window>,
    recent: Vec<Frame>,
    pub expanded: bool,
    floating: Option<Floating>,
}
impl Workspace {
    pub fn new(mode: Mode, app: App) -> Self {
        let visible = if mode == Mode::Both {
            vec![Builtin(App::Calendar), Builtin(App::Files)]
        } else {
            vec![Builtin(app)]
        };
        Self {
            names: BTreeMap::new(),
            active: Some(Builtin(app)),
            recent: visible
                .iter()
                .map(|&window| Frame {
                    window,
                    placement: None,
                })
                .collect(),
            visible,
            expanded: false,
            floating: None,
        }
    }

    pub fn minimized(&self, window: Window) -> bool {
        !self.visible.contains(&window)
    }

    pub fn recent(&self) -> impl Iterator<Item = Window> + '_ {
        self.recent.iter().map(|frame| frame.window)
    }

    pub fn float(&mut self, area: Area, tiles: Vec<(Window, Rect)>) {
        self.floating = Some(Floating {
            area,
            original_count: self.shown().len(),
        });
        for (i, frame) in self.recent.iter_mut().enumerate() {
            let window = frame.window;
            let rect = tiles
                .iter()
                .find(|(w, _)| *w == window)
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| {
                    area.cascade(
                        window,
                        self.visible.iter().position(|w| *w == window).unwrap_or(i),
                    )
                });
            frame.placement = Some(Placement::new(rect));
        }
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
        for frame in &mut self.recent {
            frame.placement = None;
        }
    }

    pub fn floating(&self) -> bool {
        self.floating.is_some() && !self.expanded
    }

    pub fn set_area(&mut self, area: Area) -> bool {
        if let Some(layout) = &mut self.floating
            && area.desktop()
            && layout.area != area
        {
            layout.area = area;
            return true;
        }
        false
    }

    pub fn placement(&self, target: Window) -> Option<(Rect, usize)> {
        let layout = self.floating.as_ref()?;
        let (i, frame) = self
            .recent
            .iter()
            .enumerate()
            .find(|(_, f)| f.window == target)?;
        Some((
            frame.placement?.bounds(target, layout.area),
            self.recent.len() - i,
        ))
    }

    pub fn saved(&self, target: Window) -> Option<Placement> {
        self.recent.iter().find(|f| f.window == target)?.placement
    }

    pub fn position(&mut self, target: Window, placement: Placement) {
        if let Some(frame) = self.recent.iter_mut().find(|f| f.window == target) {
            frame.placement = Some(placement);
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
            self.recent.clear();
        }
        for (index, title) in titles.into_iter().enumerate() {
            self.open(WindowId::first(index), title, true);
        }
    }
    fn register(&mut self, window: Window) {
        if !self.recent().any(|w| w == window) {
            let placement = self
                .floating
                .as_ref()
                .map(|layout| Placement::new(layout.area.cascade(window, self.recent.len())));
            self.recent.push(Frame { window, placement });
        }
    }

    pub fn open(&mut self, id: WindowId, title: String, activate: bool) {
        self.names.insert(id, title);
        self.visible.push(Native(id));
        self.register(Native(id));
        if activate || self.active.is_none() {
            self.activate(Native(id));
            self.expanded = false;
        }
    }
    pub fn activate(&mut self, window: Window) {
        if !self.visible.contains(&window) {
            self.visible.push(window);
        }
        self.register(window);
        let i = self.recent.iter().position(|f| f.window == window).unwrap();
        self.recent[..=i].rotate_right(1);
        self.active = Some(window);
    }

    pub fn switch_to(&mut self, window: Window) {
        if self.active != Some(window) {
            self.expanded = false;
            self.activate(window);
        }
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
        for window in self.visible.clone() {
            self.register(window);
        }
        if !self.active.is_some_and(|w| self.visible.contains(&w)) {
            self.activate(Builtin(app));
        }
    }
    pub fn hide(&mut self, window: Window) {
        let Some(index) = self.visible.iter().position(|&w| w == window) else {
            return;
        };
        self.visible.remove(index);
        if self.active == Some(window) {
            self.expanded = false;
            self.active = self
                .recent
                .iter()
                .map(|f| f.window)
                .find(|w| self.visible.contains(w));
            if let Some(next) = self.active {
                self.activate(next);
            }
        }
    }

    pub fn close(&mut self, window: Window) {
        self.hide(window);
        self.recent.retain(|f| f.window != window);
    }

    pub fn closed(&mut self, id: WindowId, app: App) {
        if self.names.remove(&id).is_none() {
            return;
        }
        self.close(Native(id));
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
