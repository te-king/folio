//! Pin a model edit to its owner and host-issued inspection across both
//! asynchronous generation and user review. Only the prompt and guide go
//! to Ollama. Neither provider revisions nor private drafts are needed.
use super::*;
use folio_html::{Grant, ModelReply, ModelRequest, PanelScope};
mod worker;
pub(super) use worker::Worker;

#[derive(Clone, Copy)]
struct Target {
    owner: App,
    inspection: Option<u64>,
}

impl Target {
    fn check(self, desktop: &Desktop, app: App) -> Result<()> {
        ensure!(
            self.owner == app
                && desktop.context == app
                && self.inspection == desktop.current_inspection(app)?,
            "The app changed. Ask again"
        );
        Ok(())
    }
}

pub(super) struct Pending {
    id: u64,
    scope: PanelScope,
    target: Target,
}

enum ReviewPage {
    Layout,
    Source,
}

pub struct Review {
    target: Target,
    page: ReviewPage,
    pub replacement: Replacement,
}

impl Review {
    pub fn preview(&self) -> Option<&Panel> {
        match self.page {
            ReviewPage::Layout => self.replacement.panel.as_ref(),
            ReviewPage::Source => None,
        }
    }

    pub fn has_inspection(&self) -> bool {
        self.target.inspection.is_some()
    }
}

pub(crate) struct Generation {
    pub(super) id: u64,
    pub request: ModelRequest,
    owner: App,
    tx: mpsc::Sender<Message>,
    wake: Arc<AtomicWaker>,
}

impl Generation {
    pub fn complete(self, reply: Result<String>) {
        let _ = self.tx.send(Message::Model(self.id, self.owner, reply));
        self.wake.wake();
    }
}

impl Desktop {
    pub fn generating(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn panel_scope(&self, app: App) -> PanelScope {
        match self.binding(app) {
            Some(binding) => PanelScope::Inspected(Grant::from_snapshot(&binding.snapshot)),
            None => PanelScope::Profile(app.capabilities()),
        }
    }

    pub(crate) fn begin_generation(&mut self, prompt: &str) -> Result<Generation> {
        ensure!(!self.generating(), "Waiting for a response");
        let owner = self.context;
        let target = Target {
            owner,
            inspection: self.current_inspection(owner)?,
        };
        let scope = self.panel_scope(owner);
        let request = scope.request(prompt, self.layer(owner).map(|l| l.source.as_str()))?;
        self.revision += 1;
        let id = self.revision;
        self.pending = Some(Pending { id, target, scope });
        Ok(Generation {
            id,
            owner,
            request,
            tx: self.tx.clone(),
            wake: self.wake.clone(),
        })
    }

    pub fn model_enabled(&self) -> bool {
        self.model.is_some()
    }

    pub(super) fn request(&mut self, prompt: &str) -> Result<()> {
        ensure!(
            self.model_enabled(),
            "Use --model to enable local generation"
        );
        let job = self.begin_generation(prompt)?;
        self.model.as_ref().unwrap().submit(job);
        Ok(())
    }

    pub(super) fn cancel_generation(&mut self) {
        if self.pending.take().is_some()
            && let Some(worker) = &self.model
        {
            worker.cancel();
        }
    }

    pub(super) fn receive_model(
        &mut self,
        id: u64,
        owner: App,
        result: Result<String>,
    ) -> Result<bool> {
        let Some(pending) = self
            .pending
            .take_if(|p| p.id == id && p.target.owner == owner)
        else {
            // An obsolete completion must not trigger a new scene or
            // clear another request's progress indicator.
            return Ok(false);
        };
        if self.context != owner {
            return Ok(true);
        }
        if let Err(error) = pending.target.check(self, owner) {
            self.cancel();
            return Err(error);
        }
        let source = result?;
        let ModelReply::Edit(panel) = pending.scope.parse_reply(&source)? else {
            bail!("This request is outside the available controls")
        };
        self.dialog = Some(Dialog::Review(Review {
            target: pending.target,
            page: ReviewPage::Layout,
            replacement: self.plan_edit(owner, source, panel),
        }));
        Ok(true)
    }

    // Both review commands must retire a stale proposal even when a plugin
    // notice is queued but the desktop has not yet processed it.
    fn take_review(&mut self, app: App) -> Result<Review> {
        let Some(Dialog::Review(review)) = self.dialog.take() else {
            bail!("Review the suggestion first")
        };
        review.target.check(self, app)?;
        Ok(review)
    }

    pub(super) fn toggle_review_source(&mut self, app: App) -> Result<()> {
        let mut review = self.take_review(app)?;
        review.page = match review.page {
            ReviewPage::Layout => ReviewPage::Source,
            ReviewPage::Source => ReviewPage::Layout,
        };
        self.dialog = Some(Dialog::Review(review));
        Ok(())
    }

    pub(super) fn accept_model(&mut self, app: App) -> Result<()> {
        let review = self.take_review(app)?;
        self.publish(app, review.replacement, None);
        Ok(())
    }
}
