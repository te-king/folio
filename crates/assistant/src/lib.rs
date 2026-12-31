//! One running generation and at most one replacement per desktop.
//! A blocking provider may finish after cancellation. Never publish that result.
use anyhow::{Context, Result};
use folio_html::Instructions;
use std::sync::{Arc, Mutex, mpsc};

pub struct Request {
    pub model: String,
    pub prompt: String,
    pub guide: Instructions,
}

pub trait Provider: Send + 'static {
    fn generate(&mut self, request: Request) -> Result<String>;
}

pub struct Ollama;
impl Provider for Ollama {
    fn generate(&mut self, r: Request) -> Result<String> {
        Ok(folio_ollama::generate(
            &r.model,
            &r.prompt,
            &r.guide.system,
            r.guide.format.as_ref(),
        )?
        .response)
    }
}

struct Work {
    request: Request,
    deliver: Box<dyn FnOnce(Result<String>) + Send>,
    ticket: Arc<()>,
}
#[derive(Default)]
struct Queue {
    next: Option<Work>,
    current: Option<Arc<()>>,
}

pub struct Service {
    queue: Arc<Mutex<Queue>>,
    worker: Option<mpsc::SyncSender<()>>,
    provider: Option<Box<dyn Provider>>,
}

impl Service {
    pub fn new(provider: impl Provider) -> Self {
        Self {
            queue: Default::default(),
            worker: None,
            provider: Some(Box::new(provider)),
        }
    }
    pub fn cancel(&self) {
        *self.queue.lock().unwrap() = Queue::default();
    }
    pub fn submit(
        &mut self,
        request: Request,
        deliver: impl FnOnce(Result<String>) + Send + 'static,
    ) -> Result<()> {
        if self.worker.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            let queue = self.queue.clone();
            let mut provider = self
                .provider
                .take()
                .context("Generation worker unavailable")?;
            std::thread::Builder::new()
                .name("folio-assistant".into())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        let work = queue.lock().unwrap().next.take();
                        let Some(work) = work else { continue };
                        let result = provider.generate(work.request);
                        let send = queue
                            .lock()
                            .unwrap()
                            .current
                            .as_ref()
                            .is_some_and(|id| Arc::ptr_eq(id, &work.ticket));
                        if send {
                            (work.deliver)(result);
                        }
                    }
                })?;
            self.worker = Some(tx);
        }
        let ticket = Arc::new(());
        *self.queue.lock().unwrap() = Queue {
            current: Some(ticket.clone()),
            next: Some(Work {
                request,
                deliver: Box::new(deliver),
                ticket,
            }),
        };
        if let Err(mpsc::TrySendError::Disconnected(_)) = self.worker.as_ref().unwrap().try_send(())
        {
            self.cancel();
            anyhow::bail!("Generation worker unavailable");
        }
        Ok(())
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    struct Slow(mpsc::Sender<String>, mpsc::Receiver<()>);
    impl Provider for Slow {
        fn generate(&mut self, r: Request) -> Result<String> {
            self.0.send(r.prompt.clone())?;
            self.1.recv()?;
            Ok(r.prompt)
        }
    }
    #[test]
    fn cancellation_discards_inflight_and_superseded_work() -> Result<()> {
        let (started, seen) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let (sent, results) = mpsc::channel();
        let mut service = Service::new(Slow(started, wait));
        let request = |s: &str| Request {
            model: "test".into(),
            prompt: s.into(),
            guide: Instructions {
                system: String::new(),
                format: None,
            },
        };
        let timeout = Duration::from_secs(2);
        for s in ["first", "second", "last"] {
            service.cancel();
            let tx = sent.clone();
            service.submit(request(s), move |r| tx.send(r.unwrap()).unwrap())?;
            if s == "first" {
                assert_eq!(seen.recv_timeout(timeout)?, s);
            }
        }
        release.send(())?;
        assert_eq!(seen.recv_timeout(timeout)?, "last");
        release.send(())?;
        assert_eq!(results.recv_timeout(timeout)?, "last");
        Ok(())
    }
}
