//! A nested Wayland display for independently launched applications.
mod popup;
mod server;
mod shm;
mod tree;

use anyhow::{Context, Result, ensure};
use command_fds::{CommandFdExt, FdMapping};
use folio_shell::Drag;
use smithay::{
    reexports::calloop::channel::{self, Sender},
    wayland::socket::ListeningSocketSource,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    os::unix::net::UnixStream,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub use smithay::input::pointer::CursorIcon;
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

/// A change from the input method of the outer desktop. Lengths and positions
/// are bytes of UTF-8.
#[derive(Clone, Debug)]
pub enum Compose {
    /// Unfinished text, and the cursor or selection in it. Empty ends it.
    Preedit(String, Option<(usize, usize)>),
    Commit(String),
    Delete {
        before: usize,
        after: usize,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purpose {
    #[default]
    Normal,
    Password,
    Terminal,
    Number,
}
/// A text field that has the keyboard, for the input method.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextField {
    pub window: WindowId,
    /// The text cursor, in the same coordinates as `Frame`.
    pub cursor: (i32, i32),
    pub size: Size,
    /// Text around the cursor, with the positions of the cursor and the other
    /// end of the selection.
    pub surrounding: Option<(String, usize, usize)>,
    pub purpose: Purpose,
}

/// What the pointer looks like over a program.
#[derive(Clone)]
pub enum Cursor {
    Named(CursorIcon),
    Hidden,
    Image { image: Layer, hotspot: (i32, i32) },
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

impl std::str::FromStr for WindowId {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let (client, number) = value.split_once('-').context("Expected client-number")?;
        Ok(Self {
            client: client.parse()?,
            number: number.parse()?,
        })
    }
}

/// Identity of the initiating button press across the host/compositor boundary.
/// A delayed client request cannot take over a subsequent drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PressId(u64);

enum Request {
    Connect(Connected),
    Clipboard(Arc<str>),
    Compose(WindowId, Compose),
    Input(WindowId, Input, Option<PressId>),
    Size(WindowId, Size),
    Visible(WindowId, bool),
    Close(WindowId),
    Shutdown,
}

pub enum Update {
    /// A live toplevel, including creation before the first buffer and
    /// subsequent unmaps. Only Closed or a client exit ends its lifetime.
    Present(Option<Frame>),
    Closed,
}

/// Why a toplevel's parent link changed. An unmap severs a link just
/// like explicit detachment, but also identifies the last mapped parent.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ParentChange {
    Set(Option<WindowId>),
    Unmapped(WindowId),
}

/// Coalesce frames per window. A disconnect or a window disappearing cannot
/// be lost to another surface's animation.
#[derive(Default)]
pub struct Changes {
    pub windows: BTreeMap<WindowId, Update>,
    /// The last xdg-toplevel parent change per child. A frame can neither
    /// erase a parent change nor be required for one.
    pub parents: BTreeMap<WindowId, ParentChange>,
    /// Latest xdg-dialog hint. It can change independently of both
    /// parentage and buffers. False also covers dialog object destruction.
    pub modal: BTreeMap<WindowId, bool>,
    pub minimized: BTreeSet<WindowId>,
    /// Presses that the seat rejected or ended before physical release.
    /// A later frame can replace an unmap, but cannot revive its grabs.
    pub cancelled_presses: BTreeSet<PressId>,
    pub drag: Option<(WindowId, PressId, Drag)>,
    pub exits: BTreeMap<usize, Result<(), String>>,
    /// Clients that connected by themselves, each with the client whose program
    /// started it if that is known.
    pub connected: BTreeMap<usize, Option<usize>>,
    /// The process of each new client, if it is known.
    pub pids: BTreeMap<usize, u32>,
    /// Latest title per toplevel.
    pub titles: BTreeMap<WindowId, String>,
    /// Text that a program copied.
    pub clipboard: Option<Arc<str>>,
    pub cursor: Option<Cursor>,
    /// The focused text field changed, or there is none any more.
    pub text_field: Option<Option<TextField>>,
}
impl Changes {
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
            && self.parents.is_empty()
            && self.modal.is_empty()
            && self.exits.is_empty()
            && self.minimized.is_empty()
            && self.cancelled_presses.is_empty()
            && self.drag.is_none()
            && self.connected.is_empty()
            && self.pids.is_empty()
            && self.titles.is_empty()
            && self.clipboard.is_none()
            && self.cursor.is_none()
            && self.text_field.is_none()
    }
}
struct Mailbox {
    latest: Mutex<Changes>,
    ready: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
}
impl Mailbox {
    /// Never wake the host halfway through a dispatch. A client can
    /// replace its last window with a save prompt in that dispatch.
    fn publish(&self, batch: Changes) {
        if batch.is_empty() {
            return;
        }
        {
            let mut current = self.latest.lock().unwrap();
            if current.is_empty() {
                *current = batch;
            } else {
                current.windows.extend(batch.windows);
                current.parents.extend(batch.parents);
                current.modal.extend(batch.modal);
                current.minimized.extend(batch.minimized);
                current.exits.extend(batch.exits);
                current.connected.extend(batch.connected);
                current.pids.extend(batch.pids);
                current.titles.extend(batch.titles);
                current.cancelled_presses.extend(batch.cancelled_presses);
                current.drag = batch.drag.or(current.drag);
                current.clipboard = batch.clipboard.or(current.clipboard.take());
                current.text_field = batch.text_field.or(current.text_field.take());
                current.cursor = batch.cursor.or(current.cursor.take());
            }
            // The request may have arrived in this dispatch or in an
            // earlier one that the host hasn't read yet.
            current.drag = current
                .drag
                .filter(|(_, press, _)| !current.cancelled_presses.contains(press));
        }
        self.ready.notify_all();
        (self.wake)();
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
    pub fn compose(&self, change: Compose) {
        let _ = self.0.send(Request::Compose(self.1, change));
    }
    /// Identify each button press across delayed drag requests and cancellations.
    pub fn input_with_token(&self, event: Input) -> Option<PressId> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let press = matches!(event, Input::Button { down: true, .. })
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

/// XKB names. Empty ones use the `XKB_DEFAULT_*` variables or the system's
/// defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keyboard {
    pub layout: String,
    pub variant: String,
    pub model: String,
    pub options: String,
    /// In milliseconds.
    pub repeat_delay: i32,
    /// Per second, or 0 for none.
    pub repeat_rate: i32,
}
impl Default for Keyboard {
    fn default() -> Self {
        Self {
            layout: String::new(),
            variant: String::new(),
            model: String::new(),
            options: String::new(),
            repeat_delay: 400,
            repeat_rate: 30,
        }
    }
}
impl Keyboard {
    /// Fail if XKB has no such keyboard.
    pub fn check(&self) -> Result<()> {
        use smithay::input::keyboard::xkb;
        xkb::Keymap::new_from_names(
            &xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
            "",
            &self.model,
            &self.layout,
            &self.variant,
            (!self.options.is_empty()).then(|| self.options.clone()),
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .with_context(|| {
            format!(
                "No keyboard layout {:?} with variant {:?}, model {:?} and options {:?}",
                self.layout, self.variant, self.model, self.options
            )
        })?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub struct Launch<'a> {
    pub argv: &'a [OsString],
    pub size: Size,
    /// The working directory, if it differs from Folio's.
    pub dir: Option<&'a Path>,
}
impl<'a> Launch<'a> {
    pub fn new(argv: &'a [OsString], size: Size) -> Self {
        Self {
            argv,
            size,
            dir: None,
        }
    }
}
/// A socket for programs that Folio did not start itself, such as those run in
/// a terminal, and for programs that connect more than once.
fn listen() -> Option<ListeningSocketSource> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("folio-{}-{number}", std::process::id());
    ListeningSocketSource::with_name(&name)
        .inspect_err(|e| eprintln!("Programs cannot open others in Folio. {e}"))
        .ok()
}

struct Connected {
    index: usize,
    socket: UnixStream,
    child: ManagedProcess,
    size: Size,
}
fn spawn(
    index: usize,
    Launch { argv, size, dir }: Launch<'_>,
    channel: Option<UnixStream>,
    display: &OsStr,
    x11: Option<u32>,
) -> Result<Connected> {
    let (program, args) = argv.split_first().context("Missing Wayland program")?;
    ensure!(size.0 > 0 && size.1 > 0, "The embedded surface has no area");
    let (socket, remote) = UnixStream::pair()?;
    socket.set_nonblocking(true)?;
    let mut command = Command::new(program);
    command
        .args(args)
        .env("WAYLAND_SOCKET", "3")
        .env("WAYLAND_DISPLAY", display)
        // Describe windows to other programs, which Qt and Firefox do only
        // on request. Nothing reads that unless the user asks for it.
        .env("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "1")
        .env("GNOME_ACCESSIBILITY", "1")
        .stdin(Stdio::null())
        .env_remove("FOLIO_INTERACTION_FD");
    // Without an X server of its own, do not let a program open its window on
    // the desktop outside.
    if let Some(number) = x11 {
        command
            .env("DISPLAY", format!(":{number}"))
            .env("GDK_BACKEND", "wayland,x11")
            .env("QT_QPA_PLATFORM", "wayland;xcb");
    } else {
        command
            .env_remove("DISPLAY")
            .env("GDK_BACKEND", "wayland")
            .env("QT_QPA_PLATFORM", "wayland");
    }
    let mut descriptors = vec![FdMapping {
        parent_fd: remote.into(),
        child_fd: 3,
    }];
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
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
        size,
    })
}

/// A shared display and seat. Each child receives its own inherited socket, and
/// the name of one that its own children can use.
pub struct Compositor {
    pids: BTreeMap<usize, u32>,
    /// The next client index. It is never reused.
    next: Arc<AtomicUsize>,
    display: OsString,
    /// The number of the X11 display, if there is one.
    x11: Option<u32>,
    tx: Sender<Request>,
    mailbox: Arc<Mailbox>,
    thread: Option<JoinHandle<()>>,
}
impl Compositor {
    pub fn start(launches: &[Launch<'_>], wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        Self::start_with(launches, BTreeMap::new(), Keyboard::default(), wake)
    }
    pub fn pid(&self, index: usize) -> Option<u32> {
        self.pids.get(&index).copied()
    }

    /// Start another program. Returns its client index.
    pub fn launch(&mut self, launch: Launch<'_>) -> Result<usize> {
        // Count it first, so that a display failing now reports it too.
        let index = self.next.fetch_add(1, Ordering::Relaxed);
        self.start_program(index, launch, None)?;
        Ok(index)
    }
    fn start_program(
        &mut self,
        index: usize,
        launch: Launch<'_>,
        channel: Option<UnixStream>,
    ) -> Result<()> {
        let client = spawn(index, launch, channel, &self.display, self.x11)?;
        let pid = client.child.0.id();
        self.tx
            .send(Request::Connect(client))
            .ok()
            .context("The Wayland display has stopped")?;
        self.pids.insert(index, pid);
        Ok(())
    }

    /// Optional, per-launch private application channels. The compositor
    /// only transfers the descriptor and never parses application messages.
    pub fn start_with(
        launches: &[Launch<'_>],
        mut channels: BTreeMap<usize, UnixStream>,
        keyboard: Keyboard,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        ensure!(
            channels.keys().all(|i| *i < launches.len()),
            "Unknown client channel"
        );
        keyboard.check()?;
        let listener = listen();
        let display = listener
            .as_ref()
            .map_or("folio-private".into(), |l| l.socket_name().to_owned());
        let next = Arc::new(AtomicUsize::new(launches.len()));
        let count = next.clone();
        let (tx, rx) = channel::channel();
        let mailbox = Arc::new(Mailbox {
            latest: Mutex::default(),
            ready: Condvar::new(),
            wake: Box::new(wake),
        });
        let shared = mailbox.clone();
        let size = launches
            .iter()
            .fold((1, 1), |(x, y), l| (x.max(l.size.0), y.max(l.size.1)));
        let (started, x11) = std::sync::mpsc::channel();
        let thread = thread::Builder::new()
            .name("folio-wayland".into())
            .spawn(move || {
                if let Err(e) = server::run(
                    size,
                    listener,
                    count.clone(),
                    keyboard,
                    started,
                    rx,
                    shared.clone(),
                ) {
                    shared.publish(Changes {
                        exits: (0..count.load(Ordering::Relaxed))
                            .map(|i| (i, Err(format!("{e:#}"))))
                            .collect(),
                        ..Changes::default()
                    });
                }
            })?;
        let mut compositor = Self {
            pids: BTreeMap::new(),
            next,
            display,
            // Programs need to know it from the start.
            x11: x11.recv().ok().flatten(),
            tx,
            mailbox,
            thread: Some(thread),
        };
        let mut failed = BTreeMap::new();
        for (index, &launch) in launches.iter().enumerate() {
            if let Err(e) = compositor.start_program(index, launch, channels.remove(&index)) {
                failed.insert(index, Err(format!("{e:#}")));
            }
        }
        if failed.len() == launches.len()
            && let Some(Err(e)) = failed.remove(&0)
        {
            anyhow::bail!("{e}");
        }
        let mut latest = compositor.mailbox.latest.lock().unwrap();
        latest.exits.extend(failed);
        drop(latest);
        Ok(compositor)
    }
    pub fn control(&self, id: WindowId) -> Control {
        Control(self.tx.clone(), id)
    }
    /// Offer text from the host to every program.
    pub fn set_clipboard(&self, text: Arc<str>) {
        let _ = self.tx.send(Request::Clipboard(text));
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

/// Reap the process and end it if needed, including on a display setup or dispatch error.
struct ManagedProcess(Child);
impl ManagedProcess {
    /// A program may keep working after its last window closes, for example
    /// to finish saving. Let it, and reap it when it ends.
    fn detach(mut self) {
        thread::spawn(move || self.0.wait());
    }
}
impl Drop for ManagedProcess {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_ids_round_trip_and_reject_malformed_components() {
        for id in [
            WindowId::first(0),
            WindowId {
                client: usize::MAX,
                number: u32::MAX,
            },
        ] {
            assert_eq!(id.to_string().parse::<WindowId>().unwrap(), id);
        }
        for key in ["", "0", "-1", "1-", "1-2-3", "a-1", "2-4294967296"] {
            assert!(key.parse::<WindowId>().is_err(), "{key}");
        }
    }

    #[test]
    fn parent_and_modal_changes_coalesce_independently_of_each_other_and_buffers() {
        let mailbox = Mailbox {
            latest: Mutex::default(),
            ready: Condvar::new(),
            wake: Box::new(|| {}),
        };
        let owner = WindowId::first(0);
        let child = WindowId {
            client: 0,
            number: 1,
        };
        let reparent = |parent| {
            mailbox.publish(Changes {
                parents: BTreeMap::from([(child, parent)]),
                ..Changes::default()
            })
        };
        let hint = |modal| {
            mailbox.publish(Changes {
                modal: BTreeMap::from([(child, modal)]),
                ..Changes::default()
            })
        };
        hint(true);
        reparent(ParentChange::Set(Some(owner)));
        mailbox.publish(Changes {
            windows: BTreeMap::from([(child, Update::Present(None))]),
            ..Changes::default()
        });
        assert_eq!(
            mailbox.latest.lock().unwrap().parents[&child],
            ParentChange::Set(Some(owner))
        );
        assert!(mailbox.latest.lock().unwrap().modal[&child]);
        reparent(ParentChange::Set(None));
        hint(false);
        assert_eq!(
            mailbox.latest.lock().unwrap().parents[&child],
            ParentChange::Set(None)
        );
        reparent(ParentChange::Unmapped(owner));
        mailbox.publish(Changes {
            windows: BTreeMap::from([(child, Update::Closed)]),
            ..Changes::default()
        });
        let batch = mailbox.latest.lock().unwrap();
        assert_eq!(batch.parents[&child], ParentChange::Unmapped(owner));
        assert!(!batch.modal[&child]);
        assert!(matches!(batch.windows[&child], Update::Closed));
    }

    #[test]
    fn cancellation_survives_coalescing_and_only_retires_the_matching_drag() {
        let mailbox = Mailbox {
            latest: Mutex::default(),
            ready: Condvar::new(),
            wake: Box::new(|| {}),
        };
        let window = WindowId::first(0);
        let drag = |press| (window, PressId(press), Drag::Move);
        mailbox.publish(Changes {
            drag: Some(drag(1)),
            ..Changes::default()
        });
        mailbox.publish(Changes {
            cancelled_presses: [PressId(1)].into(),
            ..Changes::default()
        });
        assert!(mailbox.latest.lock().unwrap().drag.is_none());
        mailbox.publish(Changes {
            drag: Some(drag(3)),
            cancelled_presses: [PressId(2)].into(),
            ..Changes::default()
        });
        let batch = mailbox.latest.lock().unwrap();
        assert_eq!(batch.drag, Some(drag(3)));
        assert_eq!(batch.cancelled_presses, [PressId(1), PressId(2)].into());
    }

    #[test]
    fn one_wake_per_dispatch_preserves_lifetimes_across_unread_frames() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        let mailbox = Mailbox {
            latest: Mutex::default(),
            ready: Condvar::new(),
            wake: Box::new(move || {
                counter.fetch_add(1, Ordering::Relaxed);
            }),
        };
        let owner = WindowId::first(0);
        let prompt = WindowId {
            client: 0,
            number: 1,
        };
        let other = WindowId::first(1);
        mailbox.publish(Changes::default());
        mailbox.publish(Changes {
            windows: BTreeMap::from([
                (owner, Update::Present(None)),
                (other, Update::Present(None)),
            ]),
            minimized: BTreeSet::from([other]),
            ..Changes::default()
        });
        mailbox.publish(Changes {
            windows: BTreeMap::from([(owner, Update::Closed), (prompt, Update::Present(None))]),
            exits: BTreeMap::from([(2, Ok(()))]),
            ..Changes::default()
        });
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
        let batch = mailbox.latest.lock().unwrap();
        assert!(matches!(batch.windows[&owner], Update::Closed));
        assert!(matches!(batch.windows[&prompt], Update::Present(None)));
        assert!(batch.windows.contains_key(&other) && batch.minimized.contains(&other));
        assert!(batch.exits[&2].is_ok());
    }
}
