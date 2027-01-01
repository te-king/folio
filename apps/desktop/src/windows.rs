//! Desktop content bindings. Shell IDs never encode an app, DOM node or Wayland ID.
mod layout;
use crate::App;
pub use folio_shell::{Area, Drag, HANDLES, Rect, Target};
use folio_shell::{Minimum, WindowId};
use folio_wayland::WindowId as Surface;
pub use layout::{Launches, LayoutSession};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Content {
    Builtin(App),
    Tool(App),
    Native(Surface),
}
use Content::*;

impl Content {
    pub fn element(self) -> String {
        match self {
            Tool(app) => format!("tool-{}", app.key()),
            Builtin(app) => format!("window-{}", app.key()),
            Native(id) => format!("window-native-{id}"),
        }
    }
    pub fn minimum(self) -> Minimum {
        match self {
            Tool(_) => Minimum(280, 220),
            Builtin(_) => Minimum(540, 280),
            Native(_) => Minimum(240, 160),
        }
    }
}

pub struct WindowBindings {
    pub shell: folio_shell::Workspace,
    contents: BTreeMap<WindowId, Content>,
    // Remember deliberate closes separately from apps absent from a launch preset.
    closed_builtins: Vec<App>,
    pub names: BTreeMap<Surface, String>,
}

impl WindowBindings {
    #[cfg(test)]
    pub fn pair() -> Self {
        let mut ws = Self::new();
        ws.register(Builtin(App::files(2)));
        ws
    }

    /// Files is the only window Folio opens by itself.
    pub fn new() -> Self {
        let mut ws = Self {
            shell: folio_shell::Workspace::new(Area::new(1280, 800)),
            contents: BTreeMap::new(),
            closed_builtins: vec![],
            names: BTreeMap::new(),
        };
        ws.register(Builtin(App::FILES));
        ws
    }

    pub fn content(&self, id: WindowId) -> Content {
        self.contents[&id]
    }

    pub fn lookup(&self, window: Content) -> Option<WindowId> {
        self.contents
            .iter()
            .find_map(|(&id, &content)| (content == window).then_some(id))
    }

    fn register(&mut self, window: Content) -> WindowId {
        if let Some(id) = self.lookup(window) {
            return id;
        }
        if let Builtin(app) = window {
            self.closed_builtins.retain(|&a| a != app);
        }
        let id = self.shell.open(window.minimum(), false);
        self.contents.insert(id, window);
        id
    }

    pub fn active(&self) -> Option<Content> {
        self.shell.active().map(|id| self.content(id))
    }
    /// The app in front, or local tools when the desktop is empty.
    pub fn target(&self) -> App {
        match self.active() {
            Some(Builtin(app) | Tool(app)) => app,
            Some(Native(id)) => App::Guest(id),
            None => App::Local,
        }
    }
    pub fn recent(&self) -> impl Iterator<Item = Content> + '_ {
        self.shell.recent().map(|id| self.content(id))
    }
    #[cfg(test)]
    pub fn shown(&self) -> Vec<Content> {
        self.shell
            .shown()
            .iter()
            .map(|&id| self.content(id))
            .collect()
    }

    pub fn guest(&self) -> Option<Surface> {
        match self.active() {
            Some(Native(id)) => Some(id),
            _ => None,
        }
    }

    pub fn launch(&mut self, titles: impl IntoIterator<Item = String>, include_app: bool) {
        if !include_app {
            for id in self.shell.recent().collect::<Vec<_>>() {
                self.shell.close(id);
            }
            self.contents.clear();
            self.names.clear();
        }
        for (index, title) in titles.into_iter().enumerate() {
            self.open(Surface::first(index), title, true);
        }
    }

    pub fn open(&mut self, id: Surface, title: String, activate: bool) {
        self.names.insert(id, title);
        let key = self.register(Native(id));
        if activate {
            self.shell.activate(key);
        }
    }

    pub fn activate(&mut self, window: Content) {
        let id = self.register(window);
        self.shell.activate(id);
    }

    pub fn show(&mut self, window: Content) {
        let id = self.register(window);
        self.shell.show(id);
    }

    pub fn toggle_zoom(&mut self, window: Content) {
        let id = self.register(window);
        self.shell.toggle_maximize(id);
    }

    #[cfg(test)]
    pub fn expanded(&self) -> bool {
        self.shell
            .active()
            .is_some_and(|id| self.shell.maximized(id))
    }

    /// An explicit launch request overrides an earlier close in the profile.
    pub fn request_files(&mut self) {
        self.register(Builtin(App::FILES));
    }

    pub fn hide(&mut self, window: Content) {
        if let Some(id) = self.lookup(window) {
            self.shell.hide(id);
        }
    }

    pub fn close(&mut self, window: Content) {
        if let Builtin(app) = window
            && app.extra_slot().is_none()
            && !self.closed_builtins.contains(&app)
        {
            self.closed_builtins.push(app);
        }
        if let Some(id) = self.lookup(window) {
            self.shell.close(id);
            self.contents.remove(&id);
        }
    }

    pub fn closed(&mut self, id: Surface) {
        if self.names.remove(&id).is_some() {
            self.close(Native(id));
        }
    }

    pub fn id(&self, key: &str) -> Option<Surface> {
        self.names.keys().copied().find(|id| id.to_string() == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independently_minimize_zoom_close_and_restore() {
        let mut w = WindowBindings::new();
        w.launch(["Terminal".into(), "Terminal".into()], true);
        let (a, b) = (Surface::first(0), Surface::first(1));
        assert_eq!(w.shown(), [Builtin(App::FILES), Native(a), Native(b)]);
        w.toggle_zoom(Native(a));
        assert_eq!(w.shown(), [Native(a)]);
        w.toggle_zoom(Native(a));
        assert_eq!(w.shown().len(), 3);
        w.hide(Native(a));
        assert_eq!(w.guest(), Some(b));
        w.closed(b);
        assert_eq!(w.active(), Some(Builtin(App::FILES)));
        w.shell.tile_all();
        assert_eq!(w.shown(), [Builtin(App::FILES), Native(a)]);
        assert_eq!(w.id("1-0"), None);
    }
    #[test]
    fn closing_the_last_native_window_leaves_an_empty_desktop() {
        let mut w = WindowBindings::new();
        w.launch(["Terminal".into()], false);
        let id = Surface::first(0);
        assert_eq!(w.target(), App::Guest(id));
        w.closed(id);
        assert!(w.shown().is_empty());
        assert_eq!(w.target(), App::Local);
    }
}
