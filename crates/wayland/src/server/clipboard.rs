//! One clipboard for all programs, and its text shared with the host. Programs
//! exchange every format with each other. The host exchanges text only.
use super::*;
use smithay::{
    delegate_primary_selection,
    reexports::calloop::RegistrationToken,
    wayland::selection::{
        SelectionSource, SelectionTarget,
        data_device::{
            request_data_device_client_selection, set_data_device_focus, set_data_device_selection,
        },
        primary_selection::{
            PrimarySelectionHandler, clear_primary_selection, request_primary_client_selection,
            set_primary_focus, set_primary_selection,
        },
    },
};
use std::{
    fs::File,
    io::{ErrorKind, Read, Write},
};

/// Names for text, in the order Folio asks for them.
const TEXT: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "TEXT",
    "STRING",
];
/// What Folio offers to Wayland programs.
#[derive(Clone)]
pub(super) enum Offer {
    Text(Arc<str>),
    /// An X11 program has the data.
    X11,
}
#[derive(Clone, Copy, PartialEq)]
enum Owner {
    Client(usize),
    X11,
}
const MAX_TEXT: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Clipboard {
    /// Whose data is on the clipboard.
    owner: Option<Owner>,
    /// The same data as text, which outlives that client.
    text: Option<Arc<str>>,
    /// Text to ask the owner for, by format.
    wanted: Option<&'static str>,
    transfer: Option<RegistrationToken>,
}

impl Server {
    pub(super) fn set_clipboard(&mut self, text: Arc<str>) {
        self.stop_transfer();
        self.clipboard.owner = None;
        self.clipboard.text = Some(text);
        self.offer_text();
    }

    pub(super) fn focus_clipboard(&self, client: Option<Client>) {
        set_data_device_focus(&self.display, &self.seat, client.clone());
        set_primary_focus(&self.display, &self.seat, client);
    }

    /// Keep what a program copied available after it exits.
    pub(super) fn keep_clipboard(&mut self, client: usize) {
        if self.clipboard.owner == Some(Owner::Client(client)) {
            self.clipboard.owner = None;
            self.offer_text();
        }
    }

    pub(super) fn offer_text(&mut self) {
        if let Some(text) = &self.clipboard.text {
            let types = TEXT.map(String::from).to_vec();
            set_data_device_selection(
                &self.display,
                &self.seat,
                types.clone(),
                Offer::Text(text.clone()),
            );
            self.offer_x11(SelectionTarget::Clipboard, Some(types));
        }
    }

    fn stop_transfer(&mut self) {
        self.clipboard.wanted = None;
        if let Some(token) = self.clipboard.transfer.take() {
            self.events.remove(token);
        }
    }

    /// Ask for a copy of new text. Smithay announces a selection before it can
    /// be read, so call this once the clients have been dispatched.
    pub(super) fn read_clipboard(&mut self) {
        if let Err(e) = self.start_transfer() {
            eprintln!("Reading the clipboard failed. {e:#}");
        }
    }
    fn start_transfer(&mut self) -> Result<()> {
        let Some(kind) = self.clipboard.wanted.take() else {
            return Ok(());
        };
        let (reader, writer) = std::io::pipe()?;
        if self.clipboard.owner == Some(Owner::X11) {
            self.ask_x11(SelectionTarget::Clipboard, kind.into(), writer.into());
        } else if request_data_device_client_selection(&self.seat, kind.into(), writer.into())
            .is_err()
        {
            return Ok(());
        }
        let reader = File::from(OwnedFd::from(reader));
        let mut data = vec![];
        let transfer = self.events.insert_source(
            Generic::new(reader, Interest::READ, PollMode::Level),
            move |_, reader, server| {
                let mut chunk = [0; 64 * 1024];
                // A ready pipe returns what it has without waiting for more.
                match (&**reader).read(&mut chunk) {
                    Ok(0) => server.copied(std::mem::take(&mut data)),
                    Ok(n) if data.len() + n <= MAX_TEXT => {
                        data.extend_from_slice(&chunk[..n]);
                        return Ok(PostAction::Continue);
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => {
                        return Ok(PostAction::Continue);
                    }
                    _ => {}
                }
                server.clipboard.transfer = None;
                Ok(PostAction::Remove)
            },
        );
        self.clipboard.transfer = Some(transfer.map_err(|e| e.error)?);
        Ok(())
    }

    fn copied_by(&mut self, owner: Option<Owner>, types: Option<Vec<String>>) {
        self.stop_transfer();
        self.clipboard = Clipboard::default();
        if let Some(types) = types {
            self.clipboard.owner = owner;
            self.clipboard.wanted = TEXT
                .into_iter()
                .find(|kind| types.iter().any(|other| other == kind));
        }
    }

    pub(super) fn x11_copied(&mut self, target: SelectionTarget, types: Vec<String>) {
        let offered = types.clone();
        if target == SelectionTarget::Primary {
            set_primary_selection(&self.display, &self.seat, offered, Offer::X11);
        } else {
            set_data_device_selection(&self.display, &self.seat, offered, Offer::X11);
            self.copied_by(Some(Owner::X11), Some(types));
        }
    }
    /// The program exited, as others replace a selection rather than clear it.
    pub(super) fn x11_cleared(&mut self, target: SelectionTarget) {
        if target == SelectionTarget::Primary {
            clear_primary_selection(&self.display, &self.seat);
        } else if self.clipboard.owner == Some(Owner::X11) {
            self.clipboard.owner = None;
            self.offer_text();
        }
    }
    pub(super) fn send_to_x11(&mut self, target: SelectionTarget, kind: String, fd: OwnedFd) {
        if target == SelectionTarget::Primary {
            let _ = request_primary_client_selection(&self.seat, kind, fd);
        } else if let (None, Some(text)) = (self.clipboard.owner, &self.clipboard.text) {
            write(fd, text.clone());
        } else {
            let _ = request_data_device_client_selection(&self.seat, kind, fd);
        }
    }

    fn copied(&mut self, data: Vec<u8>) {
        let Ok(text) = String::from_utf8(data) else {
            return;
        };
        let text: Arc<str> = text.into();
        self.pending.clipboard = Some(text.clone());
        self.clipboard.text = Some(text);
        // The program may have exited while it was sending.
        if self.clipboard.owner.is_none() {
            self.offer_text();
        }
    }
}

/// The reader sets the pace, and must not hold up other programs.
fn write(fd: OwnedFd, text: Arc<str>) {
    std::thread::spawn(move || File::from(fd).write_all(text.as_bytes()));
}

impl SelectionHandler for Server {
    type SelectionUserData = Offer;

    fn new_selection(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
        _: Seat<Self>,
    ) {
        let types = source.map(|source| source.mime_types());
        self.offer_x11(target, types.clone());
        if target == SelectionTarget::Clipboard {
            // Only the focused client can set the selection.
            let owner = self.focused.map(|id| Owner::Client(id.client));
            self.copied_by(owner, types);
        }
    }

    fn send_selection(
        &mut self,
        target: SelectionTarget,
        kind: String,
        fd: OwnedFd,
        _: Seat<Self>,
        offer: &Offer,
    ) {
        match offer {
            Offer::Text(text) => write(fd, text.clone()),
            Offer::X11 => self.ask_x11(target, kind, fd),
        }
    }
}
impl PrimarySelectionHandler for Server {
    fn primary_selection_state(&mut self) -> &mut PrimarySelectionState {
        &mut self.primary_selection
    }
}
delegate_primary_selection!(Server);
