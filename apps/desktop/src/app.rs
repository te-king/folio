//! The owner of a window, panel or dialog. Files, native programs and local
//! tools go through the same commands and differ only in what is listed here.
use crate::windows::Content;
use crate::windows::store::MAX_FILES_WINDOWS;
use folio_html::Capabilities;
use folio_wayland::WindowId;

/// Shell window IDs change on every open. This identity does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum App {
    Files(u8),
    Guest(WindowId),
    /// A calculator panel without an owner. It has no window of its own.
    Local,
}

/// A panel that ships with Folio.
#[derive(Debug, PartialEq, Eq)]
pub struct Preset {
    pub command: &'static str,
    pub label: &'static str,
    pub source: &'static str,
}
const fn preset(command: &'static str, label: &'static str, source: &'static str) -> Preset {
    Preset {
        command,
        label,
        source,
    }
}
pub const IMAGES: &str = include_str!("../../../examples/images.html");
pub const LARGEST: &str = include_str!("../../../examples/largest.html");
pub const SEARCH: &str = include_str!("../../../examples/search.html");
pub const RENAME: &str = include_str!("../../../examples/rename.html");
pub const TICKETS: &str = include_str!("../../../examples/tickets.html");
pub const PRINT: &str = include_str!("../../../examples/print.html");
static FILES_PRESETS: [Preset; 5] = [
    preset("images", "Images", IMAGES),
    preset("largest", "Largest files", LARGEST),
    preset("refine", "Quick search", SEARCH),
    preset("rename", "Number photos", RENAME),
    preset("tickets", "Ticket forecast", TICKETS),
];
static LOCAL_PRESETS: [Preset; 2] = [
    preset("tickets", "Ticket forecast", TICKETS),
    preset("print-estimate", "Print estimate", PRINT),
];

impl App {
    /// The Files window in the dock.
    pub const FILES: Self = Self::Files(1);

    /// The window that shows the app itself.
    pub fn owner(self) -> Content {
        match self {
            Self::Local => Content::Tool(self),
            _ => Content::Window(self),
        }
    }
    /// What a panel for this app may read and do.
    pub fn capabilities(self) -> Capabilities {
        match self {
            Self::Files(_) => Capabilities::Files,
            Self::Guest(_) | Self::Local => Capabilities::Local,
        }
    }
    pub fn presets(self) -> &'static [Preset] {
        match self {
            Self::Files(_) => &FILES_PRESETS,
            Self::Guest(_) | Self::Local => &LOCAL_PRESETS,
        }
    }
    pub fn key(self) -> String {
        match self {
            Self::FILES => "files".into(),
            Self::Files(n) => format!("files-{n}"),
            Self::Guest(id) => format!("guest-{id}"),
            Self::Local => "local".into(),
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        let app = match key.split_once('-') {
            None if key == "files" => Self::FILES,
            None if key == "local" => Self::Local,
            Some(("files", n)) => Self::Files(
                n.parse()
                    .ok()
                    .filter(|n| (1..=MAX_FILES_WINDOWS).contains(n))?,
            ),
            Some(("guest", id)) => {
                let (client, number) = id.split_once('-')?;
                Self::Guest(WindowId {
                    client: client.parse().ok()?,
                    number: number.parse().ok()?,
                })
            }
            _ => return None,
        };
        // One spelling per app.
        (app.key() == key).then_some(app)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_one_spelling() {
        let guest = WindowId {
            client: 2,
            number: 1,
        };
        for app in [App::FILES, App::Files(8), App::Guest(guest), App::Local] {
            assert_eq!(App::from_key(&app.key()), Some(app));
        }
        for key in [
            "",
            "files-0",
            "files-1",
            "files-02",
            "files-9",
            "guest",
            "guest-1",
            "guest-1-02",
            "other",
        ] {
            assert_eq!(App::from_key(key), None, "{key}");
        }
    }
}
