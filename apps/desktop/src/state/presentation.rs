//! The host chooses where a validated panel lives. Moving it changes only
//! presentation and focus. Its capabilities and binding owner stay fixed.
use super::*;
use clap::ValueEnum;

#[derive(Default, ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    #[default]
    Inline,
    Popup,
    Window,
}
#[derive(Default, ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    TopRight,
    BottomRight,
    BottomLeft,
    TopLeft,
}
impl Anchor {
    pub fn class(self) -> &'static str {
        match self {
            Self::TopRight => "top-right",
            Self::TopLeft => "top-left",
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::TopRight => Self::BottomRight,
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopLeft,
            Self::TopLeft => Self::TopRight,
        }
    }
}
impl Desktop {
    pub fn panel_target(&self, app: App) -> Content {
        if self
            .layer(app)
            .is_some_and(|l| l.presentation == Presentation::Window)
        {
            Content::Tool(app)
        } else {
            app.owner()
        }
    }
    pub fn popup(&self, app: App) -> bool {
        self.layer(app)
            .is_some_and(|l| l.presentation == Presentation::Popup)
    }
    pub fn place_panel(&mut self, app: App, mode: Presentation) -> Result<()> {
        ensure!(
            mode != Presentation::Inline || !matches!(app, App::Guest(_)),
            "Native clients only support popup and window panels"
        );
        ensure!(
            app != App::Local || mode == Presentation::Window,
            "This panel has no parent window"
        );
        let layer = self.layers.get_mut(&app).context("No panel")?;
        layer.presentation = mode;
        if mode != Presentation::Window {
            self.windows.close(Content::Tool(app));
        }
        self.windows.activate(self.panel_target(app));
        self.popup_focus = (mode == Presentation::Popup).then_some(app);
        self.context = app;
        Ok(())
    }
    pub(super) fn discard(&mut self, app: App) {
        self.windows.close(Content::Tool(app));
        self.layers.remove(&app);
        if self.popup_focus == Some(app) {
            self.popup_focus = None;
        }
    }
    pub fn guest_exited(&mut self, id: folio_wayland::WindowId) {
        let app = App::Guest(id);
        self.plugins.remove(&app);
        self.discard(app);
        if self.context == app {
            if self.dialog.is_some() {
                self.cancel();
                self.dialog = Some(Dialog::Closed);
            }
            self.context = self
                .windows
                .recent()
                .find_map(|w| match w {
                    Content::Builtin(a) => Some(a),
                    _ => None,
                })
                .unwrap_or(App::Calendar);
        }
        let fallback = if matches!(self.context, App::Guest(_) | App::Local) {
            App::Calendar
        } else {
            self.context
        };
        self.windows.closed(id, fallback);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_tool_is_scoped_to_one_guest_and_dies_with_it() -> Result<()> {
        let mut d = Desktop::new(
            crate::Mode::Both,
            "2026-05-13".parse()?,
            Source::Demo,
            None,
            false,
        )?;
        d.windows.launch(["First".into(), "Second".into()], false);
        let id = folio_wayland::WindowId::first(0);
        let owner = App::Guest(id);
        d.windows.activate(owner.owner());
        d.command(owner, "ask", "")?;
        let request = d.begin_generation("Edit this panel")?.id;
        d.receive(Message::Model(request, owner, Ok(PRINT.into())))?;
        assert!(d.layer(owner).is_none());
        d.command(owner, "accept", "")?;
        assert!(d.popup(owner));
        d.panel_command(owner, "detach", "")?;
        assert_eq!(d.windows.active(), Some(Content::Tool(owner)));
        d.command(owner, "ask", "")?;
        let request = d.begin_generation("Edit this panel")?.id;
        d.guest_exited(id);
        d.receive(Message::Model(request, owner, Ok(TICKETS.into())))?;
        assert!(matches!(d.dialog, Some(Dialog::Closed)));
        assert!(d.layer(owner).is_none());
        assert!(d.windows.lookup(Content::Tool(owner)).is_none());
        assert!(d.windows.guest().is_some_and(|g| g != id));
        assert!(d.install(owner, TICKETS.into()).is_err());
        Ok(())
    }
}
