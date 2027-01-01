//! Share copied text and the pointer image between native programs and the
//! desktop outside Folio. Blitz already does both for Folio's own HTML.
//!
//! Blitz only reads the clipboard to paste into a document, so the outer
//! clipboard goes through Winit, in `application.rs`.
use super::Client;
use folio_wayland::Cursor;
use std::sync::Arc;
use winit::cursor::{BadImage, CustomCursorSource};

#[derive(Default)]
pub(super) struct Exchange {
    /// The text that programs and the outer desktop last agreed on.
    text: Option<Arc<str>>,
    /// A program got the keyboard, so the outer clipboard may have changed.
    stale: bool,
    /// Waiting for the outer clipboard. Copying in a program is newer.
    reading: bool,
    /// Pointer image for programs, and whether the window shows it yet.
    cursor: Option<Cursor>,
    cursor_changed: bool,
}

impl Client {
    pub(super) fn program_copied(&mut self, text: Arc<str>) {
        let exchange = &mut self.exchange;
        (exchange.stale, exchange.reading) = (false, false);
        // There is no clipboard without a window, such as in a snapshot.
        let _ = self.dom.shell_provider.set_clipboard_text(text.to_string());
        exchange.text = Some(text);
    }
    pub(super) fn program_focused(&mut self) {
        self.exchange.stale = true;
    }
    /// Whether to read the outer clipboard now.
    pub(super) fn wants_clipboard(&mut self) -> bool {
        let wanted = std::mem::take(&mut self.exchange.stale);
        self.exchange.reading |= wanted;
        wanted
    }
    pub(super) fn outer_clipboard(&mut self, text: String) {
        // Programs may hold richer formats of text that came from one of them.
        if std::mem::take(&mut self.exchange.reading)
            && self.exchange.text.as_deref() != Some(&*text)
            && let Some(session) = &self.session
        {
            let text: Arc<str> = text.into();
            self.exchange.text = Some(text.clone());
            session.display.set_clipboard(text);
        }
    }

    pub(super) fn set_cursor(&mut self, cursor: Cursor) {
        self.exchange.cursor = Some(cursor);
        self.exchange.cursor_changed = true;
    }
    /// The image to show now. Blitz chooses it everywhere else.
    pub(super) fn take_cursor(&mut self) -> Option<Cursor> {
        let over = self.session.as_ref().is_some_and(|s| s.hovering());
        // Show it again after the pointer has been elsewhere.
        let changed = std::mem::replace(&mut self.exchange.cursor_changed, !over);
        self.exchange.cursor.clone().filter(|_| over && changed)
    }
}

/// Winit wants straight alpha and multiplies it again.
pub(super) fn custom_cursor(
    image: &folio_wayland::Layer,
    hotspot: (i32, i32),
) -> Result<CustomCursorSource, BadImage> {
    let pixels = image.pixels.chunks_exact(4).flat_map(|p| {
        let alpha = p[3] as u32;
        let straight = |c: u8| (c as u32 * 255 / alpha.max(1)).min(255) as u8;
        [straight(p[0]), straight(p[1]), straight(p[2]), p[3]]
    });
    let (width, height) = (image.width as u16, image.height as u16);
    let place = |at: i32, size: u16| (at * image.scale).clamp(0, size as i32 - 1) as u16;
    CustomCursorSource::from_rgba(
        pixels.collect(),
        width,
        height,
        place(hotspot.0, width),
        place(hotspot.1, height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_images_lose_premultiplication_and_keep_the_hotspot_inside() {
        let image = folio_wayland::Layer {
            pixels: vec![50, 100, 0, 100, 0, 0, 0, 0].into(),
            width: 2,
            height: 1,
            scale: 1,
            origin: (0, 0),
        };
        let expected =
            CustomCursorSource::from_rgba(vec![127, 255, 0, 100, 0, 0, 0, 0], 2, 1, 1, 0);
        assert_eq!(custom_cursor(&image, (7, -2)), expected);
    }
}
