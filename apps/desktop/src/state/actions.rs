//! Trusted templates render these actions as `data-action` text. Decode once,
//! check the target's capabilities here, and hand each controller its own type.
use super::*;
use folio_app::Preset;
pub use folio_calendar::application::CalendarAction;
pub use folio_files::application::FilesAction;
use folio_wayland::WindowId as Guest;
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Session(String),
    SubmitSession,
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
    ToolShow,
    ToolZoom,
    ToolHide,
    NewFiles,
    GuestShow(Guest),
    GuestFocus(Guest),
    GuestZoom(Guest),
    GuestHide(Guest),
    GuestClose(Guest),
    Ask,
    Generate,
    Activate,
    Adjust(String, bool),
    ToggleName(EntryId),
    ReviewNames,
    ApplyNames,
    UndoNames,
    Accept,
    Preset(&'static Preset),
    Dismiss,
    Search,
    Filter,
    Clear,
    Calendar(CalendarAction),
    Files(FilesAction),
}
impl Action {
    pub fn decode(app: App, cmd: &str, windows: &WindowBindings) -> Result<Self> {
        use Action::*;
        let parts = cmd.split(':').collect::<Vec<_>>();
        let guest = |key: &str| windows.id(key).context("Unknown guest");
        let action = match parts.as_slice() {
            ["guest-show", k] => GuestShow(guest(k)?),
            ["guest-focus", k] => GuestFocus(guest(k)?),
            ["guest-zoom", k] => GuestZoom(guest(k)?),
            ["guest-hide", k] => GuestHide(guest(k)?),
            ["guest-close", k] => GuestClose(guest(k)?),
            ["show", k] => Show(
                App::from_key(k)
                    .filter(|a| matches!(a.owner(), Content::Builtin(_)))
                    .context("Unknown window")?,
            ),
            ["cancel"] => Cancel,
            ["submit-session"] => SubmitSession,
            ["split"] => Tile,
            ["maximize"] => Maximize,
            ["minimize"] => Minimize,
            ["close"] => Close,
            [folio_ui::ASK] => Ask,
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
            ["tool-show"] => ToolShow,
            ["tool-hide"] => ToolHide,
            ["tool-zoom"] => ToolZoom,
            [c] if *c == TICKET_PRESET.command => Preset(&TICKET_PRESET),
            [c] if *c == PRINT_PRESET.command => Preset(&PRINT_PRESET),
            ["increase", name] => Adjust((*name).into(), true),
            ["decrease", name] => Adjust((*name).into(), false),
            ["generate"] => Generate,
            ["activate"] => Activate,
            ["accept"] => Accept,
            ["dismiss"] => Dismiss,
            ["search"] if app.capabilities() != folio_html::Capabilities::Local => Search,
            ["filter"] => Filter,
            ["clear"] => Clear,
            args => {
                let (desc, handler) = app
                    .registration()
                    .context("This client has no app actions")?;
                if let Some(p) = desc.presets.iter().find(|p| p.command == cmd) {
                    Preset(p)
                } else {
                    (handler.decode)(args)?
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
            GuestShow(id) => return write!(f, "guest-show:{id}"),
            GuestFocus(id) => return write!(f, "guest-focus:{id}"),
            GuestZoom(id) => return write!(f, "guest-zoom:{id}"),
            GuestHide(id) => return write!(f, "guest-hide:{id}"),
            GuestClose(id) => return write!(f, "guest-close:{id}"),
            Show(app) => return write!(f, "show:{}", app.key()),
            Cancel => "cancel",
            Session(command) => return f.write_str(&folio_ui::session_command(command)),
            SubmitSession => "submit-session",
            Tile => "split",
            Maximize => "maximize",
            Minimize => "minimize",
            Close => "close",
            Ask => folio_ui::ASK,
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
            ToolShow => "tool-show",
            ToolHide => "tool-hide",
            ToolZoom => "tool-zoom",
            Preset(preset) => preset.command,
            Adjust(name, true) => return write!(f, "increase:{name}"),
            Adjust(name, false) => return write!(f, "decrease:{name}"),
            Generate => "generate",
            Activate => "activate",
            Accept => "accept",
            Dismiss => "dismiss",
            Search => "search",
            Filter => "filter",
            Clear => "clear",
            NewFiles => "new-files",
            ToggleName(id) => return write!(f, "toggle-name:{}:{}", id.snapshot, id.index),
            ReviewNames => "review-names",
            ApplyNames => "apply-names",
            UndoNames => "undo-names",
            Calendar(action) => return action.fmt(f),
            Files(action) => return action.fmt(f),
        })
    }
}
pub(crate) fn files(args: &[&str]) -> Result<Action> {
    use Action::*;
    Ok(match args {
        ["new-files"] => NewFiles,
        ["toggle-name", s, i] => ToggleName(EntryId {
            snapshot: s.parse()?,
            index: i.parse()?,
        }),
        ["review-names"] => ReviewNames,
        ["apply-names"] => ApplyNames,
        ["undo-names"] => UndoNames,
        _ => Files(folio_files::application::decode(args)?),
    })
}
impl Dialog {
    pub fn allows(&self, command: &Action) -> bool {
        use Action::*;
        (matches!(command, Cancel) && !matches!(self, Self::Waiting(_, Job::Apply(_))))
            || match self {
                Self::Property { .. } => matches!(command, SaveProperty),
                Self::Session(..) => matches!(command, SubmitSession),
                Self::Search => matches!(command, Filter),
                Self::Ask => matches!(command, Generate | Preset(_) | Inspect),
                Self::Waiting(..) => false,
                Self::Proposal(_) => matches!(command, Confirm),
                Self::Draft(..) => matches!(command, Calendar(CalendarAction::Save)),
                Self::Event(_) => matches!(command, Calendar(CalendarAction::Remove)),
                Self::File(..) | Self::Closed | Self::OutcomeUnknown => false,
                Self::Names(..) => matches!(command, ApplyNames),
                Self::Review(..) => matches!(command, Accept),
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip_for_their_target() {
        use Action::*;
        let id = Guest {
            client: 2,
            number: 1,
        };
        let mut windows = WindowBindings::new(Mode::Both, App::CALENDAR);
        windows.names.insert(id, "Terminal".into());
        let check = |app, actions: Vec<Action>| {
            for action in actions {
                let text = action.to_string();
                let decoded = Action::decode(app, &text, &windows);
                assert_eq!(decoded.unwrap(), action, "{text}");
            }
        };
        let name = || "copies".to_owned();
        check(
            App::Guest(id),
            vec![
                GuestShow(id),
                GuestFocus(id),
                GuestZoom(id),
                GuestHide(id),
                GuestClose(id),
                Show(App::CALENDAR),
                Show(App::files(2)),
                Cancel,
                SubmitSession,
                Tile,
                Maximize,
                Minimize,
                Close,
                Ask,
                Inspect,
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
                ToolShow,
                ToolHide,
                ToolZoom,
                Preset(&TICKET_PRESET),
                Preset(&PRINT_PRESET),
                Adjust(name(), true),
                Adjust(name(), false),
                Generate,
                Activate,
                Accept,
                Dismiss,
                Filter,
                Clear,
            ],
        );
        check(
            App::FILES,
            vec![
                Search,
                NewFiles,
                ToggleName(EntryId {
                    snapshot: 4,
                    index: 5,
                }),
                ReviewNames,
                ApplyNames,
                UndoNames,
                Files(FilesAction::Parent),
            ],
        );
        check(App::CALENDAR, vec![Calendar(CalendarAction::Review)]);
        let notes = App::from_key("notes").unwrap();
        check(notes, vec![Session("edit-0".into())]);
        // A shell command must not shadow a preset that an app registers.
        for (desc, _) in crate::applications::APPS.iter() {
            let app = App::Builtin(folio_app::InstanceId::primary(desc.id));
            check(app, desc.presets.iter().map(Preset).collect());
        }
    }
}
