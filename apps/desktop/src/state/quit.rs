//! Review the workspace once. Ask one native window at a time to close
//! and keep the display alive until the client releases its surfaces.
use super::*;
use folio_wayland::WindowId as Guest;
use std::collections::BTreeSet;

/// The requested window and any additional toplevels it opens (e.g. Save
/// As). They may receive input, but never receive another close request.
struct Closing {
    owner: Guest,
    focus: Guest,
    open: BTreeSet<Guest>,
}

pub struct QuitReview {
    windows: Vec<(ReviewTarget, DraftChanges)>,
    pub calendar_changes: bool,
    closing: Option<Closing>,
}

impl QuitReview {
    fn capture(desktop: &Desktop, closing: Option<&Closing>) -> Result<Self> {
        let mut windows = Vec::new();
        for (id, app) in desktop.windows.owners() {
            // A request already sent cannot be recalled. Its provider may
            // disconnect while the client finishes saving.
            if let App::Guest(guest) = app
                && closing.is_some_and(|c| c.open.contains(&guest))
            {
                continue;
            }
            let drafts = desktop.window_losses(app);
            if !drafts.is_empty() || matches!(app, App::Guest(_)) {
                windows.push((ReviewTarget::at(desktop, app, Some(id))?, drafts));
            }
        }
        Ok(Self {
            windows,
            calendar_changes: desktop.calendar.has_event_changes(),
            closing: None,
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

    fn next_guest(&self, windows: &WindowBindings) -> Option<(usize, Guest)> {
        let mut guests = self
            .windows
            .iter()
            .enumerate()
            .filter_map(|(index, (target, _))| match target.owner {
                App::Guest(id) => Some((index, id)),
                _ => None,
            });
        let first = guests.next()?;
        let mut next = first;
        // Only reviewed windows may participate. Preserve review order
        // when two siblings have the same priority.
        let mut highest = Default::default();
        for candidate in guests {
            if let Some(priority) = windows.native.priority(first.1, candidate.1)
                && priority > highest
            {
                next = candidate;
                highest = priority;
            }
        }
        Some(next)
    }

    pub fn waiting(&self) -> bool {
        self.closing.is_some()
    }

    fn check(&self, desktop: &Desktop) -> Result<()> {
        let remaining = Self::capture(desktop, self.closing.as_ref())?;
        ensure!(
            self.windows == remaining.windows
                && self.calendar_changes == remaining.calendar_changes,
            "The workspace changed. Review quitting again."
        );
        Ok(())
    }

    pub(super) fn opened(&mut self, id: Guest) {
        if let Some(closing) = &mut self.closing
            && closing.owner.client == id.client
        {
            closing.open.insert(id);
        }
    }

    pub(super) fn exited(&mut self, id: Guest) {
        if let Some(closing) = &mut self.closing {
            closing.open.remove(&id);
            // A client may close several of its windows together.
            self.windows
                .retain(|(target, _)| target.owner != App::Guest(id));
        }
    }
}

impl Desktop {
    pub(crate) fn request_quit(&mut self) -> Result<CommandEffect> {
        match &self.dialog {
            Some(Dialog::Quit(review)) => {
                if review.waiting() {
                    self.cancel();
                }
                return Ok(CommandEffect::Unchanged);
            }
            Some(_) => bail!("Quit cancelled. Finish the open dialog before trying again."),
            None => {}
        }
        let review = QuitReview::capture(self, None)?;
        if review.windows.is_empty() && !review.calendar_changes {
            return Ok(CommandEffect::Quit);
        }
        self.error = None;
        self.dialog = Some(Dialog::Quit(review));
        Ok(CommandEffect::Unchanged)
    }

    /// Present the selected document or its prompt without changing the workspace.
    pub(crate) fn quit_window(&self) -> Option<(folio_shell::WindowId, Guest)> {
        let Dialog::Quit(review) = self.dialog.as_ref()? else {
            return None;
        };
        let id = review.closing.as_ref()?.focus;
        Some((self.windows.lookup(Content::Native(id))?, id))
    }

    pub(crate) fn closing_clients(&self) -> bool {
        matches!(&self.dialog, Some(Dialog::Quit(review)) if review.waiting())
    }

    pub(super) fn recheck_quit(&mut self) {
        if let Some(Dialog::Quit(review)) = &self.dialog
            && let Err(error) = review.check(self)
        {
            self.dialog = None;
            self.error.get_or_insert_with(|| error.to_string());
        }
    }

    /// Advance only after processing the entire compositor batch. The owner
    /// can disappear in the same batch that presents a new save dialog.
    pub(crate) fn after_guest_updates(
        &mut self,
        mapped: impl Fn(Guest) -> bool,
    ) -> Result<CommandEffect> {
        if let Some(Dialog::Quit(review)) = &mut self.dialog
            && let Some(closing) = &mut review.closing
        {
            if closing.open.is_empty() {
                return self.advance_quit();
            }
            // Resolve once for the whole batch. Keyboard and rendering
            // must agree even when a new surface has yet to paint.
            let owner = closing.owner;
            let open = &closing.open;
            let native = &self.windows.native;
            closing.focus = if let Some(id) = native.preferred(owner, open, mapped) {
                id
            } else if open.contains(&owner) {
                owner
            } else if let Some(id) = native.preferred(owner, open, |_| true) {
                // Keep the replacement mounted while waiting for its first buffer.
                id
            } else {
                self.cancel();
                bail!("Another window opened. Review quitting again.");
            };
        }
        Ok(CommandEffect::Unchanged)
    }

    pub(super) fn advance_quit(&mut self) -> Result<CommandEffect> {
        let Some(Dialog::Quit(mut review)) = self.dialog.take() else {
            bail!("Review quitting first")
        };
        // Check queued plugin notifications before every irreversible step.
        review.check(self)?;
        let Some((index, id)) = review.next_guest(&self.windows) else {
            return Ok(CommandEffect::Quit);
        };
        review.windows.remove(index);
        review.closing = Some(Closing {
            owner: id,
            focus: id,
            open: BTreeSet::from([id]),
        });
        self.dialog = Some(Dialog::Quit(review));
        Ok(CommandEffect::CloseGuest(id))
    }
}
