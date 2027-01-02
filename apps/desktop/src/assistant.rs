//! What the model is working on for each window, and what it came up with.
use crate::{
    App,
    state::{Message, Outbox},
};
use anyhow::{Context as _, Result};
use folio_assistant::{Model, Pace, Provider, Queue, Request};
use folio_context::{Mark, Snapshot};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Leaves room for the rest of a request in a small model.
const MAX_WINDOW: usize = 8 * 1024;

/// A panel that waits in the title bar until the user opens it.
pub struct Suggestion {
    pub title: String,
    pub source: String,
    /// The elements of the window that it shows.
    pub marks: Vec<Mark>,
    /// The user asked for it, so nothing else may take its place.
    pub asked: bool,
}
#[derive(Default)]
struct Work {
    /// Tells its answers from those for an earlier window or question.
    serial: u64,
    asking: bool,
    /// What the window showed when the model was last asked.
    sent: Option<Arc<Snapshot>>,
    suggestion: Option<Suggestion>,
    /// Why there was no suggestion the last time.
    problem: Option<String>,
}

impl Work {
    /// A question, or its answer, comes first.
    fn open_to_suggestions(&self) -> bool {
        !self.asking && !self.suggestion.as_ref().is_some_and(|s| s.asked)
    }
}

#[derive(Default)]
pub struct Assistant {
    chosen: Option<Chosen>,
    windows: BTreeMap<App, Work>,
    serials: u64,
}
struct Chosen {
    /// How to name the model to the user.
    label: String,
    /// Where it runs, unless that is this computer.
    host: Option<String>,
    queue: Queue<App>,
}

/// Who wants to know, and the serial of the work it belongs to.
#[derive(Clone, Copy, Debug)]
pub struct Ticket {
    pub app: App,
    pub serial: u64,
    pub asked: bool,
}

impl Assistant {
    pub fn new(model: Model) -> Self {
        let (label, host) = (model.to_string(), model.host().map(Into::into));
        Self::with(model, label, host, Pace::default())
    }
    pub fn with(provider: impl Provider, label: String, host: Option<String>, pace: Pace) -> Self {
        let queue = Queue::new(provider, pace);
        Self {
            chosen: Some(Chosen { label, host, queue }),
            ..Self::default()
        }
    }

    /// The name of the model, if one was chosen.
    pub fn model(&self) -> Option<&str> {
        Some(&self.chosen.as_ref()?.label)
    }
    pub fn host(&self) -> Option<&str> {
        self.chosen.as_ref()?.host.as_deref()
    }
    pub fn asking(&self, app: App) -> bool {
        self.windows.get(&app).is_some_and(|w| w.asking)
    }
    pub fn suggestion(&self, app: App) -> Option<&Suggestion> {
        self.windows.get(&app)?.suggestion.as_ref()
    }
    pub fn problem(&self, app: App) -> Option<&str> {
        self.windows.get(&app)?.problem.as_deref()
    }

    fn work(&mut self, app: App) -> &mut Work {
        self.windows.entry(app).or_insert_with(|| {
            self.serials += 1;
            Work {
                serial: self.serials,
                ..Work::default()
            }
        })
    }
    /// Start over for this window. Its earlier answers no longer count.
    pub fn forget(&mut self, app: App) {
        if self.windows.remove(&app).is_some()
            && let Some(chosen) = &self.chosen
        {
            chosen.queue.cancel(&app);
        }
    }
    pub fn take_suggestion(&mut self, app: App) -> Option<Suggestion> {
        self.windows.get_mut(&app)?.suggestion.take()
    }

    /// Answer the user. This replaces everything else for the window.
    pub fn ask(
        &mut self,
        app: App,
        request: Request,
        window: Option<Arc<Snapshot>>,
        outbox: &Outbox,
    ) -> Result<()> {
        self.forget(app);
        let ticket = self.expect(app);
        self.work(app).sent = window;
        let chosen = self.chosen.as_mut().context("Choose a model first")?;
        let sent = chosen.queue.ask(app, request, deliver(ticket, outbox));
        if sent.is_err() {
            self.forget(app);
        }
        sent
    }
    /// The next answer for this window is for the user.
    pub fn expect(&mut self, app: App) -> Ticket {
        let work = self.work(app);
        work.asking = true;
        Ticket {
            app,
            serial: work.serial,
            asked: true,
        }
    }

    /// Whether the window changed enough to think about it again.
    /// What an open panel already shows of it does not count.
    pub fn consider(&mut self, app: App, window: &Arc<Snapshot>, panel: &BTreeSet<u32>) -> bool {
        if self.chosen.is_none() || window.elements.is_empty() {
            return false;
        }
        let work = self.work(app);
        // Nothing would come of it until the user has seen the answer.
        if !work.open_to_suggestions() {
            return false;
        }
        let mut known = panel.clone();
        if let Some(suggestion) = &work.suggestion {
            known.extend(suggestion.marks.iter().map(|a| a.id));
        }
        let same = |sent: &Arc<Snapshot>| sent.gist(&known) == window.gist(&known);
        if work.sent.as_ref().is_some_and(same) {
            return false;
        }
        work.sent = Some(window.clone());
        true
    }
    pub fn suggest(&mut self, app: App, request: Request, outbox: &Outbox) -> Result<()> {
        let ticket = Ticket {
            app,
            serial: self.work(app).serial,
            asked: false,
        };
        let chosen = self.chosen.as_mut().context("Choose a model first")?;
        chosen.queue.suggest(app, request, deliver(ticket, outbox))
    }

    /// What the window showed when the model was last asked.
    pub fn sent(&self, app: App) -> Option<&Snapshot> {
        self.windows.get(&app)?.sent.as_deref()
    }

    /// Whether this answer is still wanted.
    pub fn receive(&mut self, ticket: Ticket) -> bool {
        let Some(work) = self.windows.get_mut(&ticket.app) else {
            return false;
        };
        if work.serial != ticket.serial {
            return false;
        }
        if ticket.asked {
            work.asking = false;
            return true;
        }
        work.open_to_suggestions()
    }
    /// Offer this from now on, or nothing. A problem takes no suggestion away.
    pub fn offer(&mut self, app: App, result: Result<Option<Suggestion>>) {
        if let Some(work) = self.windows.get_mut(&app) {
            match result {
                Ok(suggestion) => {
                    work.suggestion = suggestion;
                    work.problem = None;
                }
                Err(e) => work.problem = Some(format!("{e:#}")),
            }
        }
    }
}
fn deliver(ticket: Ticket, outbox: &Outbox) -> impl Fn(Result<String>) + Send + Sync + 'static {
    let outbox = outbox.clone();
    move |result| {
        outbox.send(Message::Model(ticket, result));
    }
}

/// What to send for a window. `seen` is given only if the user lets Folio watch.
pub fn request(
    text: &str,
    grants: &[folio_html::Grant],
    panel: Option<&str>,
    seen: Option<&Snapshot>,
) -> Request {
    let window = seen.map(|w| w.describe(MAX_WINDOW));
    Request {
        system: folio_html::Instructions::new(grants, window.is_some()).system,
        prompt: folio_html::prompt(text, panel, window.as_deref()),
    }
}
