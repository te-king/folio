use super::{
    Input, Mailbox, ManagedProcess, Request, Size, Update, shm,
    tree::{Tree, belongs_to},
};
use anyhow::{Context, Result, bail};
use smithay::{
    backend::input::{Axis, AxisSource, ButtonState, KeyState},
    delegate_compositor, delegate_data_device, delegate_output, delegate_seat, delegate_shm,
    delegate_xdg_decoration, delegate_xdg_shell,
    input::{
        Seat, SeatHandler, SeatState,
        keyboard::FilterResult,
        pointer::{AxisFrame, ButtonEvent, CursorImageStatus, MotionEvent},
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        calloop::{
            EventLoop, Interest, Mode as PollMode, PostAction,
            channel::{Channel, Event},
            generic::Generic,
        },
        wayland_protocols::xdg::{
            decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode,
            shell::server::xdg_toplevel,
        },
        wayland_server::{
            Client, Display,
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
        output::{OutputHandler, OutputManagerState},
        selection::{
            SelectionHandler,
            data_device::{
                ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
            },
        },
        shell::xdg::{
            PopupSurface, PositionerState, SurfaceCachedState, ToplevelSurface, XdgShellHandler,
            XdgShellState,
            decoration::{XdgDecorationHandler, XdgDecorationState},
        },
        shm::{ShmHandler, ShmState},
    },
};
use std::{
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct Connection {
    compositor: CompositorClientState,
    gone: AtomicBool,
}
impl ClientData for Connection {
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {
        self.gone.store(true, Ordering::Release);
    }
}

struct Server {
    compositor: CompositorState,
    shell: XdgShellState,
    shm: ShmState,
    seat_state: SeatState<Self>,
    seat: Seat<Self>,
    data: DataDeviceState,
    output: Output,
    window: Option<ToplevelSurface>,
    tree: Tree,
    size: Size,
    mailbox: Arc<Mailbox>,
    start: Instant,
    callbacks: Vec<WlCallback>,
    focused: bool,
    visible: bool,
    stop: bool,
    error: Option<anyhow::Error>,
}
pub(super) fn run(
    socket: UnixStream,
    size: Size,
    rx: Channel<Request>,
    mailbox: Arc<Mailbox>,
    mut process: ManagedProcess,
) -> Result<()> {
    let mut display = Display::<Server>::new()?;
    let mut dh = display.handle();
    let mut seat_state = SeatState::new();
    let mut seat = seat_state.new_wl_seat(&dh, "Folio");
    seat.add_pointer();
    seat.add_keyboard(Default::default(), 400, 30)
        .context("Initializing XKB keyboard")?;
    let _decorations = XdgDecorationState::new::<Server>(&dh);
    let _outputs = OutputManagerState::new_with_xdg_output::<Server>(&dh);
    let output = Output::new(
        "Folio-1".into(),
        PhysicalProperties {
            size: (310, 175).into(),
            subpixel: Subpixel::Unknown,
            make: "Folio".into(),
            model: "Embedded".into(),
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
    let mut server = Server {
        compositor: CompositorState::new::<Server>(&dh),
        shell: XdgShellState::new::<Server>(&dh),
        data: DataDeviceState::new::<Server>(&dh),
        shm: ShmState::new::<Server>(&dh, vec![]),
        seat_state,
        seat,
        output,
        window: None,
        tree: Tree::default(),
        size,
        mailbox,
        start: Instant::now(),
        callbacks: vec![],
        focused: false,
        visible: true,
        stop: false,
        error: None,
    };
    let connection = Arc::new(Connection::default());
    dh.insert_client(socket, connection.clone())?;
    let mut events = EventLoop::<Server>::try_new()?;
    // Register a duplicate of the poll descriptor. This leaves Display owned
    // here so we can dispatch and flush after either source wakes the loop.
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
    events
        .handle()
        .insert_source(rx, |message, _, state| match message {
            Event::Msg(Request::Input(input)) => state.input(input),
            Event::Msg(Request::Size(size)) => state.resize(size),
            Event::Msg(Request::Visible(visible)) => state.visible = visible,
            Event::Msg(Request::Close) => {
                if let Some(window) = &state.window {
                    window.send_close();
                }
            }
            Event::Msg(Request::Shutdown) | Event::Closed => state.stop = true,
        })
        .map_err(|e| e.error)?;
    let mut frame_at = Instant::now();
    loop {
        let delay = if !server.visible || server.callbacks.is_empty() {
            None
        } else {
            Some(frame_at.saturating_duration_since(Instant::now()))
        };
        events.dispatch(delay, &mut server)?;
        display.dispatch_clients(&mut server)?;
        if let Some(e) = server.error.take() {
            return Err(e);
        }
        if server.tree.dirty
            && let Some(window) = &server.window
        {
            let frame = server.tree.frame(window.wl_surface());
            server.mailbox.update(Update::Present(frame));
        }
        if server.stop {
            if let Some(window) = &server.window {
                window.send_close();
            }
            display.flush_clients()?;
            break;
        }
        if connection.gone.load(Ordering::Acquire) {
            break;
        }
        if server.visible && !server.callbacks.is_empty() && Instant::now() >= frame_at {
            let now = server.time();
            for cb in server.callbacks.drain(..) {
                cb.done(now);
            }
            frame_at = Instant::now() + Duration::from_micros(16_667);
        }
        display.flush_clients()?;
    }
    drop(display);
    // Give a regular xdg client time to finish its own shutdown.
    for _ in 0..20 {
        if let Some(status) = process.0.try_wait()? {
            if !status.success() && !server.stop {
                bail!("Wayland client exited with {status}")
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

impl Server {
    fn time(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }
    fn resize(&mut self, size: Size) {
        if self.size == size {
            return;
        }
        let previous = self.output.current_mode();
        let mode = Mode {
            size: size.into(),
            refresh: 60_000,
        };
        self.output.set_preferred(mode);
        self.output
            .change_current_state(Some(mode), None, None, None);
        if let Some(previous) = previous {
            self.output.delete_mode(previous);
        }
        self.size = size;
        if let Some(window) = &self.window {
            window.with_pending_state(|pending| pending.size = Some(size.into()));
            if window.is_initial_configure_sent() {
                window.send_pending_configure();
            }
        }
    }
    fn input(&mut self, event: Input) {
        let Some(window) = &self.window else { return };
        let surface = window.wl_surface().clone();
        let keyboard = self.seat.get_keyboard().unwrap();
        let pointer = self.seat.get_pointer().unwrap();
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.time();
        match event {
            Input::Focus(focus) => {
                self.focused = focus;
                if !focus {
                    for code in keyboard.pressed_keys() {
                        keyboard.input::<(), _>(
                            self,
                            code,
                            KeyState::Released,
                            SERIAL_COUNTER.next_serial(),
                            time,
                            |_, _, _| FilterResult::Forward,
                        );
                    }
                }
                keyboard.set_focus(self, focus.then_some(surface), serial);
            }
            Input::Key { code, down } if self.focused => {
                keyboard.input::<(), _>(
                    self,
                    (code + 8).into(),
                    if down {
                        KeyState::Pressed
                    } else {
                        KeyState::Released
                    },
                    serial,
                    time,
                    |_, _, _| FilterResult::Forward,
                );
            }
            Input::Key { .. } => {}
            Input::Motion(x, y) => {
                let target = self.tree.hit(x, y);
                pointer.motion(
                    self,
                    target,
                    &MotionEvent {
                        location: (x, y).into(),
                        serial,
                        time,
                    },
                );
                pointer.frame(self);
            }
            Input::Leave => {
                let location = pointer.current_location();
                pointer.motion(
                    self,
                    None,
                    &MotionEvent {
                        location,
                        serial,
                        time,
                    },
                );
                pointer.frame(self);
            }
            Input::Button { code, down } => {
                pointer.button(
                    self,
                    &ButtonEvent {
                        button: code,
                        serial,
                        time,
                        state: if down {
                            ButtonState::Pressed
                        } else {
                            ButtonState::Released
                        },
                    },
                );
                pointer.frame(self);
            }
            Input::Axis(x, y) => {
                let mut axis = AxisFrame::new(time).source(AxisSource::Wheel);
                if x != 0. {
                    axis = axis.value(Axis::Horizontal, x);
                }
                if y != 0. {
                    axis = axis.value(Axis::Vertical, y);
                }
                pointer.axis(self, axis);
                pointer.frame(self);
            }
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
        if window.is_initial_configure_sent() {
            window.send_pending_configure();
        }
    }
}
impl XdgShellHandler for Server {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.shell
    }
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        if self.window.is_some() {
            surface.send_close();
            return;
        }
        surface.with_pending_state(|pending| {
            pending.size = Some(self.size.into());
            pending.states.set(xdg_toplevel::State::Maximized);
            pending.states.set(xdg_toplevel::State::Activated);
        });
        self.window = Some(surface);
    }
    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if self.window.as_ref() == Some(&surface) {
            self.window = None;
            self.tree = Tree::default();
            self.mailbox.update(Update::Present(None));
        }
    }
    fn new_popup(&mut self, s: PopupSurface, _: PositionerState) {
        s.send_popup_done();
    }
    fn grab(&mut self, _: PopupSurface, _: WlSeat, _: Serial) {}
    fn reposition_request(&mut self, s: PopupSurface, _: PositionerState, _: u32) {
        s.send_popup_done();
    }
}
impl CompositorHandler for Server {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<Connection>().unwrap().compositor
    }
    fn destroyed(&mut self, surface: &WlSurface) {
        self.tree.remove(surface);
    }
    fn commit(&mut self, surface: &WlSurface) {
        let (assignment, scale, transform, geometry) = with_states(surface, |states| {
            let mut attrs = states.cached_state.get::<SurfaceAttributes>();
            let attrs = attrs.current();
            self.callbacks.append(&mut attrs.frame_callbacks);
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
            )
        });
        let window = self
            .window
            .as_ref()
            .filter(|w| belongs_to(surface.clone(), w.wl_surface()));
        if let Some(w) = window {
            if surface == w.wl_surface() && !w.is_initial_configure_sent() {
                w.send_configure();
            }
            self.tree.dirty = true;
        }
        match assignment {
            Some(BufferAssignment::NewBuffer(buffer)) => {
                // A cursor or transient surface must never replace the root.
                if let Some(window) = window
                    && window.ensure_configured()
                {
                    self.output.enter(surface);
                    if transform != wl_output::Transform::Normal {
                        self.error =
                            Some(anyhow::anyhow!("Rotated Wayland buffers are not supported"));
                    } else {
                        if let Err(e) = shm::capture(&buffer, scale, geometry)
                            .and_then(|image| self.tree.insert(surface, image))
                        {
                            self.error = Some(e);
                        }
                    }
                }
                buffer.release();
            }
            Some(BufferAssignment::Removed) => {
                self.output.leave(surface);
                self.tree.remove(surface);
            }
            _ => {}
        }
    }
}
impl SeatHandler for Server {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;
    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }
    fn cursor_image(&mut self, _: &Seat<Self>, _: CursorImageStatus) {}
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
impl SelectionHandler for Server {
    type SelectionUserData = ();
}
impl DataDeviceHandler for Server {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data
    }
}
impl ClientDndGrabHandler for Server {}
impl ServerDndGrabHandler for Server {
    fn send(&mut self, _: String, _: OwnedFd, _: Seat<Self>) {}
}
delegate_output!(Server);
delegate_compositor!(Server);
delegate_xdg_shell!(Server);
delegate_xdg_decoration!(Server);
delegate_shm!(Server);
delegate_seat!(Server);
delegate_data_device!(Server);
