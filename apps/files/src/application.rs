use crate::model::{EntryId, View as FileView};
use anyhow::{Result, bail};
use folio_app::{AppId, Descriptor, Preset};
pub const IMAGES: &str = include_str!("../../../examples/images.html");
pub const LARGEST: &str = include_str!("../../../examples/largest.html");
pub const SEARCH: &str = include_str!("../../../examples/search.html");
pub const RENAME: &str = include_str!("../../../examples/rename.html");
pub const ID: AppId = AppId("files");
pub static DESCRIPTOR: Descriptor = Descriptor {
    id: ID,
    title: "Files",
    icon: "files",
    slots: 8,
    presets: &[
        Preset {
            command: "images",
            label: "Images",
            source: IMAGES,
        },
        Preset {
            command: "largest",
            label: "Largest files",
            source: LARGEST,
        },
        Preset {
            command: "refine",
            label: "Quick search",
            source: SEARCH,
        },
        Preset {
            command: "rename",
            label: "Number photos",
            source: RENAME,
        },
    ],
};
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
        ] {
            let text = action.to_string();
            let args = text.split(':').collect::<Vec<_>>();
            assert_eq!(decode(&args).unwrap(), action, "{text}");
        }
    }
}
