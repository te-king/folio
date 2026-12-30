//! Frame gestures live above both HTML event dispatch and the Wayland seat.
//! Only a handle, empty title bar space, or a validated xdg request can start one.
use super::{Client, Content, view};
use crate::windows::{Area, Drag, HANDLES, Target};
use blitz_dom::{LocalName, QualName};
use blitz_traits::events::{BlitzPointerEvent, BlitzPointerId, MouseEventButton, UiEventData};
use folio_shell::{Gesture, WindowId};
use keyboard_types::{Key, NamedKey};

pub(super) struct Grab {
    pointer: BlitzPointerId,
    origin: (f32, f32),
    gesture: Gesture,
}

impl Client {
    fn area(&self) -> Area {
        let (w, h) = self.dom.viewport().logical_size();
        Area::new(w.floor() as i32, h.floor() as i32)
    }

    fn apply_frame(&mut self, key: WindowId) {
        if let Some(frame) = self.state.windows.shell.frame(key)
            && let Some(id) = self
                .dom
                .get_element_by_id(&self.state.windows.content(key).element())
        {
            let style = QualName::new(None, Default::default(), blitz_dom::local_name!("style"));
            self.dom
                .mutate()
                .set_attribute(id, style, &view::frame_style(frame.bounds, frame.z));
        }
    }

    pub(super) fn apply_layout(&mut self) {
        for key in self.state.windows.shell.shown().to_vec() {
            self.apply_frame(key);
        }
    }

    pub(super) fn resize_desktop(&mut self) {
        let area = self.area();
        if self.state.windows.shell.area() != area {
            self.cancel_grab();
            self.state.windows.shell.resize(area);
            self.update();
            self.apply_layout();
        }
    }

    fn handle_at(&self, p: &BlitzPointerEvent) -> Option<(WindowId, Drag)> {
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
                            .shell
                            .shown()
                            .iter()
                            .find(|&&w| self.state.windows.content(w).element() == key)?;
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
        kind: folio_wayland::WindowDrag,
    ) -> bool {
        if self.state.windows.guest() == Some(id)
            && self.state.dialog.is_none()
            && self.grab.is_none()
            && self.area().desktop()
            && let Some(key) = self.state.windows.lookup(Content::Native(id))
            && let Some(session) = &mut self.session
            && let Some(p) = session.take_press(id, press)
        {
            use folio_wayland::WindowDrag as D;
            let kind = match kind {
                D::Move => Drag::Move,
                D::Top => Drag::Top,
                D::Bottom => Drag::Bottom,
                D::Left => Drag::Left,
                D::Right => Drag::Right,
                D::TopLeft => Drag::TopLeft,
                D::TopRight => Drag::TopRight,
                D::BottomLeft => Drag::BottomLeft,
                D::BottomRight => Drag::BottomRight,
            };
            return self.start_grab(&p, key, kind);
        }
        false
    }

    fn start_grab(&mut self, p: &BlitzPointerEvent, key: WindowId, kind: Drag) -> bool {
        let Some(gesture) =
            self.state
                .windows
                .shell
                .begin_drag(key, kind, p.coords.client_x.round() as i32)
        else {
            return false;
        };
        self.dom.clear_hover();
        self.grab = Some(Grab {
            gesture,
            pointer: p.id,
            origin: (p.coords.client_x, p.coords.client_y),
        });
        if let Some(session) = &mut self.session {
            session.leave();
        }
        self.update();
        true
    }

    pub(super) fn redraw_frames(&mut self) {
        self.frame_dirty = true;
        self.state.wake.wake();
    }

    fn drag_frame(&mut self, p: &BlitzPointerEvent) {
        let Some(grab) = &mut self.grab else { return };
        let dx = (p.coords.client_x - grab.origin.0).round() as i32;
        let dy = (p.coords.client_y - grab.origin.1).round() as i32;
        let gesture = &mut grab.gesture;
        let first = !gesture.moved();
        let previous = gesture.target();
        let pointer = (!p.mods.contains(keyboard_types::Modifiers::SHIFT)).then_some((
            p.coords.client_x.round() as i32,
            p.coords.client_y.round() as i32,
        ));
        gesture.motion(&mut self.state.windows.shell, dx, dy, pointer);
        if !gesture.moved() {
            return;
        }
        let key = gesture.window();
        let target = gesture.target();
        if first {
            self.update();
        }
        self.apply_frame(key);
        if previous != target {
            self.preview(target);
        }
        self.redraw_frames();
    }

    fn preview(&mut self, target: Option<Target>) {
        let id = self.dom.get_element_by_id("snap-preview").unwrap();
        let style = QualName::new(None, Default::default(), blitz_dom::local_name!("style"));
        let css = target
            .map(|t| {
                let r = t.preview(self.area());
                format!(
                    "display:block;left:{}px;top:{}px;width:{}px;height:{}px",
                    r.x, r.y, r.width, r.height
                )
            })
            .unwrap_or_default();
        self.dom.mutate().set_attribute(id, style, &css);
    }

    fn finish_grab(&mut self) {
        if let Some(g) = self.grab.take()
            && g.gesture.target().is_some()
        {
            self.preview(None);
            g.gesture.finish(&mut self.state.windows.shell);
            self.update();
            self.apply_layout();
            self.redraw_frames();
        }
    }

    fn cancel_grab(&mut self) {
        if let Some(g) = self.grab.take()
            && g.gesture.moved()
        {
            self.preview(None);
            g.gesture.cancel(&mut self.state.windows.shell);
            self.update();
            self.apply_layout();
            self.redraw_frames();
        }
        if self.layout_deferred {
            self.commit_layout();
        }
    }

    pub(super) fn frame_event(&mut self, event: &UiEventData) -> bool {
        use UiEventData::*;
        if let Some(g) = &self.grab
            && (self.state.dialog.is_some()
                || self.state.windows.shell.active() != Some(g.gesture.window())
                || !self.area().desktop())
        {
            self.cancel_grab();
        }
        if let Some(g) = &self.grab {
            let pointer = g.pointer;
            match event {
                PointerMove(p) if p.id == pointer => self.drag_frame(p),
                PointerUp(p) if p.id == pointer && p.button == MouseEventButton::Main => {
                    self.drag_frame(p);
                    self.finish_grab();
                    self.dom
                        .set_pointer_hover_to(p.id, p.coords.client_x, p.coords.client_y);
                    self.commit_layout();
                }
                KeyDown(key) if key.key == Key::Named(NamedKey::Escape) => {
                    self.cancel_grab();
                }
                PointerCancel(p) if p.id == pointer => self.cancel_grab(),
                PointerLeave(p) if p.id == pointer => self.cancel_grab(),
                KeyUp(_) => return false,
                WindowBlur => {
                    self.cancel_grab();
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
            && self.area().desktop()
            && !self.session.as_ref().is_some_and(|s| s.grabbed())
            && let Some((window, kind)) = self.handle_at(p)
        {
            return self.start_grab(p, window, kind);
        }
        false
    }
}
