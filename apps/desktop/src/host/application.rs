//! Put the desktop between Winit and Blitz for what Blitz does not cover: it
//! drops the document on a close request, and knows nothing about the clipboard
//! and pointer of native programs. Approved closes go through Blitz's shell
//! provider, which drops the view before exiting the event loop.
use super::{
    BlitzApplication, Client,
    exchange::{custom_cursor, ime_enable, ime_request},
};
use crate::glass::Renderer;
use folio_wayland::Cursor as ProgramCursor;
use std::{collections::HashMap, io::ErrorKind};
use winit::{
    application::ApplicationHandler,
    cursor::{Cursor, CursorIcon},
    data_transfer::TypeHint,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, AsyncRequestSerial},
    window::{ImeRequest, WindowId},
};

pub(super) struct Application {
    blitz: BlitzApplication<Renderer>,
    /// Clipboard text on its way to native programs.
    transfers: HashMap<AsyncRequestSerial, WindowId>,
}

impl Application {
    pub(super) fn new(blitz: BlitzApplication<Renderer>) -> Self {
        Self {
            blitz,
            transfers: HashMap::new(),
        }
    }

    /// Any event can draw a frame, so give the renderer the current scale first.
    fn scale(&mut self) {
        for view in self.blitz.windows.values_mut() {
            let scale = view.doc.inner().viewport().scale_f64();
            view.renderer.set_scale(scale);
        }
    }

    /// Do what the document asked for while it handled the last event.
    fn exchange(&mut self, events: &dyn ActiveEventLoop) {
        for (&id, view) in &mut self.blitz.windows {
            let client = view.downcast_doc_mut::<Client>();
            let read = client.wants_clipboard();
            let cursor = client.take_cursor();
            if let Some((field, place, new)) = client.take_field() {
                let data = ime_request(field, place);
                // Without an input method outside, keys still work.
                let _ = view.window.request_ime_update(if new {
                    ImeRequest::Enable(ime_enable(data))
                } else {
                    ImeRequest::Update(data)
                });
            }
            if read
                && let Ok(Some(data)) = events.clipboard()
                && let Ok(serial) = events.fetch_data_transfer(data, &TypeHint::Plaintext)
            {
                self.transfers.insert(serial, id);
            }
            let Some(cursor) = cursor else { continue };
            view.window
                .set_cursor_visible(!matches!(cursor, ProgramCursor::Hidden));
            view.window.set_cursor(match cursor {
                ProgramCursor::Named(icon) => Cursor::Icon(icon),
                ProgramCursor::Hidden => Cursor::Icon(CursorIcon::Default),
                ProgramCursor::Image { image, hotspot } => custom_cursor(&image, hotspot)
                    .ok()
                    .and_then(|source| events.create_custom_cursor(source).ok())
                    .map_or(Cursor::Icon(CursorIcon::Default), Cursor::Custom),
            });
        }
    }
}

impl ApplicationHandler for Application {
    fn window_event(&mut self, events: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.scale();
        match &event {
            WindowEvent::CloseRequested => {
                if let Some(view) = self.blitz.windows.get_mut(&id) {
                    view.downcast_doc_mut::<Client>().request_quit();
                    view.request_redraw();
                }
            }
            WindowEvent::DataTransferReceived { serial, value, .. }
                if let Some(&target) = self.transfers.get(serial) =>
            {
                let text = value.try_as_string();
                // Large text arrives in parts, each with its own event.
                if text
                    .as_ref()
                    .is_err_and(|e| e.kind() == ErrorKind::WouldBlock)
                {
                    return;
                }
                self.transfers.remove(serial);
                if let Ok(text) = text
                    && let Some(view) = self.blitz.windows.get_mut(&target)
                {
                    view.downcast_doc_mut::<Client>().outer_clipboard(text);
                }
            }
            _ => self.blitz.window_event(events, id, event),
        }
        self.exchange(events);
    }

    fn can_create_surfaces(&mut self, events: &dyn ActiveEventLoop) {
        self.blitz.can_create_surfaces(events);
    }

    fn destroy_surfaces(&mut self, events: &dyn ActiveEventLoop) {
        self.blitz.destroy_surfaces(events);
    }

    fn proxy_wake_up(&mut self, events: &dyn ActiveEventLoop) {
        self.scale();
        self.blitz.proxy_wake_up(events);
        self.exchange(events);
    }

    fn about_to_wait(&mut self, events: &dyn ActiveEventLoop) {
        self.blitz.about_to_wait(events);
    }
}

impl Client {
    pub(super) fn request_quit(&mut self) {
        self.cancel_grab();
        // A window may have opened or closed since the last frame.
        self.read_guest();
        let result = self.state.request_quit();
        self.finish(result);
    }
}
