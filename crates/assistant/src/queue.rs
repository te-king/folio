//! One answer at a time, because a model on this computer has no room for more.
//! What the user asks goes first. Suggestions wait until a window is quiet.
use crate::{Provider, Request};
use anyhow::Result;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// When to suggest something for a window that keeps changing.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// Wait for a pause this long.
    pub settle: Duration,
    /// But not longer than this after the first change.
    pub patience: Duration,
    /// Leave at least this much between two suggestions for a window, and three
    /// times as long as the last one took.
    pub rest: Duration,
}
impl Default for Pace {
    fn default() -> Self {
        Self {
            settle: Duration::from_secs(2),
            patience: Duration::from_secs(10),
            rest: Duration::from_secs(15),
        }
    }
}

type Deliver = dyn Fn(Result<String>) + Send + Sync;
struct Job<K> {
    key: K,
    request: Request,
    deliver: Arc<Deliver>,
    asked: bool,
    since: Instant,
    due: Instant,
}
struct Running<K> {
    job: Arc<Job<K>>,
    started: Instant,
    stopped: Arc<AtomicBool>,
}
struct State<K> {
    waiting: Vec<Arc<Job<K>>>,
    running: Option<Running<K>>,
    /// The earliest next suggestion for a window.
    rested: BTreeMap<K, Instant>,
    closed: bool,
}
impl<K: Ord + Clone> State<K> {
    fn due(&self, job: &Job<K>) -> Instant {
        match self.rested.get(&job.key) {
            Some(&rested) if !job.asked => job.due.max(rested),
            _ => job.due,
        }
    }
    /// The result of stopped work is never delivered.
    fn stop(&mut self) -> Option<Arc<Job<K>>> {
        let running = self.running.take()?;
        running.stopped.store(true, Ordering::Relaxed);
        Some(running.job)
    }
}
struct Shared<K> {
    state: Mutex<State<K>>,
    changed: Condvar,
}

/// `K` names the window that an answer is for.
pub struct Queue<K: Ord> {
    shared: Arc<Shared<K>>,
    provider: Arc<dyn Provider>,
    pace: Pace,
    started: bool,
}
impl<K: Ord + Clone + Send + Sync + 'static> Queue<K> {
    pub fn new(provider: impl Provider, pace: Pace) -> Self {
        let state = State {
            waiting: vec![],
            running: None,
            rested: BTreeMap::new(),
            closed: false,
        };
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                changed: Condvar::new(),
            }),
            provider: Arc::new(provider),
            pace,
            started: false,
        }
    }

    /// Answer as soon as possible, and nothing else for this window before.
    pub fn ask(
        &mut self,
        key: K,
        request: Request,
        deliver: impl Fn(Result<String>) + Send + Sync + 'static,
    ) -> Result<()> {
        self.start()?;
        self.cancel(&key);
        let now = Instant::now();
        let mut state = self.shared.state.lock().unwrap();
        // A suggestion for another window can wait. Keep a newer one.
        if state.running.as_ref().is_some_and(|r| !r.job.asked)
            && let Some(job) = state.stop()
            && !state.waiting.iter().any(|j| j.key == job.key)
        {
            state.waiting.push(job);
        }
        state.waiting.push(Arc::new(Job {
            key,
            request,
            deliver: Arc::new(deliver),
            asked: true,
            since: now,
            due: now,
        }));
        self.shared.changed.notify_all();
        Ok(())
    }

    /// Answer once the window has been quiet for a moment. This replaces a
    /// suggestion for the same window that has not started.
    pub fn suggest(
        &mut self,
        key: K,
        request: Request,
        deliver: impl Fn(Result<String>) + Send + Sync + 'static,
    ) -> Result<()> {
        self.start()?;
        let now = Instant::now();
        let mut state = self.shared.state.lock().unwrap();
        let old = state
            .waiting
            .iter()
            .position(|j| j.key == key && !j.asked)
            .map(|i| state.waiting.remove(i));
        let since = old.map_or(now, |old| old.since);
        state.waiting.push(Arc::new(Job {
            key,
            request,
            deliver: Arc::new(deliver),
            asked: false,
            since,
            due: (now + self.pace.settle).min(since + self.pace.patience),
        }));
        self.shared.changed.notify_all();
        Ok(())
    }

    /// Drop all work for a window.
    pub fn cancel(&self, key: &K) {
        let mut state = self.shared.state.lock().unwrap();
        state.waiting.retain(|j| j.key != *key);
        state.rested.remove(key);
        if state.running.as_ref().is_some_and(|r| r.job.key == *key) {
            state.stop();
        }
        self.shared.changed.notify_all();
    }

    fn start(&mut self) -> Result<()> {
        if !self.started {
            let (shared, provider, pace) = (self.shared.clone(), self.provider.clone(), self.pace);
            thread::Builder::new()
                .name("folio-assistant".into())
                .spawn(move || run(&shared, &provider, pace))?;
            self.started = true;
        }
        Ok(())
    }
}
impl<K: Ord> Drop for Queue<K> {
    fn drop(&mut self) {
        let mut state = self.shared.state.lock().unwrap();
        state.closed = true;
        if let Some(running) = &state.running {
            running.stopped.store(true, Ordering::Relaxed);
        }
        self.shared.changed.notify_all();
    }
}

/// Start work when it is due, each on a thread of its own. A server can take a
/// while to notice that an answer was cancelled, and the next must not wait.
fn run<K: Ord + Clone + Send + Sync + 'static>(
    shared: &Arc<Shared<K>>,
    provider: &Arc<dyn Provider>,
    pace: Pace,
) {
    let mut state = shared.state.lock().unwrap();
    while !state.closed {
        let next = state
            .waiting
            .iter()
            .enumerate()
            .min_by_key(|(_, job)| (!job.asked, state.due(job)))
            .map(|(i, job)| (i, state.due(job)));
        let now = Instant::now();
        state = match next {
            Some((i, due)) if state.running.is_none() && due <= now => {
                let job = state.waiting.remove(i);
                let stopped = Arc::new(AtomicBool::new(false));
                state.running = Some(Running {
                    job: job.clone(),
                    started: now,
                    stopped: stopped.clone(),
                });
                let work = Work {
                    shared: shared.clone(),
                    provider: provider.clone(),
                    job: job.clone(),
                    stopped,
                    rest: pace.rest,
                };
                let thread = thread::Builder::new().name("folio-answer".into());
                if let Err(e) = thread.spawn(move || work.run()) {
                    state.running = None;
                    (job.deliver)(Err(e.into()));
                }
                state
            }
            Some((_, due)) if state.running.is_none() => {
                shared.changed.wait_timeout(state, due - now).unwrap().0
            }
            _ => shared.changed.wait(state).unwrap(),
        };
    }
}
struct Work<K> {
    shared: Arc<Shared<K>>,
    provider: Arc<dyn Provider>,
    job: Arc<Job<K>>,
    stopped: Arc<AtomicBool>,
    rest: Duration,
}
impl<K: Ord + Clone> Work<K> {
    fn run(self) {
        let stopped = || self.stopped.load(Ordering::Relaxed);
        let result = self.provider.answer(&self.job.request, &stopped);
        let mut state = self.shared.state.lock().unwrap();
        // Only work that was not stopped is still the running one.
        if stopped() {
            return;
        }
        let running = state.running.take().expect("running work");
        let now = Instant::now();
        let rest = self.rest.max((now - running.started) * 3);
        state.rested.insert(running.job.key.clone(), now + rest);
        self.shared.changed.notify_all();
        drop(state);
        (self.job.deliver)(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, Sender, channel};

    const SOON: Duration = Duration::from_secs(5);
    const QUICK: Pace = Pace {
        settle: Duration::from_millis(40),
        patience: Duration::from_millis(200),
        rest: Duration::from_millis(1),
    };
    /// Reports each start, and answers with the prompt when told to.
    struct Slow(Mutex<Sender<String>>, Mutex<Receiver<()>>);
    impl Provider for Slow {
        fn answer(&self, r: &Request, stopped: &dyn Fn() -> bool) -> Result<String> {
            self.0.lock().unwrap().send(r.prompt.clone())?;
            // Look before taking the signal, which may be for a later request.
            while !stopped() {
                if self.1.lock().unwrap().try_recv().is_ok() {
                    return Ok(r.prompt.clone());
                }
                thread::sleep(Duration::from_millis(1));
            }
            anyhow::bail!("stopped")
        }
    }
    struct Test {
        queue: Queue<u8>,
        started: Receiver<String>,
        go: Sender<()>,
        send: Sender<String>,
        results: Receiver<String>,
    }
    impl Test {
        fn new(pace: Pace) -> Self {
            let (report, started) = channel();
            let (go, wait) = channel();
            let (send, results) = channel();
            Self {
                queue: Queue::new(Slow(Mutex::new(report), Mutex::new(wait)), pace),
                started,
                go,
                send,
                results,
            }
        }
        fn add(&mut self, key: u8, prompt: &str, asked: bool) {
            let request = Request {
                system: String::new(),
                prompt: prompt.into(),
            };
            let send = self.send.clone();
            let deliver = move |r: Result<String>| send.send(r.unwrap()).unwrap();
            if asked {
                self.queue.ask(key, request, deliver).unwrap();
            } else {
                self.queue.suggest(key, request, deliver).unwrap();
            }
        }
        fn starts(&self, prompt: &str) {
            assert_eq!(self.started.recv_timeout(SOON).unwrap(), prompt);
        }
        fn finishes(&self, prompt: &str) {
            self.go.send(()).unwrap();
            assert_eq!(self.results.recv_timeout(SOON).unwrap(), prompt);
        }
        fn idle(&self) {
            let wait = Duration::from_millis(120);
            assert!(self.started.recv_timeout(wait).is_err());
            assert!(self.results.try_recv().is_err());
        }
    }

    #[test]
    fn only_the_last_change_of_a_busy_window_counts() {
        let mut t = Test::new(QUICK);
        let start = Instant::now();
        for word in ["a", "ab", "abc"] {
            t.add(1, word, false);
        }
        t.starts("abc");
        assert!(start.elapsed() >= QUICK.settle);
        t.finishes("abc");
        t.idle();
        // A window that never rests is not ignored for ever.
        let start = Instant::now();
        while t.started.try_recv().is_err() {
            t.add(1, "ticking", false);
            assert!(start.elapsed() < SOON);
            thread::sleep(Duration::from_millis(10));
        }
        assert!(start.elapsed() >= QUICK.patience);
    }

    #[test]
    fn suggestions_leave_the_computer_some_rest() {
        let rest = Duration::from_millis(300);
        let mut t = Test::new(Pace { rest, ..QUICK });
        t.add(1, "first", false);
        t.starts("first");
        t.finishes("first");
        let finished = Instant::now();
        t.add(1, "second", false);
        t.add(2, "other window", false);
        t.starts("other window");
        t.finishes("other window");
        t.starts("second");
        assert!(finished.elapsed() >= rest - Duration::from_millis(50));
    }

    #[test]
    fn questions_overtake_suggestions_without_losing_them() {
        let mut t = Test::new(QUICK);
        t.add(1, "suggestion", false);
        t.starts("suggestion");
        t.add(2, "question", true);
        t.starts("question");
        t.finishes("question");
        t.starts("suggestion");
        // Asking about the same window replaces it.
        t.add(1, "another question", true);
        t.starts("another question");
        t.finishes("another question");
        t.idle();
    }

    #[test]
    fn cancelled_work_is_never_delivered() {
        let mut t = Test::new(QUICK);
        t.add(1, "running", true);
        t.starts("running");
        t.add(1, "waiting", false);
        t.add(2, "kept", false);
        t.queue.cancel(&1);
        t.starts("kept");
        t.finishes("kept");
        t.idle();
    }
}
