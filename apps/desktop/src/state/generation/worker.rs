//! Ask Folio has one modal and one worker. Cancellation may race the
//! worker before it starts a turn, during HTTP, or after a reply is queued.
use super::Generation;
use anyhow::{Context, Result};
use folio_ollama::Client;
use std::{
    mem,
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

#[derive(Default)]
enum Slot {
    #[default]
    Idle,
    Queued(Generation),
    Running(Client),
    Stopped,
}

#[derive(Default)]
struct Inbox {
    slot: Mutex<Slot>,
    ready: Condvar,
}

impl Inbox {
    fn replace(&self, next: Slot) {
        let notify = !matches!(next, Slot::Idle);
        let previous = mem::replace(&mut *self.slot.lock().unwrap(), next);
        if notify {
            self.ready.notify_one();
        }
        // Never hold the queue lock across socket operations.
        if let Slot::Running(client) = previous {
            client.shutdown();
        }
    }

    fn next(&self, port: u16) -> Option<(Generation, Client)> {
        let mut slot = self
            .ready
            .wait_while(self.slot.lock().unwrap(), |s| matches!(s, Slot::Idle))
            .unwrap();
        if matches!(*slot, Slot::Stopped) {
            return None;
        }
        let client = Client::loopback(port);
        let Slot::Queued(job) = mem::replace(&mut *slot, Slot::Running(client.clone())) else {
            unreachable!("only this worker starts a request")
        };
        Some((job, client))
    }

    // Only this thread can enter Running. Leave a cancellation, queued
    // retry or shutdown intact if it arrived while HTTP was in progress.
    fn finish(&self) -> bool {
        let mut slot = self.slot.lock().unwrap();
        if !matches!(*slot, Slot::Running(_)) {
            return false;
        }
        *slot = Slot::Idle;
        true
    }

    fn run(&self, model: &str, port: u16) {
        while let Some((job, client)) = self.next(port) {
            let result = client
                .generate(
                    model,
                    &job.request.prompt,
                    &job.request.system,
                    job.request.format.as_ref(),
                )
                .map(|reply| reply.response);
            if self.finish() {
                job.complete(result);
            }
        }
    }
}

pub(in crate::state) struct Worker {
    inbox: Arc<Inbox>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub(in crate::state) fn start(model: String) -> Result<Self> {
        Self::on_port(model, folio_ollama::DEFAULT_PORT)
    }

    pub(in crate::state) fn on_port(model: String, port: u16) -> Result<Self> {
        let inbox = Arc::new(Inbox::default());
        let receiver = inbox.clone();
        let worker = thread::Builder::new()
            .name("folio-model".into())
            .spawn(move || receiver.run(&model, port))
            .context("Starting local generation")?;
        Ok(Self {
            inbox,
            thread: Some(worker),
        })
    }

    pub(super) fn submit(&self, job: Generation) {
        self.inbox.replace(Slot::Queued(job));
    }

    pub(super) fn cancel(&self) {
        self.inbox.replace(Slot::Idle);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.inbox.replace(Slot::Stopped);
        if let Some(worker) = self.thread.take()
            && worker.join().is_err()
        {
            eprintln!("The local generation worker stopped unexpectedly.");
        }
    }
}

// Exercise the handoff without relying on how quickly a worker gets scheduled.
#[test]
fn finishing_a_retired_turn_preserves_only_the_latest_retry() -> Result<()> {
    use crate::{Mode, state::Desktop};
    use folio_files::storage::Source;

    let mut desktop = Desktop::new(
        Mode::Calendar,
        "2026-05-13".parse()?,
        Source::Demo,
        None,
        false,
    )?;
    let inbox = Inbox::default();
    inbox.replace(Slot::Queued(desktop.begin_generation("First")?));
    let _running = inbox.next(0).unwrap();
    for prompt in ["Cancelled before starting", "Latest"] {
        desktop.cancel();
        inbox.replace(Slot::Idle);
        inbox.replace(Slot::Queued(desktop.begin_generation(prompt)?));
    }
    assert!(!inbox.finish());
    let (latest, _) = inbox.next(0).unwrap();
    assert!(latest.request.prompt.contains("Latest"));
    inbox.replace(Slot::Stopped);
    assert!(!inbox.finish());
    assert!(inbox.next(0).is_none());
    Ok(())
}
