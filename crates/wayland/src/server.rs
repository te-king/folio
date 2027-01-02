mod clipboard;
mod cursor;
mod dialog;
mod input;
mod text_input;
mod x11;
use super::{
    Changes, Input, Mailbox, ManagedProcess, ParentChange, PressId, Request, Size, Update, shm,
    tree::{Tree, belongs_to},
};
use super::{WindowId, popup::Popups};
use anyhow::{Context, Result};
use folio_shell::Drag;
use smithay::{
    backend::input::{Axis, AxisSource, ButtonState, KeyState},
    delegate_compositor, delegate_data_device, delegate_output, delegate_seat, delegate_shm,
    delegate_xdg_decoration, delegate_xdg_shell,
    input::{
        Seat, SeatHandler, SeatState,
        keyboard::{FilterResult, XkbConfig},
        pointer::{AxisFrame, ButtonEvent, CursorImageStatus, MotionEvent},
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, Mode as PollMode, PostAction,
            channel::{Channel, Event},
            generic::Generic,
        },
        wayland_protocols::xdg::{
            decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode,
            shell::server::xdg_toplevel,
        },
        wayland_server::{
            Client, Display, DisplayHandle, Resource,
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::{
                wl_buffer::WlBuffer, wl_callback::WlCallback, wl_output, wl_seat::WlSeat,
                wl_surface::WlSurface,
            },
        },
    },
    utils::{SERIAL_COUNTER, Serial, Transform},
    wayland::{
        buffer::BufferHandler,
        compositor::{
            BufferAssignment, CompositorClientState, CompositorHandler, CompositorState,
            SurfaceAttributes, with_states,
        },
        cursor_shape::CursorShapeManagerState,
        output::{OutputHandler, OutputManagerState},
        seat::WaylandFocus,
        selection::{
            SelectionHandler,
            data_device::{ClientDndGrabHandler, DataDeviceHandler, DataDeviceState},
            primary_selection::PrimarySelectionState,
        },
        shell::xdg::{
            PopupSurface, PositionerState, SurfaceCachedState, ToplevelSurface, XdgShellHandler,
            XdgShellState, XdgToplevelSurfaceData,
            decoration::{XdgDecorationHandler, XdgDecorationState},
            dialog::XdgDialogState,
        },
        shm::{ShmHandler, ShmState},
        socket::ListeningSocketSource,
    },
    xwayland::{X11Surface, XWaylandClientData},
};
use std::collections::{BTreeMap, VecDeque};
use std::{
    os::fd::{AsFd, OwnedFd},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct Connection {
    index: usize,
    compositor: CompositorClientState,
    gone: AtomicBool,
}
impl ClientData for Connection {
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {
        self.gone.store(true, Ordering::Release);
    }
}

enum Top {
    Xdg(ToplevelSurface),
    /// Its surface follows the window later, and only while it is shown.
    X11(X11Surface, Option<WlSurface>),
}
struct Window {
    top: Option<Top>,
    /// Only for X11 windows.
    menus: Vec<x11::Menu>,
    tree: Tree,
    popups: Popups,
    size: Size,
    visible: bool,
    closing: bool,
    /// Smithay forgets these when the window is hidden, before Folio hears of it.
    parent: Option<WlSurface>,
    decoration: Option<DecorationMode>,
    callbacks: Vec<WlCallback>,
}
impl Window {
    fn new(size: Size) -> Self {
        Self {
            top: None,
            menus: vec![],
            tree: Tree::default(),
            popups: Popups::default(),
            size,
            visible: true,
            closing: false,
            parent: None,
            decoration: None,
            callbacks: vec![],
        }
    }
    fn root(&self) -> Option<&WlSurface> {
        match self.top.as_ref()? {
            Top::Xdg(top) => Some(top.wl_surface()),
            Top::X11(_, surface) => surface.as_ref(),
        }
    }
    fn xdg(&self) -> Option<&ToplevelSurface> {
        match &self.top {
            Some(Top::Xdg(top)) => Some(top),
            _ => None,
        }
    }
    fn mapped(&self) -> bool {
        self.root().is_some_and(|root| self.tree.mapped(root))
    }
    fn owns(&self, s: &WlSurface) -> bool {
        self.root().is_some_and(|r| belongs_to(s.clone(), r))
            || self.popups.find(s).is_some()
            || self.owns_menu(s)
    }
    fn configure(&self, active: bool) {
        let top = match &self.top {
            Some(Top::Xdg(top)) => top,
            Some(Top::X11(window, _)) => return self.configure_x11(window, active),
            None => return,
        };
        top.with_pending_state(|p| {
            p.size = Some(self.size.into());
            p.decoration_mode = self.decoration;
            p.states.set(xdg_toplevel::State::Maximized);
            if active {
                p.states.set(xdg_toplevel::State::Activated);
            } else {
                p.states.unset(xdg_toplevel::State::Activated);
            }
        });
        if top.is_initial_configure_sent() {
            top.send_pending_configure();
        }
    }
    fn close(&mut self) {
        self.closing = true;
        self.popups.dismiss(&mut self.tree);
        match &self.top {
            Some(Top::Xdg(top)) => top.send_close(),
            Some(Top::X11(window, _)) => {
                let _ = window.close();
            }
            None => {}
        }
    }
}

struct Peer {
    connection: Arc<Connection>,
    /// Only for programs that Folio started.
    process: Option<ManagedProcess>,
    pid: Option<u32>,
    /// The X11 program that a script started by Folio runs.
    x11_pid: Option<u32>,
    /// It has X11 windows and no connection of its own.
    x11_only: bool,
    next: u32,
    size: Size,
    disconnected: Option<Instant>,
}
impl Peer {
    fn new(connection: Arc<Connection>, size: Size, process: Option<ManagedProcess>) -> Self {
        Self {
            connection,
            pid: process.as_ref().map(|p| p.0.id()),
            process,
            x11_pid: None,
            x11_only: false,
            next: 0,
            size,
            disconnected: None,
        }
    }
    fn is(&self, pid: u32) -> bool {
        self.pid == Some(pid) || self.x11_pid == Some(pid)
    }
    fn take_id(&mut self, client: usize) -> WindowId {
        let number = self.next;
        self.next += 1;
        WindowId { client, number }
    }
}
/// Until the host sets the size, once the window has a place.
const NEW_SIZE: Size = (800, 550);
struct Server {
    next: Arc<AtomicUsize>,
    display: DisplayHandle,
    compositor: CompositorState,
    shell: XdgShellState,
    shm: ShmState,
    seat_state: SeatState<Self>,
    seat: Seat<Self>,
    data: DataDeviceState,
    primary_selection: PrimarySelectionState,
    clipboard: clipboard::Clipboard,
    text: text_input::TextInputs,
    x11: x11::X11,
    cursor: cursor::Pointer,
    events: LoopHandle<'static, Self>,
    output: Output,
    peers: BTreeMap<usize, Peer>,
    windows: BTreeMap<WindowId, Window>,
    pending: Changes,
    start: Instant,
    focused: Option<WindowId>,
    hovering: Option<WindowId>,
    buttons: BTreeMap<u32, PressId>,
    primary: Option<Serial>,
    serials: VecDeque<Serial>,
    stop: bool,
}

pub(super) fn run(
    size: Size,
    listener: Option<ListeningSocketSource>,
    next: Arc<AtomicUsize>,
    keyboard: super::Keyboard,
    started: std::sync::mpsc::Sender<Option<u32>>,
    rx: Channel<Request>,
    mailbox: Arc<Mailbox>,
) -> Result<()> {
    let mut display = Display::<Server>::new()?;
    let dh = display.handle();
    let mut seat_state = SeatState::new();
    let mut seat = seat_state.new_wl_seat(&dh, "Folio");
    seat.add_pointer();
    let xkb = XkbConfig {
        rules: "",
        model: &keyboard.model,
        layout: &keyboard.layout,
        variant: &keyboard.variant,
        options: (!keyboard.options.is_empty()).then(|| keyboard.options.clone()),
    };
    seat.add_keyboard(xkb, keyboard.repeat_delay, keyboard.repeat_rate)
        .context("Initializing XKB keyboard")?;
    let _decorations = XdgDecorationState::new::<Server>(&dh);
    text_input::TextInputs::create_global(&dh);
    let _shapes = CursorShapeManagerState::new::<Server>(&dh);
    let _dialogs = XdgDialogState::new::<Server>(&dh);
    let _outputs = OutputManagerState::new_with_xdg_output::<Server>(&dh);
    let output = Output::new(
        "Folio-1".into(),
        PhysicalProperties {
            size: (310, 175).into(),
            subpixel: Subpixel::Unknown,
            make: "Folio".into(),
            model: "Embedded".into(),
            serial_number: "Unknown".into(),
        },
    );
    let mode = Mode {
        size: size.into(),
        refresh: 60_000,
    };
    output.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        Some(Scale::Integer(1)),
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    output.create_global::<Server>(&dh);

    let mut events = EventLoop::<Server>::try_new()?;
    let mut server = Server {
        next,
        compositor: CompositorState::new::<Server>(&dh),
        shell: XdgShellState::new::<Server>(&dh),
        data: DataDeviceState::new::<Server>(&dh),
        primary_selection: PrimarySelectionState::new::<Server>(&dh),
        clipboard: Default::default(),
        text: Default::default(),
        x11: x11::X11::new(&dh),
        cursor: Default::default(),
        events: events.handle(),
        shm: ShmState::new::<Server>(&dh, vec![]),
        display: dh.clone(),
        seat_state,
        seat,
        output,
        windows: BTreeMap::new(),
        peers: BTreeMap::new(),
        pending: Changes::default(),
        start: Instant::now(),
        focused: None,
        hovering: None,
        buttons: BTreeMap::new(),
        primary: None,
        serials: VecDeque::new(),
        stop: false,
    };
    events
        .handle()
        .insert_source(
            Generic::new(
                display.as_fd().try_clone_to_owned()?,
                Interest::READ,
                PollMode::Level,
            ),
            |_, _, _| Ok(PostAction::Continue),
        )
        .map_err(|e| e.error)?;
    if let Some(listener) = listener {
        events
            .handle()
            .insert_source(listener, |socket, _, server| {
                if let Err(e) = server.accept(socket) {
                    eprintln!("A program could not connect. {e:#}");
                }
            })
            .map_err(|e| e.error)?;
    }
    events
        .handle()
        .insert_source(rx, |message, _, state| match message {
            Event::Msg(req) => state.request(req),
            Event::Closed => state.stop = true,
        })
        .map_err(|e| e.error)?;

    let x11 = x11::start(&mut server)
        .inspect_err(|e| eprintln!("X11 programs cannot run, as Xwayland did not start. {e:#}"));
    let _ = started.send(x11.ok());

    let mut frame_at = Instant::now();
    loop {
        let mut delay = server
            .windows
            .values()
            .any(|w| w.visible && !w.callbacks.is_empty())
            .then(|| frame_at.saturating_duration_since(Instant::now()));
        if server.peers.values().any(|p| p.disconnected.is_some()) {
            delay = Some(delay.unwrap_or(Duration::MAX).min(Duration::from_millis(5)));
        }
        events.dispatch(delay, &mut server)?;
        display.dispatch_clients(&mut server)?;
        server.read_clipboard();
        server.reap();
        if server.stop {
            for w in server.windows.values_mut() {
                w.close();
            }
            display.flush_clients()?;
            break;
        }
        let mut advanced = false;
        let now = server.time();
        let due = Instant::now() >= frame_at;
        for (&id, w) in &mut server.windows {
            if w.tree.dirty
                && let Some(root) = w.root().cloned()
            {
                let layers: Vec<_> = w.popups.layers().chain(w.menus()).collect();
                let frame = w.tree.frame(&root, layers);
                server.pending.windows.insert(id, Update::Present(frame));
            }
            if due && w.visible && !w.callbacks.is_empty() {
                for cb in w.callbacks.drain(..) {
                    cb.done(now);
                }
                advanced = true;
            }
        }
        server.sync_input();
        mailbox.publish(std::mem::take(&mut server.pending));
        if advanced {
            frame_at = Instant::now() + Duration::from_micros(16_667);
        }
        display.flush_clients()?;
    }
    // DisplayHandle keeps the backend alive too. Release every owner before
    // waiting so launchers can see EOF and reap their children.
    let mut peers = std::mem::take(&mut server.peers);
    drop((events, server, dh, display));
    // Give all children the same grace period, then ManagedProcess reaps them.
    let deadline = Instant::now() + CLIENT_EXIT_GRACE;
    while Instant::now() < deadline {
        if peers
            .values_mut()
            .filter_map(|p| p.process.as_mut())
            .all(|p| matches!(p.0.try_wait(), Ok(Some(_))))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
// Client launchers may need to wait for and reap a nested process.
const CLIENT_EXIT_GRACE: Duration = Duration::from_millis(500);
impl Server {
    fn time(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }
    fn connect(&mut self, client: super::Connected) -> Result<()> {
        let super::Connected {
            index,
            socket,
            child,
            size,
        } = client;
        self.pending.pids.insert(index, child.0.id());
        self.insert(index, socket, size, Some(child))?;
        self.windows
            .insert(WindowId::first(index), Window::new(size));
        Ok(())
    }
    /// A program connected through the named socket.
    fn accept(&mut self, socket: std::os::unix::net::UnixStream) -> Result<()> {
        let index = self.next.fetch_add(1, Ordering::Relaxed);
        let client = self.insert(index, socket, NEW_SIZE, None)?;
        let pid = client
            .get_credentials(&self.display)
            .ok()
            .map(|c| c.pid as u32);
        let opener = pid.and_then(|pid| self.opener(pid));
        self.peers.get_mut(&index).unwrap().pid = pid;
        self.pending.connected.insert(index, opener);
        self.pending.pids.extend(pid.map(|pid| (index, pid)));
        Ok(())
    }
    /// The client whose process is this one or its closest ancestor.
    fn opener(&self, mut pid: u32) -> Option<usize> {
        for _ in 0..64 {
            if let Some((&index, _)) = self.peers.iter().find(|(_, p)| p.is(pid)) {
                return Some(index);
            }
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // The name before the parent's ID can contain anything.
            let (_, rest) = stat.rsplit_once(')')?;
            pid = rest.split_whitespace().nth(1)?.parse().ok()?;
        }
        None
    }
    fn insert(
        &mut self,
        index: usize,
        socket: std::os::unix::net::UnixStream,
        size: Size,
        process: Option<ManagedProcess>,
    ) -> Result<Client> {
        let connection = Arc::new(Connection {
            index,
            ..Default::default()
        });
        let client = self.display.insert_client(socket, connection.clone())?;
        self.peers
            .insert(index, Peer::new(connection, size, process));
        Ok(client)
    }
    fn reap(&mut self) {
        let mut gone = vec![];
        for (&index, peer) in &mut self.peers {
            if !peer.connection.gone.load(Ordering::Acquire) {
                continue;
            }
            // It may have closed a connection that it does not use.
            let mut windows = self.windows.iter().filter(|(id, _)| id.client == index);
            if windows.any(|(_, w)| w.x11().is_some()) {
                continue;
            }
            let since = peer.disconnected.get_or_insert_with(Instant::now);
            let status = match &mut peer.process {
                Some(process) => process.0.try_wait(),
                None => Ok(Some(Default::default())),
            };
            let result = match status {
                Ok(None) if since.elapsed() < CLIENT_EXIT_GRACE => continue,
                Ok(Some(status)) if !status.success() => {
                    Err(format!("Wayland client exited with {status}"))
                }
                Err(e) => Err(e.to_string()),
                _ => Ok(()),
            };
            gone.push(index);
            self.windows.retain(|id, _| id.client != index);
            self.pending.exits.insert(index, result);
        }
        for index in gone {
            if let Some(process) = self.peers.remove(&index).and_then(|p| p.process) {
                process.detach();
            }
            self.keep_clipboard(index);
        }
        self.release_missing_focus();
    }
    fn release_missing_focus(&mut self) {
        if self
            .focused
            .is_some_and(|id| !self.windows.contains_key(&id))
        {
            self.focus(None);
        }
        if self
            .hovering
            .is_some_and(|id| !self.windows.contains_key(&id))
        {
            self.leave();
        }
    }
    fn owner(&self, surface: &WlSurface) -> Option<WindowId> {
        self.windows
            .iter()
            .find(|(_, w)| w.owns(surface))
            .map(|(&id, _)| id)
    }
    // A dialog can outlive its role. Smithay compares ToplevelSurface
    // handles by wl_surface, which a client can reuse for a new role.
    fn toplevel_id(&self, top: &ToplevelSurface) -> Option<WindowId> {
        self.windows.iter().find_map(|(&id, window)| {
            (window.xdg()?.xdg_toplevel() == top.xdg_toplevel()).then_some(id)
        })
    }

    fn mapped_parent(&self, id: WindowId, surface: &WlSurface) -> Option<WindowId> {
        self.windows.iter().find_map(|(&key, window)| {
            (key.client == id.client
                && key != id
                && window.root() == Some(surface)
                && window.tree.mapped(surface))
            .then_some(key)
        })
    }

    // Smithay calls parent_changed for explicit requests. Keep its role
    // data authoritative for implicit changes too, including the comparison
    // it makes when a client later sets the same parent again.
    fn set_parent(top: &ToplevelSurface, parent: Option<WlSurface>) {
        with_states(top.wl_surface(), |states| {
            let role = states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .expect("xdg toplevel");
            role.lock().unwrap().parent = parent;
        });
    }

    fn unmap_toplevel(&mut self, id: WindowId) {
        // Activation can survive a rapid remap. The input sequence cannot.
        if self.focused == Some(id) {
            self.release_input();
        }
        if self.hovering == Some(id) {
            self.leave();
        }
        let window = self.windows.get_mut(&id).unwrap();
        let link = window.parent.take();
        let Some(top) = window.xdg().cloned() else {
            return;
        };
        let parent = if let Some(surface) = link {
            Self::set_parent(&top, None);
            let parent = self.mapped_parent(id, &surface);
            // Preserve the last link even when set_parent, buffer removal
            // and destruction all reach the host in the same dispatch.
            let change = parent.map_or(ParentChange::Set(None), ParentChange::Unmapped);
            self.pending.parents.insert(id, change);
            parent.map(|key| (key, surface))
        } else {
            None
        };
        // xdg-shell transfers a departing parent's children to its own
        // parent, or detaches them if no mapped ancestor remains.
        for (&child, window) in &mut self.windows {
            if child.client == id.client && window.parent.as_ref() == Some(top.wl_surface()) {
                window.parent = parent.as_ref().map(|(_, root)| root.clone());
                if let Some(other) = window.xdg() {
                    Self::set_parent(other, window.parent.clone());
                }
                self.pending.parents.insert(
                    child,
                    ParentChange::Set(parent.as_ref().map(|(key, _)| *key)),
                );
            }
        }
    }

    fn request(&mut self, req: Request) {
        match req {
            Request::Connect(client) => {
                let index = client.index;
                if let Err(e) = self.connect(client) {
                    self.pending.exits.insert(index, Err(format!("{e:#}")));
                }
            }
            Request::Compose(id, change) => self.compose(id, change),
            Request::Clipboard(text) => self.set_clipboard(text),
            Request::Input(id, input, press) => self.input(id, input, press),
            Request::Size(id, size) => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.size = size;
                    w.configure(self.focused == Some(id));
                    w.popups.resize(size);
                }
                // One shared output must accommodate the largest configured client.
                let size = self
                    .windows
                    .values()
                    .fold((1, 1), |(x, y), w| (x.max(w.size.0), y.max(w.size.1)));
                let mode = Mode {
                    size: size.into(),
                    refresh: 60_000,
                };
                if let Some(old) = self.output.current_mode()
                    && old != mode
                {
                    self.output.set_preferred(mode);
                    self.output
                        .change_current_state(Some(mode), None, None, None);
                    self.output.delete_mode(old);
                }
            }
            Request::Visible(id, visible) => {
                if !visible {
                    if self.focused == Some(id) {
                        self.focus(None);
                    }
                    if self.hovering == Some(id) {
                        self.leave();
                    }
                }
                if let Some(w) = self.windows.get_mut(&id) {
                    w.visible = visible;
                    if !visible {
                        w.popups.dismiss(&mut w.tree);
                    }
                }
            }
            Request::Close(id) => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.close();
                    self.sync_input();
                }
            }
            Request::Shutdown => self.stop = true,
        }
    }
}
// Folio supplies a frame. Respect clients that explicitly request their own.
impl XdgDecorationHandler for Server {
    fn new_decoration(&mut self, window: ToplevelSurface) {
        self.unset_mode(window);
    }
    fn unset_mode(&mut self, window: ToplevelSurface) {
        self.request_mode(window, DecorationMode::ServerSide);
    }
    fn request_mode(&mut self, window: ToplevelSurface, mode: DecorationMode) {
        window.with_pending_state(|state| state.decoration_mode = Some(mode));
        if let Some(id) = self.toplevel_id(&window) {
            self.windows.get_mut(&id).unwrap().decoration = Some(mode);
        }
        if window.is_initial_configure_sent() {
            window.send_pending_configure();
        }
    }
}

impl XdgShellHandler for Server {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.shell
    }
    fn new_toplevel(&mut self, top: ToplevelSurface) {
        let Some(client) = top.wl_surface().client() else {
            return;
        };
        let index = client.get_data::<Connection>().unwrap().index;
        let peer = self.peers.get_mut(&index).unwrap();
        let id = peer.take_id(index);
        let w = self
            .windows
            .entry(id)
            .or_insert_with(|| Window::new(peer.size));
        // Creation precedes the first buffer, which can require another
        // configure round trip. A frame in this dispatch replaces None.
        self.pending.windows.insert(id, Update::Present(None));
        w.top = Some(Top::Xdg(top));
        w.configure(self.focused == Some(id));
        if w.closing {
            w.close();
        }
    }
    fn title_changed(&mut self, top: ToplevelSurface) {
        let title = with_states(top.wl_surface(), |states| {
            let role = states.data_map.get::<XdgToplevelSurfaceData>();
            role.and_then(|role| role.lock().unwrap().title.clone())
        });
        if let Some(id) = self.toplevel_id(&top) {
            self.pending.titles.insert(id, title.unwrap_or_default());
        }
    }
    fn parent_changed(&mut self, top: ToplevelSurface) {
        let Some(id) = self.toplevel_id(&top) else {
            return;
        };
        let parent = top.parent().and_then(|surface| {
            let key = self.mapped_parent(id, &surface);
            if key.is_none() {
                Self::set_parent(&top, None);
            }
            key
        });
        self.windows.get_mut(&id).unwrap().parent = top.parent();
        self.pending.parents.insert(id, ParentChange::Set(parent));
    }
    fn toplevel_destroyed(&mut self, top: ToplevelSurface) {
        if let Some(id) = self.toplevel_id(&top) {
            self.unmap_toplevel(id);
            // Remove the role before clearing seat focus. Deactivating a
            // dead role would send a configure its client cannot acknowledge.
            let mut window = self.windows.remove(&id).unwrap();
            window.popups.dismiss(&mut window.tree);
            self.release_missing_focus();
            self.pending.windows.insert(id, Update::Closed);
        }
    }
    fn move_request(&mut self, top: ToplevelSurface, seat: WlSeat, serial: Serial) {
        self.window_drag(top, seat, serial, Drag::Move);
    }
    fn resize_request(
        &mut self,
        top: ToplevelSurface,
        seat: WlSeat,
        serial: Serial,
        edges: xdg_toplevel::ResizeEdge,
    ) {
        use xdg_toplevel::ResizeEdge::*;
        let kind = match edges {
            Top => Drag::Top,
            Bottom => Drag::Bottom,
            Left => Drag::Left,
            Right => Drag::Right,
            TopLeft => Drag::TopLeft,
            TopRight => Drag::TopRight,
            BottomLeft => Drag::BottomLeft,
            BottomRight => Drag::BottomRight,
            _ => return,
        };
        self.window_drag(top, seat, serial, kind);
    }
    fn minimize_request(&mut self, top: ToplevelSurface) {
        if let Some(id) = self.toplevel_id(&top) {
            self.pending.minimized.insert(id);
        }
    }
    fn new_popup(&mut self, popup: PopupSurface, positioner: PositionerState) {
        if let Some(parent) = popup.get_parent_surface()
            && let Some(id) = self.owner(&parent)
            && let Some(w) = self.windows.get_mut(&id)
            && w.visible
        {
            w.popups.add(popup, parent, positioner, w.size);
        } else {
            popup.send_popup_done();
        }
    }
    fn grab(&mut self, popup: PopupSurface, seat: WlSeat, serial: Serial) {
        if let Some(id) = self.owner(popup.wl_surface())
            && let Some(w) = self.windows.get_mut(&id)
        {
            if self.focused == Some(id)
                && self.seat.owns(&seat)
                && self.serials.contains(&serial)
                && let Some(root) = w.root().cloned()
                && w.popups.grab(&popup, &root)
            {
                return;
            }
            w.popups.remove(&popup, &mut w.tree, true);
        }
    }
    fn reposition_request(&mut self, popup: PopupSurface, p: PositionerState, token: u32) {
        if let Some(id) = self.owner(popup.wl_surface()) {
            let w = &self.windows[&id];
            w.popups.reposition(&popup, p, token, w.size);
        }
    }
    fn popup_destroyed(&mut self, popup: PopupSurface) {
        if let Some(id) = self.owner(popup.wl_surface())
            && let Some(w) = self.windows.get_mut(&id)
        {
            w.popups.remove(&popup, &mut w.tree, false);
        }
    }
}
impl CompositorHandler for Server {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        match client.get_data::<XWaylandClientData>() {
            Some(xwayland) => &xwayland.compositor_state,
            None => &client.get_data::<Connection>().unwrap().compositor,
        }
    }
    fn destroyed(&mut self, surface: &WlSurface) {
        self.drop_cursor(surface);
        self.x11.keep(surface, None);
        for w in self.windows.values_mut() {
            w.tree.remove(surface);
        }
    }
    fn commit(&mut self, surface: &WlSurface) {
        let (assignment, scale, transform, geometry, callbacks) = with_states(surface, |states| {
            let mut attrs = states.cached_state.get::<SurfaceAttributes>();
            let attrs = attrs.current();
            attrs.damage.clear();
            let geometry = states
                .cached_state
                .get::<SurfaceCachedState>()
                .current()
                .geometry;
            (
                attrs.buffer.take(),
                attrs.buffer_scale,
                attrs.buffer_transform,
                geometry,
                std::mem::take(&mut attrs.frame_callbacks),
            )
        });
        let Some(id) = self.owner(surface) else {
            // Cursors and dismissed popups still own their buffers.
            match assignment {
                Some(BufferAssignment::NewBuffer(buffer)) => {
                    let image = shm::capture(&buffer, scale, None).ok();
                    if x11::X11::is_window(surface) {
                        self.x11.keep(surface, image);
                    } else {
                        self.commit_cursor(surface, image);
                    }
                    buffer.release();
                }
                Some(BufferAssignment::Removed) => self.commit_cursor(surface, None),
                None => {}
            }
            for cb in callbacks {
                cb.done(self.time());
            }
            return;
        };
        let active = self.focused == Some(id);
        let w = self.windows.get_mut(&id).unwrap();
        w.callbacks.extend(callbacks);
        w.tree.dirty = true;
        let popup = w.popups.find(surface).cloned();
        let (top, root) = (w.xdg().cloned(), w.root() == Some(surface));
        // Hiding a window starts it over. Its next commit asks for a size again.
        let hiding =
            matches!(assignment, Some(BufferAssignment::Removed)) && w.tree.mapped(surface);
        if let Some(p) = &popup {
            if p.wl_surface() == surface && !hiding && !p.is_initial_configure_sent() {
                let _ = p.send_configure();
            }
        } else if let Some(top) = &top
            && root
            && !hiding
            && !top.is_initial_configure_sent()
        {
            w.configure(active);
            top.send_configure();
        }
        match assignment {
            Some(BufferAssignment::NewBuffer(buffer)) => {
                self.output.enter(surface);
                let result = if transform != wl_output::Transform::Normal {
                    Err(anyhow::anyhow!("Rotated Wayland buffers are not supported"))
                } else {
                    shm::capture(&buffer, scale, geometry)
                        .and_then(|image| w.tree.insert(surface, image))
                };
                if let Err(e) = result {
                    // A bad client must not tear down its neighbours.
                    surface.post_error(2u32, format!("{e:#}"));
                }
                buffer.release();
            }
            Some(BufferAssignment::Removed) => {
                self.output.leave(surface);
                let mapped = w.tree.mapped(surface);
                w.tree.remove(surface);
                if root {
                    w.popups.dismiss(&mut w.tree);
                    if mapped {
                        self.unmap_toplevel(id);
                    }
                } else if let Some(p) = popup
                    && p.wl_surface() == surface
                {
                    w.popups.remove(&p, &mut w.tree, false);
                }
            }
            None => {}
        }
    }
}
impl SeatHandler for Server {
    type KeyboardFocus = x11::Focus;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;
    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }
    fn cursor_image(&mut self, _: &Seat<Self>, image: CursorImageStatus) {
        self.set_cursor(image);
    }
    fn focus_changed(&mut self, _: &Seat<Self>, focus: Option<&x11::Focus>) {
        let surface = focus.and_then(|f| f.wl_surface());
        let surface = surface.as_deref();
        self.focus_clipboard(surface.and_then(|s| s.client()));
        self.focus_text(surface);
    }
}
impl OutputHandler for Server {}
impl ShmHandler for Server {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}
impl BufferHandler for Server {
    fn buffer_destroyed(&mut self, _: &WlBuffer) {}
}
impl DataDeviceHandler for Server {
    fn data_device_state(&mut self) -> &mut DataDeviceState {
        &mut self.data
    }
}
impl ClientDndGrabHandler for Server {}
delegate_output!(Server);
delegate_compositor!(Server);
delegate_xdg_shell!(Server);
delegate_xdg_decoration!(Server);
delegate_shm!(Server);
delegate_seat!(Server);
delegate_data_device!(Server);
