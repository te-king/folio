//! Carry out one decoded action for the app it came from.
use super::*;

impl Desktop {
    pub fn dispatch(
        &mut self,
        app: App,
        action: Action,
        value: &str,
        from_panel: bool,
    ) -> Result<Effect> {
        use Action as A;
        ensure!(
            !from_panel || self.panels.get(app).is_some(),
            "The panel has closed"
        );
        if let Some(dialog) = &self.dialog
            && (dialog.owner != app || !dialog.kind.allows(&action))
        {
            return Ok(Effect::None);
        }
        if action == A::Cancel {
            self.cancel();
            return Ok(Effect::None);
        }
        self.ensure_open(app)?;
        self.error = None;
        match action {
            A::Show(_) | A::NewFiles | A::Tile | A::Maximize | A::Minimize | A::Close => {
                return self.arrange(app, action, from_panel);
            }
            A::Ask => {
                ensure!(app != App::Desktop, "Open a window first");
                self.open_dialog(app, Dialog::Ask);
            }
            A::Context => {
                self.open_dialog(app, Dialog::Context);
                return Ok(Effect::None);
            }
            A::Watch(on) => {
                self.watch(app, on)?;
                return Ok(Effect::None);
            }
            A::Programs => {
                let launcher = Launcher::open(&self.programs);
                self.open_dialog(App::Desktop, Dialog::Programs(launcher));
                return Ok(Effect::None);
            }
            A::Launch(index) => {
                let launcher = self.launcher().context("Open the list of programs first")?;
                // Enter with no match leaves the list open.
                let Some(program) = launcher.program(&self.programs, index) else {
                    return Ok(Effect::None);
                };
                self.cancel();
                return Ok(Effect::Launch(program));
            }
            A::Generate => {
                self.request(app, value)?;
                return Ok(Effect::None);
            }
            A::Inspect => self.inspect(app)?,
            A::Preview(mode) => self.prepare_change(app, mode)?,
            A::Act(block) => self.review_act(app, block)?,
            A::Confirm => self.confirm(app)?,
            A::Toggle(name) => self.edit_property(app, &name, interaction::Edit::Toggle)?,
            A::Pick(name, index) => {
                self.edit_property(app, &name, interaction::Edit::Pick(index))?
            }
            A::OpenProperty(name) => self.open_property(app, name)?,
            A::SaveProperty => self.save_property(app, value)?,
            A::Place(mode) => self.place_panel(app, mode)?,
            A::CycleAnchor => {
                let layer = self.panels.get_mut(app).context("No panel")?;
                layer.anchor = layer.anchor.next();
                self.place_panel(app, Presentation::Popup)?;
            }
            A::Adjust(name, up) => {
                let layer = self.panels.get_mut(app).context("Missing panel")?;
                layer.values.adjust(&layer.panel, &name, up)?;
                return Ok(self.focus(app, from_panel));
            }
            A::OpenSuggestion => {
                self.open_suggestion(app)?;
                return Ok(self.focus(app, true));
            }
            A::StopAsking => {
                self.assistant.forget(app);
                return Ok(Effect::None);
            }
            A::Dismiss => {
                self.publish(app, String::new(), None);
                return Ok(self.focus(app, from_panel));
            }
            A::Files(action) => {
                let App::Files(n) = app else {
                    bail!("This is not a Files window")
                };
                let window = self.files.get_mut(n).context("This window is closed")?;
                match window.dispatch(action, value)? {
                    Response::Done => {}
                    Response::Open(dialog) => self.open_dialog(app, Dialog::Files(dialog)),
                    Response::Finish => self.cancel(),
                }
                return Ok(self.focus(app, from_panel));
            }
            A::Activate => return Ok(self.focus(app, from_panel)),
            A::QuitNow => return Ok(Effect::Quit),
            A::Cancel => unreachable!("handled above"),
        }
        Ok(Effect::Commit)
    }

    /// Open, close and place windows. A command from a detached panel moves the
    /// panel rather than its owner.
    fn arrange(&mut self, app: App, action: Action, from_panel: bool) -> Result<Effect> {
        let target = |panels: &Panels, app: App| {
            if from_panel {
                panels.target(app)
            } else {
                app.owner()
            }
        };
        let window = target(&self.panels, app);
        ensure!(
            app != App::Desktop
                || matches!(action, Action::NewFiles | Action::Tile | Action::Show(_)),
            "Open a window first"
        );
        match action {
            Action::Show(app) => {
                ensure!(app != App::Desktop, "The desktop is always shown");
                self.ensure_open(app)?;
                if let App::Files(n) = app {
                    self.files.open(n)?;
                }
                self.windows.show(target(&self.panels, app));
            }
            Action::NewFiles => {
                let n = self.files.vacant().context("Close a Files window first")?;
                self.files.open(n)?;
                self.windows.activate(App::Files(n).owner());
            }
            Action::Tile => {
                self.windows.shell.tile_all();
            }
            Action::Maximize => self.windows.toggle_zoom(window),
            Action::Minimize => self.windows.hide(window),
            Action::Close => match app {
                App::Files(n) => {
                    self.files.close(n);
                    self.assistant.forget(app);
                    self.discard_panel(app);
                    self.windows.close(window);
                }
                // The window goes away when the program agrees.
                App::Guest(id) => return Ok(Effect::CloseClient(id)),
                App::Desktop => unreachable!("checked above"),
            },
            _ => unreachable!("not a window command"),
        }
        Ok(Effect::Commit)
    }

    /// Bring forward the window that was used.
    fn focus(&mut self, app: App, panel: bool) -> Effect {
        if app == App::Desktop {
            return Effect::Commit;
        }
        let target = if panel {
            self.panels.target(app)
        } else {
            app.owner()
        };
        if panel && self.panels.popup(app) {
            self.panels.focused = Some(app);
        }
        if self.windows.active() == Some(target) {
            return Effect::None;
        }
        self.windows.activate(target);
        Effect::Commit
    }
}
