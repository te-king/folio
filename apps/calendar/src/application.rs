use crate::{EventId, View};
use anyhow::{Result, bail};
use folio_app::{AppId, Descriptor, Preset};
pub const FOCUS: &str = include_str!("../../../examples/focus.html");
pub const AGENDA: &str = include_str!("../../../examples/agenda.html");
pub const ID: AppId = AppId("calendar");
pub static DESCRIPTOR: Descriptor = Descriptor {
    id: ID,
    title: "Calendar",
    icon: "calendar",
    slots: 1,
    presets: &[
        Preset {
            command: "focus",
            label: "Focus time",
            source: FOCUS,
        },
        Preset {
            command: "agenda",
            label: "Agenda",
            source: AGENDA,
        },
    ],
};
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

pub fn decode(args: &[&str]) -> Result<CalendarAction> {
    use CalendarAction as C;
    Ok(match args {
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
    })
}
