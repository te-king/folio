//! A private, single-client nested compositor. There is no public display
//! socket. Only the process started by the caller receives the client end.
mod server;
mod shm;
mod tree;

use anyhow::{Context, Result, ensure};
use command_fds::{CommandFdExt, FdMapping};
use smithay::reexports::calloop::channel::{self, Sender};
use std::{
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

#[derive(Debug)]
enum Request {
    Input(Input),
    Size(Size),
    Visible(bool),
    Close,
    Shutdown,
}

#[derive(Default)]
pub enum Update {
    #[default]
    Idle,
    Present(Option<Frame>),
    Exited(Result<(), String>),
}

/// Only the latest pending buffer is retained if the UI thread falls behind.
struct Mailbox {
    latest: Mutex<Update>,
    ready: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
}
impl Mailbox {
    fn update(&self, update: Update) {
        *self.latest.lock().unwrap() = update;
        self.ready.notify_one();
        (self.wake)();
    }
}

#[derive(Clone)]
pub struct Control(Sender<Request>);
impl Control {
    pub fn close(&self) {
        let _ = self.0.send(Request::Close);
    }
    pub fn set_visible(&self, visible: bool) {
        let _ = self.0.send(Request::Visible(visible));
    }
    pub fn input(&self, event: Input) {
        let _ = self.0.send(Request::Input(event));
    }
    pub fn resize(&self, size: Size) {
        if size.0 > 0 && size.1 > 0 {
            let _ = self.0.send(Request::Size(size));
        }
    }
}

pub struct Guest {
    control: Control,
    mailbox: Arc<Mailbox>,
    thread: Option<JoinHandle<()>>,
}
impl Guest {
    pub fn start(
        argv: &[OsString],
        size: Size,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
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
            .fd_mappings(vec![FdMapping {
                parent_fd: remote.into(),
                child_fd: 3,
            }])?;
        let child = ManagedProcess(
            command
                .spawn()
                .with_context(|| format!("Launching {}", program.to_string_lossy()))?,
        );
        let (tx, rx) = channel::channel();
        let mailbox = Arc::new(Mailbox {
            latest: Mutex::default(),
            ready: Condvar::new(),
            wake: Box::new(wake),
        });
        let shared = mailbox.clone();
        let thread = thread::Builder::new()
            .name("folio-wayland".into())
            .spawn(move || {
                let result = server::run(socket, size, rx, shared.clone(), child);
                shared.update(Update::Exited(result.map_err(|e| format!("{e:#}"))));
            })?;
        Ok(Self {
            control: Control(tx),
            mailbox,
            thread: Some(thread),
        })
    }
    pub fn control(&self) -> Control {
        self.control.clone()
    }
    pub fn take(&self) -> Update {
        std::mem::take(&mut *self.mailbox.latest.lock().unwrap())
    }
    pub fn wait_for_frame(&self, timeout: Duration) -> Result<Frame> {
        let (mut update, _) = self
            .mailbox
            .ready
            .wait_timeout_while(self.mailbox.latest.lock().unwrap(), timeout, |u| {
                matches!(u, Update::Idle | Update::Present(None))
            })
            .unwrap();
        match std::mem::take(&mut *update) {
            Update::Present(Some(frame)) => Ok(frame),
            Update::Exited(Err(reason)) => anyhow::bail!("{reason}"),
            Update::Exited(Ok(())) => {
                anyhow::bail!("Wayland client closed before presenting a frame")
            }
            _ => anyhow::bail!("Timed out waiting for a Wayland SHM frame"),
        }
    }
}
impl Drop for Guest {
    fn drop(&mut self) {
        let _ = self.control.0.send(Request::Shutdown);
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
