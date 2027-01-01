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
        primary_selection::{PrimarySelectionHandler, set_primary_focus},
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
const MAX_TEXT: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Clipboard {
    /// The client whose data is on the clipboard.
    owner: Option<usize>,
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
        if self.clipboard.owner == Some(client) {
            self.clipboard.owner = None;
            self.offer_text();
        }
    }

    fn offer_text(&self) {
        if let Some(text) = &self.clipboard.text {
            let types = TEXT.map(String::from).to_vec();
            set_data_device_selection(&self.display, &self.seat, types, text.clone());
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
        if request_data_device_client_selection(&self.seat, kind.into(), writer.into()).is_err() {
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

impl SelectionHandler for Server {
    type SelectionUserData = Arc<str>;

    fn new_selection(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
        _: Seat<Self>,
    ) {
        if target != SelectionTarget::Clipboard {
            return;
        }
        self.stop_transfer();
        self.clipboard = Clipboard::default();
        if let Some(source) = source {
            // Only the focused client can set the selection.
            self.clipboard.owner = self.focused.map(|id| id.client);
            let types = source.mime_types();
            self.clipboard.wanted = TEXT
                .into_iter()
                .find(|kind| types.iter().any(|other| other == kind));
        }
    }

    fn send_selection(
        &mut self,
        _: SelectionTarget,
        _: String,
        fd: OwnedFd,
        _: Seat<Self>,
        text: &Arc<str>,
    ) {
        // The reader sets the pace, and must not hold up other programs.
        let text = text.clone();
        std::thread::spawn(move || File::from(fd).write_all(text.as_bytes()));
    }
}
impl PrimarySelectionHandler for Server {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection
    }
}
delegate_primary_selection!(Server);
