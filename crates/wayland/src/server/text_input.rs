//! Relay the input method of the outer desktop to programs, through
//! text-input-v3. Smithay's own version only serves an input method that is a
//! client of the same display.
use super::*;
use crate::{Compose, Purpose, TextField};
use smithay::reexports::{
    wayland_protocols::wp::text_input::zv3::server::{
        zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3},
        zwp_text_input_v3::{self, ContentHint, ContentPurpose, ZwpTextInputV3},
    },
    wayland_server::{DataInit, Dispatch, GlobalDispatch, New, WEnum},
};

/// What a program says about its focused text field.
#[derive(Clone, Default)]
struct Field {
    surrounding: Option<(String, usize, usize)>,
    purpose: Purpose,
    /// In the coordinates of the focused surface.
    cursor: (i32, i32, i32, i32),
}

struct Input {
    object: ZwpTextInputV3,
    /// The number of commits so far, which every answer repeats.
    serial: u32,
    /// Requests take effect together on commit.
    enable: Option<bool>,
    next: Field,
    current: Option<Field>,
}

#[derive(Default)]
pub(super) struct TextInputs {
    inputs: Vec<Input>,
    focus: Option<WlSurface>,
    /// What the host knows.
    published: Option<TextField>,
}
impl TextInputs {
    pub(super) fn create_global(display: &DisplayHandle) {
        display.create_global::<Server, ZwpTextInputManagerV3, ()>(1, ());
    }
    fn focused(&mut self) -> impl Iterator<Item = &mut Input> {
        let focus = self.focus.clone().filter(|s| s.is_alive());
        self.inputs.iter_mut().filter(move |input| {
            focus
                .as_ref()
                .is_some_and(|s| s.id().same_client_as(&input.object.id()))
        })
    }
}

impl Server {
    /// Text focus follows the keyboard.
    pub(super) fn focus_text(&mut self, surface: Option<&WlSurface>) {
        if self.text.focus.as_ref() == surface {
            return;
        }
        if let Some(old) = self.text.focus.clone() {
            for input in self.text.focused() {
                input.object.leave(&old);
                (input.enable, input.current) = (None, None);
            }
        }
        self.text.focus = surface.cloned();
        if let Some(new) = surface {
            for input in self.text.focused() {
                input.object.enter(new);
            }
        }
        self.publish_field();
    }

    fn publish_field(&mut self) {
        let field = self.text.focused().find_map(|input| input.current.clone());
        let field = field.and_then(|field| {
            let (window, surface) = (self.focused?, self.text.focus.as_ref()?);
            let at = self.windows.get(&window)?.tree.position(surface);
            // It may have the keyboard before its first image is drawn.
            let at = at.unwrap_or_default();
            let (x, y, w, h) = field.cursor;
            Some(TextField {
                window,
                cursor: (at.0.saturating_add(x), at.1.saturating_add(y)),
                size: (w.max(0), h.max(0)),
                surrounding: field.surrounding,
                purpose: field.purpose,
            })
        });
        // Most focus changes do not involve a field. Do not wake the host.
        if self.text.published != field {
            self.text.published = field.clone();
            self.pending.text_field = Some(field);
        }
    }

    pub(super) fn compose(&mut self, id: WindowId, change: Compose) {
        if self.focused != Some(id) {
            return;
        }
        let Some(input) = self.text.focused().find(|i| i.current.is_some()) else {
            return;
        };
        let object = &input.object;
        match change {
            Compose::Preedit(text, cursor) => {
                let (begin, end) = cursor.map_or((-1, -1), |(b, e)| (b as i32, e as i32));
                object.preedit_string((!text.is_empty()).then_some(text), begin, end);
            }
            Compose::Commit(text) => object.commit_string(Some(text)),
            Compose::Delete { before, after } => {
                object.delete_surrounding_text(before as u32, after as u32);
            }
        }
        object.done(input.serial);
    }
}

impl GlobalDispatch<ZwpTextInputManagerV3, ()> for Server {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ZwpTextInputManagerV3>,
        (): &(),
        init: &mut DataInit<'_, Self>,
    ) {
        init.init(manager, ());
    }
}
impl Dispatch<ZwpTextInputManagerV3, ()> for Server {
    fn request(
        server: &mut Self,
        _: &Client,
        _: &ZwpTextInputManagerV3,
        request: zwp_text_input_manager_v3::Request,
        (): &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        // Folio has a single seat.
        if let zwp_text_input_manager_v3::Request::GetTextInput { id, .. } = request {
            let object = init.init(id, ());
            if let Some(focus) = &server.text.focus
                && focus.is_alive()
                && focus.id().same_client_as(&object.id())
            {
                object.enter(focus);
            }
            server.text.inputs.push(Input {
                object,
                serial: 0,
                enable: None,
                next: Field::default(),
                current: None,
            });
        }
    }
}
impl Dispatch<ZwpTextInputV3, ()> for Server {
    fn request(
        server: &mut Self,
        _: &Client,
        object: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        use zwp_text_input_v3::Request::*;
        let Some(input) = server.text.inputs.iter_mut().find(|i| i.object == *object) else {
            return;
        };
        match request {
            Enable => (input.enable, input.next) = (Some(true), Field::default()),
            Disable => input.enable = Some(false),
            SetSurroundingText {
                text,
                cursor,
                anchor,
            } => {
                let at = |n| {
                    usize::try_from(n)
                        .ok()
                        .filter(|&n| text.is_char_boundary(n))
                };
                input.next.surrounding = at(cursor)
                    .zip(at(anchor))
                    .map(|(cursor, anchor)| (text, cursor, anchor));
            }
            SetContentType { hint, purpose } => {
                let secret = ContentHint::HiddenText | ContentHint::SensitiveData;
                let hidden = matches!(hint, WEnum::Value(hint) if hint.intersects(secret));
                input.next.purpose = match purpose {
                    _ if hidden => Purpose::Password,
                    WEnum::Value(ContentPurpose::Password | ContentPurpose::Pin) => {
                        Purpose::Password
                    }
                    WEnum::Value(ContentPurpose::Terminal) => Purpose::Terminal,
                    WEnum::Value(ContentPurpose::Digits | ContentPurpose::Number) => {
                        Purpose::Number
                    }
                    _ => Purpose::Normal,
                };
            }
            SetCursorRectangle {
                x,
                y,
                width,
                height,
            } => input.next.cursor = (x, y, width, height),
            Commit => {
                input.serial = input.serial.wrapping_add(1);
                let enabled = input.enable.take().unwrap_or(input.current.is_some());
                input.current = enabled.then(|| input.next.clone());
                // A program in the background keeps its serial up to date, but
                // gets no text.
                if server.text.focused().any(|i| i.object == *object) {
                    server.publish_field();
                } else if let Some(input) =
                    server.text.inputs.iter_mut().find(|i| i.object == *object)
                {
                    input.current = None;
                }
            }
            _ => {}
        }
    }
    fn destroyed(server: &mut Self, _: ClientId, object: &ZwpTextInputV3, (): &()) {
        let active = server
            .text
            .inputs
            .extract_if(.., |i| i.object == *object)
            .any(|i| i.current.is_some());
        if active {
            server.publish_field();
        }
    }
}
