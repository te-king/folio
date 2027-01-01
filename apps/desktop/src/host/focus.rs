//! Apply the shell's keyboard destination to both Blitz and the native seat.
//! DOM IDs can be reused after a remount. Always check the owning window too.
use super::{App, Client, Content, NodeId};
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
        if self.focused
            && let Some(id) = self.state.quit_window()
            && self.session.as_ref().is_none_or(|s| s.mapped(id))
            && let Some(key) = self.state.windows.lookup(Content::Window(App::Guest(id)))
        {
            return Keyboard::Window(key);
        }
        let shell = &self.state.windows.shell;
        let target = shell.keyboard(
            self.focused,
            self.state.dialog.is_some(),
            self.switcher.is_some(),
        );
        // A panel can take input even while the window it floats over has no
        // buffer. Dialogs and the switcher still come first.
        if target == Keyboard::Desktop
            && let Some(key) = shell.active()
            && self.focused_popup().is_some()
        {
            return Keyboard::Window(key);
        }
        target
    }

    pub(super) fn focused_popup(&self) -> Option<crate::App> {
        if self.state.quitting() {
            return None;
        }
        let app = self.state.panels.focused?;
        (self.state.windows.active() == Some(app.owner()) && self.state.panels.popup(app))
            .then_some(app)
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
            Some((_, Content::Window(App::Guest(id)))) if popup.is_none() => Some(id),
            _ => None,
        };
        if let Some(session) = &mut self.session {
            let before = session.focused;
            if before != guest {
                // Folio's own fields turn the input method on right away.
                self.exchange.leave_field(&*self.dom.shell_provider);
            }
            session.focus(&mut self.dom, guest);
            if before.is_none() && guest.is_some() {
                self.program_focused();
            }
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
            (_, Some(_), Some(app)) => {
                let root = format!("panel-{}", app.key());
                current.filter(|&n| self.within(n, &root)).or_else(|| {
                    self.dom
                        .query_selector(&format!("#{root} input, #{root} button"))
                        .ok()
                        .flatten()
                })
            }
            (_, Some((id, content)), _) => {
                let root = content.element();
                let valid = current
                    .filter(|&n| self.within(n, &root) || (!changed && self.within(n, "dock")));
                if changed || editor_removed {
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
                    if matches!(window, Content::Window(App::Guest(_))) {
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
