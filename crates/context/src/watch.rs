//! Keep reading one window until the watch is dropped.
use crate::{
    Snapshot,
    bus::{Bus, Ids, Missing, Window},
};
use anyhow::Result;
use async_io::Timer;
use futures_channel::oneshot;
use futures_util::{
    FutureExt, StreamExt,
    future::{Either, select},
};
use std::{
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
    _stop: oneshot::Sender<()>,
}
impl Watch {
    /// Call `deliver` from another thread with the first result, and each one
    /// that differs from the last.
    pub fn start(target: Target, deliver: impl Fn(Seen) + Send + 'static) -> Result<Self> {
        let target = Arc::new(Mutex::new(target));
        let (stop, stopped) = oneshot::channel();
        let shared = target.clone();
        std::thread::Builder::new()
            .name("folio-context".into())
            .spawn(move || {
                let mut reader = Reader {
                    target: shared,
                    deliver,
                    last: None,
                    ids: Ids::default(),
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
            _stop: stop,
        })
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
    ids: Ids,
}
impl<F: Fn(Seen)> Reader<F> {
    fn show(&mut self, seen: Seen) {
        if self.last.as_ref() != Some(&seen) {
            (self.deliver)(seen.clone());
            self.last = Some(seen);
        }
    }

    async fn run(&mut self) -> Result<std::convert::Infallible> {
        let bus = Bus::open().await?;
        let mut attempts = 0;
        loop {
            let target = self.target.lock().unwrap().clone();
            match bus.find(&target).await? {
                Ok(window) => {
                    // This ends when the window or its program goes away.
                    if self.follow(&bus, &window).await.is_ok() {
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
            Timer::after(RETRY).await;
        }
    }

    /// An error means that the window was never read.
    async fn follow(&mut self, bus: &Bus, window: &Window) -> Result<()> {
        let mut events = bus.listen(window).await?;
        let mut read = false;
        loop {
            let start = Instant::now();
            let (snapshot, mut changed) =
                collect(bus.read(window, &mut self.ids), &mut events).await;
            match snapshot {
                Ok(snapshot) => self.show(Seen::Window(snapshot.into())),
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
