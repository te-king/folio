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
