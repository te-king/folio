//! Apply the shell's keyboard destination to both Blitz and the native seat.
//! DOM IDs can be reused after a remount. Always check the owning window too.
use super::{BaseDocument, Client, Content, NodeId};
use blitz_dom::{ElementData, local_name};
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
        self.editors.retain(|id, _| windows.get(*id).is_some());
    }
}

pub(super) fn focused_button(dom: &BaseDocument) -> Option<(NodeId, &ElementData)> {
    let node = dom.get_focussed_node_id()?;
    let element = dom.get_node(node)?.element_data()?;
    (element.name.local == local_name!("button")).then_some((node, element))
}

impl Client {
    pub(super) fn keyboard(&self) -> Keyboard {
        if self.focused
            && let Some((key, id)) = self.state.quit_window()
            && self.session.as_ref().is_none_or(|s| s.mapped(id))
        {
            return Keyboard::Window(key);
        }
        let shell = &self.state.windows.shell;
        let target = shell.keyboard(
            self.focused,
            self.state.dialog.is_some(),
            self.switcher.is_some(),
        );
        // A local popup can take input even while its owner has no
        // buffer. Higher-priority dialogs and the switcher still win.
        if target == Keyboard::Desktop
            && let Some(key) = shell.active()
            && self.focused_popup().is_some()
        {
            return Keyboard::Window(key);
        }
        target
    }

    pub(super) fn focused_popup(&self) -> Option<crate::App> {
        if self.state.closing_clients() {
            return None;
        }
        let app = self.state.popup_focus?;
        (self.state.windows.active() == Some(app.owner()) && self.state.popup(app)).then_some(app)
    }

    /// Content takes focus on press. The frame and dock can open a
    /// cancellable dialog, so their commands decide focus on activation.
    pub(super) fn focus_pressed_content(&mut self, mut node: NodeId) {
        while let Some(current) = self.dom.get_node(node) {
            if let Some(element) = current.element_data() {
                match element.name.local.as_ref() {
                    "header" => return,
                    "aside"
                        if let Some(app) = element
                            .attr(blitz_dom::LocalName::from("data-app"))
                            .and_then(crate::App::from_key)
                            && self.state.popup(app) =>
                    {
                        self.state.activate_panel(app);
                        self.apply_keyboard(false);
                        return;
                    }
                    "folio-window" | "main" => {
                        self.state.popup_focus = None;
                        return;
                    }
                    _ => {}
                }
            }
            let Some(parent) = current.parent else { return };
            node = parent;
        }
    }

    pub(super) fn within(&self, node: NodeId, root: &str) -> bool {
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

    /// Retain only a host-assigned key inside this mount. Node IDs become
    /// invalid when the region is replaced.
    pub(super) fn region_button(&self, name: &str) -> Option<String> {
        let (node, button) = focused_button(&self.dom)?;
        let key = button.attr(local_name!("id"))?;
        self.within(node, name).then(|| key.to_owned())
    }

    pub(super) fn remember_editor(&mut self) -> Option<NodeId> {
        let node = self.dom.get_focussed_node_id()?;
        let el = self.dom.get_node(node)?.element_data()?;
        el.text_input_data()?;
        let field = el.attr(local_name!("id"))?;
        // Before reconciliation, the current DOM belongs to the previous
        // presentation. The shell may already have closed or reopened an app.
        let owner = self
            .previous
            .windows
            .iter()
            .find(|w| self.within(node, &w.element()))?;
        self.focus.editors.insert(owner.frame.id, field.to_owned());
        Some(node)
    }

    pub(super) fn apply_keyboard(&mut self, editor_removed: bool) {
        let target = self.keyboard();
        let changed = self.focus.applied.replace(target) != Some(target);
        let window = match target {
            Keyboard::Window(id) => Some((id, self.state.windows.content(id))),
            _ => None,
        };
        let popup = self.focused_popup();
        let guest = match window {
            Some((_, Content::Native(id))) if popup.is_none() => Some(id),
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
        let next = match (target, window, popup) {
            (Keyboard::Dialog, _, _) => current
                .filter(|&n| self.within(n, "overlay"))
                .or_else(|| self.dom.get_element_by_id("editor"))
                .or_else(|| self.dom.query_selector(".modal button").ok().flatten()),
            (_, Some((id, content)), popup) => {
                let root = match popup {
                    Some(app) => format!("panel-{}", app.key()),
                    None => content.element(),
                };
                let valid = current.filter(|&n| {
                    self.within(n, &root) || (popup.is_none() && !changed && self.within(n, "dock"))
                });
                let restored = if changed || editor_removed {
                    self.focus
                        .editors
                        .get(&id)
                        .and_then(|field| self.dom.get_element_by_id(field))
                        .filter(|&n| self.within(n, &root))
                        .filter(|&n| {
                            // A popup is mounted inside the owner but is a
                            // separate keyboard destination.
                            popup.is_some()
                                || !self.state.popup(content.app())
                                || !self.within(n, &format!("panel-{}", content.app().key()))
                        })
                } else {
                    None
                };
                restored.or(valid).or_else(|| {
                    popup?;
                    self.dom
                        .query_selector(&format!("#{root} input, #{root} button"))
                        .ok()
                        .flatten()
                })
            }
            (Keyboard::Desktop, _, _) => current.filter(|&n| self.within(n, "dock")),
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
        // Page through passive content without adding it to the tab order.
        if let Key::Named(key @ (NamedKey::PageUp | NamedKey::PageDown)) = k.key
            && self.keyboard() == Keyboard::Dialog
            && let Ok(Some(id)) = self.dom.query_selector(".modal .scroll-region")
            && let Some(rect) = self.dom.get_client_bounding_rect(id)
        {
            let direction = if key == NamedKey::PageDown { -1. } else { 1. };
            self.dom
                .scroll_node_by(id, 0., direction * rect.height * 0.9);
            return true;
        }
        if k.key != Key::Named(NamedKey::Tab) {
            return false;
        }
        let selector = match self.keyboard() {
            Keyboard::Dialog => ".modal input, .modal button".into(),
            Keyboard::Window(id) => {
                if let Some(app) = self.focused_popup() {
                    let root = format!("panel-{}", app.key());
                    format!("#{root} input, #{root} button")
                } else {
                    let window = self.state.windows.content(id);
                    if matches!(window, Content::Native(_)) {
                        return false;
                    }
                    let root = window.element();
                    format!("#{root} input, #{root} button, #dock button")
                }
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
