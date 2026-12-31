//! The frame, dock and window menu share one window policy.
use super::*;
use folio_shell::WindowId;

#[derive(Debug)]
pub enum WindowAction {
    Show,
    Minimize,
    Zoom,
    Close,
}

/// Keep targets fixed while a finger is down. A closed window leaves an
/// unavailable row until the menu reopens, even when its app slot is reused.
pub struct WindowMenu {
    ids: Vec<WindowId>,
    page: usize,
}

impl WindowMenu {
    const PAGE_SIZE: usize = 4;

    pub(super) fn new(windows: &WindowBindings) -> Self {
        Self {
            ids: windows.shell.recent().collect(),
            page: 0,
        }
    }

    pub fn page(&self) -> usize {
        self.page
    }

    pub fn pages(&self) -> usize {
        self.ids.len().div_ceil(Self::PAGE_SIZE)
    }

    pub fn rows(&self) -> impl Iterator<Item = (usize, WindowId)> + '_ {
        self.ids
            .iter()
            .copied()
            .enumerate()
            .skip(self.page * Self::PAGE_SIZE)
            .take(Self::PAGE_SIZE)
    }

    pub(super) fn target(&self, windows: &WindowBindings, index: usize) -> Result<Content> {
        self.rows()
            .find(|(i, _)| *i == index)
            .and_then(|(_, id)| windows.get(id))
            .context("Window no longer available")
    }

    pub(super) fn step(&mut self, forward: bool) -> Result<()> {
        self.page = self
            .page
            .checked_add_signed(if forward { 1 } else { -1 })
            .filter(|&p| p < self.pages())
            .context("No such window page")?;
        Ok(())
    }
}

impl Desktop {
    fn request_window_close(&mut self, target: Content) -> Result<PanelOutcome> {
        if let Content::Tool(app) = target {
            return self.dismiss(app);
        }
        let app = target.app();
        self.request_panel_change(app, PanelChange::CloseWindow(self.window_losses(app)))
    }

    pub(super) fn window_losses(&self, app: App) -> DraftChanges {
        let mut drafts = self.draft_changes(app, None);
        // Rename undo belongs to the browser, even after its panel is gone.
        if let Some(browser) = self.browsers.get(&app) {
            drafts.clears_undo |= browser.files.can_undo_names();
        }
        drafts
    }

    pub(super) fn apply_window_close(&mut self, app: App) -> PanelOutcome {
        // xdg_toplevel.close is advisory. Keep the panel, grant and placement
        // until guest_exited observes that the surface actually went away.
        if let App::Guest(id) = app {
            return PanelOutcome::CloseRequested(id);
        }
        self.browsers.remove(&app);
        self.discard(app);
        self.windows.close(app.owner());
        if self.context == app {
            self.cancel();
            self.context = self.windows.recent_builtin().unwrap_or(App::Calendar);
        }
        PanelOutcome::WindowClosed
    }

    pub(super) fn window_command(
        &mut self,
        target: Content,
        action: WindowAction,
    ) -> Result<CommandEffect> {
        let opening = self.windows.lookup(target).is_none();
        // A stale control must never recreate a panel, native client or Files instance.
        if opening {
            ensure!(
                matches!(action, WindowAction::Show)
                    && matches!(target, Content::Builtin(app) if app.has_launcher()),
                "This window is closed"
            );
        }
        match action {
            WindowAction::Show => {
                self.popup_focus = None;
                // Only the host knows which clients have a current buffer.
                if let Content::Native(id) = target {
                    return Ok(CommandEffect::ShowGuest(id));
                }
                self.windows.show(target);
                if opening {
                    self.attach_browsers()?;
                }
                self.context = target.app();
            }
            WindowAction::Minimize => self.windows.hide(target),
            WindowAction::Zoom => self.windows.toggle_zoom(target),
            WindowAction::Close => {
                let outcome = self.request_window_close(target)?;
                return Ok(self.panel_effect(target.app(), outcome));
            }
        }
        Ok(CommandEffect::Commit)
    }
}
