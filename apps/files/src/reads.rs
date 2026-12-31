//! One worker per live disk browser. Until the application consumes a
//! completion, keep only the newest waiting request. This bounds both work
//! and the number of complete directory listings waiting on the event loop.
use crate::{
    Execution,
    model::{EntryId, Navigation},
    storage::{Entry, Source},
};
use anyhow::{Result, anyhow};
use std::{
    path::PathBuf,
    sync::mpsc::{self, SyncSender},
};

pub enum Read {
    Folder(Navigation),
    Text(EntryId, PathBuf),
}

pub enum Data {
    Folder(Navigation, Result<Vec<Entry>>),
    Text(EntryId, Option<String>),
}

struct Job {
    serial: u64,
    read: Read,
}

pub struct Completion {
    serial: u64,
    data: Data,
}

impl Read {
    fn run(self, source: &Source) -> Data {
        match self {
            Read::Folder(nav) => {
                let entries = source.entries(&nav.path);
                Data::Folder(nav, entries)
            }
            Read::Text(id, path) => {
                let text = source
                    .read(&path, 256 * 1024)
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok());
                Data::Text(id, text)
            }
        }
    }
}

pub struct Reads(Execution<Worker>);

struct Worker {
    tx: SyncSender<Job>,
    serial: u64,
    running: Option<u64>,
    waiting: Option<Job>,
}

impl Reads {
    pub fn inline(source: Source) -> Self {
        Self(Execution::Inline(source))
    }

    pub fn background(source: Source, send: impl Fn(Completion) -> bool + Send + 'static) -> Self {
        let (tx, jobs) = mpsc::sync_channel::<Job>(1);
        std::thread::spawn(move || {
            for job in jobs {
                if !send(Completion {
                    serial: job.serial,
                    data: job.read.run(&source),
                }) {
                    break;
                }
            }
        });
        Self(Execution::Background(Worker {
            tx,
            serial: 0,
            running: None,
            waiting: None,
        }))
    }

    pub fn busy(&self) -> bool {
        matches!(&self.0, Execution::Background(w) if w.running == Some(w.serial) || w.waiting.is_some())
    }

    pub fn cancel(&mut self) {
        if let Execution::Background(w) = &mut self.0 {
            w.cancel();
        }
    }

    pub fn submit(&mut self, read: Read) -> Result<Option<Data>> {
        match &mut self.0 {
            Execution::Inline(source) => Ok(Some(read.run(source))),
            Execution::Background(w) => {
                w.submit(read)?;
                Ok(None)
            }
        }
    }

    pub fn complete(&mut self, result: Completion) -> Result<Option<Data>> {
        match &mut self.0 {
            Execution::Inline(_) => Ok(None),
            Execution::Background(w) => w.complete(result),
        }
    }
}

impl Worker {
    fn cancel(&mut self) {
        self.serial += 1;
        self.waiting = None;
    }

    fn submit(&mut self, read: Read) -> Result<()> {
        self.cancel();
        let job = Job {
            serial: self.serial,
            read,
        };
        if self.running.is_some() {
            self.waiting = Some(job);
        } else {
            self.dispatch(job)?;
        }
        Ok(())
    }
    fn dispatch(&mut self, job: Job) -> Result<()> {
        let id = job.serial;
        self.tx
            .try_send(job)
            .map_err(|_| anyhow!("Files worker unavailable"))?;
        self.running = Some(id);
        Ok(())
    }
    fn complete(&mut self, result: Completion) -> Result<Option<Data>> {
        if self.running != Some(result.serial) {
            return Ok(None);
        }
        self.running = None;
        if let Some(job) = self.waiting.take() {
            self.dispatch(job)?;
        }
        if self.serial == result.serial {
            Ok(Some(result.data))
        } else {
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn background_reads_keep_only_the_latest_waiting_request() -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let mut reads = Reads::background(Source::Demo, move |reply| tx.send(reply).is_ok());
        let request =
            |index| Read::Text(EntryId { snapshot: 1, index }, "Documents/Notes.md".into());
        for index in 0..3 {
            assert!(reads.submit(request(index))?.is_none());
        }
        let next = || rx.recv_timeout(Duration::from_secs(5));
        assert!(reads.complete(next()?)?.is_none());
        assert!(reads.busy());
        assert!(matches!(
            reads.complete(next()?)?,
            Some(Data::Text(EntryId { index: 2, .. }, Some(_)))
        ));
        assert!(!reads.busy());
        reads.submit(request(3))?;
        reads.cancel();
        assert!(!reads.busy());
        assert!(reads.complete(next()?)?.is_none());
        Ok(())
    }
}
