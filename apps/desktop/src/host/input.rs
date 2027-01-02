//! Turn Blitz events into commands. A click counts only if the same control was
//! pressed, so a control that appears under the pointer cannot be triggered.
use super::{App, Client, NodeId};
use crate::state::actions::Action;
use blitz_dom::{Document, EventDriver, EventHandler, LocalName, local_name};
use blitz_traits::events::{
    BlitzPointerId, DomEvent, DomEventData, EventState, MouseEventButton, UiEvent, UiEventData,
};
use keyboard_types::{Key, NamedKey};

#[derive(PartialEq)]
pub(super) struct Press {
    pointer: BlitzPointerId,
    control: NodeId,
    /// The same button can change owner when a dialog is replaced.
    owner: App,
}

pub(super) enum Click {
    /// Non-release events, including keyboard activation.
    Direct,
    Release(Option<Press>),
}

impl Click {
    /// Consume releases before routing. A frame, switcher or Wayland
    /// surface can take the event without Blitz ever seeing the up.
    pub(super) fn begin(press: &mut Option<Press>, event: &UiEventData) -> Self {
        use UiEventData::*;
        match event {
            PointerUp(p) if p.button == MouseEventButton::Main => {
                return Self::Release(press.take_if(|held| held.pointer == p.id));
            }
            PointerLeave(p) | PointerCancel(p) => {
                press.take_if(|held| held.pointer == p.id);
            }
            // Blitz tracks one mouse-down node across input devices.
            PointerDown(_) | WindowBlur => *press = None,
            _ => {}
        }
        Self::Direct
    }
}

pub(super) enum Trigger {
    /// Decoded with the app it belongs to.
    Command(String),
    /// Text changed in the panel field with this name.
    Edit(String),
}
pub(super) struct Intent {
    pub(super) app: Option<App>,
    pub(super) trigger: Trigger,
    pub(super) value: String,
    pub(super) panel: bool,
}

impl Client {
    pub(super) fn html_input(&mut self, event: UiEvent, click: Click) -> Option<Intent> {
        let mut intent = None;
        let input = Input {
            target: self.state.target(),
            press: &mut self.press,
            click,
            intent: &mut intent,
        };
        EventDriver::new(&mut self.dom, input).handle_ui_event(event);
        intent
    }
}

struct Input<'a> {
    target: App,
    press: &'a mut Option<Press>,
    click: Click,
    intent: &'a mut Option<Intent>,
}
impl EventHandler for Input<'_> {
    fn handle_event(
        &mut self,
        chain: &[NodeId],
        event: &mut DomEvent,
        doc: &mut dyn Document,
        state: &mut EventState,
    ) {
        let dom = doc.inner();
        let find = |name: &str| {
            let name = LocalName::from(name);
            chain
                .iter()
                .find_map(|&id| Some((id, dom.get_node(id)?.element_data()?.attr(name.clone())?)))
        };
        let attr = |name: &str| find(name).map(|(_, value)| value);
        let command = |text: &str| Trigger::Command(text.to_owned());
        let found = match &event.data {
            DomEventData::Input(_) => find("data-field").map(|(id, _)| {
                (
                    id,
                    Trigger::Edit(attr("name").unwrap_or_default().to_owned()),
                )
            }),
            DomEventData::PointerDown(p) if !p.is_primary || p.button != MouseEventButton::Main => {
                None
            }
            // An icon and a label belong to the button around them.
            DomEventData::PointerDown(_) | DomEventData::Click(_) => find("data-action")
                .map(|(id, text)| (id, command(text)))
                .or_else(|| {
                    find("data-app").map(|(id, _)| (id, command(&Action::Activate.to_string())))
                }),
            DomEventData::KeyDown(k) if k.key == Key::Named(NamedKey::Escape) => {
                Some((event.target, command(&Action::Cancel.to_string())))
            }
            DomEventData::KeyDown(k)
                if k.key == Key::Named(NamedKey::Enter)
                    && !k.is_composing
                    && !k.is_auto_repeating =>
            {
                find("data-enter")
                    .or_else(|| {
                        let button = dom.get_node(event.target)?.element_data()?;
                        (button.name.local == local_name!("button"))
                            .then(|| find("data-action"))
                            .flatten()
                    })
                    .map(|(id, text)| (id, command(text)))
            }
            DomEventData::Submit(_) => {
                state.prevent_default();
                None
            }
            _ => None,
        };
        let Some((control, trigger)) = found else {
            return;
        };
        let app = attr("data-app").and_then(App::from_key);
        let target = |pointer| Press {
            pointer,
            control,
            owner: app.unwrap_or(self.target),
        };
        match &event.data {
            DomEventData::PointerDown(p) => {
                *self.press = Some(target(p.id));
                return;
            }
            DomEventData::Click(p) => {
                // Blitz forgets the pressed node when it is removed, even if
                // its replacement gets the same numeric ID.
                if let Click::Release(held) = &mut self.click
                    && (!p.is_primary
                        || dom.get_mousedown_node_id().is_none()
                        || held.take() != Some(target(p.id)))
                {
                    state.prevent_default();
                    return;
                }
            }
            _ => {}
        }
        let field = attr("data-field").unwrap_or("editor");
        let value = dom
            .get_element_by_id(field)
            .and_then(|id| dom.get_node(id)?.element_data()?.text_input_data())
            .map(|e| e.editor.text().to_string())
            .unwrap_or_default();
        if let Trigger::Command(text) = &trigger
            && *text != Action::Activate.to_string()
        {
            state.prevent_default();
        }
        state.request_redraw();
        *self.intent = Some(Intent {
            app,
            trigger,
            value,
            panel: attr("data-panel").is_some(),
        });
    }
}
