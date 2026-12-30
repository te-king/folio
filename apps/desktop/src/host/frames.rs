//! Frame gestures live above both HTML event dispatch and the Wayland seat.
//! Only a handle, empty title bar space, or a validated xdg request can start one.
use super::{Client, Window, view};
use crate::windows::{Area, Drag, HANDLES, Rect};
use blitz_dom::{LocalName, QualName};
use blitz_traits::events::{BlitzPointerEvent, BlitzPointerId, MouseEventButton, UiEventData};
use keyboard_types::{Key, NamedKey};

pub(super) struct Grab {
    window: Window,
    pointer: BlitzPointerId,
    kind: Drag,
    origin: (f32, f32),
    start: Rect,
    // Snapshot the responsive tiles before activation can change the document.
    tiles: Option<Vec<(Window, Rect)>>,
    moved: bool,
}

impl Client {
    fn area(&self) -> Area {
        let (w, h) = self.dom.viewport().logical_size();
        Area::new(w.floor() as i32, h.floor() as i32)
    }

    fn measure(&self, window: Window) -> Option<Rect> {
        let node = self.dom.get_element_by_id(&window.element())?;
        let b = self.dom.get_client_bounding_rect(node)?;
        (b.width > 0. && b.height > 0.).then_some(Rect {
            x: b.x.round() as i32,
            y: b.y.round() as i32,
            width: b.width.round() as i32,
            height: b.height.round() as i32,
        })
    }

    fn apply_frame(&mut self, window: Window) {
        if let Some((rect, z)) = self.state.windows.placement(window)
            && let Some(id) = self.dom.get_element_by_id(&window.element())
        {
            let style = QualName::new(None, Default::default(), blitz_dom::local_name!("style"));
            self.dom
                .mutate()
                .set_attribute(id, style, &view::frame_style(rect, z));
        }
    }

    pub(super) fn apply_layout(&mut self) {
        if self.state.windows.floating() {
            for window in self.state.windows.shown().to_vec() {
                self.apply_frame(window);
            }
        }
    }

    pub(super) fn resize_desktop(&mut self) {
        let area = self.area();
        if !area.desktop() {
            self.grab = None;
        }
        if self.state.windows.set_area(area) {
            self.grab = None;
            self.apply_layout();
        }
    }

    fn handle_at(&self, p: &BlitzPointerEvent) -> Option<(Window, Drag)> {
        let mut node = self
            .dom
            .element_from_point(p.coords.client_x, p.coords.client_y)?;
        let mut drag = None;
        loop {
            let current = self.dom.get_node(node)?;
            if let Some(element) = current.element_data() {
                match element.name.local.as_ref() {
                    "button" | "input" | "folio-surface" => return None,
                    "folio-window" => {
                        let key = element.attr(blitz_dom::local_name!("id"))?;
                        let window = self
                            .state
                            .windows
                            .shown()
                            .iter()
                            .find(|w| w.element() == key)?;
                        return Some((*window, drag?));
                    }
                    "header" => drag = Some(Drag::Move),
                    "i" => {
                        if let Some(edge) = element.attr(LocalName::from("data-edge")) {
                            drag = HANDLES
                                .iter()
                                .find(|(name, _)| *name == edge)
                                .map(|&(_, kind)| kind);
                        }
                    }
                    _ => {}
                }
            }
            node = current.parent?;
        }
    }

    pub(super) fn client_drag(
        &mut self,
        id: folio_wayland::WindowId,
        press: folio_wayland::PressId,
        kind: Drag,
    ) -> bool {
        if self.state.windows.guest() == Some(id)
            && self.state.dialog.is_none()
            && self.grab.is_none()
            && self.area().desktop()
            && !self.state.windows.expanded
            && let Some(session) = &mut self.session
            && let Some(p) = session.take_press(id, press)
        {
            return self.start_grab(&p, Window::Native(id), kind);
        }
        false
    }

    fn start_grab(&mut self, p: &BlitzPointerEvent, window: Window, kind: Drag) -> bool {
        let Some(start) = self.measure(window) else {
            return false;
        };
        let tiles = (!self.state.windows.floating()).then(|| {
            self.state
                .windows
                .shown()
                .iter()
                .filter_map(|&w| Some((w, self.measure(w)?)))
                .collect()
        });
        self.grab = Some(Grab {
            window,
            pointer: p.id,
            kind,
            origin: (p.coords.client_x, p.coords.client_y),
            start,
            tiles,
            moved: false,
        });
        if let Some(session) = &mut self.session {
            session.leave();
        }
        if let Window::Builtin(app) = window {
            self.state.active = app;
        }
        self.state.windows.activate(window);
        self.update();
        true
    }

    fn redraw_frames(&mut self) {
        self.frame_dirty = true;
        self.state.wake.wake();
    }

    fn drag_frame(&mut self, p: &BlitzPointerEvent) {
        let area = self.area();
        let Some(grab) = &mut self.grab else { return };
        let dx = (p.coords.client_x - grab.origin.0).round() as i32;
        let dy = (p.coords.client_y - grab.origin.1).round() as i32;
        if !grab.moved && dx.abs().max(dy.abs()) < 3 {
            return;
        }
        grab.moved = true;
        let window = grab.window;
        let rect = grab.start.drag(window, area, grab.kind, dx, dy);
        if let Some(tiles) = &mut grab.tiles
            && !self.state.windows.floating()
        {
            self.state.windows.float(area, std::mem::take(tiles));
            self.state.windows.position(window, rect);
            self.update();
        } else {
            self.state.windows.position(window, rect);
            self.apply_frame(window);
        }
        self.redraw_frames();
    }

    fn cancel_grab(&mut self) {
        if let Some(grab) = self.grab.take()
            && grab.moved
        {
            if grab.tiles.is_some() {
                self.state.windows.reset_placement();
                self.update();
            } else {
                self.state.windows.position(grab.window, grab.start);
                self.apply_frame(grab.window);
            }
            self.redraw_frames();
        }
    }

    pub(super) fn frame_event(&mut self, event: &UiEventData) -> bool {
        use UiEventData::*;
        if let Some(g) = &self.grab
            && (self.state.dialog.is_some()
                || self.state.windows.active != Some(g.window)
                || self.state.windows.expanded
                || !self.area().desktop())
        {
            self.grab = None;
        }
        if let Some(g) = &self.grab {
            let pointer = g.pointer;
            match event {
                PointerMove(p) if p.id == pointer => self.drag_frame(p),
                PointerUp(p) if p.id == pointer && p.button == MouseEventButton::Main => {
                    self.drag_frame(p);
                    self.grab = None;
                }
                KeyDown(key) if key.key == Key::Named(NamedKey::Escape) => {
                    self.cancel_grab();
                }
                PointerCancel(p) if p.id == pointer => self.cancel_grab(),
                PointerLeave(p) if p.id == pointer => self.grab = None,
                KeyUp(_) => return false,
                WindowBlur => {
                    self.grab = None;
                    return false;
                }
                _ => {}
            }
            return true;
        }

        if let PointerDown(p) = event
            && p.is_primary
            && p.button == MouseEventButton::Main
            && self.state.dialog.is_none()
            && !self.state.windows.expanded
            && self.area().desktop()
            && !self.session.as_ref().is_some_and(|s| s.grabbed())
            && let Some((window, kind)) = self.handle_at(p)
        {
            return self.start_grab(p, window, kind);
        }
        false
    }
}
