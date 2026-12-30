use super::{EVENT_ID, Envelope, MAX_FRAME, Reply, Request, VERSION};
use anyhow::{Context, Result, ensure};
use rustix::event::{PollFd, PollFlags, poll};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

/// Dropping the owner closes the socket, waking blocked IO even if the app
/// is still alive. The sidecar is reaped by the worker, off the renderer.
pub struct Connection {
    requests: SyncSender<(u64, Request)>,
    socket: UnixStream,
    wake: UnixStream,
    snapshot: Arc<AtomicU64>,
}
impl Connection {
    pub fn sidecar(
        path: &Path,
        deliver: impl Fn(u64, Result<Reply>) + Send + 'static,
    ) -> Result<Self> {
        let (local, remote) = UnixStream::pair()?;
        let child = Command::new(path)
            .stdin(Stdio::from(OwnedFd::from(remote.try_clone()?)))
            .stdout(Stdio::from(OwnedFd::from(remote)))
            .env_remove("WAYLAND_SOCKET")
            .env_remove("FOLIO_INTERACTION_FD")
            .spawn()
            .with_context(|| format!("Starting plugin {}", path.display()))?;
        Self::start(local, Some(Process(child)), deliver)
    }
    pub fn app(
        socket: UnixStream,
        deliver: impl Fn(u64, Result<Reply>) + Send + 'static,
    ) -> Result<Self> {
        Self::start(socket, None, deliver)
    }
    fn start(
        socket: UnixStream,
        child: Option<Process>,
        deliver: impl Fn(u64, Result<Reply>) + Send + 'static,
    ) -> Result<Self> {
        let (requests, rx) = mpsc::sync_channel(1);
        let stream = BufReader::new(socket.try_clone()?);
        let (wake, mut signal) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        // Invalidate before queuing the event. Input may run before the
        // host next drains its mailbox. Keep provider revisions off this path.
        let snapshot = Arc::new(AtomicU64::new(EVENT_ID));
        let current = snapshot.clone();
        let deliver = move |id, result: Result<Reply>| {
            match &result {
                Ok(Reply::Snapshot(_) | Reply::Executed { .. }) => {
                    current.store(id, Ordering::Release)
                }
                Ok(Reply::Changed { .. }) | Err(_) => current.store(EVENT_ID, Ordering::Release),
                Ok(Reply::Prepared { .. } | Reply::Error { .. }) => {}
            }
            deliver(id, result);
        };
        thread::Builder::new()
            .name("folio-interaction".into())
            .spawn(move || {
                let _child = child;
                let mut wire = Wire {
                    stream,
                    armed: None,
                    deliver,
                };
                loop {
                    let timeout = Duration::from_secs(8);
                    let next = wire.wait(&mut signal);
                    let (id, result) = match next {
                        Ok(true) => {
                            let Ok((id, request)) = rx.recv() else { break };
                            (id, wire.round_trip(id, &request, timeout))
                        }
                        Ok(false) => {
                            let notification = wire
                                .read(Instant::now() + timeout)
                                .and_then(|frame| wire.notification(frame));
                            match notification {
                                Ok(()) => continue,
                                Err(error) => (EVENT_ID, Err(error)),
                            }
                        }
                        Err(error) => (EVENT_ID, Err(error)),
                    };
                    let failed = result.is_err();
                    (wire.deliver)(id, result);
                    if failed {
                        break;
                    }
                }
            })?;
        Ok(Self {
            requests,
            socket,
            wake,
            snapshot,
        })
    }

    /// Has the worker observed a snapshot from this unique request ID
    /// without a later invalidation, replacement or disconnect? Providers
    /// must still check the revision and target at the point of mutation.
    pub fn is_current(&self, request_id: u64) -> bool {
        request_id != EVENT_ID && self.snapshot.load(Ordering::Acquire) == request_id
    }

    pub fn send(&self, id: u64, request: Request) -> Result<()> {
        ensure!(id != EVENT_ID, "Reserved request ID");
        self.requests
            .try_send((id, request))
            .map_err(|_| anyhow::anyhow!("Plugin unavailable or busy"))?;
        (&self.wake).write_all(&[1])?;
        Ok(())
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Wire<F> {
    stream: BufReader<UnixStream>,
    armed: Option<String>,
    deliver: F,
}

impl<F: Fn(u64, Result<Reply>)> Wire<F> {
    // Sleep until the host has a request or the provider has data/EOF.
    // A notification may already be buffered behind a normal response.
    fn wait(&self, signal: &mut UnixStream) -> Result<bool> {
        if !self.stream.buffer().is_empty() {
            return Ok(false);
        }
        let mut fds = [
            PollFd::new(self.stream.get_ref(), PollFlags::IN),
            PollFd::new(&*signal, PollFlags::IN),
        ];
        rustix::io::retry_on_intr(|| poll(&mut fds, None))?;
        if !fds[0].revents().is_empty() {
            return Ok(false);
        }
        signal.read_exact(&mut [0])?;
        Ok(true)
    }

    fn notification(&mut self, frame: Envelope<Reply>) -> Result<()> {
        ensure!(
            frame.id == EVENT_ID
                && matches!(&frame.body, Reply::Changed { revision }
                if self.armed.as_ref() == Some(revision)),
            "Unexpected plugin notification"
        );
        self.armed = None;
        (self.deliver)(EVENT_ID, Ok(frame.body));
        Ok(())
    }

    fn round_trip(&mut self, id: u64, request: &Request, timeout: Duration) -> Result<Reply> {
        let deadline = Instant::now() + timeout;
        let mut out = serde_json::to_vec(&Envelope {
            version: VERSION,
            id,
            body: request,
        })?;
        out.push(b'\n');
        ensure!(out.len() <= MAX_FRAME, "Oversized request");
        self.stream.get_mut().set_write_timeout(Some(timeout))?;
        self.stream.get_mut().write_all(&out)?;
        loop {
            let frame = self.read(deadline)?;
            if frame.id == EVENT_ID {
                self.notification(frame)?;
                continue;
            }
            ensure!(frame.id == id, "Stale plugin reply");
            frame.body.validate(request)?;
            if let Reply::Snapshot(s) | Reply::Executed { snapshot: s, .. } = &frame.body {
                self.armed = s.live.then(|| s.revision.clone());
            }
            return Ok(frame.body);
        }
    }

    fn read(&mut self, deadline: Instant) -> Result<Envelope<Reply>> {
        let stream = &mut self.stream;
        let mut frame = Vec::new();
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .context("Plugin timeout")?;
            stream.get_ref().set_read_timeout(Some(remaining))?;
            let buf = stream.fill_buf().context("Reading plugin reply")?;
            ensure!(!buf.is_empty(), "Plugin disconnected");
            let end = buf.iter().position(|b| *b == b'\n');
            let n = end.map_or(buf.len(), |i| i + 1);
            ensure!(frame.len() + n <= MAX_FRAME, "Oversized plugin reply");
            frame.extend_from_slice(&buf[..n]);
            stream.consume(n);
            if end.is_some() {
                break;
            }
        }
        let reply: Envelope<Reply> =
            serde_json::from_slice(&frame).context("Malformed plugin reply")?;
        ensure!(reply.version == VERSION, "Incompatible plugin reply");
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange(data: &[u8]) -> Result<Reply> {
        let (host, mut provider) = UnixStream::pair()?;
        provider.write_all(data)?;
        Wire {
            stream: BufReader::new(host),
            armed: None,
            deliver: |_, _| {},
        }
        .round_trip(
            42,
            &Request::Inspect { pid: 23 },
            Duration::from_millis(100),
        )
    }

    #[test]
    fn transport_rejects_unmatched_and_malformed_replies() {
        let valid = "{\"version\":1,\"id\":42,\"body\":{\"op\":\"snapshot\",\"title\":\"App\",\"context\":\"UI\",\"revision\":\"a\"}}\n";
        assert!(matches!(exchange(valid.as_bytes()), Ok(Reply::Snapshot(_))));
        for invalid in [
            valid.replace("42", "24"),
            valid.replace(":1,", ":2,"),
            valid.replace("\"revision\"", "\"script\":true,\"revision\""),
            valid.replace("\"body\":", "\"unexpected\":true,\"body\":"),
            String::from("bad json\n"),
        ] {
            assert!(exchange(invalid.as_bytes()).is_err());
        }
        assert!(exchange(&vec![b'x'; MAX_FRAME + 1]).is_err());
        assert!(exchange(b"unterminated").is_err());
    }

    #[test]
    fn buffered_notices_are_one_shot_and_only_carry_a_revision() -> Result<()> {
        let (host, mut provider) = UnixStream::pair()?;
        let (tx, rx) = mpsc::channel();
        let connection = Connection::app(host, move |id, r| {
            let _ = tx.send((id, r));
        })?;
        let inspect = || Request::Inspect { pid: 25 };
        assert!(connection.send(EVENT_ID, inspect()).is_err());
        connection.send(1, inspect())?;
        let mut line = String::new();
        provider.set_read_timeout(Some(Duration::from_secs(2)))?;
        BufReader::new(&provider).read_line(&mut line)?;
        let snapshot = r#"{"version":1,"id":1,"body":{"op":"snapshot","title":"App","context":"UI","revision":"r1","live":true}}"#;
        let notice = r#"{"version":1,"id":0,"body":{"op":"changed","revision":"r1"}}"#;
        writeln!(provider, "{snapshot}\n{notice}\n{notice}")?;
        let receive = || rx.recv_timeout(Duration::from_secs(2));
        assert!(matches!(receive()?, (1, Ok(Reply::Snapshot(_)))));
        assert!(matches!(receive()?,(EVENT_ID,Ok(Reply::Changed { revision })) if revision=="r1"));
        assert!(matches!(receive()?, (EVENT_ID, Err(_))));
        let injected = notice.replace("r1\"", "r1\",\"items\":[]");
        assert!(serde_json::from_str::<Envelope<Reply>>(&injected).is_err());
        Ok(())
    }

    #[test]
    fn closing_a_channel_wakes_a_blocked_worker() -> Result<()> {
        let (host, provider) = UnixStream::pair()?;
        let (tx, rx) = mpsc::channel();
        let connection = Connection::app(host, move |id, r| tx.send((id, r.is_err())).unwrap())?;
        connection.send(7, Request::Inspect { pid: 25 })?;
        provider.set_read_timeout(Some(Duration::from_secs(1)))?;
        let mut line = String::new();
        BufReader::new(&provider).read_line(&mut line)?;
        let msg: Envelope<Request> = serde_json::from_str(&line)?;
        assert!(matches!(msg.body, Request::Inspect { pid: 25 }));
        drop(connection);
        assert_eq!(rx.recv_timeout(Duration::from_secs(1))?, (7, true));
        Ok(())
    }
}
