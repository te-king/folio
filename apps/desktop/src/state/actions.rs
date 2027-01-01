//! Only trusted templates produce these commands. Decode once, check the
//! target's capabilities here, and hand each controller its own action type.
use super::*;
pub use folio_calendar::application::CalendarAction;
pub use folio_files::application::FilesAction;
use folio_wayland::WindowId as Guest;

#[derive(Debug)]
pub enum Action {
    Session(String),
    SubmitSession,
    Inspect,
    Preview(ChangeMode),
    EditProperty(String, interaction::Edit),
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
    Ask,
    Generate,
    Activate,
    Adjust(String, bool),
    ToggleName(EntryId),
    ReviewNames,
    ApplyNames,
    UndoNames,
    Accept,
    Preset(&'static str),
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
            ["ask"] => Ask,
            ["inspect"] if matches!(app, App::Guest(_)) => Inspect,
            ["preview-change"] => Preview(ChangeMode::Edit),
            ["restore-change"] => Preview(ChangeMode::Undo),
            ["invoke", name] => Preview(ChangeMode::Action((*name).into())),
            ["toggle", name] => EditProperty((*name).into(), interaction::Edit::Toggle),
            ["pick", name, index] => {
                EditProperty((*name).into(), interaction::Edit::Pick(index.parse()?))
            }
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
            ["tickets"] => Preset(TICKETS),
            ["print-estimate"] => Preset(PRINT),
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
                    Preset(p.source)
                } else {
                    (handler.decode)(args)?
                }
            }
        };
        Ok(action)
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
