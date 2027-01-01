//! Durable window geometry and atomic background writes.
mod storage;
mod writer;
use folio_shell::Placement;
use serde::{Deserialize, Serialize};
pub use storage::Store;
pub use writer::Writer;
pub const MAX_FILES_WINDOWS: u8 = 8;

/// Identifies a window across launches. Arguments, paths and titles never
/// reach the file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Key {
    Files(u8),
    Native {
        program: String,
        /// Launch order among launches of the same program.
        instance: usize,
        /// Creation order among the windows of that launch.
        window: u32,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    #[default]
    Open,
    Minimized,
    /// Remembered for the next time the window opens.
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub window: Key,
    #[serde(default)]
    pub state: State,
    #[serde(default)]
    pub maximized: bool,
    pub placement: Option<Placement>,
}

/// Open windows come first, most recently used at the front.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub floating: bool,
    pub windows: Vec<Entry>,
}
