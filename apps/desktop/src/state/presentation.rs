//! The host chooses where a validated panel lives. Moving it changes only
//! presentation and focus. Its capabilities and binding owner stay fixed.
use super::*;
use clap::ValueEnum;

#[derive(Default, ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    #[default]
    Inline,
    Popup,
    Window,
}
#[derive(Default, ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    TopRight,
    BottomRight,
    BottomLeft,
    TopLeft,
}
impl Anchor {
    pub fn class(self) -> &'static str {
        match self {
            Self::TopRight => "top-right",
            Self::TopLeft => "top-left",
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::TopRight => Self::BottomRight,
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopLeft,
            Self::TopLeft => Self::TopRight,
        }
    }
}
impl Desktop {
    pub fn panel_target(&self, app: App) -> Content {
        if self
            .layer(app)
            .is_some_and(|l| l.presentation == Presentation::Window)
        {
            Content::Tool(app)
        } else {
            app.owner()
        }
    }
    pub fn popup(&self, app: App) -> bool {
        self.layer(app)
            .is_some_and(|l| l.presentation == Presentation::Popup)
    }
    pub fn place_panel(&mut self, app: App, mode: Presentation) -> Result<()> {
        ensure!(
            mode != Presentation::Inline || !matches!(app, App::Guest(_)),
            "Native clients only support popup and window panels"
        );
        ensure!(
            app != App::Local || mode == Presentation::Window,
            "This panel has no parent window"
        );
        let layer = self.layers.get_mut(&app).context("No panel")?;
        layer.presentation = mode;
        if mode != Presentation::Window {
            self.windows.close(Content::Tool(app));
        }
        self.activate_panel(app);
        Ok(())
    }

    fn activate_target(&mut self, target: Content) -> CommandEffect {
        self.context = target.app();
        if self.windows.active() == Some(target) && !self.windows.shell.awaiting_startup_focus() {
            return CommandEffect::Unchanged;
        }
        self.windows.activate(target);
        CommandEffect::Commit
    }

    // The owner and its popup occupy one shell window. A command chooses
    // which one gets input, even when the active window ID stays the same.
    pub(crate) fn activate_owner(&mut self, app: App) -> CommandEffect {
        self.popup_focus = None;
        self.activate_target(app.owner())
    }

    pub(crate) fn activate_panel(&mut self, app: App) -> CommandEffect {
        if app == App::Local && self.layer(app).is_none() {
            return CommandEffect::Commit;
        }
        self.popup_focus = self.popup(app).then_some(app);
        self.activate_target(self.panel_target(app))
    }

    pub(super) fn discard(&mut self, app: App) {
        self.windows.close(Content::Tool(app));
        self.layers.remove(&app);
        if self.popup_focus == Some(app) {
            self.popup_focus = None;
        }
    }

    pub fn guest_opened(&mut self, id: folio_wayland::WindowId, title: String) {
        self.windows.open(id, title, false);
        if let Some(Dialog::Quit(review)) = &mut self.dialog {
            review.opened(id);
        }
        self.recheck_quit();
    }

    pub fn guest_exited(&mut self, id: folio_wayland::WindowId) {
        let app = App::Guest(id);
        self.plugins.remove(&app);
        self.discard(app);
        if self.context == app {
            if self.dialog.as_ref().is_some_and(Dialog::app_scoped) {
                self.cancel();
                self.dialog = Some(Dialog::Closed);
            }
            self.context = self.windows.recent_builtin().unwrap_or(App::Calendar);
        }
        let fallback = if matches!(self.context, App::Guest(_) | App::Local) {
            App::Calendar
        } else {
            self.context
        };
        self.windows.closed(id, fallback);
        if let Some(Dialog::Quit(review)) = &mut self.dialog {
            review.exited(id);
        }
        self.recheck_quit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn desktop() -> Result<Desktop> {
        Desktop::new(
            crate::Mode::Both,
            "2026-05-13".parse()?,
            Source::Demo,
            None,
            false,
        )
    }

    #[test]
    fn window_close_preserves_the_owner_and_its_panel_until_approval() -> Result<()> {
        for app in [App::Calendar, App::Files, App::FilesWindow(2)] {
            for placement in ["inline", "popup", "detach"] {
                let mut d = desktop()?;
                if app == App::FilesWindow(2) {
                    d.command(App::Files, "new-files", "")?;
                }
                let other = if app == App::Calendar {
                    App::Files
                } else {
                    App::Calendar
                };
                d.install(app, TICKETS.into())?;
                d.panel_command(app, placement, "")?;
                d.panel_command(app, "increase:price", "")?;
                let owner = d.windows.lookup(app.owner()).unwrap();
                let panel = d.windows.lookup(d.panel_target(app)).unwrap();
                let active = d.windows.active();

                assert!(matches!(
                    d.command(app, "close", "")?,
                    CommandEffect::Unchanged
                ));
                d.command(other, "confirm-panel", "")?;
                let Some(Dialog::PanelReview(review)) = &d.dialog else {
                    bail!("The owner must approve the loss")
                };
                assert_eq!(review.change.drafts().discarded, ["price"]);
                d.command(app, "cancel", "")?;
                assert!(d.command(app, "confirm-panel", "").is_err());
                assert_eq!(d.windows.active(), active);
                assert_eq!(d.windows.lookup(app.owner()), Some(owner));
                assert_eq!(d.windows.lookup(d.panel_target(app)), Some(panel));
                assert_eq!(d.layer(app).unwrap().values.get("price"), Some(60));

                d.command(app, "close", "")?;
                assert!(matches!(
                    d.command(app, "confirm-panel", "")?,
                    CommandEffect::Commit
                ));
                assert!(d.dialog.is_none() && d.layer(app).is_none());
                assert!(d.windows.lookup(app.owner()).is_none());
                assert!(d.windows.lookup(Content::Tool(app)).is_none());
                assert_ne!(d.context, app);
                assert_ne!(d.popup_focus, Some(app));
                assert!(d.command(app, "confirm-panel", "").is_err());
            }
        }
        Ok(())
    }

    #[test]
    fn quit_checks_standalone_tools_and_reused_slots() -> Result<()> {
        let mut d = desktop()?;
        d.install(App::Local, TICKETS.into())?;
        d.panel_command(App::Local, "increase:price", "")?;
        let app = App::FilesWindow(2);
        d.command(App::Files, "new-files", "")?;
        d.install(app, SEARCH.into())?;
        d.edit(app, "Draft".into());
        d.request_quit()?;
        let Some(Dialog::Quit(review)) = d.dialog.take() else {
            bail!("Expected quit review")
        };
        assert_eq!(review.losses().count(), 2);
        d.edit(app, String::new());
        d.command(app, "close", "")?;
        d.command(App::Files, "new-files", "")?;
        d.install(app, SEARCH.into())?;
        d.edit(app, "Replacement".into());
        d.dialog = Some(Dialog::Quit(review));
        assert!(d.command(app, "confirm-quit", "").is_err());
        assert!(d.dialog.is_none());
        Ok(())
    }

    #[test]
    fn window_close_cannot_follow_a_reused_slot() -> Result<()> {
        let mut d = desktop()?;
        let app = App::FilesWindow(2);
        d.command(App::Files, "new-files", "")?;
        d.install(app, SEARCH.into())?;
        d.edit(app, "Old draft".into());
        d.command(app, "close", "")?;
        let pending = d.dialog.take().context("Expected a close review")?;
        d.edit(app, String::new());
        d.command(app, "close", "")?;
        assert!(d.dialog.is_none() && d.windows.lookup(app.owner()).is_none());
        d.command(App::Files, "new-files", "")?;
        d.install(app, SEARCH.into())?;
        d.edit(app, "New draft".into());
        d.dialog = Some(pending);
        assert!(d.command(app, "confirm-panel", "").is_err());
        assert!(d.windows.lookup(app.owner()).is_some());
        assert_eq!(d.layer(app).unwrap().draft.as_deref(), Some("New draft"));
        Ok(())
    }

    #[test]
    fn window_close_accounts_for_files_undo_even_without_a_panel() -> Result<()> {
        let mut d = desktop()?;
        let app = App::Files;
        d.install(app, RENAME.into())?;
        d.panel_command(app, "review-names", "")?;
        d.command(app, "apply-names", "")?;
        d.panel_command(app, "dismiss", "")?;
        assert!(d.dialog.is_none() && d.layer(app).is_none());
        d.request_quit()?;
        let Some(Dialog::Quit(review)) = &d.dialog else {
            bail!("Quitting loses undo even after dismissing the panel")
        };
        assert!(
            review
                .losses()
                .any(|(owner, loss)| owner == app && loss.clears_undo)
        );
        d.command(app, "cancel", "")?;
        d.command(app, "close", "")?;
        let Some(Dialog::PanelReview(review)) = &d.dialog else {
            bail!("Closing the window loses undo")
        };
        assert!(review.change.drafts().clears_undo);
        d.command(app, "cancel", "")?;
        assert!(d.browser(app).files.can_undo_names());
        d.install(app, RENAME.into())?;
        d.panel_command(app, "undo-names", "")?;
        d.command(app, "close", "")?;
        assert!(d.dialog.is_none() && d.windows.lookup(app.owner()).is_none());
        Ok(())
    }

    #[test]
    fn native_close_is_immediate_after_reverting_edits() -> Result<()> {
        let mut d = desktop()?;
        d.windows.launch(["Editor".into()], true);
        let id = folio_wayland::WindowId::first(0);
        let owner = App::Guest(id);
        d.install(owner, PRINT.into())?;
        d.panel_command(owner, "increase:copies", "")?;
        d.panel_command(owner, "decrease:copies", "")?;
        assert!(
            matches!(d.command(owner, "guest-close:0-0", "")?, CommandEffect::CloseGuest(target) if target == id)
        );
        assert!(d.dialog.is_none() && d.popup(owner));
        Ok(())
    }

    #[test]
    fn native_close_reviews_the_owner_and_keeps_edits_until_exit() -> Result<()> {
        let id = folio_wayland::WindowId::first(0);
        let owner = App::Guest(id);
        let other = App::Guest(folio_wayland::WindowId::first(1));
        for placement in ["popup", "detach"] {
            let mut d = desktop()?;
            d.windows.launch(["Editor".into(), "Editor".into()], false);
            d.install(owner, PRINT.into())?;
            d.panel_command(owner, placement, "")?;
            d.panel_command(owner, "increase:copies", "")?;
            d.windows.activate(other.owner());
            let panel = d.windows.lookup(d.panel_target(owner)).unwrap();
            let window = d.windows.lookup(owner.owner()).unwrap();

            // A request from another window (e.g. the dock) belongs to the target.
            for confirm in [false, true, true] {
                assert!(matches!(
                    d.command(other, "guest-close:0-0", "")?,
                    CommandEffect::Unchanged
                ));
                assert_eq!(d.context, owner);
                assert!(matches!(
                    d.command(other, "confirm-panel", "")?,
                    CommandEffect::Unchanged
                ));
                let Some(Dialog::PanelReview(review)) = &d.dialog else {
                    bail!("Expected close review")
                };
                assert_eq!(review.change.drafts().discarded, ["copies"]);
                assert!(crate::view::page(&d).contains("Close Editor · 1?"));
                if confirm {
                    assert!(
                        matches!(d.command(owner, "confirm-panel", "")?, CommandEffect::CloseGuest(target) if target == id)
                    );
                } else {
                    assert!(matches!(
                        d.command(owner, "cancel", "")?,
                        CommandEffect::Unchanged
                    ));
                }
                // The app may refuse the request, in which case a retry needs fresh consent.
                assert!(d.dialog.is_none());
                assert!(d.command(owner, "confirm-panel", "").is_err());
                assert_eq!(d.windows.active(), Some(other.owner()));
                assert_eq!(d.windows.lookup(owner.owner()), Some(window));
                assert_eq!(d.windows.lookup(d.panel_target(owner)), Some(panel));
                assert_eq!(d.layer(owner).unwrap().values.get("copies"), Some(5));
            }
            d.command(other, "guest-close:0-0", "")?;
            d.guest_exited(id);
            assert!(matches!(d.dialog, Some(Dialog::Closed)));
            assert!(d.windows.get(window).is_none() && d.windows.get(panel).is_none());
            assert!(d.layer(owner).is_none());
            assert!(d.command(owner, "confirm-panel", "").is_err());
            assert_eq!(d.windows.active(), Some(other.owner()));
        }
        Ok(())
    }

    #[test]
    fn native_exit_withdraws_a_detached_panel_during_review() -> Result<()> {
        let mut d = desktop()?;
        d.windows.launch(["Guest".into()], true);
        let id = folio_wayland::WindowId::first(0);
        let app = App::Guest(id);
        d.install(app, PRINT.into())?;
        d.panel_command(app, "detach", "")?;
        d.panel_command(app, "increase:copies", "")?;
        assert!(d.command(app, "close", "").is_err());
        assert!(d.dialog.is_none());
        d.panel_command(app, "dismiss", "")?;
        assert!(matches!(d.dialog, Some(Dialog::PanelReview(_))));
        d.guest_exited(id);
        assert!(matches!(d.dialog, Some(Dialog::Closed)));
        assert!(d.layer(app).is_none() && d.windows.lookup(Content::Tool(app)).is_none());
        assert!(d.command(app, "confirm-panel", "").is_err());
        Ok(())
    }

    #[test]
    fn reviewed_tool_is_scoped_to_one_guest_and_dies_with_it() -> Result<()> {
        let mut d = desktop()?;
        d.windows.launch(["First".into(), "Second".into()], false);
        let id = folio_wayland::WindowId::first(0);
        let owner = App::Guest(id);
        d.windows.activate(owner.owner());
        d.command(owner, "ask", "")?;
        let request = d.begin_generation("Edit this panel")?.id;
        d.receive(Message::Model(request, owner, Ok(PRINT.into())))?;
        assert!(d.layer(owner).is_none());
        d.command(owner, "accept", "")?;
        assert!(d.popup(owner));
        d.panel_command(owner, "detach", "")?;
        assert_eq!(d.windows.active(), Some(Content::Tool(owner)));
        d.command(owner, "ask", "")?;
        let request = d.begin_generation("Edit this panel")?.id;
        d.guest_exited(id);
        d.receive(Message::Model(request, owner, Ok(TICKETS.into())))?;
        assert!(matches!(d.dialog, Some(Dialog::Closed)));
        assert!(d.layer(owner).is_none());
        assert!(d.windows.lookup(Content::Tool(owner)).is_none());
        assert!(d.windows.guest().is_some_and(|g| g != id));
        assert!(d.install(owner, TICKETS.into()).is_err());
        Ok(())
    }
}
