//! Desktop content bindings. Shell IDs never encode an app, DOM node or Wayland ID.
mod layout;
mod native;
use crate::{App, Mode};
pub use folio_shell::{Area, Drag, HANDLES, Placement, Rect, Target};
use folio_shell::{Minimum, WindowId};
use folio_wayland::WindowId as Surface;
pub use layout::{Launches, LayoutSession};
pub use native::FocusBatch;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Content {
    Builtin(App),
    Tool(App),
    Native(Surface),
}
use Content::*;

impl Content {
    pub fn app(self) -> App {
        match self {
            Builtin(app) | Tool(app) => app,
            Native(id) => App::Guest(id),
        }
    }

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
    pub native: native::NativeFocus,
}

impl WindowBindings {
    pub fn new(mode: Mode, app: App) -> Self {
        let mut ws = Self {
            shell: folio_shell::Workspace::new(Area::new(1280, 800)),
            contents: BTreeMap::new(),
            closed_builtins: vec![],
            names: BTreeMap::new(),
            native: Default::default(),
        };
        ws.register(Builtin(app));
        if mode == Mode::Both {
            ws.register(Builtin(App::Files));
        }
        ws
    }

    pub fn content(&self, id: WindowId) -> Content {
        self.get(id).expect("Every live shell window has content")
    }

    pub fn get(&self, id: WindowId) -> Option<Content> {
        self.contents.get(&id).copied()
    }

    /// Asynchronous callbacks can outlive a window and its reusable app slot.
    pub fn builtin(&self, id: WindowId) -> Option<App> {
        match self.get(id)? {
            Builtin(app) => Some(app),
            _ => None,
        }
    }

    /// Stable owner order includes minimized windows. A detached tool
    /// belongs to its app, unless it is itself a standalone window.
    pub fn owners(&self) -> impl Iterator<Item = (WindowId, App)> + '_ {
        self.contents.iter().filter_map(|(&id, &content)| {
            let app = content.app();
            (app.owner() == content).then_some((id, app))
        })
    }

    pub fn recent_builtin(&self) -> Option<App> {
        self.shell.recent().find_map(|id| self.builtin(id))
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
            self.native = Default::default();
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
    pub fn request_builtins(&mut self, mode: Mode) {
        for (app, single) in [(App::Calendar, Mode::Calendar), (App::Files, Mode::Files)] {
            if mode == Mode::Both || mode == single {
                self.register(Builtin(app));
            }
        }
    }

    pub fn tile(&mut self, app: App) {
        if self.names.is_empty() {
            self.request_builtins(Mode::Both);
        } else {
            self.register(app.owner());
        }
        self.shell.tile_all();
    }

    pub fn hide(&mut self, window: Content) {
        if let Some(id) = self.lookup(window) {
            self.shell.hide(id);
        }
    }

    pub fn close(&mut self, window: Content) {
        if let Builtin(app) = window
            && app.has_launcher()
            && !self.closed_builtins.contains(&app)
        {
            self.closed_builtins.push(app);
        }
        if let Some(id) = self.lookup(window) {
            self.shell.close(id);
            self.contents.remove(&id);
        }
    }

    pub fn closed(&mut self, id: Surface, app: App) {
        if self.names.remove(&id).is_none() {
            return;
        }
        self.native.closed(id);
        self.close(Native(id));
        if self.shell.active().is_none() {
            self.show(Builtin(app));
        }
    }

    pub fn id(&self, key: &str) -> Option<Surface> {
        let id = key.parse::<Surface>().ok()?;
        // Commands accept only the exact spelling emitted by trusted templates.
        (self.names.contains_key(&id) && id.to_string() == key).then_some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guest_commands_require_a_canonical_live_id() {
        let mut w = WindowBindings::new(Mode::Calendar, App::Calendar);
        let id = Surface::first(0);
        w.launch(["Terminal".into()], true);
        assert_eq!(w.id("0-0"), Some(id));
        for key in ["0-1", "00-0", "0-00", "+0-0", "0-+0", "guest-0-0"] {
            assert_eq!(w.id(key), None);
        }
        w.closed(id, App::Calendar);
        assert_eq!(w.id("0-0"), None);
    }

    #[test]
    fn independently_minimize_zoom_close_and_restore() {
        let mut w = WindowBindings::new(Mode::Calendar, App::Calendar);
        w.launch(["Terminal".into(), "Terminal".into()], true);
        let (a, b) = (Surface::first(0), Surface::first(1));
        assert_eq!(w.shown(), [Builtin(App::Calendar), Native(a), Native(b)]);
        w.toggle_zoom(Native(a));
        assert_eq!(w.shown(), [Native(a)]);
        w.toggle_zoom(Native(a));
        assert_eq!(w.shown().len(), 3);
        w.hide(Native(a));
        assert_eq!(w.guest(), Some(b));
        w.closed(b, App::Calendar);
        assert_eq!(w.active(), Some(Builtin(App::Calendar)));
        w.tile(App::Calendar);
        assert_eq!(w.shown(), [Builtin(App::Calendar), Native(a)]);
        assert_eq!(w.id("1-0"), None);
    }
}
