//! Durable workspace format, migration and atomic background writes.
mod storage;
mod writer;
use folio_shell::Placement;
use serde::{Deserialize, Serialize};
pub use storage::Store;
pub use writer::Writer;
pub const MAX_FILES_WINDOWS: u8 = 8;
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Instance {
    Slot(usize),
    Label(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Key {
    Calendar,
    Files,
    FilesWindow(u8),
    Native {
        program: String,
        instance: Instance,
        toplevel: u32,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    #[default]
    Tiled,
    Solo,
    Floating,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub window: Key,
    // The array follows focus order. A null tile slot means minimized.
    pub slot: Option<usize>,
    pub placement: Option<Placement>,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub layout: Layout,
    pub windows: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed: Vec<Key>,
}
