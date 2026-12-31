//! Notifications have no authority on their own. Re-read only an existing
//! binding, retaining its layout and the desktop's current focus.
use super::*;
use folio_interaction::EVENT_ID;

impl Desktop {
    pub(in crate::state) fn plugin_reply(
        &mut self,
        app: App,
        id: u64,
        result: Result<Reply>,
    ) -> Result<()> {
        let Some(plugin) = self.plugins.get_mut(&app) else {
            return Ok(());
        };
        let Ok(reply) = result else {
            self.plugins.remove(&app);
            let applying = self.context == app
                && matches!(self.dialog, Some(Dialog::Waiting(_, Job::Apply(_))));
            let waiting = matches!(self.dialog, Some(Dialog::Waiting(..)))
                || matches!(&self.dialog, Some(Dialog::PanelReview(review)) if review.needs_provider());
            let bound = self.binding(app).is_some();
            if bound {
                self.discard(app);
            }
            if self.context == app && (waiting || bound) {
                if self.dialog.as_ref().is_none_or(Dialog::app_scoped) {
                    self.cancel();
                }
                if applying {
                    bail!("Lost contact during apply. Check the app before retrying");
                }
                bail!("Plugin disconnected. Reopen the app to reconnect");
            }
            return Ok(());
        };
        if id == EVENT_ID {
            let Reply::Changed { revision } = reply else {
                bail!("Unexpected notification")
            };
            let Some(binding) = self.layers.get_mut(&app).and_then(|l| l.binding.as_mut()) else {
                // A dismissed panel consumes the one-shot notice without rearming.
                return Ok(());
            };
            if !binding.snapshot.live || binding.snapshot.revision != revision {
                return Ok(());
            }
            binding.stale = true;
            // A confirmed write still needs its receipt. A pending preparation
            // must never open a review after this change.
            if self.context == app
                && (self.pending.is_some()
                    || matches!(
                        self.dialog,
                        Some(
                            Dialog::PanelReview(_)
                                | Dialog::Proposal(_)
                                | Dialog::Property { .. }
                                | Dialog::Review(..)
                                | Dialog::Waiting(_, Job::Prepare(_))
                        )
                    ))
            {
                self.cancel();
                self.error = Some("App changed. Review the latest values.".into());
            }
            return self.refresh_if_idle(app);
        }
        match plugin.busy {
            Some(Flight::Refresh(n)) if n == id => {
                plugin.busy = None;
                self.receive_refresh(app, id, reply)
            }
            Some(Flight::Foreground(n)) if n == id => {
                plugin.busy = None;
                let completed = self.complete_job(app, id, reply);
                self.refresh_if_idle(app)?;
                completed
            }
            _ => Ok(()),
        }
    }

    fn refresh_if_idle(&mut self, app: App) -> Result<()> {
        let Some(binding) = self.binding(app).filter(|b| b.stale) else {
            return Ok(());
        };
        let revision = binding.snapshot.revision.clone();
        let plugin = self.plugins.get_mut(&app).context("Missing provider")?;
        if plugin.busy.is_none() {
            self.revision += 1;
            plugin
                .connection
                .send(self.revision, Request::Refresh { revision })?;
            plugin.busy = Some(Flight::Refresh(self.revision));
        }
        Ok(())
    }

    fn receive_refresh(&mut self, app: App, id: u64, reply: Reply) -> Result<()> {
        if !self.binding(app).is_some_and(|b| b.stale) {
            return Ok(());
        }
        let refreshed = match reply {
            Reply::Snapshot(snapshot) => {
                self.replace_binding(app, id, snapshot, RevisionSource::Refresh)
            }
            _ => Err(anyhow::anyhow!("Live update unavailable")),
        };
        if refreshed.is_err() {
            self.discard(app);
            if self.context == app {
                bail!("App controls changed. Inspect the app again");
            }
        }
        Ok(())
    }
}
