//! Apply the shell's keyboard destination to both Blitz and the native seat.
//! DOM IDs can be reused after a remount. Always check the owning window too.
use super::{Client, Content, NodeId};
use blitz_dom::local_name;
use blitz_traits::events::UiEventData;
use folio_shell::{Keyboard, WindowId};
use keyboard_types::{Key, Modifiers, NamedKey};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Focus {
    editors: BTreeMap<WindowId, String>,
    applied: Option<Keyboard>,
}

impl Focus {
    pub(super) fn prune(&mut self, windows: &crate::windows::WindowBindings) {
        self.editors
            .retain(|id, _| windows.shell.recent().any(|w| w == *id));
    }
}

impl Client {
    pub(super) fn keyboard(&self) -> Keyboard {
        self.state.windows.shell.keyboard(
            self.focused,
            self.state.dialog.is_some(),
            self.switcher.is_some(),
        )
    }

    fn within(&self, node: NodeId, root: &str) -> bool {
        let Some(root) = self.dom.get_element_by_id(root) else {
            return false;
        };
        let mut next = Some(node);
        while let Some(id) = next {
            if id == root {
                return true;
            }
            next = self.dom.get_node(id).and_then(|n| n.parent);
        }
        false
    }

    pub(super) fn remember_editor(&mut self) {
        let Some(node) = self.dom.get_focussed_node_id() else {
            return;
        };
        let Some(el) = self.dom.get_node(node).and_then(|n| n.element_data()) else {
            return;
        };
        if el.text_input_data().is_none() {
            return;
        }
        let Some(field) = el.attr(local_name!("id")) else {
            return;
        };
        for id in self.state.windows.shell.recent() {
            if self.within(node, &self.state.windows.content(id).element()) {
                self.focus.editors.insert(id, field.to_owned());
                break;
            }
        }
    }

    pub(super) fn apply_keyboard(&mut self, remounted: bool) {
        let target = self.keyboard();
        let changed = self.focus.applied.replace(target) != Some(target);
        let window = match target {
            Keyboard::Window(id) => Some((id, self.state.windows.content(id))),
            _ => None,
        };
        let guest = match window {
            Some((_, Content::Native(id))) => Some(id),
            _ => None,
        };
        if let Some(session) = &mut self.session {
            session.focus(&mut self.dom, guest);
        }
        if guest.is_some() {
            if self.session.is_none() {
                self.dom.clear_focus();
            }
            return;
        }

        let current = self.dom.get_focussed_node_id();
        let next = match (target, window) {
            (Keyboard::Dialog, _) => current
                .filter(|&n| self.within(n, "overlay"))
                .or_else(|| self.dom.get_element_by_id("editor"))
                .or_else(|| self.dom.query_selector(".modal button").ok().flatten()),
            (_, Some((id, content))) => {
                let root = content.element();
                let valid = current
                    .filter(|&n| self.within(n, &root) || (!changed && self.within(n, "dock")));
                if changed || remounted {
                    self.focus
                        .editors
                        .get(&id)
                        .and_then(|field| self.dom.get_element_by_id(field))
                        .filter(|&n| self.within(n, &root))
                        .or(valid)
                } else {
                    valid
                }
            }
            (Keyboard::Desktop, _) => current.filter(|&n| self.within(n, "dock")),
            _ => None,
        };
        if next != current {
            if let Some(node) = next {
                self.dom.set_focus_to(node);
            } else {
                self.dom.clear_focus();
            }
        }
    }

    /// Tab stays in the current window and dock, or inside a modal. Native
    /// windows receive their own Tab events through the seat.
    pub(super) fn traverse(&mut self, data: &UiEventData) -> bool {
        let UiEventData::KeyDown(k) = data else {
            return false;
        };
        if k.key != Key::Named(NamedKey::Tab) {
            return false;
        }
        let selector = match self.keyboard() {
            Keyboard::Dialog => ".modal input, .modal button".into(),
            Keyboard::Window(id) => {
                let window = self.state.windows.content(id);
                if matches!(window, Content::Native(_)) {
                    return false;
                }
                let root = window.element();
                format!("#{root} input, #{root} button, #dock button")
            }
            Keyboard::Desktop => "#dock button".into(),
            _ => return true,
        };
        let Ok(items) = self.dom.query_selector_all(&selector) else {
            return true;
        };
        let items: Vec<_> = items
            .into_iter()
            .filter(|&id| {
                self.dom
                    .get_client_bounding_rect(id)
                    .is_some_and(|r| r.width > 0. && r.height > 0.)
            })
            .collect();
        if items.is_empty() {
            return true;
        }
        let back = k.modifiers.contains(Modifiers::SHIFT);
        let current = items
            .iter()
            .position(|&id| Some(id) == self.dom.get_focussed_node_id());
        let next = if back {
            current.unwrap_or(0) + items.len() - 1
        } else {
            current.map_or(0, |i| i + 1)
        };
        self.dom.set_focus_to(items[next % items.len()]);
        true
    }
}
