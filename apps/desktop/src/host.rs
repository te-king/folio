//! The shell and the snapshot renderer share the parser, resources and widgets.
mod embedded;
use embedded::Session;

use crate::{App, icons, state::Desktop, view};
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
pub fn snapshot(page: &str, w: u32, h: u32, path: &Path, argv: &[OsString]) -> Result<()> {
    let mut doc = parse(page, w, h);
    let _session = if argv.is_empty() {
        None
    } else {
        let session = Session::start(&mut doc, argv, || {})?;
        session.snapshot()?;
        Some(session)
    };
    let pixels = render(&mut doc, w, h);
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
struct Input<'a>(&'a mut Option<(Option<App>, String, String)>);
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
            DomEventData::KeyDown(k) if k.key == Key::Named(NamedKey::Enter) => attr("data-enter"),
            DomEventData::Submit(_) => {
                state.prevent_default();
                None
            }
            _ => None,
        };
        if let Some(cmd) = cmd {
            let app = match attr("data-app") {
                Some("calendar") => Some(App::Calendar),
                Some("files") => Some(App::Files),
                _ => None,
            };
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
            *self.0 = Some((app, cmd.to_string(), value));
        }
    }
}

struct Client {
    session: Option<Session>,
    dom: HtmlDocument,
    state: Desktop,
    previous: view::Parts,
}
impl Client {
    fn new(mut state: Desktop, w: u32, h: u32) -> Self {
        let previous = view::parts(&mut state);
        let dom = parse(&view::document(&previous), w, h);
        Self {
            session: None,
            dom,
            state,
            previous,
        }
    }
    fn embed(&mut self, argv: &[OsString]) -> Result<()> {
        let wake = self.state.wake.clone();
        self.session = Some(Session::start(&mut self.dom, argv, move || wake.wake())?);
        Ok(())
    }
    fn read_guest(&mut self) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        use folio_wayland::Update;
        match session.take() {
            Update::Idle => false,
            Update::Present(frame) => {
                session.present(frame);
                true
            }
            Update::Exited(result) => {
                self.session = None;
                self.state.guest_exited();
                if let Err(reason) = result {
                    self.state.error = Some(reason);
                }
                self.update()
            }
        }
    }
    fn update(&mut self) -> bool {
        let parts = view::parts(&mut self.state);
        let mut changed = false;
        for ((name, fragment), (_, old)) in parts.iter().zip(self.previous.iter()) {
            if fragment == old {
                continue;
            }
            let id = self
                .dom
                .get_element_by_id(name)
                .expect("static mount point");
            let focus = self.dom.get_focussed_node_id().and_then(|id| {
                self.dom
                    .get_node(id)?
                    .element_data()?
                    .attr(blitz_dom::local_name!("id"))
                    .map(str::to_owned)
            });
            self.dom.mutate().set_inner_html(id, fragment);
            if *name == "workspace"
                && let Some(session) = &mut self.session
            {
                session.rebind(&mut self.dom);
            }
            if *name == "dock" {
                attach(&mut self.dom);
            }
            if *name == "overlay"
                && let Some(editor) = self
                    .dom
                    .get_element_by_id("editor")
                    .or_else(|| self.dom.query_selector(".modal button").ok().flatten())
            {
                self.dom.set_focus_to(editor);
            } else if let Some(key) = focus
                && let Some(target) = self.dom.get_element_by_id(&key)
                && self.dom.get_focussed_node_id() != Some(target)
            {
                self.dom.set_focus_to(target);
            }
            changed = true;
        }
        self.previous = parts;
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
        self.dom.resolve_and_settle(now, waker);
        if let Some(session) = &mut self.session {
            session.sync_visibility(&self.dom);
        }
    }
    fn handle_ui_event(&mut self, event: UiEvent) {
        if self.state.dialog.is_none()
            && let Some(session) = &mut self.session
            && session.input(&mut self.dom, &event.data)
        {
            if matches!(
                event.data,
                blitz_traits::events::UiEventData::PointerDown(_)
            ) && !self.state.guest_active()
            {
                let _ = self.state.command(self.state.active, "guest-focus", "");
                self.update();
            }
            return;
        }
        if self.state.dialog.is_some()
            && let blitz_traits::events::UiEventData::KeyDown(k) = &event.data
            && k.key == Key::Named(NamedKey::Tab)
            && let Ok(items) = self.dom.query_selector_all(".modal input, .modal button")
            && !items.is_empty()
        {
            let current = items
                .iter()
                .position(|&id| Some(id) == self.dom.get_focussed_node_id());
            let step = if k.modifiers.contains(keyboard_types::Modifiers::SHIFT) {
                items.len() - 1
            } else {
                1
            };
            let next = current.map_or(0, |n| (n + step) % items.len());
            self.dom.set_focus_to(items[next]);
            return;
        }
        let mut action = None;
        EventDriver::new(&mut self.dom, Input(&mut action)).handle_ui_event(event);
        if let Some((app, cmd, value)) = action {
            if let Some(session) = &mut self.session {
                if cmd == "guest-close" && self.state.dialog.is_none() {
                    session.close();
                    return;
                }
                session.blur();
            }
            if cmd == "edit"
                && let Some(app) = app
            {
                self.state.edit(app, value);
                return;
            }
            if let Err(e) = self
                .state
                .command(app.unwrap_or(self.state.active), &cmd, &value)
            {
                self.state.error = Some(e.to_string());
            }
            self.update();
        }
    }
    fn poll(&mut self, cx: Option<Context<'_>>) -> bool {
        if let Some(ctx) = &cx {
            self.state.wake.register(ctx.waker());
        }
        let changed = self.dom.poll(cx);
        let guest_changed = self.read_guest();
        (self.state.poll() && self.update()) || guest_changed || changed
    }
}
pub fn launch(state: Desktop, w: u32, h: u32, argv: &[OsString]) -> Result<()> {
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
    shell.add_window(WindowConfig::with_attributes(
        Box::new(client),
        VelloWindowRenderer::new(),
        attr,
    ));
    event_loop.run_app(Box::new(shell))?;
    Ok(())
}

#[cfg(test)]
mod tests;
