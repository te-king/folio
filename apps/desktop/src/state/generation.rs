//! Pin a model edit to its owner and host-issued inspection across both
//! asynchronous generation and user review. Only the prompt and guide go
//! to Ollama. Neither provider revisions nor private drafts are needed.
use super::*;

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
    target: Target,
}

pub struct Review {
    target: Target,
    pub source: String,
    pub panel: Option<Panel>,
}

pub(crate) struct Generation {
    pub(super) id: u64,
    pub prompt: String,
    pub guide: folio_html::Instructions,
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

    pub(crate) fn begin_generation(&mut self, prompt: &str) -> Result<Generation> {
        ensure!(!self.generating(), "Waiting for a response");
        ensure!(
            !prompt.trim().is_empty() && prompt.len() <= 1024,
            "Enter a short request"
        );
        let owner = self.context;
        let target = Target {
            owner,
            inspection: self.current_inspection(owner)?,
        };
        let guide = match self.binding(owner) {
            Some(binding) => folio_html::Instructions::for_grants(&binding.grants()),
            _ => owner.capabilities().instructions(),
        };
        let prompt = folio_html::prompt(prompt, self.layer(owner).map(|l| l.source.as_str()));
        self.revision += 1;
        let id = self.revision;
        self.pending = Some(Pending { id, target });
        Ok(Generation {
            id,
            owner,
            guide,
            prompt,
            tx: self.tx.clone(),
            wake: self.wake.clone(),
        })
    }

    pub(super) fn request(&mut self, prompt: &str) -> Result<()> {
        let model = self
            .model
            .clone()
            .context("Use --model to enable local generation")?;
        let job = self.begin_generation(prompt)?;
        let worker = std::thread::Builder::new()
            .name("folio-model".into())
            .spawn(move || {
                let result = folio_ollama::generate(
                    &model,
                    &job.prompt,
                    &job.guide.system,
                    job.guide.format.as_ref(),
                )
                .map(|reply| reply.response);
                job.complete(result);
            });
        if let Err(error) = worker {
            self.pending = None;
            return Err(error).context("Starting local generation");
        }
        Ok(())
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
        ensure!(
            source != "REFUSE",
            "This request is outside the available controls"
        );
        let panel = self.parse_proposal(owner, &source)?;
        self.dialog = Some(Dialog::Review(Review {
            target: pending.target,
            source,
            panel,
        }));
        Ok(true)
    }

    pub(super) fn accept_model(&mut self, app: App) -> Result<()> {
        let Some(Dialog::Review(review)) = self.dialog.take() else {
            bail!("Review the suggestion first")
        };
        review.target.check(self, app)?;
        self.accept_proposal(app, review.source, review.panel);
        Ok(())
    }
}
