//! The pointer image that the program under the pointer asked for, by name or
//! as a surface. The host draws it.
use super::*;
use crate::{Cursor, Layer};
use smithay::{
    delegate_cursor_shape,
    input::pointer::CursorImageSurfaceData,
    wayland::{compositor::get_role, tablet_manager::TabletSeatHandler},
};
use std::collections::HashMap;

const MAX_SIZE: u32 = 256;

pub(super) struct Pointer {
    image: CursorImageStatus,
    /// Programs attach an image once and name its surface again on every entry.
    /// Surfaces without a role are included, as the image may come first.
    surfaces: HashMap<WlSurface, Layer>,
}
impl Default for Pointer {
    fn default() -> Self {
        Self {
            image: CursorImageStatus::default_named(),
            surfaces: HashMap::new(),
        }
    }
}

impl Server {
    pub(super) fn set_cursor(&mut self, image: CursorImageStatus) {
        self.cursor.image = image;
        self.publish_cursor();
    }

    /// Take the image of a surface that is not part of a window.
    pub(super) fn commit_cursor(&mut self, surface: &WlSurface, image: Option<Layer>) {
        if get_role(surface).is_some_and(|role| role != "cursor_image") {
            return;
        }
        match image {
            Some(i) if i.width <= MAX_SIZE && i.height <= MAX_SIZE => {
                self.cursor.surfaces.insert(surface.clone(), i);
            }
            _ => {
                self.cursor.surfaces.remove(surface);
            }
        }
        if self.cursor.image == CursorImageStatus::Surface(surface.clone()) {
            self.publish_cursor();
        }
    }

    pub(super) fn drop_cursor(&mut self, surface: &WlSurface) {
        self.cursor.surfaces.remove(surface);
    }

    fn publish_cursor(&mut self) {
        self.pending.cursor = Some(match &self.cursor.image {
            CursorImageStatus::Named(icon) => Cursor::Named(*icon),
            CursorImageStatus::Hidden => Cursor::Hidden,
            CursorImageStatus::Surface(surface) => match self.cursor.surfaces.get(surface) {
                Some(image) => Cursor::Image {
                    image: image.clone(),
                    hotspot: with_states(surface, |states| {
                        let data = states.data_map.get::<CursorImageSurfaceData>();
                        data.map_or((0, 0), |d| d.lock().unwrap().hotspot.into())
                    }),
                },
                None => Cursor::Hidden,
            },
        });
    }
}

// The cursor-shape protocol covers tablet tools too. Folio has none.
impl TabletSeatHandler for Server {}
delegate_cursor_shape!(Server);
