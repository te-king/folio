//! Assemble the committed buffers for one xdg window in Wayland paint order.
//! The UI receives owned pixels and coordinates, never Wayland resources.
use super::{Frame, Layer, Size};
use anyhow::{Result, ensure};
use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
    wayland::compositor::{
        SubsurfaceCachedState, SurfaceAttributes, SurfaceData, TraversalAction, get_parent,
        with_states, with_surface_tree_upward,
    },
};
use std::collections::HashMap;

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_LAYERS: usize = 128;

#[derive(Default)]
pub struct Tree {
    buffers: HashMap<WlSurface, Layer>,
    order: Vec<(WlSurface, Size)>,
    pub dirty: bool,
}

fn offset(parent: Size, data: &SurfaceData) -> Size {
    let p = data
        .cached_state
        .get::<SubsurfaceCachedState>()
        .current()
        .location;
    (parent.0.saturating_add(p.x), parent.1.saturating_add(p.y))
}

pub fn belongs_to(mut surface: WlSurface, root: &WlSurface) -> bool {
    while &surface != root {
        let Some(parent) = get_parent(&surface) else {
            return false;
        };
        surface = parent;
    }
    true
}

impl Tree {
    pub fn insert(&mut self, surface: &WlSurface, image: Layer) -> Result<()> {
        self.remove(surface);
        let bytes: usize = self.buffers.values().map(|b| b.pixels.len()).sum();
        ensure!(
            self.buffers.len() < MAX_LAYERS && bytes + image.pixels.len() <= MAX_BYTES,
            "Wayland window exceeds 128 layers or 64 MiB"
        );
        self.buffers.insert(surface.clone(), image);
        self.dirty = true;
        Ok(())
    }

    pub fn remove(&mut self, surface: &WlSurface) {
        self.dirty |= self.buffers.remove(surface).is_some();
    }

    // Called once after dispatching the whole batch, so a synchronized child
    // and its parent appear in the same frame. Offsets and stacking can change
    // on a parent commit even when no new buffer is attached.
    pub fn frame(
        &mut self,
        root: &WlSurface,
        popups: impl IntoIterator<Item = (WlSurface, Size)>,
    ) -> Option<Frame> {
        self.order.clear();
        self.dirty = false;
        let base = self.buffers.get(root)?;
        let mut frame = Frame {
            origin: base.origin,
            size: base.size(),
            layers: Vec::new(),
        };
        self.append(root, (0, 0), &mut frame);
        for (popup, (x, y)) in popups {
            let Some(layer) = self.buffers.get(&popup) else {
                continue;
            };
            let at = (
                frame
                    .origin
                    .0
                    .saturating_add(x)
                    .saturating_sub(layer.origin.0),
                frame
                    .origin
                    .1
                    .saturating_add(y)
                    .saturating_sub(layer.origin.1),
            );
            self.append(&popup, at, &mut frame);
        }
        Some(frame)
    }

    pub fn mapped(&self, surface: &WlSurface) -> bool {
        self.buffers.contains_key(surface)
    }
    pub fn remove_branch(&mut self, root: &WlSurface) {
        self.buffers.retain(|s, _| !belongs_to(s.clone(), root));
        self.order.retain(|(s, _)| self.buffers.contains_key(s));
        self.dirty = true;
    }

    fn append(&mut self, root: &WlSurface, at: Size, frame: &mut Frame) {
        with_surface_tree_upward(
            root,
            at,
            |surface, states, parent| {
                if self.buffers.contains_key(surface) {
                    TraversalAction::DoChildren(offset(*parent, states))
                } else {
                    TraversalAction::SkipChildren
                }
            },
            |surface, states, parent| {
                if let Some(buffer) = self.buffers.get(surface) {
                    let pos = offset(*parent, states);
                    self.order.push((surface.clone(), pos));
                    let mut layer = buffer.clone();
                    layer.origin = (
                        pos.0.saturating_add(buffer.origin.0),
                        pos.1.saturating_add(buffer.origin.1),
                    );
                    frame.layers.push(layer);
                }
            },
            |_, _, _| true,
        );
    }

    /// Where a presented surface is, in root coordinates.
    pub fn position(&self, surface: &WlSurface) -> Option<Size> {
        let (_, at) = self.order.iter().rev().find(|(s, _)| s == surface)?;
        Some(*at)
    }
    /// A subsurface may still own a buffer after its parent disappears.
    pub fn presented(&self, surface: &WlSurface) -> bool {
        self.order.iter().rev().any(|(s, _)| s == surface)
    }
    pub fn hit(&self, x: f64, y: f64) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.order.iter().rev().find_map(|(surface, pos)| {
            let (ox, oy) = *pos;
            let image = self.buffers.get(surface)?;
            let (x, y) = (x - ox as f64, y - oy as f64);
            let (w, h) = image.size();
            let (u, v) = (x - image.origin.0 as f64, y - image.origin.1 as f64);
            if u < 0. || v < 0. || u >= w as f64 || v >= h as f64 {
                return None;
            }
            let accepts = with_states(surface, |states| {
                states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .current()
                    .input_region
                    .as_ref()
                    .is_none_or(|r| r.contains((x.floor() as i32, y.floor() as i32)))
            });
            accepts.then(|| (surface.clone(), (ox as f64, oy as f64).into()))
        })
    }
}
