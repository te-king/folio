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
        self.popup_focus = None;
        self.activate_panel(app);
        Ok(())
    }
    pub(super) fn activate_target(&mut self, app: App, target: Content) -> LayoutEffect {
        self.context = app;
        if self.windows.active() == Some(target) && !self.windows.shell.awaiting_startup_focus() {
            return LayoutEffect::Unchanged;
        }
        self.windows.activate(target);
        LayoutEffect::Commit
    }

    pub(super) fn activate_panel(&mut self, app: App) -> LayoutEffect {
        if app == App::Local && self.layer(app).is_none() {
            return LayoutEffect::Commit;
        }
        if self.popup(app) {
            self.popup_focus = Some(app);
        }
        self.activate_target(app, self.panel_target(app))
    }

    pub(super) fn request_window_close(&mut self, app: App) -> Result<PanelOutcome> {
        ensure!(
            matches!(app.owner(), Content::Builtin(_)),
            "Close native clients through their application"
        );
        ensure!(
            self.windows.lookup(app.owner()).is_some(),
            "This window is closed"
        );
        let mut drafts = self.draft_changes(app, None);
        // Rename undo belongs to the browser, even after its panel is gone.
        if let Some(browser) = self.browsers.get(&app) {
            drafts.clears_undo |= browser.files.can_undo_names();
        }
        self.request_panel_change(app, PanelChange::CloseWindow(drafts))
    }

    pub(super) fn close_builtin(&mut self, app: App) {
        self.browsers.remove(&app);
        self.discard(app);
        self.windows.close(app.owner());
        if self.context == app {
            self.cancel();
            self.context = self.windows.recent_builtin().unwrap_or(App::Calendar);
        }
    }

    pub(super) fn discard(&mut self, app: App) {
        self.windows.close(Content::Tool(app));
        self.layers.remove(&app);
        if self.popup_focus == Some(app) {
            self.popup_focus = None;
        }
    }
    pub fn guest_exited(&mut self, id: folio_wayland::WindowId) {
        let app = App::Guest(id);
        self.plugins.remove(&app);
        self.discard(app);
        if self.context == app {
            if self.dialog.is_some() {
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
                    LayoutEffect::Unchanged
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
                    LayoutEffect::Commit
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
