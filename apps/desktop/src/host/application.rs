//! Blitz drops the document on a Winit close request. Give the desktop
//! policy a chance to review it first. Approved closes go through Blitz’s
//! shell provider, which drops the view before exiting the event loop.
use super::{BlitzApplication, Client, VelloWindowRenderer};
use winit::{
    application::ApplicationHandler, event::WindowEvent, event_loop::ActiveEventLoop,
    window::WindowId,
};

pub(super) struct Application(pub(super) BlitzApplication<VelloWindowRenderer>);

impl ApplicationHandler for Application {
    fn window_event(&mut self, events: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested)
            && let Some(view) = self.0.windows.get_mut(&id)
        {
            view.downcast_doc_mut::<Client>().request_quit();
            view.request_redraw();
            return;
        }
        self.0.window_event(events, id, event);
    }

    fn can_create_surfaces(&mut self, events: &dyn ActiveEventLoop) {
        self.0.can_create_surfaces(events);
    }

    fn destroy_surfaces(&mut self, events: &dyn ActiveEventLoop) {
        self.0.destroy_surfaces(events);
    }

    fn proxy_wake_up(&mut self, events: &dyn ActiveEventLoop) {
        self.0.proxy_wake_up(events);
    }

    fn about_to_wait(&mut self, events: &dyn ActiveEventLoop) {
        self.0.about_to_wait(events);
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
