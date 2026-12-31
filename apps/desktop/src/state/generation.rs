//! Pin a model edit to its owner and host-issued inspection across both
//! asynchronous generation and user review. Only the prompt and guide go
//! to Ollama. Neither provider revisions nor private drafts are needed.
use super::*;
use folio_html::{Grant, ModelReply, ModelRequest, PanelScope};
mod worker;
pub(super) use worker::Worker;

pub(super) struct Pending {
    id: u64,
    scope: PanelScope,
    target: ReviewTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewPage {
    Layout,
    Source,
    Refine,
}

pub struct Review {
    target: ReviewTarget,
    page: ReviewPage,
    pub replacement: Replacement,
}

impl Review {
    pub fn preview(&self) -> Option<&Panel> {
        match self.page {
            ReviewPage::Layout | ReviewPage::Refine => self.replacement.panel.as_ref(),
            ReviewPage::Source => None,
        }
    }

    pub fn refining(&self) -> bool {
        self.page == ReviewPage::Refine
    }

    pub(super) fn allows(&self, action: &Action) -> bool {
        match action {
            Action::Accept => !self.refining(),
            Action::Generate => self.refining(),
            Action::ShowReview(page) => {
                self.replacement.panel.is_some()
                    && self.page != *page
                    && (!self.refining() || *page == ReviewPage::Layout)
            }
            _ => false,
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
        // A refinement edits the proposed definition. Authority and draft
        // migration still belong to the installed panel until Apply.
        let (target, source) = match &self.dialog {
            Some(Dialog::Review(review)) => {
                ensure!(review.refining(), "Choose Refine first");
                if let Err(error) = review.target.check(self, owner) {
                    self.cancel();
                    return Err(error);
                }
                (review.target, Some(review.replacement.source.as_str()))
            }
            _ => (
                ReviewTarget::capture(self, owner)?,
                self.layer(owner).map(|l| l.source.as_str()),
            ),
        };
        let scope = self.panel_scope(owner);
        let request = scope.request(prompt, source)?;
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

    // All review commands must retire a stale proposal even when a plugin
    // notice is queued but the desktop has not yet processed it.
    fn take_review(&mut self, app: App) -> Result<Review> {
        let Some(Dialog::Review(review)) = self.dialog.take() else {
            bail!("Review the suggestion first")
        };
        // Leaving the editor also invalidates any reply already queued.
        self.cancel_generation();
        review.target.check(self, app)?;
        Ok(review)
    }

    pub(super) fn show_review(&mut self, app: App, page: ReviewPage) -> Result<()> {
        let mut review = self.take_review(app)?;
        review.page = page;
        self.dialog = Some(Dialog::Review(review));
        Ok(())
    }

    pub(super) fn accept_model(&mut self, app: App) -> Result<()> {
        let review = self.take_review(app)?;
        self.publish(app, review.replacement, None);
        Ok(())
    }
}
