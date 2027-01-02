//! The host chooses where a validated panel lives. Moving it changes only
//! presentation and focus. Its capabilities and binding owner stay fixed.
use super::*;
impl Desktop {
    pub fn place_panel(&mut self, app: App, mode: Presentation) -> Result<()> {
        ensure!(
            mode != Presentation::Inline || !matches!(app, App::Guest(_)),
            "Native clients only support popup and window panels"
        );
        let layer = self.panels.get_mut(app).context("No panel")?;
        layer.presentation = mode;
        if mode != Presentation::Window {
            self.windows.close(Content::Tool(app));
        }
        self.windows.activate(self.panels.target(app));
        self.panels.focused = (mode == Presentation::Popup).then_some(app);
        Ok(())
    }
    pub(super) fn discard_panel(&mut self, app: App) {
        self.windows.close(Content::Tool(app));
        self.panels.remove(app);
    }
    pub fn guest_opened(&mut self, id: folio_wayland::WindowId, title: String) {
        self.windows.open(id, title, false);
        if let Err(e) = self.watching.opened(id, &self.outbox) {
            self.error = Some(format!("{e:#}"));
        }
        if let Some(Modal {
            kind: Dialog::Quit(quit),
            ..
        }) = &mut self.dialog
        {
            quit.opened(id);
        }
    }
    pub fn guest_exited(&mut self, id: folio_wayland::WindowId) {
        let app = App::Guest(id);
        self.plugins.disconnect(app);
        self.watching.closed(id);
        self.assistant.forget(app);
        self.discard_panel(app);
        if let Some(dialog) = &self.dialog
            && dialog.owner == app
        {
            // Closing a window cannot retract an apply already sent to a provider.
            let applying = dialog.kind.working();
            // A button can be there to close the window.
            let pressed = matches!(&dialog.kind, Dialog::Acting(_, act) if act.change == folio_context::Change::Press);
            self.cancel();
            if !pressed {
                self.open_dialog(
                    app,
                    if applying {
                        Dialog::OutcomeUnknown
                    } else {
                        Dialog::Closed
                    },
                );
            }
        }
        if let Some(Modal {
            kind: Dialog::Quit(quit),
            ..
        }) = &mut self.dialog
        {
            quit.exited(id);
        }
        self.windows.closed(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_tool_is_scoped_to_one_guest_and_dies_with_it() -> Result<()> {
        let mut d = Desktop::new(crate::state::sample(), None, false)?;
        d.windows.launch(["First".into(), "Second".into()], false);
        let id = folio_wayland::WindowId::first(0);
        let owner = App::Guest(id);
        d.windows.activate(owner.owner());
        d.answer(owner, PANEL)?;
        assert!(d.panels.get(owner).is_none());
        d.command(owner, "open-suggestion", "")?;
        assert!(d.panels.popup(owner));
        d.panel_command(owner, "detach", "")?;
        assert_eq!(d.windows.active(), Some(Content::Tool(owner)));
        let ticket = d.assistant.expect(owner);
        d.command(owner, "ask", "")?;
        d.guest_exited(id);
        d.receive(Message::Model(ticket, Ok(NOTE.into())))?;
        assert!(d.assistant.suggestion(owner).is_none());
        assert!(matches!(d.take_dialog(), Some(Dialog::Closed)));
        assert!(d.panels.get(owner).is_none());
        assert!(d.windows.lookup(Content::Tool(owner)).is_none());
        assert!(d.windows.guest().is_some_and(|g| g != id));
        assert!(d.install(owner, NOTE.into()).is_err());
        Ok(())
    }
}
