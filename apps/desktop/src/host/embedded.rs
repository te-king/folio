//! CSS owns the slot. The connection and latest image outlive individual DOM
//! nodes, so switching windows never restarts the client.
use super::frames::Press;
use crate::programs::Program;
use anyhow::Result;
use anyrender::{PaintScene, Scene};
use blitz_dom::{BaseDocument, BoundingRect, Widget};
use blitz_traits::events::{BlitzImeEvent, MouseEventButton, PointerCoords, UiEventData};
use folio_wayland::{
    Compose, Compositor, Frame, Input, Keyboard, Launch, PressId, Size, TextField, WindowId,
};
use kurbo::{Affine, Rect, RoundedRect};
use peniko::{Blob, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    ffi::OsString,
    rc::Rc,
};
use winit::platform::scancode::PhysicalKeyExtScancode;

fn element(id: WindowId) -> String {
    format!("wayland-{id}")
}

struct Image {
    layers: Vec<(ImageBrush, Affine)>,
    size: Size,
    origin: (i32, i32),
}
impl From<Frame> for Image {
    fn from(f: Frame) -> Self {
        let layers = f
            .layers
            .into_iter()
            .map(|layer| {
                let image = ImageData {
                    data: Blob::new(layer.pixels),
                    format: ImageFormat::Rgba8,
                    alpha_type: ImageAlphaType::AlphaPremultiplied,
                    width: layer.width,
                    height: layer.height,
                };
                let transform = Affine::translate((
                    layer.origin.0 as f64 - f.origin.0 as f64,
                    layer.origin.1 as f64 - f.origin.1 as f64,
                )) * Affine::scale(1. / layer.scale as f64);
                (ImageBrush::new(image), transform)
            })
            .collect();
        Self {
            layers,
            size: f.size,
            origin: f.origin,
        }
    }
}

/// Both drawing and hit testing use this same fitted rectangle. A client with
/// a fixed size can decline the configure without stretching its contents.
#[derive(Clone, Copy)]
struct Fit {
    left: f64,
    top: f64,
    scale: f64,
}
impl Fit {
    fn new(w: f64, h: f64, pw: i32, ph: i32) -> Self {
        let scale = (w / pw as f64).min(h / ph as f64);
        Self {
            left: (w - pw as f64 * scale) * 0.5,
            top: (h - ph as f64 * scale) * 0.5,
            scale,
        }
    }
}
impl Image {
    fn fit(&self, w: f64, h: f64) -> Fit {
        Fit::new(w, h, self.size.0, self.size.1)
    }
    fn point(&self, b: BoundingRect, point: PointerCoords, grabbed: bool) -> Option<(f64, f64)> {
        let fit = self.fit(b.width, b.height);
        let x = (point.client_x as f64 - b.x - fit.left) / fit.scale;
        let y = (point.client_y as f64 - b.y - fit.top) / fit.scale;
        if !grabbed && (x < 0. || y < 0. || x >= self.size.0 as f64 || y >= self.size.1 as f64) {
            return None;
        }
        Some((x + self.origin.0 as f64, y + self.origin.1 as f64))
    }
}

struct Slot {
    size: Option<Size>,
    visible: bool,
    image: Option<Image>,
}
struct Surface(Rc<RefCell<Slot>>);
impl Widget for Surface {
    fn paint(
        &mut self,
        _: &mut dyn anyrender::RenderContext,
        _: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Scene {
        let mut scene = Scene::new();
        if width == 0 || height == 0 {
            return scene;
        }
        let slot = self.0.borrow();
        let (w, h) = (width as f64, height as f64);
        if let Some(image) = &slot.image {
            let fit = image.fit(w, h);
            let transform = Affine::translate((fit.left, fit.top)) * Affine::scale(fit.scale);
            let clip = RoundedRect::new(
                0.,
                0.,
                image.size.0 as f64,
                image.size.1 as f64,
                13. * scale / fit.scale,
            );
            scene.push_clip_layer(Fill::NonZero, transform, &clip);
            for (brush, position) in &image.layers {
                let rect = Rect::new(0., 0., brush.image.width as f64, brush.image.height as f64);
                scene.fill(
                    Fill::NonZero,
                    transform * (*position),
                    brush.as_ref(),
                    None,
                    &rect,
                    Default::default(),
                );
            }
            scene.pop_layer();
        }
        scene
    }
}

pub(super) struct Session {
    pub display: Compositor,
    slots: BTreeMap<WindowId, Rc<RefCell<Slot>>>,
    /// Clients that connected by themselves. Their windows go by their titles.
    /// Each has the client that opened it, if known.
    external: BTreeMap<usize, Option<usize>>,
    hovering: Option<WindowId>,
    buttons: BTreeMap<u32, (PressId, Press)>,
    pub focused: Option<WindowId>,
}

impl Session {
    pub fn start(
        dom: &mut BaseDocument,
        argv: &[&[OsString]],
        channels: BTreeMap<usize, std::os::unix::net::UnixStream>,
        keyboard: Keyboard,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        dom.resolve_at_time_origin();
        let launches: Vec<_> = argv
            .iter()
            .enumerate()
            .map(|(i, args)| {
                let size = dom
                    .get_element_by_id(&element(WindowId::first(i)))
                    .and_then(|id| dom.get_node(id))
                    .map(|node| node.final_layout().size)
                    .map(|s| (s.width.round() as i32, s.height.round() as i32))
                    .filter(|&(w, h)| w > 0 && h > 0)
                    // A compact layout may not mount this client until it is activated.
                    .unwrap_or((800, 550));
                Launch::new(args, size)
            })
            .collect();
        let display = Compositor::start_with(&launches, channels, keyboard, wake)?;
        let mut session = Self {
            display,
            slots: BTreeMap::new(),
            external: BTreeMap::new(),
            hovering: None,
            buttons: BTreeMap::new(),
            focused: None,
        };
        for (i, launch) in launches.iter().enumerate() {
            let id = WindowId::first(i);
            session.add(id, Some(launch.size));
            session.bind(dom, id);
        }
        Ok(session)
    }
    /// Start another program. Its first window has this ID.
    pub fn launch(&mut self, program: &Program) -> Result<WindowId> {
        // The real size follows once the window has a place.
        let size = (800, 550);
        let client = self.display.launch(Launch {
            dir: program.dir.as_deref(),
            ..Launch::new(&program.argv, size)
        })?;
        let id = WindowId::first(client);
        self.add(id, Some(size));
        Ok(id)
    }
    pub fn add(&mut self, id: WindowId, size: Option<Size>) {
        self.slots.insert(
            id,
            Rc::new(RefCell::new(Slot {
                size,
                image: None,
                visible: true,
            })),
        );
    }
    pub fn remove(&mut self, id: WindowId) {
        if self.hovering == Some(id) {
            self.leave();
        }
        if self.focused == Some(id) {
            self.blur();
        }
        self.slots.remove(&id);
    }
    pub fn bind(&self, dom: &mut BaseDocument, id: WindowId) {
        if let Some(node) = dom.get_element_by_id(&element(id)) {
            dom.mutate()
                .set_custom_widget(node, Box::new(Surface(self.slots[&id].clone())));
        }
    }
    #[cfg(test)]
    pub fn dimensions(&self, id: WindowId) -> Option<Size> {
        self.slots.get(&id)?.borrow().image.as_ref().map(|i| i.size)
    }
    #[cfg(test)]
    pub fn layer_count(&self, id: WindowId) -> usize {
        self.slots[&id]
            .borrow()
            .image
            .as_ref()
            .map_or(0, |i| i.layers.len())
    }
    /// Configure from the resolved CSS rectangle before painting. Return
    /// whether visible clients already match it (fixed-size clients may not).
    pub fn sync_layout(&mut self, dom: &BaseDocument) -> bool {
        let mut ready = true;
        for (&key, slot) in &self.slots {
            let bounds = dom
                .get_element_by_id(&element(key))
                .and_then(|id| dom.get_client_bounding_rect(id))
                .filter(|r| r.width > 0. && r.height > 0.);
            let mut slot = slot.borrow_mut();
            // Use the same presented surface that supplies input and size.
            // A save prompt can temporarily replace the workspace.
            let visible = bounds.is_some();
            if slot.visible != visible {
                slot.visible = visible;
                self.display.control(key).set_visible(visible);
            }
            if let Some(r) = bounds {
                let size = (r.width.round() as i32, r.height.round() as i32);
                if Some(size) != slot.size {
                    slot.size = Some(size);
                    self.display.control(key).resize(size);
                }
                ready &= slot.image.as_ref().is_some_and(|image| image.size == size);
            }
        }
        if self
            .focused
            .is_some_and(|key| !self.slots[&key].borrow().visible)
        {
            self.blur();
        }
        ready
    }
    pub fn mapped(&self, id: WindowId) -> bool {
        self.slots
            .get(&id)
            .is_some_and(|slot| slot.borrow().image.is_some())
    }

    /// Only a map or unmap can affect focus. Ordinary repaints do not
    /// need to revisit the toplevel hierarchy.
    pub fn present(&self, id: WindowId, frame: Option<Frame>) -> bool {
        let Some(slot) = self.slots.get(&id) else {
            return false;
        };
        let mut slot = slot.borrow_mut();
        let changed = slot.image.is_some() != frame.is_some();
        slot.image = frame.map(Into::into);
        changed
    }
    fn send(&self, id: WindowId, input: Input) {
        self.display.control(id).input(input);
    }
    pub fn grabbed(&self) -> bool {
        !self.buttons.is_empty()
    }
    pub fn connected(&mut self, client: usize, opener: Option<usize>) {
        self.external.insert(client, opener);
    }
    pub fn opener(&self, id: WindowId) -> Option<usize> {
        *self.external.get(&id.client)?
    }
    pub fn disconnected(&mut self, client: usize) {
        self.external.remove(&client);
    }
    pub fn external(&self, id: WindowId) -> bool {
        self.external.contains_key(&id.client)
    }
    pub fn hovering(&self) -> bool {
        self.hovering.is_some()
    }
    pub fn leave(&mut self) {
        if let Some(id) = self.hovering.take() {
            self.send(id, Input::Leave);
        }
    }
    /// The guest has one Wayland pointer. Once captured, another touch
    /// cannot move it, release its buttons or cancel the gesture.
    pub fn other_pointer(&self, event: &UiEventData) -> bool {
        use UiEventData::*;
        let Some((_, press)) = self.buttons.values().next() else {
            return false;
        };
        matches!(event, PointerDown(p) | PointerMove(p) | PointerUp(p)
            | PointerCancel(p) | PointerLeave(p) if p.id != press.pointer)
    }
    pub fn cancel_presses(&mut self, cancelled: &BTreeSet<PressId>) {
        self.buttons
            .retain(|_, (press, _)| !cancelled.contains(press));
    }
    /// Hand the implicit client grab to the frame manager. Balance the
    /// original press now, since the shell will own the physical release.
    pub fn take_press(&mut self, id: WindowId, token: PressId) -> Option<Press> {
        if self.focused != Some(id)
            || self.buttons.len() != 1
            || self.buttons.get(&0x110)?.0 != token
        {
            return None;
        }
        self.send(
            id,
            Input::Button {
                code: 0x110,
                down: false,
            },
        );
        self.buttons.remove(&0x110).map(|(_, p)| p)
    }
    pub fn blur(&mut self) {
        self.buttons.clear();
        if let Some(id) = self.focused.take() {
            // The seat balances all held input when focus ends.
            self.send(id, Input::Focus(false));
        }
    }
    pub fn focus(&mut self, dom: &mut BaseDocument, next: Option<WindowId>) {
        if next != self.focused {
            self.blur();
        }
        if let Some(id) = next
            && let Some(slot) = self.slots.get(&id)
            && let Some(node) = dom.get_element_by_id(&element(id))
        {
            if !slot.borrow().visible {
                slot.borrow_mut().visible = true;
                self.display.control(id).set_visible(true);
            }
            if dom.get_focussed_node_id() != Some(node) {
                dom.set_focus_to(node);
            }
            if self.focused != Some(id) {
                self.focused = Some(id);
                self.send(id, Input::Focus(true));
            }
        }
    }
    fn point(&self, dom: &BaseDocument, coords: PointerCoords) -> Option<(WindowId, f64, f64)> {
        let grabbed = !self.buttons.is_empty();
        let hit = if grabbed {
            None
        } else {
            dom.element_from_point(coords.client_x, coords.client_y)
        };
        self.slots.iter().find_map(|(&key, slot)| {
            let node = dom.get_element_by_id(&element(key))?;
            if (grabbed && self.focused != Some(key)) || (!grabbed && hit != Some(node)) {
                return None;
            }
            let bounds = dom.get_client_bounding_rect(node)?;
            if bounds.width <= 0. || bounds.height <= 0. {
                return None;
            }
            let (x, y) = slot
                .borrow()
                .image
                .as_ref()?
                .point(bounds, coords, grabbed)?;
            Some((key, x, y))
        })
    }
    /// The text cursor in the desktop's coordinates.
    pub fn place(&self, dom: &BaseDocument, field: &TextField) -> Option<Rect> {
        let node = dom.get_element_by_id(&element(field.window))?;
        let bounds = dom.get_client_bounding_rect(node)?;
        let slot = self.slots.get(&field.window)?.borrow();
        let image = slot.image.as_ref()?;
        let fit = image.fit(bounds.width, bounds.height);
        let x = bounds.x + fit.left + (field.cursor.0 - image.origin.0) as f64 * fit.scale;
        let y = bounds.y + fit.top + (field.cursor.1 - image.origin.1) as f64 * fit.scale;
        let (w, h) = (field.size.0 as f64, field.size.1 as f64);
        Some(Rect::new(x, y, x + w * fit.scale, y + h * fit.scale))
    }
    pub fn hit(&self, dom: &BaseDocument, coords: PointerCoords) -> Option<WindowId> {
        self.point(dom, coords).map(|(id, _, _)| id)
    }
    fn motion(&mut self, dom: &mut BaseDocument, coords: PointerCoords) -> Option<WindowId> {
        if let Some((key, x, y)) = self.point(dom, coords) {
            // Guest motion bypasses Blitz. Retire its last pointer position
            // so a later layout cannot hover a control under the old point.
            dom.clear_hover();
            if self.hovering != Some(key) {
                self.leave();
            }
            self.send(key, Input::Motion(x, y));
            self.hovering = Some(key);
            Some(key)
        } else {
            self.leave();
            None
        }
    }
    pub fn input(&mut self, dom: &mut BaseDocument, event: &UiEventData) -> bool {
        use UiEventData::*;
        match event {
            PointerMove(p) => self.motion(dom, p.coords).is_some(),
            PointerDown(p) | PointerUp(p) => {
                let down = matches!(event, PointerDown(_));
                let code = match p.button {
                    MouseEventButton::Main => 0x110,
                    MouseEventButton::Secondary => 0x111,
                    MouseEventButton::Auxiliary => 0x112,
                    MouseEventButton::Fourth => 0x113,
                    MouseEventButton::Fifth => 0x114,
                };
                let Some(id) = self.motion(dom, p.coords) else {
                    return false;
                };
                if down {
                    if self.focused != Some(id) {
                        return false;
                    }
                    if let Entry::Vacant(entry) = self.buttons.entry(code)
                        && let Some(token) = self
                            .display
                            .control(id)
                            .input_with_token(Input::Button { code, down })
                    {
                        entry.insert((token, p.into()));
                    }
                } else {
                    if self.buttons.remove(&code).is_none() {
                        return false;
                    }
                    self.send(id, Input::Button { code, down });
                    if self.buttons.is_empty() {
                        self.motion(dom, p.coords);
                    }
                }
                true
            }
            PointerLeave(_) | PointerCancel(_) => {
                self.leave();
                if !self.buttons.is_empty() {
                    self.blur();
                }
                false
            }
            Wheel(w) => {
                let Some(id) = self.motion(dom, w.coords) else {
                    return false;
                };
                let (x, y) = w.delta.to_pixels(15.);
                self.send(id, Input::Axis(-x, -y));
                true
            }
            Ime(event) => {
                let Some(id) = self.focused else {
                    return false;
                };
                use BlitzImeEvent::*;
                let change = match event {
                    Enabled => return true,
                    Disabled => Compose::Preedit(String::new(), None),
                    Preedit(text, cursor) => Compose::Preedit(text.clone(), *cursor),
                    Commit(text) => Compose::Commit(text.clone()),
                    DeleteSurrounding {
                        before_bytes,
                        after_bytes,
                    } => Compose::Delete {
                        before: *before_bytes,
                        after: *after_bytes,
                    },
                };
                self.display.control(id).compose(change);
                true
            }
            KeyDown(k) | KeyUp(k) => {
                let Some(id) = self.focused else {
                    return false;
                };
                if !k.is_auto_repeating
                    && let Some(code) = k.code.to_scancode()
                {
                    self.send(
                        id,
                        Input::Key {
                            code,
                            down: matches!(event, KeyDown(_)),
                        },
                    );
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_accounts_for_letterboxing_cropping_and_pointer_grabs() {
        let image = Image {
            layers: vec![],
            size: (200, 100),
            origin: (8, 12),
        };
        let bounds = BoundingRect {
            x: 50.,
            y: 40.,
            width: 400.,
            height: 400.,
        };
        let point = |x, y| PointerCoords {
            page_x: x,
            page_y: y,
            screen_x: x,
            screen_y: y,
            client_x: x,
            client_y: y,
        };
        // The 400 by 200 image is inset by 100 on the top and bottom.
        assert_eq!(
            image.point(bounds, point(50., 140.), false),
            Some((8., 12.))
        );
        assert_eq!(
            image.point(bounds, point(250., 240.), false),
            Some((108., 62.))
        );
        assert_eq!(image.point(bounds, point(250., 100.), false), None);
        assert_eq!(
            image.point(bounds, point(250., 100.), true),
            Some((108., -8.))
        );
    }
}
