//! Hold the candidate order steady until the initiating modifier is released.
//! The host desktop may reserve Alt+Tab, so Ctrl+Backquote is also supported.
use super::{Client, view};
use blitz_traits::events::{BlitzKeyEvent, UiEventData};
use keyboard_types::{Code, Key, Modifiers, NamedKey};

pub(super) struct Switcher {
    choice: folio_shell::Switcher,
    modifier: NamedKey,
}

fn shortcut(k: &BlitzKeyEvent) -> Option<NamedKey> {
    if k.is_composing
        || k.modifiers
            .intersects(Modifiers::META | Modifiers::ALT_GRAPH)
    {
        return None;
    }
    match (
        k.modifiers.contains(Modifiers::ALT),
        k.modifiers.contains(Modifiers::CONTROL),
    ) {
        (true, false) if k.code == Code::Tab || k.key == Key::Named(NamedKey::Tab) => {
            Some(NamedKey::Alt)
        }
        (false, true) if k.code == Code::Backquote => Some(NamedKey::Control),
        _ => None,
    }
}

impl Client {
    pub(super) fn check_switcher(&mut self) -> bool {
        // The destination can change even if no window opens or closes.
        if let Some(s) = &self.switcher
            && (self.state.dialog.is_some()
                || !s
                    .choice
                    .valid(&self.state.windows.shell, self.navigation_targets()))
        {
            self.switcher = None;
            self.draw_switcher();
            return true;
        }
        false
    }

    fn draw_switcher(&mut self) {
        let id = self.dom.get_element_by_id("switcher").unwrap();
        let html = self
            .switcher
            .as_ref()
            .map(|s| view::switcher(&self.state, s.choice.candidates(), s.choice.selected()))
            .unwrap_or_default();
        self.dom.mutate().set_inner_html(id, &html);
        self.redraw_frames();
    }

    fn finish_switch(&mut self, commit: bool) {
        // A final hint or unmap may already be waiting for the next
        // frame. Draining it can also cancel this chooser.
        if commit {
            self.read_guest();
        }
        let Some(s) = self.switcher.take() else {
            return;
        };
        if commit {
            let targets = self.navigation_targets();
            if s.choice.commit(&mut self.state.windows.shell, targets) {
                self.commit_layout();
            }
        }
        self.draw_switcher();
        self.update();
    }

    pub(super) fn switch_event(&mut self, event: &UiEventData) -> bool {
        use UiEventData::*;
        if self.grab.is_some()
            || self.state.dialog.is_some()
            || self.session.as_ref().is_some_and(|s| s.grabbed())
        {
            return false;
        }
        if let KeyDown(k) = event
            && let Some(modifier) = shortcut(k)
        {
            let reverse = k.modifiers.contains(Modifiers::SHIFT);
            if let Some(s) = &mut self.switcher {
                if s.modifier != modifier {
                    return true;
                }
                s.choice.step(reverse);
            } else {
                let targets = self.navigation_targets();
                let Some(choice) = self.state.windows.shell.switcher(reverse, targets) else {
                    return false;
                };
                if let Some(session) = &mut self.session {
                    session.leave();
                }
                self.switcher = Some(Switcher { choice, modifier });
                self.apply_keyboard(false);
            }
            self.draw_switcher();
            return true;
        }

        let Some(s) = &mut self.switcher else {
            return false;
        };
        match event {
            KeyUp(k) if k.key == Key::Named(s.modifier) => self.finish_switch(true),
            KeyDown(k) if k.key == Key::Named(NamedKey::Enter) => self.finish_switch(true),
            KeyDown(k) if k.key == Key::Named(NamedKey::Escape) => self.finish_switch(false),
            PointerMove(p) => {
                self.dom
                    .set_pointer_hover_to(p.id, p.coords.client_x, p.coords.client_y);
            }
            PointerUp(p) => {
                let mut node = self
                    .dom
                    .element_from_point(p.coords.client_x, p.coords.client_y);
                let mut choice = None;
                while let Some(current) = node.and_then(|id| self.dom.get_node(id)) {
                    if let Some(i) = current
                        .element_data()
                        .and_then(|el| el.attr(blitz_dom::LocalName::from("data-switch")))
                        .and_then(|v| v.parse::<usize>().ok())
                    {
                        choice = Some(i);
                        break;
                    }
                    node = current.parent;
                }
                let commit = choice.is_some_and(|i| s.choice.select(i));
                self.finish_switch(commit);
            }
            WindowBlur => {
                self.switcher = None;
                self.draw_switcher();
                return false;
            }
            _ => {}
        }
        true
    }
}
