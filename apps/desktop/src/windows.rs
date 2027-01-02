//! Desktop content bindings. Shell IDs never encode an app, DOM node or Wayland ID.
mod layout;
mod native;
pub mod store;
use crate::App;
pub use folio_shell::{Area, Drag, HANDLES, Rect, Target};
use folio_shell::{Minimum, WindowId};
use folio_wayland::WindowId as Surface;
pub use layout::LayoutSession;
pub use native::FocusBatch;
use std::collections::BTreeMap;

/// An app's own window, or a panel detached from it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Content {
    Window(App),
    Tool(App),
}
use Content::*;

impl Content {
    pub fn app(self) -> App {
        match self {
            Window(app) | Tool(app) => app,
        }
    }
    pub fn element(self) -> String {
        match self {
            Tool(app) => format!("tool-{}", app.key()),
            Window(App::Guest(id)) => format!("window-native-{id}"),
            Window(app) => format!("window-{}", app.key()),
        }
    }
    pub fn minimum(self) -> Minimum {
        match self {
            Tool(_) => Minimum(280, 220),
            Window(App::Guest(_)) => Minimum(240, 160),
            Window(_) => Minimum(540, 280),
        }
    }
}

pub struct WindowBindings {
    pub shell: folio_shell::Workspace,
    contents: BTreeMap<WindowId, Content>,
    pub names: BTreeMap<Surface, String>,
    pub native: native::NativeFocus,
}

impl WindowBindings {
    #[cfg(test)]
    pub fn pair() -> Self {
        let mut ws = Self::new();
        ws.register(Window(App::Files(2)));
        ws
    }

    /// Files is the only window Folio opens by itself.
    pub fn new() -> Self {
        let mut ws = Self {
            shell: folio_shell::Workspace::new(Area::new(1280, 800)),
            contents: BTreeMap::new(),
            names: BTreeMap::new(),
            native: Default::default(),
        };
        ws.register(Window(App::FILES));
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
        let id = self.shell.open(window.minimum(), false);
        self.contents.insert(id, window);
        id
    }

    pub fn active(&self) -> Option<Content> {
        self.shell.active().map(|id| self.content(id))
    }
    /// The app in front, or the desktop when nothing is open.
    pub fn target(&self) -> App {
        self.active().map_or(App::Desktop, Content::app)
    }
    pub fn title(&self, app: App) -> &str {
        match app {
            App::Files(_) => "Files",
            App::Guest(id) => &self.names[&id],
            App::Desktop => "Folio",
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
            Some(Window(App::Guest(id))) => Some(id),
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
            self.native = Default::default();
        }
        for (index, title) in titles.into_iter().enumerate() {
            self.open(Surface::first(index), title, true);
        }
    }

    pub fn open(&mut self, id: Surface, title: String, activate: bool) {
        self.names.insert(id, title);
        let key = self.register(Window(App::Guest(id)));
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

    pub fn hide(&mut self, window: Content) {
        if let Some(id) = self.lookup(window) {
            self.shell.hide(id);
        }
    }

    pub fn close(&mut self, window: Content) {
        if let Some(id) = self.lookup(window) {
            self.shell.close(id);
            self.contents.remove(&id);
        }
    }

    pub fn closed(&mut self, id: Surface) {
        if self.names.remove(&id).is_some() {
            self.native.closed(id);
            self.close(Window(App::Guest(id)));
        }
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
        assert_eq!(
            w.shown(),
            [
                Window(App::FILES),
                Window(App::Guest(a)),
                Window(App::Guest(b))
            ]
        );
        w.toggle_zoom(Window(App::Guest(a)));
        assert_eq!(w.shown(), [Window(App::Guest(a))]);
        w.toggle_zoom(Window(App::Guest(a)));
        assert_eq!(w.shown().len(), 3);
        w.hide(Window(App::Guest(a)));
        assert_eq!(w.guest(), Some(b));
        w.closed(b);
        assert_eq!(w.active(), Some(Window(App::FILES)));
        w.shell.tile_all();
        assert_eq!(w.shown(), [Window(App::FILES), Window(App::Guest(a))]);
        assert!(!w.names.contains_key(&b));
    }
    #[test]
    fn closing_the_last_native_window_leaves_an_empty_desktop() {
        let mut w = WindowBindings::new();
        w.launch(["Terminal".into()], false);
        let id = Surface::first(0);
        assert_eq!(w.target(), App::Guest(id));
        w.closed(id);
        assert!(w.shown().is_empty());
        assert_eq!(w.target(), App::Desktop);
    }
}
