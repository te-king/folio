//! An xdg_dialog_v1 becomes inert when its xdg_toplevel is destroyed.
//! Smithay 0.7 stores the hint on wl_surface and checks for changes
//! before invoking dialog_hint_changed. Gate requests before that comparison
//! so a retired dialog cannot suppress a reused surface's next hint.
use super::{Client, Server, ToplevelSurface, XdgDialogState};
use smithay::{
    reexports::{
        wayland_protocols::xdg::dialog::v1::server::{
            xdg_dialog_v1::{self, XdgDialogV1},
            xdg_wm_dialog_v1::XdgWmDialogV1,
        },
        wayland_server::{
            DataInit, Dispatch, DisplayHandle, delegate_dispatch, delegate_global_dispatch,
        },
    },
    wayland::shell::xdg::dialog::{ToplevelDialogHint, XdgDialogHandler},
};

delegate_global_dispatch!(Server: [XdgWmDialogV1: ()] => XdgDialogState);
delegate_dispatch!(Server: [XdgWmDialogV1: ()] => XdgDialogState);

impl Dispatch<XdgDialogV1, ToplevelSurface> for Server {
    fn request(
        state: &mut Self,
        client: &Client,
        dialog: &XdgDialogV1,
        request: xdg_dialog_v1::Request,
        top: &ToplevelSurface,
        display: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if top.alive() {
            XdgDialogState::request(state, client, dialog, request, top, display, init);
        }
    }
}

impl XdgDialogHandler for Server {
    fn dialog_hint_changed(&mut self, top: ToplevelSurface, hint: ToplevelDialogHint) {
        let modal = hint == ToplevelDialogHint::Modal;
        if let Some(id) = self.toplevel_id(&top) {
            self.pending.modal.insert(id, modal);
        }
    }
}
