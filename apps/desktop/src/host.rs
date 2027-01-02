//! The shell and the snapshot renderer share the parser, resources and widgets.
mod application;
mod embedded;
mod exchange;
mod focus;
mod frames;
mod input;
mod launcher;
mod rendering;
mod switcher;
use crate::windows::{Content, FocusBatch, LayoutSession};
use embedded::Session;
use folio_wayland::{Changes, Update, WindowId};
use input::{Intent, Trigger};

use crate::document::{attach, parse, render};
use crate::{
    App, glass,
    state::{Desktop, Effect, actions::Action},
    view,
};
use anyhow::Result;

use blitz_dom::{BaseDocument, DocGuard, DocGuardMut, Document, NodeId};
use blitz_html::HtmlDocument;
use blitz_shell::{BlitzApplication, BlitzShellProxy, WindowConfig, create_default_event_loop};
use blitz_traits::events::UiEvent;
use keyboard_types::{Key, NamedKey};
use std::{
    ffi::OsString,
    path::Path,
    task::{Context, Waker},
};
use winit::{
    dpi::LogicalSize,
    platform::{
        wayland::{EventLoopExtWayland, WindowAttributesWayland},
        x11::WindowAttributesX11,
    },
    window::{PlatformWindowAttributes, WindowAttributes},
};

pub fn snapshot(
    state: Desktop,
    w: u32,
    h: u32,
    path: &Path,
    argv: &[&[OsString]],
    layout: Option<LayoutSession>,
) -> Result<()> {
    let pixels = if argv.is_empty() {
        render(&mut parse(&view::page(&state), w, h), w, h)
    } else {
        render(&mut settle(state, w, h, argv, layout)?.dom, w, h)
    };
    image::save_buffer_with_format(
        path,
        &pixels,
        w,
        h,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )?;
    Ok(())
}
/// A desktop whose programs have drawn and, if asked for, shown their controls.
fn settle(
    state: Desktop,
    w: u32,
    h: u32,
    argv: &[&[OsString]],
    layout: Option<LayoutSession>,
) -> Result<Client> {
    let mut client = Client::new(state, w, h);
    client.layout = layout;
    // The first frame would start this without waiting for the answer.
    let inspect = client.state.plugins.registrations.inspect.take();
    client.embed_ready(argv)?;
    if let Some(index) = inspect {
        let app = App::Guest(WindowId::first(index));
        client.state.inspect_for_export(app)?;
        client.update();
    }
    // Reconcile additional toplevels and their resize replies using the
    // same CSS bounds as the live host. Animation or a fixed-size client
    // cannot hold a snapshot open indefinitely.
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        client.read_guest();
        client.dom.resolve_at_time_origin();
        let session = client.session.as_mut().unwrap();
        let ready = session.sync_layout(&client.dom);
        let remaining = deadline.saturating_duration_since(Instant::now());
        let wait = if ready {
            remaining.min(Duration::from_millis(50))
        } else {
            remaining
        };
        if wait.is_zero() || !session.display.wait_for_updates(wait) {
            break;
        }
    }
    Ok(client)
}
struct Client {
    // Close interaction sockets before the compositor waits for its children.
    state: Desktop,
    session: Option<Session>,
    dom: HtmlDocument,
    previous: view::Scene,
    grab: Option<frames::Grab>,
    press: Option<input::Press>,
    frame_dirty: bool,
    layout_deferred: bool,
    switcher: Option<switcher::Switcher>,
    focused: bool,
    focus: focus::Focus,
    exchange: exchange::Exchange,
    layout: Option<LayoutSession>,
}
impl Client {
    fn new(mut state: Desktop, w: u32, h: u32) -> Self {
        state
            .windows
            .shell
            .resize(crate::windows::Area::new(w as i32, h as i32));
        state.prepare_previews();
        let previous = view::scene(&state);
        let dom = parse(&previous.document(), w, h);
        let mut client = Self {
            session: None,
            dom,
            state,
            previous,
            grab: None,
            press: None,
            frame_dirty: false,
            layout_deferred: false,
            switcher: None,
            focused: true,
            focus: focus::Focus::default(),
            exchange: Default::default(),
            layout: None,
        };
        client.apply_keyboard(false);
        client
    }
    fn embed(&mut self, argv: &[&[OsString]]) -> Result<()> {
        let wake = self.state.outbox.wake.clone();
        let channels = self.state.plugins.registrations.channels()?;
        let keyboard = self.state.keyboard.clone();
        let session = Session::start(&mut self.dom, argv, channels.guests, keyboard, move || {
            wake.wake()
        })?;
        if let Some(warning) =
            self.state
                .plugins
                .connect(&session.display, channels.host, &self.state.outbox)?
        {
            self.state.error = Some(warning);
        }
        self.state.windows.sync_navigation(|id| session.mapped(id));
        self.session = Some(session);
        self.apply_keyboard(false);
        Ok(())
    }
    /// Wait for the first frame of every launch, as snapshots and tests need.
    fn embed_ready(&mut self, argv: &[&[OsString]]) -> Result<()> {
        use std::time::{Duration, Instant};
        self.embed(argv)?;
        let session = self.session.as_ref().unwrap();
        let mut updates = Changes::default();
        let start = Instant::now();
        for index in 0..argv.len() {
            let id = WindowId::first(index);
            let frame = session
                .display
                .wait_for_frame(id, Duration::from_secs(8).saturating_sub(start.elapsed()))?;
            updates.windows.insert(id, Update::Present(Some(frame)));
        }
        self.apply_guest_updates(updates);
        Ok(())
    }
    fn read_guest(&mut self) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        self.apply_guest_updates(session.display.take())
    }
    fn apply_guest_updates(&mut self, updates: Changes) -> bool {
        if updates.is_empty() {
            return false;
        }
        // A panel over the window has its own keyboard focus. The program
        // below cannot take that away by opening or closing windows.
        let foreground = self
            .state
            .windows
            .guest()
            .filter(|_| self.state.dialog.is_none() && self.focused_popup().is_none());
        let session = self.session.as_mut().unwrap();
        session.cancel_presses(&updates.cancelled_presses);
        if let Some(text) = updates.clipboard {
            self.program_copied(text);
        }
        if let Some(field) = updates.text_field {
            self.text_field(field);
        }
        if let Some(cursor) = updates.cursor {
            self.set_cursor(cursor);
        }
        let session = self.session.as_mut().unwrap();
        for (client, opener) in updates.connected {
            session.connected(client, opener);
        }
        for (client, pid) in updates.pids {
            self.state.watching.launched(client, pid);
        }
        for (&id, title) in &updates.titles {
            self.state.watching.titled(id, title);
        }
        let repaint = !updates.windows.is_empty();
        let mut rebuild = !updates.exits.is_empty();
        let mut focus = FocusBatch {
            parents: updates.parents,
            modal: updates.modal,
            minimized: updates.minimized,
            ..Default::default()
        };
        let mut closed = Vec::new();
        for (id, update) in updates.windows {
            match update {
                Update::Present(frame) => {
                    if !self.state.windows.names.contains_key(&id) {
                        let names = &self.state.windows.names;
                        let title = match names.get(&WindowId::first(id.client)) {
                            Some(title) => format!("{title} · {}", id.number + 1),
                            None => "Application".into(),
                        };
                        self.state.guest_opened(id, title);
                        if let Some(layout) = &self.layout {
                            layout.place(&mut self.state.windows, Content::Window(App::Guest(id)));
                        }
                        if let Some(owner) = foreground {
                            self.state.windows.native.arriving(id, owner);
                            // A program started from the one in front.
                            if session.opener(id) == Some(owner.client) {
                                self.state.windows.activate(Content::Window(App::Guest(id)));
                            }
                        }
                        session.add(id, frame.as_ref().map(|image| image.size));
                        rebuild = true;
                    }
                    let mapped = frame.is_some();
                    if session.present(id, frame) {
                        if mapped {
                            focus.first_frames.insert(id);
                        } else {
                            focus.unmapped.insert(id);
                        }
                    }
                    let inspect = &mut self.state.plugins.registrations.inspect;
                    if mapped
                        && inspect.map(WindowId::first) == Some(id)
                        && self.state.dialog.is_none()
                    {
                        *inspect = None;
                        self.state.windows.activate(Content::Window(App::Guest(id)));
                        if let Err(e) = self.state.inspect(App::Guest(id)) {
                            self.state.error = Some(e.to_string());
                        }
                        rebuild = true;
                    }
                }
                Update::Closed => {
                    session.remove(id);
                    closed.push(id);
                    rebuild = true;
                }
            }
        }
        for (id, title) in updates.titles {
            if session.external(id)
                && !title.trim().is_empty()
                && let Some(name) = self.state.windows.names.get_mut(&id)
                && *name != title
            {
                *name = title;
                rebuild = true;
            }
        }
        let exits = updates.exits;
        let focus_changed = rebuild || !focus.is_empty();
        let keyboard_changed = foreground
            .is_some_and(|id| focus.first_frames.contains(&id) || focus.unmapped.contains(&id));
        if focus_changed {
            let owner = foreground
                .filter(|id| self.state.dialog.is_none() && !exits.contains_key(&id.client));
            rebuild |= self.state.windows.resolve_native_focus(owner, focus, |id| {
                session.mapped(id) && !exits.contains_key(&id.client)
            });
        }
        for id in closed {
            self.state.guest_exited(id);
        }
        for (index, result) in exits {
            session.disconnected(index);
            self.state.watching.exited(index);
            let ids: Vec<_> = self
                .state
                .windows
                .names
                .keys()
                .filter(|id| id.client == index)
                .copied()
                .collect();
            for id in ids {
                session.remove(id);
                self.state.guest_exited(id);
            }
            if let Err(reason) = result {
                self.state.error = Some(reason);
            }
        }
        let quitting = self.state.quit_window();
        let mut refresh = rebuild;
        if quitting.is_some() && (rebuild || focus_changed) {
            let effect = self.state.continue_quit(|id| session.mapped(id));
            refresh |= repaint || effect != Effect::None || quitting != self.state.quit_window();
            if refresh {
                self.layout_deferred = true;
                self.finish(Ok(effect));
            }
        } else if rebuild {
            self.finish(Ok(Effect::Commit));
        }
        // The active window can lose or regain input while the layout stays
        // the same, and a hint alone can invalidate a tentative switch.
        if !refresh && focus_changed && (self.check_switcher() || keyboard_changed) {
            self.apply_keyboard(false);
            refresh = true;
        }
        let drag = updates
            .drag
            .is_some_and(|(id, press, kind)| self.client_drag(id, press, kind));
        refresh || repaint || drag
    }

    fn finish(&mut self, result: Result<Effect>) {
        match result {
            Err(e) => self.state.error = Some(e.to_string()),
            Ok(Effect::None) => {}
            Ok(Effect::Commit) => self.commit_layout(),
            Ok(Effect::CloseClient(id)) => {
                if let Some(session) = &self.session {
                    session.display.control(id).close();
                }
            }
            Ok(Effect::Launch(program)) => {
                if let Err(e) = self.start_program(program) {
                    self.state.error = Some(format!("{e:#}"));
                }
            }
            Ok(Effect::Quit) => {
                // Keep the layout from before the windows started closing.
                self.layout = None;
                self.dom.shell_provider.request_window_close();
                return;
            }
        }
        self.update();
    }
    fn commit_layout(&mut self) {
        self.layout_deferred = true;
        self.flush_layout();
    }
    /// A program may open or close windows during a drag or while Folio is
    /// closing. Save when that ends, not the temporary arrangement.
    fn flush_layout(&mut self) {
        if !self.layout_deferred || self.grab.is_some() || self.state.quitting() {
            return;
        }
        self.layout_deferred = false;
        if let Some(session) = &mut self.layout {
            session.commit(&self.state.windows);
        }
    }
    fn update(&mut self) -> bool {
        self.flush_layout();
        self.check_switcher();
        let editor = self.remember_editor();
        self.focus.prune(&self.state.windows);
        if self.state.dialog.is_none() {
            self.state.windows.commit_selection();
        }
        self.state.prepare_previews();
        let changed = self.reconcile(view::scene(&self.state));
        self.apply_keyboard(editor.is_some_and(|id| self.dom.get_node(id).is_none()));
        changed
    }
}
impl Document for Client {
    fn inner(&self) -> DocGuard<'_> {
        self.dom.inner()
    }
    fn inner_mut(&mut self) -> DocGuardMut<'_> {
        self.dom.inner_mut()
    }
    fn resolve_and_settle(&mut self, now: blitz_traits::time::Timestamp, waker: Option<&Waker>) {
        if let Some(w) = waker {
            self.state.outbox.wake.register(w);
        }
        self.read_guest();
        self.resize_desktop();
        self.dom.resolve_and_settle(now, waker);
        if let Some(session) = &mut self.session {
            session.sync_layout(&self.dom);
        }
    }
    fn handle_ui_event(&mut self, event: UiEvent) {
        use blitz_traits::events::UiEventData::*;
        let click = input::Click::begin(&mut self.press, &event.data);
        let keyboard = matches!(
            event.data,
            KeyDown(_) | KeyUp(_) | Ime(_) | Paste(_) | AppleStandardKeybinding(_)
        );
        if !self.focused && (keyboard || matches!(event.data, PointerDown(_))) {
            return;
        }
        if matches!(event.data, PointerDown(_) | WindowBlur | KeyDown(_)) {
            self.remember_editor();
        }
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.other_pointer(&event.data))
            || self.switch_event(&event.data)
            || self.frame_event(&event.data)
            || self.launcher_event(&event.data)
        {
            return;
        }
        if let KeyDown(k) = &event.data
            && k.key == Key::Named(NamedKey::Escape)
        {
            if self.state.quitting() {
                let result = self
                    .state
                    .dispatch(self.state.target(), Action::Cancel, "", false);
                self.finish(result);
                return;
            }
            if self.state.dialog.is_none()
                && self.switcher.is_none()
                && let Some(app) = self.focused_popup()
            {
                let result = self.state.dispatch(app, Action::Dismiss, "", true);
                self.finish(result);
                return;
            }
        }
        match &event.data {
            WindowBlur | WindowFocus => {
                self.focused = matches!(event.data, WindowFocus);
                if !self.focused
                    && let Some(session) = &mut self.session
                {
                    session.leave();
                }
                self.apply_keyboard(false);
            }
            PointerDown(p) if self.state.dialog.is_none() && self.focused => {
                if let Some(id) = self
                    .session
                    .as_ref()
                    .and_then(|s| s.hit(&self.dom, p.coords))
                {
                    self.state.panels.focused = None;
                    self.state.windows.activate(Content::Window(App::Guest(id)));
                    self.apply_keyboard(false);
                } else if let Some(node) = self
                    .dom
                    .element_from_point(p.coords.client_x, p.coords.client_y)
                {
                    let popup = self
                        .previous
                        .windows
                        .iter()
                        .filter_map(|w| w.panel.as_ref())
                        .find(|panel| {
                            panel.presentation == crate::state::Presentation::Popup
                                && self.within(node, &format!("panel-{}", panel.app.key()))
                        })
                        .map(|panel| panel.app);
                    self.state.panels.focused = popup;
                    if let Some(app) = popup {
                        self.state.windows.activate(app.owner());
                        self.apply_keyboard(false);
                    }
                }
            }
            _ if keyboard => self.apply_keyboard(false),
            _ => {}
        }
        if (self.state.dialog.is_none() || self.state.quitting())
            && self.focused
            && let Some(session) = &mut self.session
            && session.input(&mut self.dom, &event.data)
        {
            if self.state.dialog.is_none() && matches!(event.data, PointerDown(_)) {
                self.update();
                self.commit_layout();
            }
            return;
        }
        if self.traverse(&event.data) {
            return;
        }
        if let Some(Intent {
            app,
            trigger,
            value,
            panel,
        }) = self.html_input(event, click)
        {
            let text = match trigger {
                Trigger::Command(text) => text,
                Trigger::Edit(field) => {
                    if let Some(launcher) = self.state.launcher_mut() {
                        launcher.search(&value);
                        self.update();
                        self.show_selected_program();
                        return;
                    }
                    if let Some(app) = app
                        && self.state.dialog.is_none()
                        && self.state.windows.active() == Some(self.state.panels.target(app))
                    {
                        self.previous.record_edit(app, &field, &value);
                        self.state.edit(app, &field, value);
                        self.update();
                    }
                    return;
                }
            };
            let owner = app.unwrap_or_else(|| self.state.target());
            // A queued update can change where this command lands.
            let quitting = self.state.quitting();
            self.read_guest();
            if quitting && !self.state.quitting() {
                return;
            }
            let result = Action::decode(owner, &text)
                .and_then(|action| self.state.dispatch(owner, action, &value, panel));
            self.finish(result);
        }
    }
    fn poll(&mut self, cx: Option<Context<'_>>) -> bool {
        if let Some(ctx) = &cx {
            self.state.outbox.wake.register(ctx.waker());
        }
        let changed = self.dom.poll(cx);
        let guest_changed = self.read_guest();
        let frame_changed = std::mem::take(&mut self.frame_dirty);
        (self.state.poll() && self.update()) || guest_changed || changed || frame_changed
    }
}
pub fn launch(
    state: Desktop,
    w: u32,
    h: u32,
    argv: &[&[OsString]],
    startup: &[String],
    layout: Option<LayoutSession>,
) -> Result<()> {
    let event_loop = create_default_event_loop();
    let (proxy, receiver) = BlitzShellProxy::new(event_loop.create_proxy());
    let mut shell = BlitzApplication::new(proxy, receiver);
    // The name of the desktop entry, by which the outer desktop finds the icon.
    let id = "io.github.te_king.Folio";
    let platform: Box<dyn PlatformWindowAttributes> = if event_loop.is_wayland() {
        Box::new(WindowAttributesWayland::default().with_name(id, "folio"))
    } else {
        Box::new(WindowAttributesX11::default().with_name(id, "folio"))
    };
    let attr = WindowAttributes::default()
        .with_platform_attributes(platform)
        .with_title("Folio")
        .with_surface_size(LogicalSize::new(w, h))
        .with_min_surface_size(LogicalSize::new(320, 480));
    let mut client = Client::new(state, w, h);
    if !argv.is_empty() {
        client.embed(argv)?;
    }
    client.layout = layout;
    client.start_programs(startup);
    client.commit_layout();
    shell.add_window(WindowConfig::with_attributes(
        Box::new(client),
        glass::Renderer::new(),
        attr,
    ));
    event_loop.run_app(Box::new(application::Application::new(shell)))?;
    Ok(())
}

#[cfg(test)]
mod tests;
