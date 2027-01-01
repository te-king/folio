//! Share copied text, the pointer image and the input method between native programs and the
//! desktop outside Folio. Blitz already does both for Folio's own HTML.
//!
//! Blitz only reads the clipboard to paste into a document, so the outer
//! clipboard goes through Winit, in `application.rs`.
use super::Client;
use blitz_traits::shell::ShellProvider;
use folio_wayland::{Cursor, Purpose, TextField};
use kurbo::Rect;
use std::sync::Arc;
use winit::{
    cursor::{BadImage, CustomCursorSource},
    dpi::{LogicalPosition, LogicalSize},
    window::{
        ImeCapabilities, ImeEnableRequest, ImeHint, ImePurpose, ImeRequestData, ImeSurroundingText,
    },
};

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
    /// The text field of the program with the keyboard.
    field: Option<TextField>,
    field_changed: bool,
    /// Whether the input method serves that field, rather than one of Folio's.
    composing: bool,
}
impl Exchange {
    pub(super) fn leave_field(&mut self, shell: &dyn ShellProvider) {
        self.field = None;
        self.field_changed = false;
        if std::mem::take(&mut self.composing) {
            shell.set_ime_enabled(false);
        }
    }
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

    pub(super) fn text_field(&mut self, field: Option<TextField>) {
        let focused = self.session.as_ref().and_then(|s| s.focused);
        match field {
            // An update can arrive after the keyboard has moved on.
            Some(field) if focused == Some(field.window) => {
                self.exchange.field_changed |= self.exchange.field.as_ref() != Some(&field);
                self.exchange.field = Some(field);
            }
            _ => self.exchange.leave_field(&*self.dom.shell_provider),
        }
    }
    /// A changed text field, where its cursor is, and whether it is a new one.
    pub(super) fn take_field(&mut self) -> Option<(TextField, Rect, bool)> {
        if !std::mem::take(&mut self.exchange.field_changed) {
            return None;
        }
        let field = self.exchange.field.clone()?;
        let place = self.session.as_ref()?.place(&self.dom, &field)?;
        let new = !std::mem::replace(&mut self.exchange.composing, true);
        Some((field, place, new))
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

/// Everything the input method may know about a field.
pub(super) fn ime_request(field: TextField, place: Rect) -> ImeRequestData {
    let (hint, purpose) = match field.purpose {
        Purpose::Normal => (ImeHint::NONE, ImePurpose::Normal),
        Purpose::Password => (ImeHint::HIDDEN_TEXT, ImePurpose::Password),
        Purpose::Terminal => (ImeHint::NONE, ImePurpose::Terminal),
        Purpose::Number => (ImeHint::NONE, ImePurpose::Number),
    };
    let surrounding = field
        .surrounding
        .filter(|_| field.purpose != Purpose::Password)
        .and_then(|(text, cursor, anchor)| ImeSurroundingText::new(text, cursor, anchor).ok())
        .unwrap_or_else(|| ImeSurroundingText::new(String::new(), 0, 0).expect("empty text"));
    ImeRequestData::default()
        .with_hint_and_purpose(hint, purpose)
        .with_surrounding_text(surrounding)
        .with_cursor_area(
            LogicalPosition::new(place.x0, place.y0).into(),
            LogicalSize::new(place.width(), place.height()).into(),
        )
}
pub(super) fn ime_enable(data: ImeRequestData) -> ImeEnableRequest {
    let capabilities = ImeCapabilities::new()
        .with_hint_and_purpose()
        .with_surrounding_text()
        .with_cursor_area();
    ImeEnableRequest::new(capabilities, data).expect("data for each capability")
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
