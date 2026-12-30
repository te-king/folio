use folio_components::{
    AppId, Client, HitMap,
    preview::{Dock, background, begin_desktop, foreground},
};
use folio_ui::{App, Canvas, Command, Input, Rect, rect};

pub struct Desktop<C, F> {
    calendar: C,
    files: F,
    active: AppId,
    other: Other,
    maximized: bool,
    switches: HitMap<AppId>,
    displayed: Option<AppId>,
    frame: Windows,
}

pub enum Message<C, F> {
    Calendar(C),
    Files(F),
}

/// One client always has focus. Only the other can be hidden or closed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Other {
    Visible,
    Minimized,
    Closed,
}

fn opposite(id: AppId) -> AppId {
    match id {
        AppId::Calendar => AppId::Files,
        AppId::Files => AppId::Calendar,
    }
}

#[derive(Default)]
struct Windows {
    front: Rect,
    back: Option<Rect>,
}

impl Windows {
    fn layout(screen: Rect, active: AppId, other: Other, maximized: bool) -> Self {
        let (w, h) = (screen.width(), screen.height());
        let dock = if w < 700. { 68. } else { 94. };
        if maximized {
            return Self {
                front: Rect::new(8., 8., w - 8., h - dock - 8.),
                back: None,
            };
        }
        let pad = (w * 0.024).clamp(12., 60.);
        let y = ((h - dock - 490.) / 2.).clamp(10., h * 0.09);
        let middle = w * 0.5;
        if other != Other::Visible || middle - pad * 1.5 < 360. {
            let x = if w < 700. { 8. } else { pad };
            return Self {
                front: Rect::new(x, y, w - x, h - dock - y),
                back: None,
            };
        }
        let left = Rect::new(pad, y, middle - pad * 0.5, h - dock - y);
        let right = Rect::new(middle + pad * 0.5, y, w - pad, h - dock - y);
        let (front, back) = match active {
            AppId::Calendar => (left, right),
            AppId::Files => (right, left),
        };
        Self {
            front,
            back: Some(back),
        }
    }
}

impl<C: Client, F: Client> Desktop<C, F> {
    pub fn new(calendar: C, files: F, active: AppId) -> Self {
        assert_eq!((C::ID, F::ID), (AppId::Calendar, AppId::Files));
        Self {
            calendar,
            files,
            active,
            other: Other::Visible,
            maximized: false,
            switches: HitMap::default(),
            displayed: None,
            frame: Windows::default(),
        }
    }

    fn switch(&mut self, to: AppId) -> Command<Message<C::Message, F::Message>> {
        if self.active == to || self.other == Other::Closed {
            return Command::Ignore;
        }
        self.active = to;
        self.maximized = false;
        self.other = Other::Visible;
        self.switches.clear();
        Command::Redraw
    }
}

// Both demos use in-memory sources and synchronous thumbnails. No disk
// connection or model is configured by this fixture.
impl<C: Client, F: Client> App for Desktop<C, F> {
    type Message = Message<C::Message, F::Message>;

    fn message(&mut self, message: Self::Message) -> Command<Self::Message> {
        match message {
            Message::Calendar(m) => self.calendar.message(m).map(Message::Calendar),
            Message::Files(m) => self.files.message(m).map(Message::Files),
        }
    }

    fn draw(&mut self, c: &mut Canvas, w: f64, h: f64) {
        let screen = rect(0., 0., w, h);
        self.frame = Windows::layout(screen, self.active, self.other, self.maximized);
        if self.displayed != Some(self.active) {
            // Identically named controls in different clients must never
            // reuse one another's native IDs across a focus change.
            c.access = Default::default();
        }
        begin_desktop(c, screen);
        let tasks = Dock::Running {
            apps: if self.other == Other::Closed {
                std::slice::from_ref(&self.active)
            } else {
                &[AppId::Files, AppId::Calendar]
            },
            switches: &mut self.switches,
        };
        match self.active {
            AppId::Calendar => {
                if let Some(back) = self.frame.back {
                    background(&mut self.files, c, back);
                }
                foreground(&mut self.calendar, c, self.frame.front, screen, tasks);
            }
            AppId::Files => {
                if let Some(back) = self.frame.back {
                    background(&mut self.calendar, c, back);
                }
                foreground(&mut self.files, c, self.frame.front, screen, tasks);
            }
        }
        self.displayed = Some(self.active);
    }

    fn input(&mut self, event: Input) -> Command<Self::Message> {
        // Never deliver another event to a newly focused client using
        // targets left over from its inactive frame.
        if self.displayed != Some(self.active) {
            return Command::Ignore;
        }
        if !self.switches.is_empty() {
            if let Some(to) = self.switches.activation(&event) {
                return self.switch(to);
            }
            match &event {
                Input::Click(p) | Input::Touch(p)
                    if self.frame.back.is_some_and(|r| r.contains(*p)) =>
                {
                    return self.switch(opposite(self.active));
                }
                Input::Scroll(p, _) if !self.frame.front.contains(*p) => return Command::Ignore,
                _ => {}
            }
        }
        let command = match self.active {
            AppId::Calendar => self.calendar.input(event).map(Message::Calendar),
            AppId::Files => self.files.input(event).map(Message::Files),
        };
        // Window buttons belong to the client that drew them. A final
        // close or minimize can pass through to the native host.
        let command = match command {
            Command::Maximize => {
                self.maximized = !self.maximized;
                self.displayed = None;
                Command::Redraw
            }
            Command::Close | Command::Minimize if self.other != Other::Closed => {
                self.switch(opposite(self.active));
                self.other = if matches!(command, Command::Close) {
                    Other::Closed
                } else {
                    Other::Minimized
                };
                Command::Redraw
            }
            other => other,
        };
        // The client may just have opened a modal. Retire the old desktop
        // targets immediately, before the next frame publishes new ones.
        self.switches.finish(command)
    }

    fn presentation_token(&self) -> Option<u64> {
        match self.active {
            AppId::Calendar => self.calendar.presentation_token(),
            AppId::Files => self.files.presentation_token(),
        }
    }
    fn presented(&mut self, token: u64) {
        match self.displayed {
            Some(AppId::Calendar) => self.calendar.presented(token),
            Some(AppId::Files) => self.files.presented(token),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests;
