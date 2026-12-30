//! Popups stay inside their owner's work area. Positions are relative to the
//! parent's xdg window geometry, not its buffer (which can include shadows).
use super::{
    Size,
    tree::{Tree, belongs_to},
};
use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::Rectangle,
    wayland::{
        compositor::with_states,
        shell::xdg::{PopupSurface, PositionerState, XdgPopupSurfaceData},
    },
};

struct Entry {
    popup: PopupSurface,
    parent: WlSurface,
    grabbed: bool,
}
#[derive(Default)]
pub struct Popups(Vec<Entry>);
impl Popups {
    pub fn find(&self, surface: &WlSurface) -> Option<&PopupSurface> {
        self.0
            .iter()
            .find(|p| belongs_to(surface.clone(), p.popup.wl_surface()))
            .map(|p| &p.popup)
    }
    fn position(&self, surface: &WlSurface) -> Size {
        let mut point = (0i32, 0i32);
        let mut ancestor = surface;
        for entry in self.0.iter().rev() {
            if entry.popup.wl_surface() != ancestor {
                continue;
            }
            // Only use the configuration the client actually committed.
            let pos = with_states(ancestor, |s| {
                s.data_map
                    .get::<XdgPopupSurfaceData>()
                    .unwrap()
                    .lock()
                    .unwrap()
                    .current
                    .geometry
                    .loc
            });
            point = (point.0.saturating_add(pos.x), point.1.saturating_add(pos.y));
            ancestor = &entry.parent;
        }
        point
    }
    pub fn layers(&self) -> impl Iterator<Item = (WlSurface, Size)> + '_ {
        self.0.iter().map(|p| {
            let root = p.popup.wl_surface();
            (root.clone(), self.position(root))
        })
    }
    pub fn add(
        &mut self,
        popup: PopupSurface,
        parent: WlSurface,
        positioner: PositionerState,
        size: Size,
    ) {
        if self.0.len() >= 32 {
            popup.send_popup_done();
            return;
        }
        self.configure(&popup, &parent, positioner, size);
        self.0.push(Entry {
            popup,
            parent,
            grabbed: false,
        });
    }
    fn configure(
        &self,
        popup: &PopupSurface,
        parent: &WlSurface,
        positioner: PositionerState,
        size: Size,
    ) {
        let (x, y) = self.position(parent);
        let target = Rectangle::new((x.saturating_neg(), y.saturating_neg()).into(), size.into());
        popup.with_pending_state(|state| {
            state.positioner = positioner;
            state.geometry = positioner.get_unconstrained_geometry(target);
        });
    }
    pub fn reposition(
        &self,
        popup: &PopupSurface,
        positioner: PositionerState,
        token: u32,
        size: Size,
    ) {
        if let Some(p) = self.0.iter().find(|p| &p.popup == popup) {
            self.configure(popup, &p.parent, positioner, size);
            popup.send_repositioned(token);
        }
    }
    pub fn resize(&self, size: Size) {
        for p in &self.0 {
            let positioner = p.popup.with_pending_state(|state| state.positioner);
            if positioner.reactive && p.popup.is_initial_configure_sent() {
                self.configure(&p.popup, &p.parent, positioner, size);
                let _ = p.popup.send_pending_configure();
            }
        }
    }
    pub fn grab(&mut self, popup: &PopupSurface, root: &WlSurface) -> bool {
        let Some((p, previous)) = self.0.split_last_mut() else {
            return false;
        };
        let parent = previous
            .iter()
            .rev()
            .find(|e| e.grabbed)
            .map_or(root, |e| e.popup.wl_surface());
        if &p.popup != popup || &p.parent != parent {
            return false;
        }
        p.grabbed = true;
        true
    }
    pub fn keyboard(&self, tree: &Tree) -> Option<WlSurface> {
        self.0
            .iter()
            .rev()
            .find(|p| p.grabbed && tree.mapped(p.popup.wl_surface()))
            .map(|p| p.popup.wl_surface().clone())
    }
    pub fn outside_grab(&self, hit: Option<&WlSurface>) -> bool {
        self.0.iter().any(|p| p.grabbed) && hit.is_none_or(|s| self.find(s).is_none())
    }
    pub fn dismiss_top(&mut self, tree: &mut Tree) -> bool {
        if let Some(p) = self.0.pop() {
            tree.remove_branch(p.popup.wl_surface());
            p.popup.send_popup_done();
            return true;
        }
        false
    }
    pub fn dismiss(&mut self, tree: &mut Tree) {
        while self.dismiss_top(tree) {}
    }
    pub fn remove(&mut self, popup: &PopupSurface, tree: &mut Tree, notify: bool) {
        let Some(i) = self.0.iter().position(|p| &p.popup == popup) else {
            return;
        };
        // A destroyed parent also tears down its descendants, topmost first.
        let mut removed = vec![popup.wl_surface().clone()];
        for entry in &self.0[i + 1..] {
            if removed.contains(&entry.parent) {
                removed.push(entry.popup.wl_surface().clone());
            }
        }
        for index in (i..self.0.len()).rev() {
            if removed.contains(self.0[index].popup.wl_surface()) {
                let p = self.0.remove(index);
                tree.remove_branch(p.popup.wl_surface());
                if notify || index != i {
                    p.popup.send_popup_done();
                }
            }
        }
    }
}
