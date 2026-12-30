//! A nested Wayland display for independently launched applications.
mod popup;
mod server;
mod shm;
mod tree;

use anyhow::{Context, Result, ensure};
use command_fds::{CommandFdExt, FdMapping};
use smithay::reexports::calloop::channel::{self, Sender};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    os::unix::net::UnixStream,
    process::{Child, Command, Stdio},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};

pub type Size = (i32, i32);
/// Logical window geometry and buffers from back to front, in root coordinates.
pub struct Frame {
    pub origin: (i32, i32),
    pub size: Size,
    pub layers: Vec<Layer>,
}
/// Owned, tightly packed premultiplied RGBA. No client mappings escape a commit.
#[derive(Clone)]
pub struct Layer {
    pub pixels: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub scale: i32,
    pub origin: (i32, i32),
}

impl Layer {
    fn size(&self) -> Size {
        (
            self.width as i32 / self.scale,
            self.height as i32 / self.scale,
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Motion(f64, f64),
    Leave,
    Button { code: u32, down: bool },
    Axis(f64, f64),
    Key { code: u32, down: bool },
    Focus(bool),
}

/// Scoped to one compositor lifetime. A destroyed surface ID is never reused.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId {
    pub client: usize,
    pub number: u32,
}
impl WindowId {
    pub const fn first(client: usize) -> Self {
        Self { client, number: 0 }
    }
}
impl std::fmt::Display for WindowId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}", self.client, self.number)
    }
}

/// Identity of the initiating button press across the host/compositor boundary.
/// A delayed client request cannot take over a subsequent drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PressId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowDrag {
    Move,
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug)]
enum Request {
    Input(WindowId, Input, Option<PressId>),
    Size(WindowId, Size),
    Visible(WindowId, bool),
    Close(WindowId),
    Shutdown,
}

pub enum Update {
    Present(Option<Frame>),
    Closed,
}
/// Coalesce frames per window. A disconnect or a window disappearing cannot
/// be lost to another surface's animation.
#[derive(Default)]
pub struct Changes {
    pub windows: BTreeMap<WindowId, Update>,
    pub minimized: BTreeSet<WindowId>,
    pub drag: Option<(WindowId, PressId, WindowDrag)>,
    pub exits: BTreeMap<usize, Result<(), String>>,
}
impl Changes {
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
            && self.exits.is_empty()
            && self.minimized.is_empty()
            && self.drag.is_none()
    }
}
struct Mailbox {
    latest: Mutex<Changes>,
    ready: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
}
impl Mailbox {
    fn publish(&self, change: impl FnOnce(&mut Changes)) {
        change(&mut self.latest.lock().unwrap());
        self.ready.notify_all();
        (self.wake)();
    }
    fn update(&self, id: WindowId, update: Update) {
        self.publish(|c| {
            c.windows.insert(id, update);
        });
    }
    fn exited(&self, client: usize, result: Result<(), String>) {
        self.publish(|c| {
            c.exits.insert(client, result);
        });
    }
}
#[derive(Clone)]
pub struct Control(Sender<Request>, WindowId);
impl Control {
    pub fn close(&self) {
        let _ = self.0.send(Request::Close(self.1));
    }
    pub fn set_visible(&self, visible: bool) {
        let _ = self.0.send(Request::Visible(self.1, visible));
    }
    pub fn input(&self, event: Input) {
        self.input_with_token(event);
    }
    /// Returns the token for a primary press, used by xdg-shell drag requests.
    pub fn input_with_token(&self, event: Input) -> Option<PressId> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let press = matches!(
            event,
            Input::Button {
                code: 0x110,
                down: true
            }
        )
        .then(|| PressId(NEXT.fetch_add(1, Ordering::Relaxed)));
        self.0.send(Request::Input(self.1, event, press)).ok()?;
        press
    }
    pub fn resize(&self, size: Size) {
        if size.0 > 0 && size.1 > 0 {
            let _ = self.0.send(Request::Size(self.1, size));
        }
    }
}

pub struct Launch<'a> {
    pub argv: &'a [OsString],
    pub size: Size,
}
struct Connected {
    index: usize,
    socket: UnixStream,
    child: ManagedProcess,
    size: Size,
}
fn spawn(
    index: usize,
    Launch { argv, size }: &Launch<'_>,
    channel: Option<UnixStream>,
) -> Result<Connected> {
    let (program, args) = argv.split_first().context("Missing Wayland program")?;
    ensure!(size.0 > 0 && size.1 > 0, "The embedded surface has no area");
    let (socket, remote) = UnixStream::pair()?;
    socket.set_nonblocking(true)?;
    let mut command = Command::new(program);
    command
        .args(args)
        .env("WAYLAND_SOCKET", "3")
        .env("WAYLAND_DISPLAY", "folio-private")
        .env_remove("DISPLAY")
        .env("GDK_BACKEND", "wayland")
        .env("QT_QPA_PLATFORM", "wayland")
        .stdin(Stdio::null())
        .env_remove("FOLIO_INTERACTION_FD");
    let mut descriptors = vec![FdMapping {
        parent_fd: remote.into(),
        child_fd: 3,
    }];
    if let Some(socket) = channel {
        command.env("FOLIO_INTERACTION_FD", "4");
        descriptors.push(FdMapping {
            parent_fd: socket.into(),
            child_fd: 4,
        });
    }
    command.fd_mappings(descriptors)?;
    let child = ManagedProcess(
        command
            .spawn()
            .with_context(|| format!("Launching {}", program.to_string_lossy()))?,
    );
    Ok(Connected {
        index,
        socket,
        child,
        size: *size,
    })
}

/// A shared display and seat. Each child receives its own inherited socket.
pub struct Compositor {
    pids: BTreeMap<usize, u32>,
    tx: Sender<Request>,
    mailbox: Arc<Mailbox>,
    thread: Option<JoinHandle<()>>,
}
impl Compositor {
    pub fn start(launches: &[Launch<'_>], wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        Self::start_with_channels(launches, BTreeMap::new(), wake)
    }
    pub fn pid(&self, index: usize) -> Option<u32> {
        self.pids.get(&index).copied()
    }

    /// Optional, per-launch private application channels. The compositor
    /// only transfers the descriptor and never parses application messages.
    pub fn start_with_channels(
        launches: &[Launch<'_>],
        mut channels: BTreeMap<usize, UnixStream>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        ensure!(!launches.is_empty(), "No Wayland clients requested");
        ensure!(
            channels.keys().all(|i| *i < launches.len()),
            "Unknown client channel"
        );
        let mut clients = Vec::new();
        let mut initial = Changes::default();
        for (index, launch) in launches.iter().enumerate() {
            match spawn(index, launch, channels.remove(&index)) {
                Ok(client) => clients.push(client),
                Err(e) => {
                    initial.exits.insert(index, Err(format!("{e:#}")));
                }
            }
        }
        if clients.is_empty()
            && let Some(Err(e)) = initial.exits.remove(&0)
        {
            anyhow::bail!("{e}");
        }
        let pids = clients.iter().map(|c| (c.index, c.child.0.id())).collect();
        let count = launches.len();
        let (tx, rx) = channel::channel();
        let mailbox = Arc::new(Mailbox {
            latest: Mutex::new(initial),
            ready: Condvar::new(),
            wake: Box::new(wake),
        });
        let shared = mailbox.clone();
        let thread = thread::Builder::new()
            .name("folio-wayland".into())
            .spawn(move || {
                if let Err(e) = server::run(clients, rx, shared.clone()) {
                    for i in 0..count {
                        shared.exited(i, Err(format!("{e:#}")));
                    }
                }
            })?;
        Ok(Self {
            pids,
            tx,
            mailbox,
            thread: Some(thread),
        })
    }
    pub fn control(&self, id: WindowId) -> Control {
        Control(self.tx.clone(), id)
    }
    pub fn take(&self) -> Changes {
        std::mem::take(&mut *self.mailbox.latest.lock().unwrap())
    }
    /// For headless hosts that do not run a shell event loop.
    pub fn wait_for_updates(&self, timeout: Duration) -> bool {
        let (changes, _) = self
            .mailbox
            .ready
            .wait_timeout_while(self.mailbox.latest.lock().unwrap(), timeout, |changes| {
                changes.is_empty()
            })
            .unwrap();
        !changes.is_empty()
    }
    pub fn wait_for_frame(&self, id: WindowId, timeout: Duration) -> Result<Frame> {
        let (mut updates, _) = self
            .mailbox
            .ready
            .wait_timeout_while(self.mailbox.latest.lock().unwrap(), timeout, |u| {
                !matches!(
                    u.windows.get(&id),
                    Some(Update::Present(Some(_)) | Update::Closed)
                ) && !u.exits.contains_key(&id.client)
            })
            .unwrap();
        match updates.windows.remove(&id) {
            Some(Update::Present(Some(frame))) => return Ok(frame),
            Some(Update::Closed) => anyhow::bail!("Wayland window closed"),
            _ => {}
        }
        if let Some(Err(reason)) = updates.exits.get(&id.client) {
            anyhow::bail!("{reason}")
        }
        if updates.exits.contains_key(&id.client) {
            anyhow::bail!("Wayland client closed before presenting a frame")
        }
        anyhow::bail!("Timed out waiting for a Wayland SHM frame")
    }
}
impl Drop for Compositor {
    fn drop(&mut self) {
        let _ = self.tx.send(Request::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Always reap the process, including on a display setup or dispatch error.
struct ManagedProcess(Child);
impl Drop for ManagedProcess {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
