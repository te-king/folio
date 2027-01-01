use crate::{EventId, View};
use anyhow::{Result, bail};
use folio_app::{AppId, Descriptor, Preset};
pub const FOCUS: &str = include_str!("../../../examples/focus.html");
pub const AGENDA: &str = include_str!("../../../examples/agenda.html");
pub const ID: AppId = AppId("calendar");
pub const FOCUS_PRESET: Preset = Preset {
    command: "focus",
    label: "Focus time",
    source: FOCUS,
};
pub static DESCRIPTOR: Descriptor = Descriptor {
    id: ID,
    title: "Calendar",
    icon: "calendar",
    slots: 1,
    presets: &[
        FOCUS_PRESET,
        Preset {
            command: "agenda",
            label: "Agenda",
            source: AGENDA,
        },
    ],
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalendarAction {
    SetView(View),
    Previous,
    Next,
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

impl std::fmt::Display for CalendarAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::SetView(View::Day) => "day",
            Self::SetView(View::Week) => "week",
            Self::SetView(View::Month) => "month",
            Self::Previous => "prev",
            Self::Next => "next",
            Self::Today => "today",
            Self::Group(n) => return write!(f, "group:{n}"),
            Self::Date(n) => return write!(f, "date:{n}"),
            Self::New(None) => "new",
            Self::New(Some((day, hour))) => return write!(f, "new:{day}:{hour}"),
            Self::Review => "review",
            Self::Gap(key) => return write!(f, "gap:{key}"),
            Self::Event(id) => return write!(f, "event:{}", id.0),
            Self::Save => "save",
            Self::Remove => "remove",
        })
    }
}

pub fn decode(args: &[&str]) -> Result<CalendarAction> {
    use CalendarAction as C;
    Ok(match args {
        ["day"] => C::SetView(View::Day),
        ["week"] => C::SetView(View::Week),
        ["month"] => C::SetView(View::Month),
        ["prev"] => C::Previous,
        ["next"] => C::Next,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip() {
        use CalendarAction as C;
        for action in [
            C::SetView(View::Day),
            C::SetView(View::Week),
            C::SetView(View::Month),
            C::Previous,
            C::Next,
            C::Today,
            C::Group(1),
            C::Date(2),
            C::New(None),
            C::New(Some((3, 14))),
            C::Review,
            C::Gap(u64::MAX),
            C::Event(EventId(5)),
            C::Save,
            C::Remove,
        ] {
            let text = action.to_string();
            let args = text.split(':').collect::<Vec<_>>();
            assert_eq!(decode(&args).unwrap(), action, "{text}");
        }
    }
}
