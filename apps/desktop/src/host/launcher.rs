//! Start installed programs, and drive their list from the keyboard.
use super::{App, Client, Content, Session};
use crate::{programs::Program, state::actions::Action, view::PROGRAM_ROW};
use anyhow::{Context, Result};
use blitz_dom::ScrollBehavior;
use blitz_traits::events::UiEventData;
use keyboard_types::{Code, Key, Modifiers, NamedKey};
use std::collections::BTreeMap;

impl Client {
    /// Open a window for a program right away, so there is something to see
    /// while it loads.
    pub(super) fn start_program(&mut self, program: Program) -> Result<()> {
        let session = match &mut self.session {
            Some(session) => session,
            none => {
                let wake = self.state.outbox.wake.clone();
                let wake = move || wake.wake();
                let keyboard = self.state.keyboard.clone();
                none.insert(Session::start(
                    &mut self.dom,
                    &[],
                    BTreeMap::new(),
                    keyboard,
                    wake,
                )?)
            }
        };
        let id = session.launch(&program)?;
        let windows = &mut self.state.windows;
        if let Some(layout) = &mut self.layout {
            layout.launched(id.client, program.id, windows);
        }
        windows.open(id, program.title, true);
        windows.sync_navigation(|id| session.mapped(id));
        if let Some(layout) = &self.layout {
            layout.place(windows, Content::Window(App::Guest(id)));
        }
        self.commit_layout();
        Ok(())
    }

    /// Start the programs from the settings file, and report the others.
    pub(super) fn start_programs(&mut self, ids: &[String]) {
        for id in ids {
            let result = self
                .state
                .programs
                .find(id)
                .context("It is not installed, or is hidden")
                .and_then(|program| self.start_program(program));
            if let Err(e) = result {
                self.state.error = Some(format!("Could not start {id}. {e:#}"));
            }
        }
        self.update();
    }

    /// Ctrl+Alt+Space opens the list from anywhere. Up and Down move its
    /// selection while the search field keeps the focus.
    pub(super) fn launcher_event(&mut self, event: &UiEventData) -> bool {
        let UiEventData::KeyDown(k) = event else {
            return false;
        };
        if k.code == Code::Space
            && k.modifiers.contains(Modifiers::CONTROL | Modifiers::ALT)
            && self.state.dialog.is_none()
        {
            let result = self
                .state
                .dispatch(self.state.target(), Action::Programs, "", false);
            self.finish(result);
            return true;
        }
        let back = match k.key {
            Key::Named(NamedKey::ArrowUp) => true,
            Key::Named(NamedKey::ArrowDown) => false,
            _ => return false,
        };
        let Some(launcher) = self.state.launcher_mut() else {
            return false;
        };
        launcher.step(back);
        self.update();
        self.show_selected_program();
        true
    }

    pub(super) fn show_selected_program(&mut self) {
        let Some(launcher) = self.state.launcher() else {
            return;
        };
        let top = (launcher.selected() * PROGRAM_ROW) as f64;
        let list = self.dom.get_element_by_id("programs").expect("open list");
        let node = self.dom.get_node(list).expect("open list");
        let height = node.final_layout().size.height as f64;
        let bottom = top + PROGRAM_ROW as f64 - height;
        let current = node.scroll_offset().y;
        let next = current.min(top).max(bottom);
        if next != current {
            self.dom.scroll_to(list, 0., next, ScrollBehavior::Instant);
        }
        self.redraw_frames();
    }
}
