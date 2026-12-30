//! Shell layout and focus. The last built-in app remains the target of Ask
//! Folio even while a native window has keyboard focus.
use crate::{App, Mode};
use folio_wayland::WindowId;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Window {
    Builtin(App),
    Native(WindowId),
}
use Window::*;

pub struct Workspace {
    pub names: BTreeMap<WindowId, String>,
    pub active: Option<Window>,
    tiled: Vec<Window>,
    pub expanded: bool,
}
impl Workspace {
    pub fn new(mode: Mode, app: App) -> Self {
        Self {
            names: BTreeMap::new(),
            active: Some(Builtin(app)),
            tiled: if mode == Mode::Both {
                vec![Builtin(App::Calendar), Builtin(App::Files)]
            } else {
                vec![Builtin(app)]
            },
            expanded: false,
        }
    }
    pub fn shown(&self) -> &[Window] {
        if self.expanded {
            return self.active.as_slice();
        }
        // Keep the active tile in view even when there are more than four clients.
        let page = self
            .tiled
            .iter()
            .position(|&w| Some(w) == self.active)
            .unwrap_or(0)
            / 4;
        let start = page * 4;
        &self.tiled[start..self.tiled.len().min(start + 4)]
    }
    pub fn guest(&self) -> Option<WindowId> {
        match self.active {
            Some(Native(id)) => Some(id),
            _ => None,
        }
    }
    pub fn launch(&mut self, titles: impl IntoIterator<Item = String>, include_app: bool) {
        if !include_app {
            self.tiled.clear();
        }
        for (index, title) in titles.into_iter().enumerate() {
            self.open(WindowId::first(index), title, true);
        }
    }
    pub fn open(&mut self, id: WindowId, title: String, activate: bool) {
        self.names.insert(id, title);
        self.tiled.push(Native(id));
        if activate || self.active.is_none() {
            self.active = Some(Native(id));
            self.expanded = false;
        }
    }
    pub fn activate(&mut self, window: Window) {
        if !self.tiled.contains(&window) {
            self.tiled.push(window);
        }
        self.active = Some(window);
    }
    pub fn show(&mut self, window: Window) {
        self.tiled = vec![window];
        self.active = Some(window);
        self.expanded = false;
    }
    pub fn toggle_zoom(&mut self, window: Window) {
        self.activate(window);
        self.expanded = !self.expanded;
    }
    pub fn tile(&mut self, app: App) {
        self.expanded = false;
        if self.names.is_empty() {
            self.tiled = vec![Builtin(App::Calendar), Builtin(App::Files)];
        } else {
            self.tiled = vec![Builtin(app)];
            self.tiled.extend(self.names.keys().copied().map(Native));
        }
        if !self.active.is_some_and(|w| self.tiled.contains(&w)) {
            self.active = Some(Builtin(app));
        }
    }
    pub fn hide(&mut self, window: Window) {
        let Some(index) = self.tiled.iter().position(|&w| w == window) else {
            return;
        };
        self.tiled.remove(index);
        if self.active == Some(window) {
            self.expanded = false;
            self.active = self.tiled.get(index).or_else(|| self.tiled.last()).copied();
        }
    }
    pub fn closed(&mut self, id: WindowId, app: App) {
        if self.names.remove(&id).is_none() {
            return;
        }
        self.hide(Native(id));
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
