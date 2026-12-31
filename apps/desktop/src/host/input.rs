//! Turn Blitz events into commands. A physical release belongs to the
//! control that received the press, including its displayed inspection.
use super::{App, Client, Desktop, NodeId, focus};
use blitz_dom::{Document, EventDriver, EventHandler, LocalName};
use blitz_traits::events::{
    BlitzPointerId, DomEvent, DomEventData, EventState, MouseEventButton, UiEvent, UiEventData,
};
use keyboard_types::{Key, NamedKey};

#[derive(PartialEq)]
pub(super) struct Press {
    pointer: BlitzPointerId,
    control: NodeId,
    owner: App,
    inspection: Option<u64>,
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

impl Client {
    pub(super) fn html_input(&mut self, event: UiEvent, click: Click) -> Option<Intent> {
        let mut intent = None;
        let input = Input {
            desktop: &self.state,
            press: &mut self.press,
            click,
            intent: &mut intent,
        };
        EventDriver::new(&mut self.dom, input).handle_ui_event(event);
        intent
    }
}

pub(super) struct Intent {
    pub(super) owner: App,
    pub(super) cmd: String,
    pub(super) value: String,
    pub(super) panel: bool,
}
struct Input<'a> {
    desktop: &'a Desktop,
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
        // Resolve the same actionable ancestor on both ends of a press.
        // An icon and a label can belong to one button.
        let action = match &event.data {
            DomEventData::Input(_) => find("data-field").map(|(id, _)| (id, "edit")),
            DomEventData::PointerDown(p) if !p.is_primary || p.button != MouseEventButton::Main => {
                return;
            }
            DomEventData::PointerDown(_) | DomEventData::Click(_) => {
                find("data-action").or_else(|| find("data-app").map(|(id, _)| (id, "activate")))
            }
            DomEventData::KeyDown(k) if k.key == Key::Named(NamedKey::Escape) => {
                Some((event.target, "cancel"))
            }
            DomEventData::KeyDown(k)
                if k.key == Key::Named(NamedKey::Enter)
                    && !k.is_composing
                    && !k.is_auto_repeating =>
            {
                find("data-enter").or_else(|| {
                    let (node, button) = focus::focused_button(&dom)?;
                    if !chain.contains(&node) {
                        return None;
                    }
                    Some((node, button.attr(LocalName::from("data-action"))?))
                })
            }
            DomEventData::Submit(_) => {
                state.prevent_default();
                None
            }
            _ => None,
        };
        let Some((control, cmd)) = action else { return };
        let owner = match attr("data-app").and_then(App::from_key) {
            Some(app) => app,
            None if cmd == "edit" => return,
            None if cmd == "ask" => self
                .desktop
                .windows
                .guest()
                .map(App::Guest)
                .unwrap_or(self.desktop.context),
            None => self.desktop.context,
        };
        let panel = attr("data-panel").is_some();
        let target = |pointer| Press {
            pointer,
            control,
            owner,
            inspection: if panel
                || dom
                    .get_element_by_id("overlay")
                    .is_some_and(|id| chain.contains(&id))
            {
                self.desktop.displayed_inspection(owner)
            } else {
                None
            },
        };
        match &event.data {
            DomEventData::PointerDown(p) => {
                *self.press = Some(target(p.id));
                return;
            }
            DomEventData::Click(p) => {
                // Blitz clears its down node on detach, even if the
                // replacement gets the same numeric node id.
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
        if !matches!(cmd, "activate" | "edit") {
            state.prevent_default();
        }
        state.request_redraw();
        *self.intent = Some(Intent {
            owner,
            cmd: cmd.to_string(),
            value,
            panel,
        });
    }
}
