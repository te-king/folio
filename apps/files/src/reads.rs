//! One worker per live disk browser. Until the application consumes a
//! completion, keep only the newest waiting request. This bounds both work
//! and the number of complete directory listings waiting on the event loop.
use crate::{
    Message,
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

impl Job {
    fn run(self, source: &Source) -> Completion {
        let data = match self.read {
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
        };
        Completion {
            serial: self.serial,
            data,
        }
    }
}

#[derive(Default)]
pub struct Reads {
    worker: Option<SyncSender<Job>>,
    serial: u64,
    running: Option<u64>,
    waiting: Option<Job>,
}
impl Reads {
    pub fn start(&mut self, source: Source, send: Box<dyn Fn(Message) -> bool + Send>) {
        let (tx, jobs) = mpsc::sync_channel::<Job>(1);
        std::thread::spawn(move || {
            for job in jobs {
                if !send(Message::Disk(job.run(&source))) {
                    break;
                }
            }
        });
        self.worker = Some(tx);
    }
    pub fn busy(&self) -> bool {
        self.running == Some(self.serial) || self.waiting.is_some()
    }
    pub fn cancel(&mut self) {
        self.serial += 1;
        self.waiting = None;
    }
    pub fn submit(&mut self, source: &Source, read: Read) -> Result<Option<Data>> {
        self.cancel();
        let job = Job {
            serial: self.serial,
            read,
        };
        if self.worker.is_none() {
            // Demo, snapshots and one-frame mode have no worker.
            return Ok(Some(job.run(source).data));
        }
        if self.running.is_some() {
            self.waiting = Some(job);
        } else {
            self.dispatch(job)?;
        }
        Ok(None)
    }
    fn dispatch(&mut self, job: Job) -> Result<()> {
        let id = job.serial;
        self.worker
            .as_ref()
            .expect("connected worker")
            .try_send(job)
            .map_err(|_| anyhow!("Files worker unavailable"))?;
        self.running = Some(id);
        Ok(())
    }
    pub fn complete(&mut self, result: Completion) -> Result<Option<Data>> {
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
