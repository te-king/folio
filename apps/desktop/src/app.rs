//! The owner of a window, panel or dialog. Files and native programs go
//! through the same commands and differ only in what is listed here.
use crate::windows::Content;
use crate::windows::store::MAX_FILES_WINDOWS;
use folio_wayland::WindowId;

/// Shell window IDs change on every open. This identity does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum App {
    Files(u8),
    Guest(WindowId),
    /// The desktop itself, when no window is selected. It has no window and no
    /// panel, but it can own a dialog.
    Desktop,
}

impl App {
    /// The Files window in the dock.
    pub const FILES: Self = Self::Files(1);

    /// The window that shows the app itself.
    pub fn owner(self) -> Content {
        Content::Window(self)
    }
    pub fn guest(self) -> Option<WindowId> {
        match self {
            Self::Guest(id) => Some(id),
            _ => None,
        }
    }
    pub fn key(self) -> String {
        match self {
            Self::FILES => "files".into(),
            Self::Files(n) => format!("files-{n}"),
            Self::Guest(id) => format!("guest-{id}"),
            Self::Desktop => "desktop".into(),
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        let app = match key.split_once('-') {
            None if key == "files" => Self::FILES,
            None if key == "desktop" => Self::Desktop,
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
        for app in [App::FILES, App::Files(8), App::Guest(guest), App::Desktop] {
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
