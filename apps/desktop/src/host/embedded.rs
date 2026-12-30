//! CSS owns the slot. The connection and latest image outlive individual DOM
//! nodes, so switching windows never restarts the client.
use anyhow::{Context, Result};
use anyrender::{PaintScene, Scene};
use blitz_dom::{BaseDocument, BoundingRect, Widget};
use blitz_traits::events::{MouseEventButton, PointerCoords, UiEventData};
use folio_wayland::{Control, Frame, Guest, Input, Size};
use kurbo::{Affine, Rect, RoundedRect};
use peniko::{Blob, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use std::{cell::RefCell, ffi::OsString, rc::Rc, time::Duration};
use winit::platform::scancode::PhysicalKeyExtScancode;

const ID: &str = "wayland";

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

#[derive(Default)]
struct Slot {
    size: Size,
    control: Option<Control>,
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
        let mut slot = self.0.borrow_mut();
        let (w, h) = (width as f64, height as f64);
        let size = ((w / scale).round() as i32, (h / scale).round() as i32);
        if size != slot.size {
            slot.size = size;
            if let Some(control) = &slot.control {
                control.resize(size);
            }
        }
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
    guest: Guest,
    slot: Rc<RefCell<Slot>>,
    hovering: bool,
    buttons: Vec<u32>,
    focused: bool,
    visible: bool,
}
fn bind(dom: &mut BaseDocument, slot: &Rc<RefCell<Slot>>) {
    if let Some(id) = dom.get_element_by_id(ID) {
        dom.mutate()
            .set_custom_widget(id, Box::new(Surface(slot.clone())));
    }
}
impl Session {
    pub fn start(
        dom: &mut BaseDocument,
        argv: &[OsString],
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let slot = Rc::new(RefCell::new(Slot::default()));
        bind(dom, &slot);
        dom.resolve_at_time_origin();
        let id = dom
            .get_element_by_id(ID)
            .context("Missing Wayland surface")?;
        let layout = dom
            .get_node(id)
            .context("Missing layout")?
            .final_layout()
            .size;
        let size = (layout.width.round() as i32, layout.height.round() as i32);
        let guest = Guest::start(argv, size, wake)?;
        slot.borrow_mut().size = size;
        slot.borrow_mut().control = Some(guest.control());
        Ok(Self {
            guest,
            slot,
            hovering: false,
            buttons: vec![],
            focused: false,
            visible: true,
        })
    }
    pub fn rebind(&mut self, dom: &mut BaseDocument) {
        bind(dom, &self.slot);
        if dom.get_element_by_id(ID).is_none() {
            self.blur();
        }
    }
    pub fn snapshot(&self) -> Result<()> {
        let frame = self.guest.wait_for_frame(Duration::from_secs(8))?;
        self.slot.borrow_mut().image = Some(frame.into());
        Ok(())
    }
    #[cfg(test)]
    pub fn dimensions(&self) -> Option<Size> {
        self.slot.borrow().image.as_ref().map(|i| i.size)
    }
    pub fn sync_visibility(&mut self, dom: &BaseDocument) {
        let visible = dom
            .get_element_by_id(ID)
            .and_then(|id| dom.get_client_bounding_rect(id))
            .is_some_and(|r| r.width > 0. && r.height > 0.);
        if self.visible != visible {
            self.visible = visible;
            self.guest.control().set_visible(visible);
            if !visible {
                self.blur();
            }
        }
    }
    pub fn take(&self) -> folio_wayland::Update {
        self.guest.take()
    }
    pub fn present(&self, frame: Option<Frame>) {
        self.slot.borrow_mut().image = frame.map(Into::into);
    }
    pub fn close(&self) {
        self.guest.control().close();
    }
    fn send(&self, input: Input) {
        self.guest.control().input(input);
    }
    fn leave(&mut self) {
        if self.hovering {
            self.send(Input::Leave);
            self.hovering = false;
        }
    }
    pub fn blur(&mut self) {
        for code in std::mem::take(&mut self.buttons) {
            self.send(Input::Button { code, down: false });
        }
        self.leave();
        if self.focused {
            self.send(Input::Focus(false));
            self.focused = false;
        }
    }
    fn motion(&mut self, dom: &BaseDocument, coords: PointerCoords) -> bool {
        let grabbed = !self.buttons.is_empty();
        let target = dom.get_element_by_id(ID).and_then(|id| {
            if !grabbed && dom.element_from_point(coords.client_x, coords.client_y) != Some(id) {
                return None;
            }
            let bounds = dom.get_client_bounding_rect(id)?;
            if bounds.width <= 0. || bounds.height <= 0. {
                return None;
            }
            self.slot
                .borrow()
                .image
                .as_ref()?
                .point(bounds, coords, grabbed)
        });
        if let Some((x, y)) = target {
            self.send(Input::Motion(x, y));
            self.hovering = true;
            true
        } else {
            self.leave();
            false
        }
    }
    pub fn input(&mut self, dom: &mut BaseDocument, event: &UiEventData) -> bool {
        use UiEventData::*;
        match event {
            PointerMove(p) => self.motion(dom, p.coords),
            PointerDown(p) | PointerUp(p) => {
                let down = matches!(event, PointerDown(_));
                let code = match p.button {
                    MouseEventButton::Main => 0x110,
                    MouseEventButton::Secondary => 0x111,
                    MouseEventButton::Auxiliary => 0x112,
                    MouseEventButton::Fourth => 0x113,
                    MouseEventButton::Fifth => 0x114,
                };
                if !self.motion(dom, p.coords) {
                    if down {
                        self.blur();
                    }
                    return false;
                }
                if down {
                    if let Some(id) = dom.get_element_by_id(ID) {
                        dom.set_focus_to(id);
                    }
                    if !self.focused {
                        self.send(Input::Focus(true));
                        self.focused = true;
                    }
                    if !self.buttons.contains(&code) {
                        self.buttons.push(code);
                    }
                } else if let Some(i) = self.buttons.iter().position(|&button| button == code) {
                    self.buttons.swap_remove(i);
                } else {
                    return false;
                }
                self.send(Input::Button { code, down });
                if !down && self.buttons.is_empty() {
                    self.motion(dom, p.coords);
                }
                true
            }
            PointerLeave(_) | PointerCancel(_) => {
                self.blur();
                false
            }
            Wheel(w) if self.motion(dom, w.coords) => {
                let (x, y) = w.delta.to_pixels(15.);
                self.send(Input::Axis(-x, -y));
                true
            }
            KeyDown(k) | KeyUp(k) if self.focused => {
                if !k.is_auto_repeating
                    && let Some(code) = k.code.to_scancode()
                {
                    self.send(Input::Key {
                        code,
                        down: matches!(event, KeyDown(_)),
                    });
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
