//! Commands from trusted Files templates. Each one formats its own text next
//! to the decoder.
use crate::model::{EntryId, View as FileView};
use anyhow::{Result, bail};
#[derive(Clone, Debug, PartialEq, Eq)]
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
    Search,
    Filter,
    Clear,
    ToggleName(EntryId),
    ReviewNames,
}

impl std::fmt::Display for FilesAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Back => "back",
            Self::Forward => "forward",
            Self::Parent => "parent",
            Self::Refresh => "refresh",
            Self::Place(n) => return write!(f, "place:{n}"),
            Self::Pin(n) => return write!(f, "pin:{n}"),
            Self::SetView(FileView::Grid) => "grid",
            Self::SetView(FileView::List) => "list",
            Self::Zoom(false) => "smaller",
            Self::Zoom(true) => "larger",
            Self::Before => "before",
            Self::After => "after",
            Self::Entry(id) => return write!(f, "entry:{}:{}", id.snapshot, id.index),
            Self::Search => "search",
            Self::Filter => "filter",
            Self::Clear => "clear",
            Self::ToggleName(id) => {
                return write!(f, "toggle-name:{}:{}", id.snapshot, id.index);
            }
            Self::ReviewNames => "review-names",
        })
    }
}

pub fn decode(args: &[&str]) -> Result<FilesAction> {
    use FilesAction as F;
    Ok(match args {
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
        ["search"] => F::Search,
        ["filter"] => F::Filter,
        ["clear"] => F::Clear,
        ["toggle-name", s, i] => F::ToggleName(EntryId {
            snapshot: s.parse()?,
            index: i.parse()?,
        }),
        ["review-names"] => F::ReviewNames,
        _ => bail!("Unknown Files control"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip() {
        use FilesAction as F;
        for action in [
            F::Back,
            F::Forward,
            F::Parent,
            F::Refresh,
            F::Place(1),
            F::Pin(2),
            F::SetView(FileView::Grid),
            F::SetView(FileView::List),
            F::Zoom(false),
            F::Zoom(true),
            F::Before,
            F::After,
            F::Entry(EntryId {
                snapshot: 3,
                index: 4,
            }),
            F::Search,
            F::Filter,
            F::Clear,
            F::ToggleName(EntryId {
                snapshot: 4,
                index: 5,
            }),
            F::ReviewNames,
        ] {
            let text = action.to_string();
            let args = text.split(':').collect::<Vec<_>>();
            assert_eq!(decode(&args).unwrap(), action, "{text}");
        }
    }
}
