use super::{Canvas, Edit, Point, gpu};
use accesskit_winit::{Adapter, Event as AccessEvent, WindowEvent as AccessEventKind};
use anyhow::{Context, Result};
use std::sync::Arc;
use vello::{
    Renderer,
    util::{RenderContext, RenderSurface},
    wgpu::{PresentMode, SurfaceError},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, Ime, MouseButton, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{Key, ModifiersState},
    window::{CursorIcon, ResizeDirection, Window, WindowId},
};

enum HostEvent<M> {
    Message(M),
    Input(Input),
    Access(AccessEvent),
}
impl<M> From<AccessEvent> for HostEvent<M> {
    fn from(event: AccessEvent) -> Self {
        Self::Access(event)
    }
}
/// Who handles the native top-level window's frame and edge resizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decorations {
    System,
    Client,
}

pub enum Input {
    Access(accesskit::ActionRequest),
    Click(Point),
    Touch(Point),
    Scroll(Point, f64),
    Key(Key),
    Edit(Edit),
    Patch(String),
}
#[derive(Default)]
pub enum Command<M> {
    Ignore,
    #[default]
    Redraw,
    Minimize,
    Maximize,
    Close,
    Drag,
    Task(Box<dyn FnOnce() -> M + Send>),
}
impl<M> Command<M> {
    /// Tag a task result with the client that requested it. The active
    /// client may have changed by the time the event loop delivers it.
    pub fn map<N>(self, tag: impl FnOnce(M) -> N + Send + 'static) -> Command<N>
    where
        M: 'static,
    {
        match self {
            Self::Ignore => Command::Ignore,
            Self::Redraw => Command::Redraw,
            Self::Minimize => Command::Minimize,
            Self::Maximize => Command::Maximize,
            Self::Close => Command::Close,
            Self::Drag => Command::Drag,
            Self::Task(work) => Command::Task(Box::new(move || tag(work()))),
        }
    }
    pub fn requests_redraw(&self) -> bool {
        matches!(self, Self::Redraw | Self::Task(_))
    }
}

// Enter can move from one surface to a different confirmation action.
// Only the initial key press may activate it, even across redraws.
fn key_input(key: Key, repeat: bool, modifiers: ModifiersState, editing: bool) -> Option<Input> {
    if repeat && matches!(key, Key::Named(crate::NamedKey::Enter)) {
        return None;
    }
    if modifiers.control_key() && !modifiers.alt_key() {
        return matches!(&key, Key::Character(s) if s.eq_ignore_ascii_case("a"))
            .then_some(Input::Edit(Edit::SelectAll));
    }
    if editing
        && modifiers.shift_key()
        && let Some(Edit::Move(k, _)) = Edit::key(&key)
    {
        return Some(Input::Edit(Edit::Move(k, true)));
    }
    Some(Input::Key(key))
}

pub trait App {
    type Message: Send + 'static;
    /// A single sink per event loop for long-lived workers.
    fn connect(&mut self, _send: Box<dyn Fn(Self::Message) -> bool + Send>) {}
    fn message(&mut self, message: Self::Message) -> Command<Self::Message>;
    /// A background worker may request a fresh frame without owning a window.
    fn set_redraw(&mut self, _redraw: Box<dyn Fn() + Send>) {}
    fn draw(&mut self, canvas: &mut Canvas, width: f64, height: f64);
    /// Only the live window acknowledges the token captured for a submitted
    /// frame. Offscreen draws and failed surface acquisitions cannot do so.
    fn presentation_token(&self) -> Option<u64> {
        None
    }
    fn presented(&mut self, _token: u64) {}
    fn input(&mut self, event: Input) -> Command<Self::Message>;
}
struct Graphics {
    adapter: Adapter,
    surface: RenderSurface<'static>,
    window: Arc<Window>,
    renderer: Renderer,
    context: RenderContext,
    ime_allowed: bool,
}
impl Graphics {
    fn new<M: Send + 'static>(
        event_loop: &ActiveEventLoop,
        proxy: winit::event_loop::EventLoopProxy<HostEvent<M>>,
        title: &str,
        size: (u32, u32),
        decorations: Decorations,
    ) -> Result<Self> {
        let attributes = Window::default_attributes()
            .with_title(title)
            .with_visible(false)
            .with_decorations(decorations == Decorations::System)
            .with_min_inner_size(LogicalSize::new(360, 480))
            .with_inner_size(LogicalSize::new(size.0, size.1));
        let window = Arc::new(event_loop.create_window(attributes)?);
        let adapter = Adapter::with_event_loop_proxy(event_loop, &window, proxy);
        window.set_visible(true);
        let mut context = RenderContext::new();
        let s = window.inner_size();
        let surface = pollster::block_on(context.create_surface(
            window.clone(),
            s.width.max(1),
            s.height.max(1),
            PresentMode::AutoVsync,
        ))?;
        let renderer = gpu::renderer(&context.devices[surface.dev_id])?;
        Ok(Self {
            adapter,
            surface,
            window,
            renderer,
            context,
            ime_allowed: false,
        })
    }
    fn draw(&mut self, app: &mut impl App, c: &mut Canvas) -> Result<bool> {
        let s = self.window.inner_size();
        let (w, h) = (s.width, s.height);
        if w == 0 || h == 0 {
            return Ok(false);
        }
        let scale = self.window.scale_factor();
        let screen = &mut self.surface;
        if (w, h) != (screen.config.width, screen.config.height) {
            self.context.resize_surface(screen, w, h)
        }
        let frame = match screen.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(SurfaceError::Lost | SurfaceError::Outdated) => {
                self.context.resize_surface(screen, w, h);
                self.window.request_redraw();
                return Ok(false);
            }
            Err(SurfaceError::Timeout) => {
                self.window.request_redraw();
                return Ok(false);
            }
            Err(err) => return Err(err.into()),
        };
        let token = app.presentation_token();
        c.clear();
        app.draw(c, w as f64 / scale, h as f64 / scale);
        if self.ime_allowed != c.ime.is_some() {
            self.ime_allowed = c.ime.is_some();
            self.window.set_ime_allowed(self.ime_allowed);
        }
        if let Some((_, r)) = c.ime {
            self.window.set_ime_cursor_area(
                LogicalPosition::new(r.x0, r.y0),
                LogicalSize::new(r.width().max(1.), r.height().max(1.)),
            );
        }
        self.adapter.update_if_active(|| {
            c.access.tree(
                &self.window.title(),
                crate::rect(0., 0., w as f64 / scale, h as f64 / scale),
                scale,
            )
        });
        let d = &self.context.devices[screen.dev_id];
        gpu::paint(&mut self.renderer, d, c, &screen.target_view, w, h, scale)?;
        let mut encoder = d.device.create_command_encoder(&Default::default());
        screen.blitter.copy(
            &d.device,
            &mut encoder,
            &screen.target_view,
            &frame.texture.create_view(&Default::default()),
        );
        d.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        frame.present();
        if let Some(token) = token {
            app.presented(token);
        }
        Ok(true)
    }
}
/// Undecorated clients must initiate edge resizes from the original input
/// event so the compositor can validate the Wayland seat serial.
fn resize_edge(pos: Point, w: f64, h: f64) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let side = |a: f64, b: f64| {
        if a < 6. {
            -1
        } else if a >= b - 6. {
            1
        } else {
            0
        }
    };
    Some(match (side(pos.x, w), side(pos.y, h)) {
        (-1, -1) => NorthWest,
        (0, -1) => North,
        (1, -1) => NorthEast,
        (-1, 0) => West,
        (1, 0) => East,
        (-1, 1) => SouthWest,
        (0, 1) => South,
        (1, 1) => SouthEast,
        _ => return None,
    })
}

struct Host<A: App> {
    proxy: winit::event_loop::EventLoopProxy<HostEvent<A::Message>>,
    app: A,
    graphics: Option<Graphics>,
    canvas: Canvas,
    pos: Point,
    modifiers: ModifiersState,
    title: String,
    size: (u32, u32),
    decorations: Decorations,
    once: bool,
    error: Option<anyhow::Error>,
}
impl<A: App> Host<A> {
    fn edge(decorations: Decorations, window: &Window, pos: Point) -> Option<ResizeDirection> {
        if decorations == Decorations::System || window.is_maximized() {
            return None;
        }
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        resize_edge(pos, size.width, size.height)
    }
    fn input(&mut self, el: &ActiveEventLoop, input: Input) {
        if let Input::Click(p) | Input::Touch(p) = input
            && let Some(g) = &self.graphics
            && let Some(edge) = Self::edge(self.decorations, &g.window, p)
        {
            let _ = g.window.drag_resize_window(edge);
            return;
        }
        let input = match input {
            Input::Click(p) | Input::Touch(p)
                if self.canvas.ime.is_some_and(|(area, _)| area.contains(p)) =>
            {
                Input::Edit(Edit::Point(p))
            }
            other => other,
        };
        let command = self.app.input(input);
        self.command(el, command);
    }
    fn command(&mut self, el: &ActiveEventLoop, command: Command<A::Message>) {
        if let Some(g) = &self.graphics {
            if command.requests_redraw() {
                g.window.request_redraw();
            }
            match command {
                Command::Task(task) => {
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let _ = proxy.send_event(HostEvent::Message(task()));
                    });
                }
                Command::Redraw | Command::Ignore => {}
                Command::Close => el.exit(),
                Command::Maximize => g.window.set_maximized(!g.window.is_maximized()),
                Command::Minimize => g.window.set_minimized(true),
                Command::Drag => {
                    let _ = g.window.drag_window();
                }
            }
        }
    }
}
impl<A: App> ApplicationHandler<HostEvent<A::Message>> for Host<A> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.graphics.is_none() {
            match Graphics::new(
                el,
                self.proxy.clone(),
                &self.title,
                self.size,
                self.decorations,
            ) {
                Ok(g) => {
                    if !self.once {
                        let window = Arc::downgrade(&g.window);
                        self.app.set_redraw(Box::new(move || {
                            if let Some(w) = window.upgrade() {
                                w.request_redraw()
                            }
                        }));
                    }
                    g.window.request_redraw();
                    self.graphics = Some(g)
                }
                Err(err) => {
                    self.error = Some(err);
                    el.exit()
                }
            }
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Tear down Vulkan surfaces while the Wayland display is still alive.
        self.graphics = None;
    }
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.graphics = None
    }
    fn user_event(&mut self, el: &ActiveEventLoop, source: HostEvent<A::Message>) {
        let event = match source {
            HostEvent::Access(event) => event,
            HostEvent::Message(message) => {
                let command = self.app.message(message);
                return self.command(el, command);
            }
            HostEvent::Input(input) => return self.input(el, input),
        };
        let Some(g) = &self.graphics else { return };
        if event.window_id != g.window.id() {
            return;
        }
        match event.window_event {
            AccessEventKind::InitialTreeRequested => g.window.request_redraw(),
            AccessEventKind::AccessibilityDeactivated => {}
            AccessEventKind::ActionRequested(request)
                if request.target_tree == accesskit::TreeId::ROOT =>
            {
                self.input(el, Input::Access(request));
            }
            _ => {}
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(g) = self.graphics.as_mut() else {
            return;
        };
        g.adapter.process_event(&g.window, &event);
        let scale = g.window.scale_factor();
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                g.window.request_redraw()
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pos = Point::new(position.x / scale, position.y / scale);
                if self.decorations == Decorations::Client {
                    let cursor = Self::edge(self.decorations, &g.window, self.pos)
                        .map(CursorIcon::from)
                        .unwrap_or_default();
                    g.window.set_cursor(cursor)
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                use winit::event::MouseScrollDelta;
                let rows = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(p) => p.y / (scale * 48.),
                };
                if rows != 0. {
                    self.input(el, Input::Scroll(self.pos, -rows))
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.input(el, Input::Click(self.pos)),
            WindowEvent::Touch(t) if t.phase == TouchPhase::Started => self.input(
                el,
                Input::Touch(Point::new(t.location.x / scale, t.location.y / scale)),
            ),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::Ime(Ime::Preedit(s, cursor)) => {
                self.input(el, Input::Edit(Edit::Preedit(s, cursor)))
            }
            WindowEvent::Ime(Ime::Commit(s)) => self.input(el, Input::Edit(Edit::Insert(s))),
            WindowEvent::Ime(Ime::Disabled) => {
                self.input(el, Input::Edit(Edit::Preedit(String::new(), None)))
            }
            WindowEvent::Focused(false) if g.ime_allowed => {
                self.input(el, Input::Edit(Edit::Preedit(String::new(), None)))
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let Some(input) = key_input(
                    event.logical_key,
                    event.repeat,
                    self.modifiers,
                    g.ime_allowed,
                ) {
                    self.input(el, input)
                }
            }
            WindowEvent::RedrawRequested => match g.draw(&mut self.app, &mut self.canvas) {
                Ok(true) if self.once => {
                    eprintln!("Presented a native frame");
                    el.exit()
                }
                Err(err) => {
                    self.error = Some(err);
                    el.exit()
                }
                _ => {}
            },
            _ => {}
        }
    }
}

/// A producer can deliver validated protocol frames without touching the UI thread.
pub type Source = Box<dyn FnOnce(Box<dyn Fn(String) -> bool + Send>) + Send>;

pub fn run<A: App>(
    mut app: A,
    title: &str,
    size: (u32, u32),
    decorations: Decorations,
    once: bool,
    source: Option<Source>,
) -> Result<()> {
    let el = EventLoop::<HostEvent<A::Message>>::with_user_event()
        .build()
        .context("Start a Wayland/X11 session or use --snapshot")?;
    if !once {
        let proxy = el.create_proxy();
        app.connect(Box::new(move |message| {
            proxy.send_event(HostEvent::Message(message)).is_ok()
        }));
    }
    if let Some(source) = source {
        let proxy = el.create_proxy();
        std::thread::spawn(move || {
            source(Box::new(move |frame| {
                proxy
                    .send_event(HostEvent::Input(Input::Patch(frame)))
                    .is_ok()
            }))
        });
    }
    let mut host = Host {
        proxy: el.create_proxy(),
        app,
        graphics: None,
        canvas: Canvas::default(),
        pos: Point::ZERO,
        modifiers: ModifiersState::default(),
        title: title.into(),
        size,
        decorations,
        once,
        error: None,
    };
    el.run_app(&mut host)?;
    if let Some(err) = host.error {
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enter_is_a_single_activation_but_typing_and_navigation_repeat() {
        use crate::NamedKey::*;
        let input = |key, repeat| key_input(key, repeat, ModifiersState::empty(), true);
        assert!(input(Key::Named(Enter), true).is_none());
        assert!(matches!(
            input(Key::Named(Enter), false),
            Some(Input::Key(Key::Named(Enter)))
        ));
        for key in [
            Key::Character("x".into()),
            Key::Named(ArrowLeft),
            Key::Named(Backspace),
        ] {
            assert!(matches!(input(key.clone(), true), Some(Input::Key(k)) if k == key));
        }
    }

    #[test]
    fn resize_hit_regions_leave_client_interactive() {
        let edge = |x, y| resize_edge(Point::new(x, y), 800., 600.);
        assert_eq!(edge(0., 0.), Some(ResizeDirection::NorthWest));
        assert_eq!(edge(798., 599.), Some(ResizeDirection::SouthEast));
        assert_eq!(edge(12., 1.), Some(ResizeDirection::North));
        assert_eq!(edge(790., 18.), None);
        assert_eq!(edge(40., 35.), None);
    }
}
