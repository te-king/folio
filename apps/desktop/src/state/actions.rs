//! Only trusted templates produce these commands. Decode once, check the
//! target's capabilities here, and hand each controller its own action type.
use super::window::WindowAction;
use super::*;
use folio_calendar::View;
use folio_files::model::View as FileView;
use folio_wayland::WindowId as Guest;

#[derive(Debug)]
pub enum Action {
    Inspect,
    ConfirmPanel,
    ConfirmQuit,
    DismissError,
    Preview(ChangeMode),
    EditProperty(String, interaction::Edit),
    OpenProperty(String),
    SaveProperty,
    Confirm,
    Cancel,
    Window(Content, WindowAction),
    Windows,
    WindowPage(bool),
    ChooseWindow(WindowAction, usize),
    Tile,
    Place(Presentation),
    CycleAnchor,
    NewFiles,
    GuestFocus(Guest),
    Ask,
    Generate,
    Activate,
    Adjust(String, bool),
    ToggleName(EntryId),
    ReviewNames,
    ApplyNames,
    UndoNames,
    ShowReview(generation::ReviewPage),
    Accept,
    Preset(&'static str),
    Dismiss,
    DismissUpdate,
    Search,
    Filter,
    Clear,
    Calendar(CalendarAction),
    Files(FilesAction),
}
#[derive(Debug)]
pub enum CalendarAction {
    SetView(View),
    Move(i32),
    Today,
    Group(usize),
    Date(usize),
    New(Option<(usize, u8)>),
    Review,
    Gap(u64),
    Event(EventId),
    Save,
    Remove,
}
#[derive(Debug)]
pub enum FilesAction {
    Back,
    Forward,
    Parent,
    Refresh,
    Place(usize),
    Pin(usize),
    SetView(FileView),
    Zoom(bool),
    Before,
    After,
    Entry(EntryId),
}

impl Action {
    pub fn decode(app: App, cmd: &str, windows: &WindowBindings) -> Result<Self> {
        use Action::*;
        use CalendarAction as C;
        use FilesAction as F;
        use WindowAction as W;
        let parts = cmd.split(':').collect::<Vec<_>>();
        let guest = |key: &str| windows.id(key).context("Unknown guest");
        let builtin = |app: App| match app.owner() {
            target @ Content::Builtin(_) => Ok(target),
            _ => bail!("Expected a built-in window"),
        };
        let action = match parts.as_slice() {
            ["guest-show", k] => Window(Content::Native(guest(k)?), W::Show),
            ["guest-focus", k] => GuestFocus(guest(k)?),
            ["guest-zoom", k] => Window(Content::Native(guest(k)?), W::Zoom),
            ["guest-hide", k] => Window(Content::Native(guest(k)?), W::Minimize),
            ["guest-close", k] => Window(Content::Native(guest(k)?), W::Close),
            ["show", k] => Window(
                builtin(App::from_key(k).context("Unknown window")?)?,
                W::Show,
            ),
            ["cancel"] => Cancel,
            ["dismiss-error"] => DismissError,
            ["confirm-quit"] => ConfirmQuit,
            ["split"] => Tile,
            ["windows"] => Windows,
            ["window", "next"] => WindowPage(true),
            ["window", "prev"] => WindowPage(false),
            ["window", "show", i] => ChooseWindow(W::Show, i.parse()?),
            ["window", "hide", i] => ChooseWindow(W::Minimize, i.parse()?),
            ["window", "close", i] => ChooseWindow(W::Close, i.parse()?),
            ["maximize"] => Window(builtin(app)?, W::Zoom),
            ["minimize"] => Window(builtin(app)?, W::Minimize),
            ["close"] => Window(builtin(app)?, W::Close),
            ["ask"] => Ask,
            ["inspect"] if matches!(app, App::Guest(_)) => Inspect,
            ["confirm-panel"] => ConfirmPanel,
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
            ["tool-show"] => Window(Content::Tool(app), W::Show),
            ["tool-hide"] => Window(Content::Tool(app), W::Minimize),
            ["tool-zoom"] => Window(Content::Tool(app), W::Zoom),
            ["tool-close"] => Window(Content::Tool(app), W::Close),
            ["tickets"] => Preset(TICKETS),
            ["print-estimate"] => Preset(PRINT),
            ["increase", name] => Adjust((*name).into(), true),
            ["decrease", name] => Adjust((*name).into(), false),
            ["generate"] => Generate,
            ["activate"] => Activate,
            ["view-source"] => ShowReview(generation::ReviewPage::Source),
            ["view-layout"] => ShowReview(generation::ReviewPage::Layout),
            ["refine-preview"] => ShowReview(generation::ReviewPage::Refine),
            ["accept"] => Accept,
            ["dismiss"] => Dismiss,
            ["dismiss-update"] => DismissUpdate,
            ["search"] if app.capabilities() != folio_html::Capabilities::Local => Search,
            ["filter"] => Filter,
            ["clear"] => Clear,
            args => match app.capabilities() {
                folio_html::Capabilities::Local => bail!("This client has no app actions"),
                folio_html::Capabilities::Calendar => match args {
                    ["focus"] => Preset(FOCUS),
                    ["agenda"] => Preset(AGENDA),
                    _ => Calendar(match args {
                        ["day"] => C::SetView(View::Day),
                        ["week"] => C::SetView(View::Week),
                        ["month"] => C::SetView(View::Month),
                        ["prev"] => C::Move(-1),
                        ["next"] => C::Move(1),
                        ["today"] => C::Today,
                        ["group", n] => C::Group(n.parse()?),
                        ["date", n] => C::Date(n.parse()?),
                        ["new"] => C::New(None),
                        ["new", d, h] => C::New(Some((d.parse()?, h.parse()?))),
                        ["review"] => C::Review,
                        ["gap", k] => C::Gap(k.parse()?),
                        ["event", id] => C::Event(EventId(id.parse()?)),
                        ["save"] => C::Save,
                        ["remove"] => C::Remove,
                        _ => bail!("Unknown Calendar control"),
                    }),
                },
                folio_html::Capabilities::Files => match args {
                    ["new-files"] => NewFiles,
                    ["rename"] => Preset(RENAME),
                    ["toggle-name", s, i] => ToggleName(EntryId {
                        snapshot: s.parse()?,
                        index: i.parse()?,
                    }),
                    ["review-names"] => ReviewNames,
                    ["apply-names"] => ApplyNames,
                    ["undo-names"] => UndoNames,
                    ["images"] => Preset(IMAGES),
                    ["largest"] => Preset(LARGEST),
                    ["refine"] => Preset(SEARCH),
                    _ => Files(match args {
                        ["back"] => F::Back,
                        ["forward"] => F::Forward,
                        ["parent"] => F::Parent,
                        ["refresh"] => F::Refresh,
                        ["place", n] => F::Place(n.parse()?),
                        ["pin", n] => F::Pin(n.parse()?),
                        ["grid"] => F::SetView(FileView::Grid),
                        ["list"] => F::SetView(FileView::List),
                        ["smaller"] => F::Zoom(false),
                        ["larger"] => F::Zoom(true),
                        ["before"] => F::Before,
                        ["after"] => F::After,
                        ["entry", s, i] => F::Entry(EntryId {
                            snapshot: s.parse()?,
                            index: i.parse()?,
                        }),
                        _ => bail!("Unknown Files control"),
                    }),
                },
            },
        };
        Ok(action)
    }
}

impl Dialog {
    pub(super) fn app_scoped(&self) -> bool {
        !matches!(self, Self::Windows(_) | Self::Quit(_))
    }

    pub fn allows(&self, command: &Action) -> bool {
        use Action::*;
        (matches!(command, Cancel) && !matches!(self, Self::Waiting(_, Job::Apply(_))))
            || match self {
                Self::Windows(_) => matches!(command, WindowPage(_) | ChooseWindow(..) | Tile),
                Self::Quit(review) => !review.waiting() && matches!(command, ConfirmQuit),
                Self::Property { .. } => matches!(command, SaveProperty),
                Self::Search => matches!(command, Filter),
                Self::Ask => matches!(command, Generate | Preset(_) | Inspect),
                Self::PanelReview(_) => matches!(command, ConfirmPanel),
                Self::Waiting(..) => false,
                Self::Proposal(_) => matches!(command, Confirm),
                Self::Draft(..) => matches!(command, Calendar(CalendarAction::Save)),
                Self::Event(_) => matches!(command, Calendar(CalendarAction::Remove)),
                Self::File(..) | Self::Closed => false,
                Self::Names(..) => matches!(command, ApplyNames),
                Self::Review(review) => review.allows(command),
            }
    }
}
