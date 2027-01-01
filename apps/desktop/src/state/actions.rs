//! Trusted templates render these actions as `data-action` text. Decode once,
//! check the target's capabilities here, and hand each controller its own type.
use super::*;
use crate::app::Preset;
pub use folio_files::action::FilesAction;
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Inspect,
    Preview(ChangeMode),
    Toggle(String),
    Pick(String, usize),
    OpenProperty(String),
    SaveProperty,
    Confirm,
    Cancel,
    Show(App),
    Tile,
    Maximize,
    Minimize,
    Close,
    Place(Presentation),
    CycleAnchor,
    NewFiles,
    /// Show the installed programs.
    Programs,
    /// Start a listed program, or the selected one.
    Launch(Option<usize>),
    Ask,
    Generate,
    Activate,
    Adjust(String, bool),
    Accept,
    Preset(&'static Preset),
    Dismiss,
    QuitNow,
    Files(FilesAction),
}
impl Action {
    pub fn decode(app: App, cmd: &str) -> Result<Self> {
        use Action::*;
        let parts = cmd.split(':').collect::<Vec<_>>();
        let action = match parts.as_slice() {
            ["show", key] => Show(App::from_key(key).context("Unknown window")?),
            ["cancel"] => Cancel,
            ["split"] => Tile,
            ["maximize"] => Maximize,
            ["minimize"] => Minimize,
            ["close"] => Close,
            [crate::widgets::ASK] => Ask,
            ["inspect"] if matches!(app, App::Guest(_)) => Inspect,
            ["preview-change"] => Preview(ChangeMode::Edit),
            ["restore-change"] => Preview(ChangeMode::Undo),
            ["invoke", name] => Preview(ChangeMode::Action((*name).into())),
            ["toggle", name] => Toggle((*name).into()),
            ["pick", name, index] => Pick((*name).into(), index.parse()?),
            ["edit-property", name] => OpenProperty((*name).into()),
            ["save-property"] => SaveProperty,
            ["confirm-change"] => Confirm,
            ["inline"] => Place(Presentation::Inline),
            ["popup"] => Place(Presentation::Popup),
            ["detach"] => Place(Presentation::Window),
            ["corner"] => CycleAnchor,
            ["increase", name] => Adjust((*name).into(), true),
            ["decrease", name] => Adjust((*name).into(), false),
            ["generate"] => Generate,
            ["activate"] => Activate,
            ["accept"] => Accept,
            ["dismiss"] => Dismiss,
            ["new-files"] => NewFiles,
            ["programs"] => Programs,
            ["launch"] => Launch(None),
            ["launch", index] => Launch(Some(index.parse()?)),
            ["quit-now"] => QuitNow,
            args => {
                if let Some(preset) = app.presets().iter().find(|p| p.command == cmd) {
                    Preset(preset)
                } else if let App::Files(_) = app {
                    Files(folio_files::action::decode(args)?)
                } else {
                    bail!("Unknown command for this window")
                }
            }
        };
        Ok(action)
    }
}
impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Action::*;
        f.write_str(match self {
            Show(app) => return write!(f, "show:{}", app.key()),
            Cancel => "cancel",
            Tile => "split",
            Maximize => "maximize",
            Minimize => "minimize",
            Close => "close",
            Ask => crate::widgets::ASK,
            Inspect => "inspect",
            Preview(ChangeMode::Edit) => "preview-change",
            Preview(ChangeMode::Undo) => "restore-change",
            Preview(ChangeMode::Action(name)) => return write!(f, "invoke:{name}"),
            Toggle(name) => return write!(f, "toggle:{name}"),
            Pick(name, index) => return write!(f, "pick:{name}:{index}"),
            OpenProperty(name) => return write!(f, "edit-property:{name}"),
            SaveProperty => "save-property",
            Confirm => "confirm-change",
            Place(Presentation::Inline) => "inline",
            Place(Presentation::Popup) => "popup",
            Place(Presentation::Window) => "detach",
            CycleAnchor => "corner",
            Preset(preset) => preset.command,
            Adjust(name, true) => return write!(f, "increase:{name}"),
            Adjust(name, false) => return write!(f, "decrease:{name}"),
            Generate => "generate",
            Activate => "activate",
            Accept => "accept",
            QuitNow => "quit-now",
            Dismiss => "dismiss",
            NewFiles => "new-files",
            Programs => "programs",
            Launch(None) => "launch",
            Launch(Some(index)) => return write!(f, "launch:{index}"),
            Files(action) => return action.fmt(f),
        })
    }
}
impl Dialog {
    pub fn allows(&self, command: &Action) -> bool {
        use Action::*;
        (matches!(command, Cancel) && !matches!(self, Self::Waiting(_, Job::Apply(_))))
            || match self {
                Self::Property { .. } => matches!(command, SaveProperty),
                Self::Files(FilesDialog::Search) => {
                    matches!(command, Files(FilesAction::Filter))
                }
                Self::Programs(_) => matches!(command, Launch(_)),
                Self::Ask { .. } => matches!(command, Generate | Preset(_) | Inspect),
                Self::Waiting(..) => false,
                Self::Proposal(_) => matches!(command, Confirm),
                Self::Files(..) | Self::Closed | Self::OutcomeUnknown => false,
                Self::Review(..) => matches!(command, Accept),
                Self::Quit(_) => matches!(command, QuitNow),
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip_for_their_target() {
        use Action::*;
        let guest = App::Guest(folio_wayland::WindowId {
            client: 2,
            number: 1,
        });
        let check = |app, actions: Vec<Action>| {
            for action in actions {
                let text = action.to_string();
                let decoded = Action::decode(app, &text);
                assert_eq!(decoded.unwrap(), action, "{text}");
            }
        };
        let name = || "copies".to_owned();
        for app in [App::FILES, guest, App::Local] {
            check(
                app,
                vec![
                    Show(guest),
                    Show(App::FILES),
                    Show(App::Files(2)),
                    NewFiles,
                    Programs,
                    Launch(None),
                    Launch(Some(7)),
                    Cancel,
                    Tile,
                    Maximize,
                    Minimize,
                    Close,
                    Ask,
                    Preview(ChangeMode::Edit),
                    Preview(ChangeMode::Undo),
                    Preview(ChangeMode::Action(name())),
                    Toggle(name()),
                    Pick(name(), 3),
                    OpenProperty(name()),
                    SaveProperty,
                    Confirm,
                    Place(Presentation::Inline),
                    Place(Presentation::Popup),
                    Place(Presentation::Window),
                    CycleAnchor,
                    Adjust(name(), true),
                    Adjust(name(), false),
                    Generate,
                    Activate,
                    Accept,
                    QuitNow,
                    Dismiss,
                ],
            );
            // No command may shadow a preset.
            check(app, app.presets().iter().map(Preset).collect());
        }
        check(guest, vec![Inspect]);
        check(App::FILES, vec![Files(FilesAction::Parent)]);
        assert!(Action::decode(guest, "parent").is_err());
        assert!(Action::decode(App::FILES, "inspect").is_err());
    }
}
