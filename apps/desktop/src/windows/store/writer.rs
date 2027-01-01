//! One writer per live profile. Each queued snapshot is complete. While a
//! replacement is in progress, only the latest waiting snapshot matters.
use super::Snapshot;
use anyhow::Result;
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
};

enum Signal {
    Changed,
    Stop,
    /// Tests wait for the file this way.
    #[cfg(test)]
    Flush(SyncSender<()>),
}

pub struct Writer {
    latest: Arc<Mutex<Option<Arc<Snapshot>>>>,
    signal: SyncSender<Signal>,
    worker: Option<JoinHandle<()>>,
}

impl Writer {
    pub fn start(write: impl Fn(&Snapshot) -> Result<()> + Send + 'static) -> Result<Self> {
        let latest = Arc::new(Mutex::new(None::<Arc<Snapshot>>));
        let inbox = latest.clone();
        let (signal, receiver) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("folio-layout".into())
            .spawn(move || {
                while let Ok(signal) = receiver.recv() {
                    // Release the mutex before serialization or any filesystem I/O.
                    let next = inbox.lock().unwrap().take();
                    if let Some(snapshot) = next
                        && let Err(error) = write(&snapshot)
                    {
                        eprintln!("Workspace persistence disabled. {error:#}");
                        break;
                    }
                    match signal {
                        Signal::Changed => {}
                        Signal::Stop => break,
                        #[cfg(test)]
                        Signal::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            })?;
        Ok(Self {
            latest,
            signal,
            worker: Some(worker),
        })
    }

    pub fn submit(&self, next: Arc<Snapshot>) {
        *self.latest.lock().unwrap() = Some(next);
        // A full channel already has a wakeup for this value. A disconnected
        // receiver has reported its write error and disabled further writes.
        let _ = self.signal.try_send(Signal::Changed);
    }

    #[cfg(test)]
    pub fn flush(&self) -> Result<()> {
        let (tx, rx) = mpsc::sync_channel(0);
        self.signal.send(Signal::Flush(tx))?;
        rx.recv()?;
        Ok(())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.signal.send(Signal::Stop);
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            eprintln!("The workspace writer stopped unexpectedly.");
        }
    }
}
