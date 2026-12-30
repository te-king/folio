//! Hold the candidate order steady until the initiating modifier is released.
//! The host desktop may reserve Alt+Tab, so Ctrl+Backquote is also supported.
use super::{Client, Window, view};
use blitz_traits::events::{BlitzKeyEvent, UiEventData};
use keyboard_types::{Code, Key, Modifiers, NamedKey};

pub(super) struct Switcher {
    windows: Vec<Window>,
    selected: usize,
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
    pub(super) fn check_switcher(&mut self) {
        // A client may open or close a window while a choice is pending.
        if let Some(s) = &self.switcher
            && (self.state.dialog.is_some()
                || self.state.windows.recent().ne(s.windows.iter().copied()))
        {
            self.switcher = None;
            self.draw_switcher();
        }
    }

    fn draw_switcher(&mut self) {
        let id = self.dom.get_element_by_id("switcher").unwrap();
        let html = self
            .switcher
            .as_ref()
            .map(|s| view::switcher(&self.state.windows, &s.windows, s.selected))
            .unwrap_or_default();
        self.dom.mutate().set_inner_html(id, &html);
        self.redraw_frames();
    }

    fn finish_switch(&mut self, commit: bool) {
        let Some(s) = self.switcher.take() else {
            return;
        };
        if commit {
            let window = s.windows[s.selected];
            self.state.windows.switch_to(window);
            if let Window::Builtin(app) = window {
                self.state.active = app;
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
            let first = self.switcher.is_none();
            if first {
                let windows: Vec<_> = self.state.windows.recent().collect();
                if windows.is_empty() || (windows.len() == 1 && self.state.windows.active.is_some())
                {
                    return false;
                }
                if let Some(session) = &mut self.session {
                    session.leave();
                    session.blur();
                }
                self.switcher = Some(Switcher {
                    windows,
                    selected: 0,
                    modifier,
                });
            }
            let s = self.switcher.as_mut().unwrap();
            if s.modifier == modifier {
                let n = s.windows.len();
                if k.modifiers.contains(Modifiers::SHIFT) {
                    s.selected = (s.selected + n - 1) % n;
                } else if !first || self.state.windows.active.is_some() {
                    s.selected = (s.selected + 1) % n;
                }
                self.draw_switcher();
            }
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
                        .filter(|&i| i < s.windows.len())
                    {
                        choice = Some(i);
                        break;
                    }
                    node = current.parent;
                }
                if let Some(i) = choice {
                    s.selected = i;
                }
                self.finish_switch(choice.is_some());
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
