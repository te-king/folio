//! Only trusted templates produce these commands. Decode once, check the
//! target's capabilities here, and hand each controller its own action type.
use super::*;
use folio_calendar::View;
use folio_files::model::View as FileView;
use folio_wayland::WindowId as Guest;

#[derive(Debug)]
pub enum Action {
    Inspect,
    ConfirmPanel,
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
    ToggleSource,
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
        let parts = cmd.split(':').collect::<Vec<_>>();
        let guest = |key: &str| windows.id(key).context("Unknown guest");
        let action = match parts.as_slice() {
            ["guest-show", k] => GuestShow(guest(k)?),
            ["guest-focus", k] => GuestFocus(guest(k)?),
            ["guest-zoom", k] => GuestZoom(guest(k)?),
            ["guest-hide", k] => GuestHide(guest(k)?),
            ["show", k] => Show(
                App::from_key(k)
                    .filter(|a| {
                        matches!(a.owner(), Content::Builtin(_))
                            && (a.has_launcher() || windows.lookup(a.owner()).is_some())
                    })
                    .context("Unknown window")?,
            ),
            ["cancel"] => Cancel,
            ["split"] => Tile,
            ["maximize"] => Maximize,
            ["minimize"] => Minimize,
            ["close"] => Close,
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
            ["tool-show"] => ToolShow,
            ["tool-hide"] => ToolHide,
            ["tool-zoom"] => ToolZoom,
            ["tickets"] => Preset(TICKETS),
            ["print-estimate"] => Preset(PRINT),
            ["increase", name] => Adjust((*name).into(), true),
            ["decrease", name] => Adjust((*name).into(), false),
            ["generate"] => Generate,
            ["activate"] => Activate,
            ["toggle-source"] => ToggleSource,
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
    pub fn allows(&self, command: &Action) -> bool {
        use Action::*;
        (matches!(command, Cancel) && !matches!(self, Self::Waiting(_, Job::Apply(_))))
            || match self {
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
                Self::Review(review) => {
                    matches!(command, Accept)
                        || (review.replacement.panel.is_some() && matches!(command, ToggleSource))
                }
            }
    }
}
