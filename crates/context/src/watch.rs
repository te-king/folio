//! Keep reading one window until the watch is dropped.
use crate::{
    Change, Element, Snapshot,
    bus::{Bus, Ids, Missing, Window},
};
use anyhow::{Result, anyhow};
use async_io::Timer;
use futures_channel::{mpsc, oneshot};
use futures_util::{
    FutureExt, StreamExt,
    future::{Either, select},
};
use std::{
    cell::Cell,
    pin::pin,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zbus::MessageStream;

/// Changes often come several at a time.
const SETTLE: Duration = Duration::from_millis(50);
/// Reading takes time from the program, so leave it most of its own.
const REST: Duration = Duration::from_millis(200);
/// A program can take a while to describe a window that it just opened.
const RETRY: Duration = Duration::from_millis(500);
const PATIENCE: u32 = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The program, or the script that started it.
    pub pid: u32,
    /// What the window calls itself now.
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    Window(Arc<Snapshot>),
    /// The program describes no window to others.
    Nothing,
    /// The program has several windows that could be this one.
    Unclear,
    /// The accessibility service cannot be used.
    Unavailable(String),
}

/// Reads a window from creation until it is dropped.
pub struct Watch {
    target: Arc<Mutex<Target>>,
    jobs: mpsc::UnboundedSender<Job>,
    _stop: oneshot::Sender<()>,
}

/// Something to do, and whom to tell how it went.
struct Job {
    element: Element,
    change: Change,
    done: Option<Box<dyn FnOnce(Result<()>) + Send>>,
}
impl Job {
    fn finish(mut self, result: Result<()>) {
        if let Some(done) = self.done.take() {
            done(result);
        }
    }
}
/// The user has to know if Folio never got an answer.
impl Drop for Job {
    fn drop(&mut self) {
        if let Some(done) = self.done.take() {
            done(Err(anyhow!(
                "Folio lost sight of the window. Check what the program did"
            )));
        }
    }
}
impl Watch {
    /// Call `deliver` from another thread with the first result, and each one
    /// that differs from the last.
    pub fn start(target: Target, deliver: impl Fn(Seen) + Send + 'static) -> Result<Self> {
        let target = Arc::new(Mutex::new(target));
        let (stop, stopped) = oneshot::channel();
        let (jobs, waiting) = mpsc::unbounded();
        let shared = target.clone();
        std::thread::Builder::new()
            .name("folio-context".into())
            .spawn(move || {
                let mut reader = Reader {
                    target: shared,
                    deliver,
                    last: None,
                    jobs: waiting,
                };
                // A dropped watch cancels whatever is being read.
                let failed = async_io::block_on(async {
                    match select(stopped, pin!(reader.run())).await {
                        Either::Left(_) => None,
                        Either::Right((Err(e), _)) => Some(e),
                    }
                });
                if let Some(e) = failed {
                    reader.show(Seen::Unavailable(format!("{e:#}")));
                }
            })?;
        Ok(Self {
            target,
            jobs,
            _stop: stop,
        })
    }
    /// Do this with an element from the last reading, and call `done` from
    /// another thread. It is done only if the element has not changed since.
    pub fn act(
        &self,
        element: Element,
        change: Change,
        done: impl FnOnce(Result<()>) + Send + 'static,
    ) {
        let done: Box<dyn FnOnce(Result<()>) + Send> = Box::new(done);
        // A job that nobody takes reports that by itself.
        let _ = self.jobs.unbounded_send(Job {
            element,
            change,
            done: Some(done),
        });
    }
    /// The title finds the window among others of its program.
    pub fn set_title(&self, title: &str) {
        title.clone_into(&mut self.target.lock().unwrap().title);
    }
}

struct Reader<F> {
    target: Arc<Mutex<Target>>,
    deliver: F,
    last: Option<Seen>,
    jobs: mpsc::UnboundedReceiver<Job>,
}
impl<F: Fn(Seen)> Reader<F> {
    fn show(&mut self, seen: Seen) {
        show(&self.deliver, &mut self.last, seen);
    }

    async fn run(&mut self) -> Result<std::convert::Infallible> {
        let bus = Bus::open().await?;
        let ids = Ids::default();
        let mut attempts = 0;
        loop {
            let target = self.target.lock().unwrap().clone();
            match bus.find(&target).await? {
                Ok(window) => {
                    // This ends when the window or its program goes away.
                    if self.follow(&bus, &window, &ids).await.is_ok() {
                        attempts = 0;
                    }
                }
                Err(missing) if attempts >= PATIENCE => self.show(match missing {
                    Missing::Program => Seen::Nothing,
                    Missing::Unclear => Seen::Unclear,
                }),
                Err(_) => {}
            }
            attempts += 1;
            while let Ok(job) = self.jobs.try_recv() {
                job.finish(Err(anyhow!("The window is gone. Nothing was done")));
            }
            Timer::after(RETRY).await;
        }
    }

    /// An error means that the window was never read.
    async fn follow(&mut self, bus: &Bus, window: &Window, ids: &Ids) -> Result<()> {
        let Self {
            deliver,
            last,
            jobs,
            ..
        } = self;
        let state = Cell::new(Working::Idle);
        let work = pin!(async {
            while let Some(job) = jobs.next().await {
                state.set(Working::Busy);
                let result = bus.act(window, ids, &job.element, &job.change).await;
                job.finish(result);
                if state.replace(Working::Idle) == Working::Last {
                    break;
                }
            }
        });
        let reading = pin!(read(bus, window, ids, |seen| show(deliver, last, seen)));
        match select(reading, work).await {
            Either::Left((result, work)) => {
                // Pressing a button can close the window before it answers.
                if state.get() == Working::Busy {
                    state.set(Working::Last);
                    work.await;
                }
                result
            }
            Either::Right(((), reading)) => reading.await,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Working {
    Idle,
    Busy,
    /// Busy, and nothing may follow.
    Last,
}
fn show(deliver: &impl Fn(Seen), last: &mut Option<Seen>, seen: Seen) {
    if last.as_ref() != Some(&seen) {
        deliver(seen.clone());
        *last = Some(seen);
    }
}
async fn read(bus: &Bus, window: &Window, ids: &Ids, mut show: impl FnMut(Seen)) -> Result<()> {
    let mut events = bus.listen(window).await?;
    let mut read = false;
    loop {
        let start = Instant::now();
        let (snapshot, mut changed) = collect(bus.read(window, ids), &mut events).await;
        match snapshot {
            Ok(snapshot) => show(Seen::Window(snapshot.into())),
            Err(_) if read => return Ok(()),
            Err(e) => return Err(e),
        }
        read = true;
        let rest = Timer::after(REST.max(start.elapsed() * 3));
        changed |= collect(rest, &mut events).await.1;
        if !changed && events.next().await.is_none() {
            return Ok(());
        }
        collect(Timer::after(SETTLE), &mut events).await;
    }
}

/// Wait for the work, and say whether an event arrived meanwhile. The bus stops
/// while nobody takes its events.
async fn collect<T>(work: impl Future<Output = T>, events: &mut MessageStream) -> (T, bool) {
    let mut work = pin!(work.fuse());
    let mut changed = false;
    loop {
        match select(&mut work, events.next()).await {
            Either::Left((done, _)) => return (done, changed),
            Either::Right((Some(_), _)) => changed = true,
            Either::Right((None, _)) => return (work.await, changed),
        }
    }
}
