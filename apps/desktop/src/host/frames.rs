//! Frame gestures live above both HTML event dispatch and the Wayland seat.
//! Only a handle, empty title bar space, or a validated xdg request can start one.
use super::{Client, Window, view};
use crate::windows::{Area, Drag, HANDLES, Placement, Rect, Target};
use blitz_dom::{LocalName, QualName};
use blitz_traits::events::{BlitzPointerEvent, BlitzPointerId, MouseEventButton, UiEventData};
use keyboard_types::{Key, NamedKey};

pub(super) struct Grab {
    window: Window,
    pointer: BlitzPointerId,
    kind: Drag,
    origin: (f32, f32),
    start: Rect,
    saved: Option<Placement>,
    expanded: bool,
    target: Option<Target>,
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
        let resized = self.state.windows.set_area(area);
        if !area.desktop() || resized {
            self.cancel_grab();
        }
        if resized {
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
            && let Some(session) = &mut self.session
            && let Some(p) = session.take_press(id, press)
        {
            return self.start_grab(&p, Window::Native(id), kind);
        }
        false
    }

    fn start_grab(&mut self, p: &BlitzPointerEvent, window: Window, kind: Drag) -> bool {
        let Some(mut start) = self.measure(window) else {
            return false;
        };
        let saved = self.state.windows.saved(window);
        let expanded = self.state.windows.expanded;
        if expanded && kind != Drag::Move {
            return false;
        }
        if kind == Drag::Move && (expanded || saved.is_some_and(|f| f.snap.is_some())) {
            // Keep the same point along the title bar under the pointer on pull-away.
            let area = self.area();
            let free = saved.map_or_else(|| area.cascade(window, 0), |f| f.free.fit(window, area));
            let x = p.coords.client_x.round() as i32;
            let offset =
                ((x - start.x) as f64 * free.width as f64 / start.width as f64).round() as i32;
            start = Rect {
                x: x - offset,
                y: start.y,
                ..free
            }
            .fit(window, area);
        }
        let tiles = saved.is_none().then(|| {
            if expanded {
                return Vec::new();
            }
            self.state
                .windows
                .shown()
                .iter()
                .filter_map(|&w| Some((w, self.measure(w)?)))
                .collect()
        });
        // Blitz re-evaluates hover after layout. Forget the old pointer
        // position while the shell owns the drag, then restore it on release.
        self.dom.clear_hover();
        self.grab = Some(Grab {
            window,
            pointer: p.id,
            kind,
            origin: (p.coords.client_x, p.coords.client_y),
            start,
            saved,
            expanded,
            target: None,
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

    pub(super) fn redraw_frames(&mut self) {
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
        let first = !grab.moved;
        grab.moved = true;
        let window = grab.window;
        let rect = grab.start.drag(window, area, grab.kind, dx, dy);
        let target =
            if grab.kind == Drag::Move && !p.mods.contains(keyboard_types::Modifiers::SHIFT) {
                area.target(
                    window,
                    p.coords.client_x.round() as i32,
                    p.coords.client_y.round() as i32,
                )
            } else {
                None
            };
        let preview_changed = grab.target != target;
        grab.target = target;
        if first {
            self.state.windows.expanded = false;
            if let Some(tiles) = grab.tiles.take() {
                self.state.windows.float(area, tiles);
            }
        }
        self.state.windows.position(window, Placement::new(rect));
        if first && (grab.expanded || grab.saved.is_none()) {
            self.update();
        } else {
            self.apply_frame(window);
        }
        if preview_changed {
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
        let Some(g) = self.grab.take() else { return };
        if let Some(target) = g.target {
            self.preview(None);
            let mut placement = g.saved.unwrap_or_else(|| Placement::new(g.start));
            match target {
                Target::Snap(snap) => placement.snap = Some(snap),
                Target::Maximize => self.state.windows.expanded = true,
            }
            self.state.windows.position(g.window, placement);
            if self.state.windows.expanded {
                self.update();
            } else {
                self.apply_frame(g.window);
            }
            self.redraw_frames();
        }
    }

    fn cancel_grab(&mut self) {
        if let Some(grab) = self.grab.take()
            && grab.moved
        {
            self.preview(None);
            self.state.windows.expanded = grab.expanded;
            if let Some(placement) = grab.saved {
                self.state.windows.position(grab.window, placement);
            } else {
                self.state.windows.reset_placement();
            }
            if grab.expanded || grab.saved.is_none() {
                self.update();
            } else {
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
                || !self.area().desktop())
        {
            self.grab = None;
            self.preview(None);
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
                    self.save_layout();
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
