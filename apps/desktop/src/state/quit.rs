//! Quitting ends the nested display. Unlike an individual window close,
//! no client can decline, so include every native window in the review.
use super::*;

#[derive(PartialEq, Eq)]
pub struct QuitReview {
    windows: Vec<(ReviewTarget, DraftChanges)>,
    pub calendar_changes: bool,
}

impl QuitReview {
    fn capture(desktop: &Desktop) -> Result<Self> {
        let mut windows = Vec::new();
        for (id, app) in desktop.windows.owners() {
            let drafts = desktop.window_losses(app);
            if !drafts.is_empty() || matches!(app, App::Guest(_)) {
                windows.push((ReviewTarget::at(desktop, app, Some(id))?, drafts));
            }
        }
        // Calendar events outlive the Calendar window, but not the process.
        Ok(Self {
            windows,
            calendar_changes: desktop.calendar.has_event_changes(),
        })
    }

    pub fn losses(&self) -> impl Iterator<Item = (App, &DraftChanges)> {
        self.windows
            .iter()
            .map(|(target, drafts)| (target.owner, drafts))
    }

    pub fn ends_clients(&self) -> bool {
        self.losses().any(|(app, _)| matches!(app, App::Guest(_)))
    }

    fn check(&self, desktop: &Desktop) -> Result<()> {
        ensure!(
            *self == Self::capture(desktop)?,
            "The workspace changed. Review quitting again."
        );
        Ok(())
    }
}

impl Desktop {
    pub(crate) fn request_quit(&mut self) -> Result<CommandEffect> {
        match self.dialog {
            Some(Dialog::Quit(_)) => return Ok(CommandEffect::Unchanged),
            Some(_) => bail!("Quit cancelled. Finish the open dialog before trying again."),
            None => {}
        }
        let review = QuitReview::capture(self)?;
        if review.windows.is_empty() && !review.calendar_changes {
            return Ok(CommandEffect::Quit);
        }
        self.error = None;
        self.dialog = Some(Dialog::Quit(review));
        Ok(CommandEffect::Unchanged)
    }

    /// A change in a background window can invalidate desktop-wide consent.
    pub(super) fn recheck_quit(&mut self) {
        if let Some(Dialog::Quit(review)) = &self.dialog
            && let Err(error) = review.check(self)
        {
            self.dialog = None;
            self.error.get_or_insert_with(|| error.to_string());
        }
    }

    pub(super) fn confirm_quit(&mut self) -> Result<CommandEffect> {
        let Some(Dialog::Quit(review)) = self.dialog.take() else {
            bail!("Review quitting first")
        };
        // Input may arrive before the next poll of the plugin channel.
        review.check(self)?;
        Ok(CommandEffect::Quit)
    }
}
