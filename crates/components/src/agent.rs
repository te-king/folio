//! Optional, explicit loopback Ollama adapter. The model supplies view
//! definitions only. No event data, files or shell commands cross this API.
use crate::{HitMap, Interface, Schema};
use anyhow::{Context, Result, ensure};
use folio_runtime::assistant::{Request, Resolution};
use folio_ui::Command;

pub struct Reply {
    pub id: u64,
    pub result: Result<String>,
}

#[derive(Default)]
pub struct Assistant {
    sequence: u64,
    pub model: Option<String>,
    pub generation: folio_model::Mode,
    pending: Option<Request>,
}
impl Assistant {
    pub fn pending_id(&self) -> Option<u64> {
        self.pending.as_ref().map(|_| self.sequence)
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn ready(&self) -> bool {
        self.model.is_some() && !self.pending()
    }
    pub fn request<S: Schema>(
        &mut self,
        ui: &Interface<S>,
        prompt: &str,
    ) -> Result<Box<dyn FnOnce() -> Reply + Send>> {
        let model = self.model.clone().context("No local model configured")?;
        ensure!(
            !self.pending() && !prompt.trim().is_empty(),
            "Enter a request"
        );
        ensure!(ui.offer.is_none(), "Review the pending change first");
        self.pending = Some(ui.begin_request(ui.forms.stamp())?);
        let current = ui.assistant_source().map(str::to_owned);
        let message = prompt.to_owned();
        let mode = self.generation;
        let guide = mode.instructions::<S>();
        self.sequence += 1;
        let id = self.sequence;
        Ok(Box::new(move || Reply {
            id,
            result: folio_ollama::generate(&model, &message, current.as_deref(), &guide)
                .and_then(|reply| mode.decode::<S>(&reply.response)),
        }))
    }
    /// Match the ticket before taking the pending request. A duplicate
    /// completion cannot consume a newer request or disturb its editor.
    pub fn deliver<S: Schema, A, M>(
        &mut self,
        ui: &mut Interface<S>,
        hits: &mut HitMap<A>,
        notice: &mut String,
        reply: Reply,
    ) -> Command<M> {
        if self.pending_id() != Some(reply.id) {
            return Command::Ignore;
        }
        let revision = ui.revision;
        match self.receive(ui, reply) {
            Ok(()) => notice.clear(),
            Err(e) => *notice = format!("{e:#}"),
        }
        if ui.kept_targets_since(revision) {
            Command::Redraw
        } else {
            hits.finish(Command::Redraw)
        }
    }
    fn receive<S: Schema>(&mut self, ui: &mut Interface<S>, reply: Reply) -> Result<()> {
        let request = self.pending.take().context("Unexpected model response")?;
        match ui.resolve(request, ui.forms.stamp(), &reply.result?)? {
            Resolution::Publish(proposal) => ui.publish(proposal.transition),
            Resolution::Review(proposal) => ui.offer = Some(proposal),
        }
        Ok(())
    }
}

impl<S: Schema> Interface<S> {
    pub fn has_offer(&self) -> bool {
        self.offer.is_some()
    }

    pub fn keep_draft(&mut self) {
        self.offer = None;
    }

    pub fn accept_change(&mut self) {
        if let Some(proposal) = self.offer.take() {
            self.publish(proposal.transition);
        }
    }
}

/// An explicit host operation, with no asynchronous request in flight.
pub fn apply<S: Schema>(ui: &mut Interface<S>, source: &str) -> Result<()> {
    ui.publish(ui.propose(source)?.transition);
    Ok(())
}
