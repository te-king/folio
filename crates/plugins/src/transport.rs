use anyhow::{Context, Result, ensure};
use folio_interaction::{Envelope, MAX_FRAME, Reply, Request, VERSION};
use std::{
    io::{BufRead, BufReader, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, SyncSender},
    thread,
    time::{Duration, Instant},
};

/// Dropping the owner closes the socket, waking blocked IO even if the app
/// is still alive. The sidecar is reaped by the worker, off the renderer.
pub struct Connection {
    requests: SyncSender<(u64, Request)>,
    socket: UnixStream,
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
        let mut stream = BufReader::new(socket.try_clone()?);
        thread::Builder::new()
            .name("folio-interaction".into())
            .spawn(move || {
                let _child = child;
                for (id, request) in rx {
                    let reply = round_trip(&mut stream, id, &request, Duration::from_secs(8));
                    let failed = reply.is_err();
                    deliver(id, reply);
                    if failed {
                        break;
                    }
                }
            })?;
        Ok(Self { requests, socket })
    }
    pub fn send(&self, id: u64, request: Request) -> Result<()> {
        self.requests
            .try_send((id, request))
            .map_err(|_| anyhow::anyhow!("Plugin unavailable or busy"))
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
fn round_trip(
    stream: &mut BufReader<UnixStream>,
    id: u64,
    request: &Request,
    timeout: Duration,
) -> Result<Reply> {
    let deadline = Instant::now() + timeout;
    let mut out = serde_json::to_vec(&Envelope {
        version: VERSION,
        id,
        body: request,
    })?;
    out.push(b'\n');
    ensure!(out.len() <= MAX_FRAME, "Oversized request");
    stream.get_mut().set_write_timeout(Some(timeout))?;
    stream.get_mut().write_all(&out)?;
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
    ensure!(
        reply.version == VERSION && reply.id == id,
        "Incompatible or stale plugin reply"
    );
    reply.body.validate(request)?;
    Ok(reply.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exchange(data: &[u8]) -> Result<Reply> {
        let (host, mut provider) = UnixStream::pair()?;
        provider.write_all(data)?;
        round_trip(
            &mut BufReader::new(host),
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
