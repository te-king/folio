//! Close Folio by asking its programs to close, one window at a time. The
//! display stays up until each has gone, so they can show their save prompts.
use super::*;
use folio_wayland::WindowId as Guest;
use std::collections::BTreeSet;

pub struct Quit {
    /// The window that was asked to close.
    owner: Guest,
    /// The window in front: the owner, or a prompt it opened.
    focus: Guest,
    /// The owner and every window its program opened since. Prompts take input
    /// but are not asked to close, because that would cancel them.
    open: BTreeSet<Guest>,
}

impl Quit {
    pub(super) fn opened(&mut self, id: Guest) {
        if self.owner.client == id.client {
            self.open.insert(id);
        }
    }
    pub(super) fn exited(&mut self, id: Guest) {
        self.open.remove(&id);
    }
}

impl Desktop {
    /// Asking again while programs are closing cancels.
    pub fn request_quit(&mut self) -> Result<Effect> {
        if self.quitting() {
            self.cancel();
            return Ok(Effect::None);
        }
        if let Some(Modal {
            kind: Dialog::Waiting(_, Job::Apply(_)),
            ..
        }) = self.dialog
        {
            bail!("Folio is applying a change. Close it again when that finishes.")
        }
        self.cancel();
        Ok(self.close_next())
    }

    pub fn quitting(&self) -> bool {
        self.quit_window().is_some()
    }

    /// The only window that takes input while Folio is closing.
    pub fn quit_window(&self) -> Option<Guest> {
        match &self.dialog.as_ref()?.kind {
            Dialog::Quit(quit) => Some(quit.focus),
            _ => None,
        }
    }

    /// Dialogs close before the window they belong to.
    fn close_next(&mut self) -> Effect {
        let mut guests = self.windows.names.keys().copied();
        let Some(first) = guests.next() else {
            return Effect::Quit;
        };
        let mut owner = first;
        let mut highest = Default::default();
        for id in guests {
            if let Some(priority) = self.windows.native.priority(first, id)
                && priority > highest
            {
                owner = id;
                highest = priority;
            }
        }
        let quit = Quit {
            owner,
            focus: owner,
            open: BTreeSet::from([owner]),
        };
        self.open_dialog(App::Desktop, Dialog::Quit(quit));
        Effect::CloseClient(owner)
    }

    /// Call once per batch of compositor updates. A window can close in the same
    /// batch that presents its save prompt.
    pub fn continue_quit(&mut self, mapped: impl Fn(Guest) -> bool) -> Effect {
        let Some(Modal {
            kind: Dialog::Quit(quit),
            ..
        }) = &mut self.dialog
        else {
            return Effect::None;
        };
        let native = &self.windows.native;
        let (owner, open) = (quit.owner, &quit.open);
        let next = native
            .preferred(owner, open, mapped)
            .or_else(|| open.contains(&owner).then_some(owner))
            // Show a prompt that has yet to paint rather than nothing.
            .or_else(|| native.preferred(owner, open, |_| true));
        match next {
            Some(id) => {
                quit.focus = id;
                Effect::None
            }
            None => self.close_next(),
        }
    }
}
