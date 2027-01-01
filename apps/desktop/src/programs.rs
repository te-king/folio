//! Programs installed on this computer, and the list that starts them.
mod entry;
pub use entry::Entry;
use entry::{Locale, installed};
use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

/// A command to start, and how to name its window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// Identifies the program in the layout file.
    pub id: String,
    pub title: String,
    pub argv: Vec<OsString>,
    pub dir: Option<PathBuf>,
}

/// Where to look for programs. Earlier folders win.
pub struct Catalog {
    dirs: Vec<PathBuf>,
    /// Runs another command in a terminal window. Empty if there is none.
    terminal: Vec<String>,
}

/// Wayland terminals that run the rest of their command line.
const TERMINALS: [&[&str]; 5] = [
    &["xdg-terminal-exec"],
    &["foot"],
    &["kitty"],
    &["alacritty", "-e"],
    &["wezterm", "start", "--"],
];

impl Catalog {
    pub fn from_env() -> Self {
        let absolute = |path: &PathBuf| path.is_absolute();
        let home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(absolute)
            .or_else(|| Some(std::env::home_dir()?.join(".local/share")));
        let shared = std::env::var_os("XDG_DATA_DIRS")
            .filter(|dirs| !dirs.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let dirs = home
            .into_iter()
            .chain(std::env::split_paths(&shared).filter(absolute))
            .map(|dir| dir.join("applications"))
            .collect();
        let terminal = TERMINALS.iter().find(|command| installed(command[0]));
        Self {
            dirs,
            terminal: terminal
                .into_iter()
                .flat_map(|command| command.iter().map(|arg| arg.to_string()))
                .collect(),
        }
    }
    #[cfg(test)]
    pub fn in_dirs(dirs: impl Into<Vec<PathBuf>>) -> Self {
        Self {
            dirs: dirs.into(),
            terminal: vec![],
        }
    }

    /// Use this command for programs that need a terminal.
    pub fn set_terminal(&mut self, command: Vec<String>) {
        self.terminal = command;
    }

    /// `id` may include the `.desktop` ending.
    pub fn find(&self, id: &str) -> Option<Program> {
        let id = id.strip_suffix(".desktop").unwrap_or(id);
        let entries = self.read();
        let entry = entries.iter().find(|entry| entry.id == id)?;
        Some(entry.program(&self.terminal))
    }

    /// Read the installed programs, sorted by name.
    pub fn read(&self) -> Vec<Entry> {
        let locale = Locale::from_env();
        let mut seen = HashSet::new();
        let mut entries = vec![];
        for dir in &self.dirs {
            let mut files = vec![];
            collect(dir, "", 0, &mut files);
            for (id, path) in files {
                // An entry hides others with its ID even when it is hidden.
                if !seen.insert(id.clone()) {
                    continue;
                }
                if let Ok(text) = fs::read_to_string(&path)
                    && let Some(entry) = Entry::parse(id, &text, &path, &locale)
                    && !(entry.needs_terminal() && self.terminal.is_empty())
                {
                    entries.push(entry);
                }
            }
        }
        entries.sort_by_cached_key(|e| (e.name.to_lowercase(), e.id.clone()));
        entries
    }
}

/// A file's ID is its path below the folder, with dashes between the parts.
fn collect(dir: &Path, prefix: &str, depth: usize, files: &mut Vec<(String, PathBuf)>) {
    let Ok(listing) = fs::read_dir(dir) else {
        return;
    };
    for item in listing.flatten() {
        let (path, name) = (item.path(), item.file_name());
        let Some(name) = name.to_str() else { continue };
        if let Some(stem) = name.strip_suffix(".desktop") {
            files.push((format!("{prefix}{stem}"), path));
        } else if depth < 4 && path.is_dir() {
            collect(&path, &format!("{prefix}{name}-"), depth + 1, files);
        }
    }
}

/// The open list of programs: what was typed, what matches, what is selected.
pub struct Launcher {
    entries: Vec<Entry>,
    /// Indexes into `entries`, best match first.
    matches: Vec<usize>,
    selected: usize,
}
impl Launcher {
    pub fn open(catalog: &Catalog) -> Self {
        let mut launcher = Self {
            entries: catalog.read(),
            matches: vec![],
            selected: 0,
        };
        launcher.search("");
        launcher
    }
    pub fn search(&mut self, query: &str) {
        let query = query.trim().to_lowercase();
        let mut ranked: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| Some((rank(entry, &query)?, i)))
            .collect();
        ranked.sort();
        self.matches = ranked.into_iter().map(|(_, i)| i).collect();
        self.selected = 0;
    }
    /// Move the selection by one, around the ends.
    pub fn step(&mut self, back: bool) {
        let count = self.matches.len().max(1);
        self.selected = (self.selected + if back { count - 1 } else { 1 }) % count;
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// The matches with the number that starts each one.
    pub fn matches(&self) -> impl Iterator<Item = (usize, &Entry)> {
        self.matches.iter().map(|&i| (i, &self.entries[i]))
    }
    /// The numbered program, or the selected one.
    pub fn program(&self, catalog: &Catalog, index: Option<usize>) -> Option<Program> {
        let index = index.or_else(|| self.matches.get(self.selected).copied())?;
        Some(self.entries.get(index)?.program(&catalog.terminal))
    }
}

/// Lower is better. Every word has to appear somewhere.
fn rank(entry: &Entry, query: &str) -> Option<u8> {
    let name = entry.name.to_lowercase();
    if !query
        .split_whitespace()
        .all(|word| name.contains(word) || entry.words.contains(word))
    {
        return None;
    }
    Some(if name.starts_with(query) {
        0
    } else if name.split_whitespace().any(|w| w.starts_with(query)) {
        1
    } else if name.contains(query) {
        2
    } else {
        3
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, file: &str, name: &str, extra: &str) {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=run {name}\n");
        fs::write(path, text + extra).unwrap();
    }
    fn names(launcher: &Launcher) -> Vec<&str> {
        launcher.matches().map(|(_, e)| e.name.as_str()).collect()
    }

    #[test]
    fn earlier_folders_replace_and_hide_later_entries() {
        let temp = tempfile::tempdir().unwrap();
        let (home, shared) = (temp.path().join("home"), temp.path().join("shared"));
        write(&shared, "a.desktop", "Zebra", "");
        write(&shared, "kde/b.desktop", "Apple", "");
        write(&shared, "c.desktop", "Gone", "");
        write(&shared, "d.desktop", "Shell", "Terminal=true\n");
        write(&shared, "notes.txt", "Notes", "");
        write(&home, "a.desktop", "Yak", "");
        write(&home, "c.desktop", "Gone", "Hidden=true\n");
        let mut catalog = Catalog::in_dirs([home, shared, temp.path().join("missing")]);
        let found = catalog.read();
        let ids: Vec<_> = found.iter().map(|e| (&*e.id, &*e.name)).collect();
        assert_eq!(ids, [("kde-b", "Apple"), ("a", "Yak")]);
        assert!(catalog.find("d").is_none());
        catalog.set_terminal(vec!["term".into()]);
        assert_eq!(catalog.find("kde-b.desktop").unwrap().title, "Apple");
        let launcher = Launcher::open(&catalog);
        assert_eq!(names(&launcher), ["Apple", "Shell", "Yak"]);
        let shell = launcher.program(&catalog, Some(1)).unwrap();
        assert_eq!(shell.argv, ["term", "run", "Shell"]);
    }

    #[test]
    fn search_prefers_names_and_keeps_a_valid_selection() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        write(dir, "1.desktop", "Advanced Text Editor", "");
        write(dir, "2.desktop", "Context", "");
        write(dir, "3.desktop", "Notepad", "Keywords=text;\n");
        write(dir, "4.desktop", "Text", "");
        write(dir, "5.desktop", "Paint", "");
        let catalog = Catalog::in_dirs([dir.to_owned()]);
        let mut launcher = Launcher::open(&catalog);
        launcher.step(true);
        assert_eq!(launcher.selected(), 4);
        launcher.search(" TEXT ");
        assert_eq!(
            names(&launcher),
            ["Text", "Advanced Text Editor", "Context", "Notepad"]
        );
        launcher.step(false);
        let program = launcher.program(&catalog, None).unwrap();
        assert_eq!(program.title, "Advanced Text Editor");
        launcher.search("text editor");
        assert_eq!(names(&launcher), ["Advanced Text Editor"]);
        launcher.search("nothing");
        launcher.step(false);
        assert!(launcher.program(&catalog, None).is_none());
        assert!(launcher.program(&catalog, Some(99)).is_none());
    }
}
