//! The shell and the snapshot renderer share the parser, resources and widgets.
mod application;
mod embedded;
mod focus;
mod frames;
mod rendering;
mod switcher;
use crate::windows::{Content, FocusBatch, LayoutSession};
use embedded::Session;
use folio_wayland::{Update, WindowId};

use crate::{
    App, icons,
    state::{CommandEffect, Desktop},
    view,
};
use anyhow::Result;
use anyrender::{ImageRenderer, PaintScene};
use anyrender_vello::VelloWindowRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{
    BaseDocument, DocGuard, DocGuardMut, Document, DocumentConfig, EventDriver, EventHandler,
    NodeId,
};
use blitz_html::{HtmlDocument, HtmlProvider};
use blitz_shell::{BlitzApplication, BlitzShellProxy, WindowConfig, create_default_event_loop};
use blitz_traits::{
    events::{DomEvent, DomEventData, EventState, UiEvent},
    net::DataUriNetProvider,
    shell::{ColorScheme, Viewport},
};
use keyboard_types::{Key, NamedKey};
use std::{
    ffi::OsString,
    path::Path,
    sync::Arc,
    task::{Context, Waker},
};
use winit::{dpi::LogicalSize, window::WindowAttributes};

/// A native node sized by CSS. The HTML export has an inline SVG fallback.
struct Mark;
impl blitz_dom::Widget for Mark {
    fn paint(
        &mut self,
        _: &mut dyn anyrender::RenderContext,
        _: &blitz_dom::node::ComputedStyles,
        w: u32,
        h: u32,
        _: f64,
    ) -> anyrender::Scene {
        let mut scene = anyrender::Scene::new();
        let transform = kurbo::Affine::scale_non_uniform(w as f64 / 24., h as f64 / 24.);
        let path = kurbo::BezPath::from_svg(icons::BIRD).expect("static bird path");
        scene.fill(
            peniko::Fill::NonZero,
            transform,
            peniko::Color::from_rgb8(255, 111, 91),
            None,
            &path,
            Default::default(),
        );
        scene
    }
}
fn attach(doc: &mut BaseDocument) {
    if let Some(id) = doc.get_element_by_id("bird") {
        let mut m = doc.mutate();
        m.remove_and_drop_all_children(id);
        m.set_custom_widget(id, Box::new(Mark));
    }
}
fn parse(page: &str, w: u32, h: u32) -> HtmlDocument {
    let mut doc = HtmlDocument::from_html(
        page,
        DocumentConfig {
            viewport: Some(Viewport::new(w, h, 1., ColorScheme::Light)),
            html_parser_provider: Some(Arc::new(HtmlProvider)),
            net_provider: Some(DataUriNetProvider::shared(None)),
            ..Default::default()
        },
    );
    attach(&mut doc);
    doc
}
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
        let mut client = Client::new(state, w, h);
        client.layout = layout;
        let inspect = client.state.registrations.inspect.take();
        client.embed_ready(argv)?;
        if let Some(app) = inspect {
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
        render(&mut client.dom, w, h)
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
fn render(doc: &mut BaseDocument, w: u32, h: u32) -> Vec<u8> {
    doc.resolve_at_time_origin();
    let mut renderer = VelloCpuImageRenderer::new(w, h);
    let mut pixels = vec![0; w as usize * h as usize * 4];
    renderer.render(
        |scene| blitz_paint::paint_scene(scene, doc, 1., w, h, 0, 0),
        &mut pixels,
    );
    pixels
}
struct Intent {
    app: Option<App>,
    cmd: String,
    value: String,
    panel: bool,
}
struct Input<'a>(&'a mut Option<Intent>);
impl EventHandler for Input<'_> {
    fn handle_event(
        &mut self,
        chain: &[NodeId],
        event: &mut DomEvent,
        doc: &mut dyn Document,
        state: &mut EventState,
    ) {
        let dom = doc.inner();
        let attr = |name: &str| {
            chain.iter().find_map(|&id| {
                dom.get_node(id)?
                    .element_data()?
                    .attr(blitz_dom::LocalName::from(name))
            })
        };
        let cmd = match &event.data {
            DomEventData::Input(_) if attr("data-field").is_some() => Some("edit"),
            DomEventData::Click(_) => {
                attr("data-action").or_else(|| attr("data-app").map(|_| "activate"))
            }
            DomEventData::KeyDown(k) if k.key == Key::Named(NamedKey::Escape) => Some("cancel"),
            DomEventData::KeyDown(k)
                if k.key == Key::Named(NamedKey::Enter)
                    && !k.is_composing
                    && !k.is_auto_repeating =>
            {
                attr("data-enter").or_else(|| {
                    let (node, button) = focus::focused_button(&dom)?;
                    if !chain.contains(&node) {
                        return None;
                    }
                    button.attr(blitz_dom::LocalName::from("data-action"))
                })
            }
            DomEventData::Submit(_) => {
                state.prevent_default();
                None
            }
            _ => None,
        };
        if let Some(cmd) = cmd {
            let app = attr("data-app").and_then(App::from_key);
            let field = attr("data-field").unwrap_or("editor");
            let value = dom
                .get_element_by_id(field)
                .and_then(|id| dom.get_node(id)?.element_data()?.text_input_data())
                .map(|e| e.editor.text().to_string())
                .unwrap_or_default();
            if !matches!(cmd, "activate" | "edit") {
                state.prevent_default();
            }
            state.request_redraw();
            *self.0 = Some(Intent {
                app,
                cmd: cmd.to_string(),
                value,
                panel: attr("data-panel").is_some(),
            });
        }
    }
}

struct Client {
    // Close interaction sockets before the compositor waits for its children.
    state: Desktop,
    session: Option<Session>,
    dom: HtmlDocument,
    previous: view::Scene,
    grab: Option<frames::Grab>,
    frame_dirty: bool,
    layout_deferred: bool,
    switcher: Option<switcher::Switcher>,
    focused: bool,
    focus: focus::Focus,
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
            frame_dirty: false,
            layout_deferred: false,
            switcher: None,
            focused: true,
            focus: focus::Focus::default(),
            layout: None,
        };
        client.apply_keyboard(false);
        client
    }
    fn embed(&mut self, argv: &[&[OsString]]) -> Result<()> {
        let wake = self.state.wake.clone();
        let channels = self.state.registrations.channels()?;
        let session = Session::start(&mut self.dom, argv, channels.guests, move || wake.wake())?;
        self.state
            .connect_plugins(&session.display, channels.host)?;
        self.state.windows.sync_navigation(|id| session.mapped(id));
        self.session = Some(session);
        self.apply_keyboard(false);
        Ok(())
    }
    // Snapshot exports and tests wait for the reserved windows only.
    // Install their buffers through the same path as live updates.
    fn embed_ready(&mut self, argv: &[&[OsString]]) -> Result<()> {
        use std::time::{Duration, Instant};
        self.embed(argv)?;
        let session = self.session.as_ref().unwrap();
        let mut updates = folio_wayland::Changes::default();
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

    fn apply_guest_updates(&mut self, updates: folio_wayland::Changes) -> bool {
        if updates.is_empty() {
            return false;
        }
        // A local popup owns its own keyboard input. Its backing client
        // cannot take the editor away by mapping or unmapping a surface.
        let foreground = self
            .state
            .windows
            .guest()
            .filter(|_| self.state.dialog.is_none() && self.focused_popup().is_none());
        let session = self.session.as_mut().unwrap();
        if !updates.cancelled_presses.is_empty() {
            session.cancel_presses(&updates.cancelled_presses);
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
                        let title = self
                            .state
                            .windows
                            .names
                            .get(&WindowId::first(id.client))
                            .map_or("Application", String::as_str);
                        let title = format!("{title} · {}", id.number + 1);
                        self.state.guest_opened(id, title);
                        let restored = self.layout.as_mut().is_some_and(|store| {
                            store.restore_arrival(&mut self.state.windows, Content::Native(id))
                        });
                        if !restored && let Some(owner) = foreground {
                            self.state.windows.native.arriving(id, owner);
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
                    if mapped
                        && self.state.registrations.inspect == Some(App::Guest(id))
                        && self.state.dialog.is_none()
                    {
                        self.state.registrations.inspect = None;
                        self.state.windows.activate(Content::Native(id));
                        if let Err(e) = self.state.inspect(App::Guest(id)) {
                            self.state.error = Some(e.to_string());
                        }
                        rebuild = true;
                    }
                }
                Update::Closed => {
                    // A toplevel may be destroyed before it produces its first frame.
                    if let Some(layout) = &mut self.layout {
                        layout.forget(Content::Native(id));
                    }
                    session.remove(id);
                    closed.push(id);
                    rebuild = true;
                }
            }
        }
        let focus_changed = rebuild || !focus.is_empty();
        let keyboard_changed = foreground
            .is_some_and(|id| focus.first_frames.contains(&id) || focus.unmapped.contains(&id));
        if focus_changed {
            let owner = foreground.filter(|id| {
                self.state.dialog.is_none() && !updates.exits.contains_key(&id.client)
            });
            rebuild |= self.state.windows.resolve_native_focus(owner, focus, |id| {
                session.mapped(id) && !updates.exits.contains_key(&id.client)
            });
        }
        for id in closed {
            self.state.guest_exited(id);
        }
        for (index, result) in updates.exits {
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
        if rebuild {
            self.layout_deferred = true;
        }
        let mut refresh = rebuild;
        if rebuild || (focus_changed && self.state.closing_clients()) {
            let previous = self.state.quit_window();
            let result = self.state.after_guest_updates(|id| session.mapped(id));
            // Link and hint changes can reorder the candidates without
            // changing the displayed prompt. A map or unmap still needs
            // keyboard synchronization even when the target stays put.
            refresh |= repaint
                || !matches!(result, Ok(CommandEffect::Unchanged))
                || previous != self.state.quit_window();
            if refresh {
                self.finish_command(result);
            }
        }
        // An active surface can lose or regain input without changing
        // the layout. A hint alone can invalidate a tentative choice.
        if !refresh && focus_changed && (self.check_switcher() || keyboard_changed) {
            self.apply_keyboard(false);
            refresh = true;
        }
        let drag = updates
            .drag
            .is_some_and(|(id, press, kind)| self.client_drag(id, press, kind));
        refresh || repaint || drag
    }

    fn finish_command(&mut self, result: Result<CommandEffect>) {
        match result {
            Err(e) => self.state.error = Some(e.to_string()),
            Ok(CommandEffect::Unchanged) => {}
            Ok(CommandEffect::Quit) => {
                // A process exit may follow surface destruction before
                // Blitz handles the asynchronous host close.
                self.layout = None;
                self.dom.shell_provider.request_window_close();
                return;
            }
            Ok(CommandEffect::Commit) => self.commit_layout(),
            Ok(CommandEffect::CloseGuest(id)) => {
                if let Some(session) = &self.session {
                    session.display.control(id).close();
                }
            }
            Ok(CommandEffect::Reset) => {
                if let Some(layout) = &mut self.layout {
                    layout.reset();
                }
                self.commit_layout();
            }
        }
        self.update();
    }

    fn commit_layout(&mut self) {
        self.layout_deferred = true;
        self.flush_layout();
    }

    // A native lifecycle change can arrive during a drag or a quit. Save
    // the surviving windows on cancellation, never the temporary view or
    // an increasingly empty workspace on the way out.
    fn flush_layout(&mut self) {
        if !self.layout_deferred || self.grab.is_some() || self.state.closing_clients() {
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
        if self.state.dialog.is_none()
            && let Some(content) = self.state.windows.commit_selection()
        {
            self.state.context = content.app();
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
            self.state.wake.register(w);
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
        let keyboard = matches!(
            event.data,
            KeyDown(_) | KeyUp(_) | Ime(_) | Paste(_) | AppleStandardKeybinding(_)
        );
        if !self.focused && keyboard {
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
        {
            return;
        }
        if let KeyDown(k) = &event.data
            && k.key == Key::Named(NamedKey::Escape)
        {
            if self.state.closing_clients() {
                let result = self.state.command(self.state.context, "cancel", "");
                self.finish_command(result);
                return;
            }
            if self.state.dialog.is_none()
                && self.switcher.is_none()
                && let Some(app) = self.focused_popup()
            {
                let result = self.state.panel_command(app, "dismiss", "");
                self.finish_command(result);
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
                    self.state.activate_owner(App::Guest(id));
                    self.apply_keyboard(false);
                } else if let Some(node) = self
                    .dom
                    .element_from_point(p.coords.client_x, p.coords.client_y)
                {
                    self.focus_pressed_content(node);
                }
            }
            _ if keyboard => self.apply_keyboard(false),
            _ => {}
        }
        if (self.state.dialog.is_none() || self.state.closing_clients())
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
        let mut action = None;
        EventDriver::new(&mut self.dom, Input(&mut action)).handle_ui_event(event);
        if let Some(Intent {
            app,
            cmd,
            value,
            panel,
        }) = action
        {
            if cmd == "edit" {
                if let Some(app) = app
                    && self.state.dialog.is_none()
                    && self.state.windows.active() == Some(self.state.panel_target(app))
                {
                    self.previous.record_edit(app, &value);
                    self.state.edit(app, value);
                    self.update();
                }
                return;
            }
            let owner = app.unwrap_or_else(|| {
                if cmd == "ask"
                    && let Some(id) = self.state.windows.guest()
                {
                    App::Guest(id)
                } else {
                    self.state.context
                }
            });
            // Fix the command owner before draining client updates. A
            // queued hint can change where a show, minimize or close
            // lands. A new toplevel can also invalidate a quit review.
            if !self.state.closing_clients() {
                let reviewing = matches!(self.state.dialog, Some(crate::state::Dialog::Quit(_)));
                self.read_guest();
                if reviewing && self.state.dialog.is_none() {
                    return;
                }
            }
            let result = if panel {
                self.state.panel_command(owner, &cmd, &value)
            } else {
                self.state.command(owner, &cmd, &value)
            };
            self.finish_command(result);
        }
    }
    fn poll(&mut self, cx: Option<Context<'_>>) -> bool {
        if let Some(ctx) = &cx {
            self.state.wake.register(ctx.waker());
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
    layout: Option<LayoutSession>,
) -> Result<()> {
    let event_loop = create_default_event_loop();
    let (proxy, receiver) = BlitzShellProxy::new(event_loop.create_proxy());
    let mut shell = BlitzApplication::new(proxy, receiver);
    let attr = WindowAttributes::default()
        .with_title("Folio")
        .with_surface_size(LogicalSize::new(w, h))
        .with_min_surface_size(LogicalSize::new(320, 480));
    let mut client = Client::new(state, w, h);
    if !argv.is_empty() {
        client.embed(argv)?;
    }
    client.layout = layout;
    client.commit_layout();
    shell.add_window(WindowConfig::with_attributes(
        Box::new(client),
        VelloWindowRenderer::new(),
        attr,
    ));
    event_loop.run_app(Box::new(application::Application(shell)))?;
    Ok(())
}

#[cfg(test)]
mod tests;
