//! X11 programs, through Xwayland. Folio is their window manager, and shows
//! their windows like any other.
//!
//! Every window sits at the origin of the X11 screen, because its real place
//! is the host's business. Menus then keep their offset from their window. The
//! X server still sends the pointer to the topmost window, so raise the one
//! under it.
use super::*;
use crate::Layer;
use smithay::{
    delegate_xwayland_shell,
    input::keyboard::{KeyboardTarget, KeysymHandle, ModifiersState},
    reexports::calloop::RegistrationToken,
    utils::{IsAlive, Logical, Rectangle},
    wayland::{
        compositor,
        seat::WaylandFocus,
        selection::SelectionTarget,
        xwayland_shell::{self, XWaylandShellHandler, XWaylandShellState},
    },
    xwayland::{
        X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler,
        xwm::{Reorder, ResizeEdge, WmWindowProperty, XwmId},
    },
};
use std::{
    borrow::Cow, collections::HashMap, fs, os::unix::fs::PermissionsExt, path::Path, process::Stdio,
};

pub(super) struct X11 {
    shell: XWaylandShellState,
    wm: Option<X11Wm>,
    /// Surfaces that have an image before Folio knows their window.
    early: HashMap<WlSurface, Layer>,
    process: Option<Process>,
}
/// Ends the X server and frees its display. The window manager keeps the event
/// loop alive, so the loop does not do this.
struct Process(LoopHandle<'static, Server>, RegistrationToken);
impl Drop for Process {
    fn drop(&mut self) {
        self.0.remove(self.1);
    }
}
impl X11 {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        Self {
            shell: XWaylandShellState::new::<Server>(display),
            wm: None,
            early: HashMap::new(),
            process: None,
        }
    }
    pub(super) fn is_window(surface: &WlSurface) -> bool {
        compositor::get_role(surface) == Some(xwayland_shell::XWAYLAND_SHELL_ROLE)
    }
    pub(super) fn keep(&mut self, surface: &WlSurface, image: Option<Layer>) {
        match image {
            Some(image) => self.early.insert(surface.clone(), image),
            None => self.early.remove(surface),
        };
    }
    /// Smithay leaves some requests in its buffer, but not this one.
    fn flush(&mut self) {
        if let Some(wm) = &mut self.wm {
            let _ = wm.update_stacking_order_upwards(std::iter::empty::<&X11Surface>());
        }
    }
}

/// Start the X server. Returns the number of its display.
pub(super) fn start(server: &mut Server) -> Result<u32> {
    // Whoever starts the first X server makes this, open to all users.
    let sockets = Path::new("/tmp/.X11-unix");
    if fs::create_dir(sockets).is_ok() {
        fs::set_permissions(sockets, fs::Permissions::from_mode(0o1777))?;
    }
    let (xwayland, client) = XWayland::spawn(
        &server.display,
        None,
        std::iter::empty::<(&str, &str)>(),
        true,
        Stdio::null(),
        Stdio::null(),
        |_| {},
    )?;
    let number = xwayland.display_number();
    let token = server
        .events
        .insert_source(xwayland, move |event, _, server| match event {
            XWaylandEvent::Ready { x11_socket, .. } => {
                match X11Wm::start_wm(server.events.clone(), x11_socket, client.clone()) {
                    Ok(wm) => {
                        server.x11.wm = Some(wm);
                        server.offer_text();
                    }
                    Err(e) => eprintln!("X11 programs cannot open windows. {e}"),
                }
            }
            XWaylandEvent::Error => eprintln!("X11 programs cannot open windows. Xwayland failed"),
        })
        .map_err(|e| e.error)?;
    server.x11.process = Some(Process(server.events.clone(), token));
    Ok(number)
}

/// A window without a frame that its program places itself, such as a menu or
/// a tooltip.
pub(super) struct Menu {
    window: X11Surface,
    surface: Option<WlSurface>,
}

fn pid(window: &X11Surface) -> Option<u32> {
    let pid = window.get_client_pid().ok().filter(|&pid| pid != 0);
    pid.or_else(|| window.pid())
}

impl Window {
    pub(super) fn x11(&self) -> Option<&X11Surface> {
        match &self.top {
            Some(Top::X11(window, _)) => Some(window),
            _ => None,
        }
    }
    pub(super) fn menus(&self) -> impl Iterator<Item = (WlSurface, Size)> + '_ {
        let base = self.x11().map(|w| w.geometry().loc).unwrap_or_default();
        self.menus.iter().filter_map(move |menu| {
            let at = menu.window.geometry().loc - base;
            Some((menu.surface.clone()?, (at.x, at.y)))
        })
    }
    pub(super) fn owns_menu(&self, surface: &WlSurface) -> bool {
        self.menus.iter().any(|menu| {
            menu.surface
                .as_ref()
                .is_some_and(|root| belongs_to(surface.clone(), root))
        })
    }
    pub(super) fn configure_x11(&self, window: &X11Surface, active: bool) {
        // A window with a fixed size would leave the rest unpainted.
        let (w, h) = window
            .max_size()
            .filter(|max| max.w > 0 && max.h > 0)
            .map_or(self.size, |max| {
                (self.size.0.min(max.w), self.size.1.min(max.h))
            });
        let area = Rectangle::new((0, 0).into(), (w, h).into());
        if window.geometry() != area {
            let _ = window.configure(area);
        }
        let _ = window.set_maximized(true);
        let _ = window.set_activated(active);
    }
}

impl Server {
    fn x11_id(&self, window: u32) -> Option<WindowId> {
        self.windows
            .iter()
            .find(|(_, w)| w.x11().is_some_and(|x| x.window_id() == window))
            .map(|(&id, _)| id)
    }
    fn menu_owner(&self, window: u32) -> Option<WindowId> {
        self.windows
            .iter()
            .find(|(_, w)| w.menus.iter().any(|m| m.window.window_id() == window))
            .map(|(&id, _)| id)
    }

    /// The program of a new window. All X11 programs share one connection, so
    /// only the process tells them apart.
    fn x11_client(&mut self, pid: Option<u32>) -> usize {
        let opener = pid.and_then(|pid| self.opener(pid));
        if let Some(index) = opener {
            let peer = self.peers.get_mut(&index).unwrap();
            if peer.is(pid.unwrap()) {
                return index;
            }
            // Folio started a script that runs the program.
            let waiting = self
                .windows
                .get(&WindowId::first(index))
                .is_some_and(|w| w.top.is_none());
            if waiting {
                peer.x11_pid = pid;
                return index;
            }
        }
        let index = self.next.fetch_add(1, Ordering::Relaxed);
        let mut peer = Peer::new(Arc::default(), NEW_SIZE, None);
        (peer.pid, peer.x11_only) = (pid, true);
        self.peers.insert(index, peer);
        self.pending.connected.insert(index, opener);
        self.pending.pids.extend(pid.map(|pid| (index, pid)));
        index
    }

    fn open_x11(&mut self, window: X11Surface) {
        let client = self.x11_client(pid(&window));
        let peer = self.peers.get_mut(&client).unwrap();
        let id = peer.take_id(client);
        let size = peer.size;
        let w = self.windows.entry(id).or_insert_with(|| Window::new(size));
        self.pending.windows.insert(id, Update::Present(None));
        self.pending.titles.insert(id, window.title());
        if window.is_popup() {
            self.pending.modal.insert(id, true);
        }
        let surface = window.wl_surface();
        w.top = Some(Top::X11(window.clone(), surface));
        w.configure(self.focused == Some(id));
        if w.closing {
            w.close();
        }
        self.x11_parent(id, &window);
    }
    fn x11_parent(&mut self, id: WindowId, window: &X11Surface) {
        let parent = window
            .is_transient_for()
            .and_then(|parent| self.x11_id(parent))
            .filter(|parent| parent.client == id.client && *parent != id);
        self.pending.parents.insert(id, ParentChange::Set(parent));
    }

    fn close_x11(&mut self, window: &X11Surface) {
        let window = window.window_id();
        if let Some(id) = self.menu_owner(window) {
            let w = self.windows.get_mut(&id).unwrap();
            for menu in w.menus.extract_if(.., |m| m.window.window_id() == window) {
                if let Some(surface) = menu.surface {
                    w.tree.remove(&surface);
                }
            }
            w.tree.dirty = true;
        }
        let Some(id) = self.x11_id(window) else {
            return;
        };
        if self.focused == Some(id) {
            self.release_input();
        }
        if self.hovering == Some(id) {
            self.leave();
        }
        self.windows.remove(&id);
        for (&child, w) in &self.windows {
            if w.x11().and_then(|x| x.is_transient_for()) == Some(window) {
                self.pending.parents.insert(child, ParentChange::Set(None));
            }
        }
        self.release_missing_focus();
        self.pending.windows.insert(id, Update::Closed);
        // Only a program that Folio started has a process to wait for.
        if let Some(peer) = self.peers.get(&id.client)
            && peer.x11_only
            && !self.windows.keys().any(|other| other.client == id.client)
        {
            peer.connection.gone.store(true, Ordering::Release);
        }
    }

    /// Put a window and its menus above the rest, where the pointer finds them.
    pub(super) fn raise_x11(&mut self, id: WindowId) {
        if let Some(w) = self.windows.get(&id)
            && let Some(window) = w.x11()
            && let Some(wm) = &mut self.x11.wm
        {
            let _ = wm.raise_window(window);
            for menu in &w.menus {
                let _ = wm.raise_window(&menu.window);
            }
        }
    }

    fn open_menu(&mut self, window: X11Surface) {
        let parent = window.is_transient_for();
        let owner = parent
            .and_then(|p| self.x11_id(p).or_else(|| self.menu_owner(p)))
            .or_else(|| {
                let pid = pid(&window)?;
                [self.hovering, self.focused]
                    .into_iter()
                    .flatten()
                    .find(|id| {
                        let client = self.peers.get(&id.client);
                        self.windows[id].x11().is_some() && client.is_some_and(|c| c.is(pid))
                    })
            });
        // One that belongs to no window has no place here.
        let Some(id) = owner else { return };
        let w = self.windows.get_mut(&id).unwrap();
        let surface = window.wl_surface();
        w.menus.push(Menu { window, surface });
        w.tree.dirty = true;
        self.raise_x11(id);
    }

    /// Tell X11 programs what they can paste.
    pub(super) fn offer_x11(&mut self, target: SelectionTarget, types: Option<Vec<String>>) {
        if let Some(wm) = &mut self.x11.wm {
            if let Err(e) = wm.new_selection(target, types) {
                eprintln!("Sharing the clipboard with X11 programs failed. {e}");
            }
            self.x11.flush();
        }
    }
    pub(super) fn ask_x11(&mut self, target: SelectionTarget, kind: String, fd: OwnedFd) {
        let events = self.events.clone();
        if let Some(wm) = &mut self.x11.wm
            && let Err(e) = wm.send_selection::<Self>(target, kind, fd, events)
        {
            eprintln!("Reading the clipboard of an X11 program failed. {e}");
        }
        self.x11.flush();
    }
}

impl XwmHandler for Server {
    fn xwm_state(&mut self, _: XwmId) -> &mut X11Wm {
        self.x11
            .wm
            .as_mut()
            .expect("events come from a window manager")
    }
    fn new_window(&mut self, _: XwmId, _: X11Surface) {}
    fn new_override_redirect_window(&mut self, _: XwmId, _: X11Surface) {}
    fn map_window_request(&mut self, _: XwmId, window: X11Surface) {
        if self.x11_id(window.window_id()).is_none() {
            self.open_x11(window.clone());
        }
        let _ = window.set_mapped(true);
    }
    fn mapped_override_redirect_window(&mut self, _: XwmId, window: X11Surface) {
        self.open_menu(window);
    }
    fn unmapped_window(&mut self, _: XwmId, window: X11Surface) {
        self.close_x11(&window);
        if !window.is_override_redirect() {
            let _ = window.set_mapped(false);
        }
    }
    fn destroyed_window(&mut self, _: XwmId, window: X11Surface) {
        self.close_x11(&window);
    }
    fn configure_request(
        &mut self,
        _: XwmId,
        window: X11Surface,
        _: Option<i32>,
        _: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
        _: Option<Reorder>,
    ) {
        // Once a window is open, the host alone decides. Programs wait for an
        // answer in either case.
        let area = self.x11_id(window.window_id()).is_none().then(|| {
            let mut area = window.geometry();
            area.size.w = width.map_or(area.size.w, |w| w as i32);
            area.size.h = height.map_or(area.size.h, |h| h as i32);
            area
        });
        let _ = window.configure(area);
    }
    fn configure_notify(
        &mut self,
        _: XwmId,
        window: X11Surface,
        _: Rectangle<i32, Logical>,
        _: Option<u32>,
    ) {
        if let Some(id) = self.menu_owner(window.window_id()) {
            self.windows.get_mut(&id).unwrap().tree.dirty = true;
        }
    }
    fn property_notify(&mut self, _: XwmId, window: X11Surface, property: WmWindowProperty) {
        let Some(id) = self.x11_id(window.window_id()) else {
            return;
        };
        match property {
            WmWindowProperty::Title => {
                self.pending.titles.insert(id, window.title());
            }
            WmWindowProperty::TransientFor => self.x11_parent(id, &window),
            _ => {}
        }
    }
    fn minimize_request(&mut self, _: XwmId, window: X11Surface) {
        self.pending
            .minimized
            .extend(self.x11_id(window.window_id()));
    }
    fn resize_request(&mut self, _: XwmId, window: X11Surface, _: u32, edge: ResizeEdge) {
        let kind = match edge {
            ResizeEdge::Top => Drag::Top,
            ResizeEdge::Bottom => Drag::Bottom,
            ResizeEdge::Left => Drag::Left,
            ResizeEdge::Right => Drag::Right,
            ResizeEdge::TopLeft => Drag::TopLeft,
            ResizeEdge::TopRight => Drag::TopRight,
            ResizeEdge::BottomLeft => Drag::BottomLeft,
            ResizeEdge::BottomRight => Drag::BottomRight,
        };
        if let Some(id) = self.x11_id(window.window_id()) {
            self.drag(id, kind);
        }
    }
    fn move_request(&mut self, _: XwmId, window: X11Surface, _: u32) {
        if let Some(id) = self.x11_id(window.window_id()) {
            self.drag(id, Drag::Move);
        }
    }
    fn allow_selection_access(&mut self, _: XwmId, _: SelectionTarget) -> bool {
        // The same rule as for Wayland programs.
        self.focused
            .and_then(|id| self.windows.get(&id))
            .is_some_and(|w| w.x11().is_some())
    }
    fn send_selection(&mut self, _: XwmId, target: SelectionTarget, kind: String, fd: OwnedFd) {
        self.send_to_x11(target, kind, fd);
    }
    fn new_selection(&mut self, _: XwmId, target: SelectionTarget, types: Vec<String>) {
        self.x11_copied(target, types);
    }
    fn cleared_selection(&mut self, _: XwmId, target: SelectionTarget) {
        self.x11_cleared(target);
    }
    fn disconnected(&mut self, _: XwmId) {
        self.x11.wm = None;
        let ids: Vec<_> = self
            .windows
            .values()
            .filter_map(|w| w.x11().cloned())
            .collect();
        for window in ids {
            self.close_x11(&window);
        }
    }
}
impl XWaylandShellHandler for Server {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.x11.shell
    }
    fn surface_associated(&mut self, _: XwmId, surface: WlSurface, window: X11Surface) {
        let image = self.x11.early.remove(&surface);
        let id = self
            .x11_id(window.window_id())
            .or_else(|| self.menu_owner(window.window_id()));
        let Some(id) = id else { return };
        let w = self.windows.get_mut(&id).unwrap();
        if let Some(menu) = w.menus.iter_mut().find(|m| m.window == window) {
            menu.surface = Some(surface.clone());
        } else if let Some(Top::X11(_, root)) = &mut w.top {
            *root = Some(surface.clone());
        }
        if let Some(image) = image {
            self.output.enter(&surface);
            if let Err(e) = w.tree.insert(&surface, image) {
                eprintln!("An X11 window could not be shown. {e:#}");
            }
        }
    }
}
delegate_xwayland_shell!(Server);

/// What has the keyboard. The X server has to be told apart from the Wayland
/// surface that stands for the window.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Focus {
    Wayland(WlSurface),
    X11(X11Surface),
}
impl IsAlive for Focus {
    fn alive(&self) -> bool {
        match self {
            Self::Wayland(s) => s.alive(),
            Self::X11(w) => w.alive(),
        }
    }
}
impl WaylandFocus for Focus {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self {
            Self::Wayland(s) => Some(Cow::Borrowed(s)),
            Self::X11(w) => w.wl_surface().map(Cow::Owned),
        }
    }
}
impl KeyboardTarget<Server> for Focus {
    fn enter(&self, seat: &Seat<Server>, s: &mut Server, keys: Vec<KeysymHandle<'_>>, at: Serial) {
        match self {
            Self::Wayland(t) => KeyboardTarget::enter(t, seat, s, keys, at),
            Self::X11(t) => KeyboardTarget::enter(t, seat, s, keys, at),
        }
    }
    fn leave(&self, seat: &Seat<Server>, s: &mut Server, at: Serial) {
        match self {
            Self::Wayland(t) => KeyboardTarget::leave(t, seat, s, at),
            Self::X11(t) => KeyboardTarget::leave(t, seat, s, at),
        }
    }
    fn key(
        &self,
        seat: &Seat<Server>,
        s: &mut Server,
        key: KeysymHandle<'_>,
        state: KeyState,
        at: Serial,
        time: u32,
    ) {
        match self {
            Self::Wayland(t) => KeyboardTarget::key(t, seat, s, key, state, at, time),
            Self::X11(t) => KeyboardTarget::key(t, seat, s, key, state, at, time),
        }
    }
    fn modifiers(&self, seat: &Seat<Server>, s: &mut Server, held: ModifiersState, at: Serial) {
        match self {
            Self::Wayland(t) => KeyboardTarget::modifiers(t, seat, s, held, at),
            Self::X11(t) => KeyboardTarget::modifiers(t, seat, s, held, at),
        }
    }
}
