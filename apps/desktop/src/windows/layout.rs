//! Versioned workspace state. Layout files describe already launched windows.
//! They contain no commands, arguments, document paths or client-supplied titles.
use super::{Area, Content, Placement, WindowBindings};
use crate::{App, Mode};
use anyhow::{Context, Result, ensure};
use folio_shell::Saved;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    ffi::OsString,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const VERSION: u32 = 1;
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Identity {
    Calendar,
    Files,
    Native {
        program: String,
        instance: usize,
        toplevel: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    window: Identity,
    // Document order is independent of focus order. Null means minimized.
    slot: Option<usize>,
    placement: Option<Placement>,
    #[serde(default)]
    maximized: bool,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Layout {
    version: u32,
    expanded: bool,
    #[serde(default)]
    solo: bool,
    floating_from: Option<usize>,
    windows: Vec<Entry>,
}

impl Layout {
    fn read(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let mut buf = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut buf)?;
        ensure!(buf.len() <= MAX_BYTES as usize, "Layout file is too large");
        let layout: Self = serde_json::from_slice(&buf)?;
        ensure!(
            layout.version == VERSION,
            "Unsupported layout version {}",
            layout.version
        );
        let mut keys = HashSet::new();
        let mut slots = HashSet::new();
        for entry in &layout.windows {
            ensure!(keys.insert(&entry.window), "Duplicate window in layout");
            if let Some(slot) = entry.slot {
                ensure!(slots.insert(slot), "Duplicate visible slot in layout");
            }
            ensure!(
                entry.placement.is_some() == layout.floating_from.is_some(),
                "Incomplete floating layout"
            );
            if let Some(p) = entry.placement {
                ensure!(p.free.width > 0 && p.free.height > 0, "Invalid window size");
            }
        }
        Ok(layout)
    }

    fn write(&self, path: &Path) -> Result<()> {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut tmp, &self)?;
        tmp.write_all(b"\n")?;
        ensure!(
            tmp.as_file().metadata()?.len() <= MAX_BYTES,
            "Layout exceeds storage limit"
        );
        tmp.persist(path)?;
        Ok(())
    }
}

pub struct LayoutFile {
    path: PathBuf,
    programs: Vec<String>,
    initial: Layout,
    last: Option<Layout>,
    writable: bool,
}

impl LayoutFile {
    pub fn default_path(mode: Mode, embedded: bool, include_app: bool) -> Option<PathBuf> {
        let state_dir = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .map(|p| p.join(".local/state"))
            })?;
        let profile = match (embedded, include_app, mode) {
            (true, false, _) => "clients",
            (_, _, Mode::Calendar) => "calendar",
            (_, _, Mode::Files) => "files",
            (_, _, Mode::Both) => "desktop",
        };
        let suffix = if embedded && include_app {
            "-clients"
        } else {
            ""
        };
        Some(
            state_dir
                .join("folio")
                .join(format!("{profile}{suffix}.json")),
        )
    }

    pub fn open(
        path: PathBuf,
        clients: &[&[OsString]],
        writable: bool,
        fresh: bool,
    ) -> Result<Self> {
        let programs = clients
            .iter()
            .map(|args| {
                Path::new(&args[0])
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        let last = match Layout::read(&path) {
            Ok(layout) => layout,
            Err(e)
                if writable
                    && e.downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == ErrorKind::NotFound) =>
            {
                Layout::default()
            }
            Err(e) => return Err(e).with_context(|| format!("Cannot load {}", path.display())),
        };
        let last = if fresh { Layout::default() } else { last };
        Ok(Self {
            path,
            programs,
            initial: last,
            last: None,
            writable,
        })
    }

    fn key(&self, window: Content) -> Identity {
        match window {
            Content::Builtin(App::Calendar) => Identity::Calendar,
            Content::Builtin(App::Files) => Identity::Files,
            Content::Native(id) => {
                let program = &self.programs[id.client];
                let instance = self.programs[..id.client]
                    .iter()
                    .filter(|p| *p == program)
                    .count();
                Identity::Native {
                    program: program.clone(),
                    instance,
                    toplevel: id.number,
                }
            }
        }
    }

    fn find(&self, window: Content) -> Option<(usize, &Entry)> {
        let key = self.key(window);
        self.initial
            .windows
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.window == key)
    }

    fn saved(&self, ws: &WindowBindings, window: Content) -> Option<Saved> {
        let (rank, entry) = self.find(window)?;
        Some(Saved {
            id: ws.lookup(window)?,
            rank,
            slot: entry.slot,
            placement: entry.placement,
            // Version one originally stored only the active window's mode.
            maximized: entry.maximized || (rank == 0 && self.initial.expanded),
        })
    }

    pub fn restore(&self, ws: &mut WindowBindings, area: Area) {
        ws.shell.resize(area);
        if !ws.recent().any(|w| self.find(w).is_some()) {
            return;
        }
        for window in [
            Content::Builtin(App::Calendar),
            Content::Builtin(App::Files),
        ] {
            if self.find(window).is_some() {
                ws.register(window);
            }
        }
        let saved: Vec<_> = ws.recent().filter_map(|w| self.saved(ws, w)).collect();
        ws.shell.restore(
            &saved,
            self.initial.floating_from.is_some(),
            self.initial.solo,
        );
    }

    pub fn restore_arrival(&self, ws: &mut WindowBindings, window: Content) -> bool {
        let Some(saved) = self.saved(ws, window) else {
            return false;
        };
        ws.shell.restore_arrival(saved);
        true
    }

    pub fn save(&mut self, ws: &WindowBindings) -> Result<()> {
        if !self.writable {
            return Ok(());
        }
        let next = Layout {
            version: VERSION,
            expanded: ws.expanded(),
            solo: ws.shell.solo(),
            floating_from: ws.shell.floating().then(|| ws.shell.recent().count()),
            windows: ws
                .shell
                .saved()
                .map(|s| Entry {
                    window: self.key(ws.content(s.id)),
                    slot: s.slot,
                    placement: s.placement,
                    maximized: s.maximized,
                })
                .collect(),
        };
        if self.last.as_ref().unwrap_or(&self.initial) != &next {
            next.write(&self.path)
                .with_context(|| format!("Cannot save {}", self.path.display()))?;
            self.last = Some(next);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_shell::{Rect, Snap};
    use folio_wayland::WindowId;

    fn workspace(n: usize) -> WindowBindings {
        let mut ws = WindowBindings::new(Mode::Calendar, App::Calendar);
        ws.launch((0..n).map(|_| "Private document".into()), false);
        ws
    }

    #[test]
    fn same_program_instances_reordered_launches_and_late_siblings() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("profile/layout.json");
        let a: &[OsString] = &["/private/editor".into(), "/home/demo/Report.txt".into()];
        let b: &[OsString] = &["terminal".into(), "--private".into()];
        let area = Area::new(1500, 900);
        let mut file = LayoutFile::open(path.clone(), &[a, b, a], true, false)?;
        let mut ws = workspace(3);
        let sibling = WindowId {
            client: 0,
            number: 1,
        };
        ws.open(sibling, "Second document".into(), true);
        ws.shell.resize(area);
        ws.shell.float(&[]);
        let hidden = Content::Native(WindowId::first(2));
        ws.hide(hidden);
        let rect = Rect {
            x: 42,
            y: 25,
            width: 690,
            height: 540,
        };
        let placement = Placement {
            free: rect,
            snap: Some(Snap::Right),
        };
        ws.shell.position(
            ws.lookup(Content::Native(WindowId::first(0))).unwrap(),
            Placement::new(rect),
        );
        ws.shell
            .position(ws.lookup(Content::Native(sibling)).unwrap(), placement);
        ws.toggle_zoom(Content::Native(sibling));
        file.save(&ws)?;
        let text = fs::read_to_string(&path)?;
        for private in ["Report", "private", "document", "/home/"] {
            assert!(!text.contains(private));
        }
        let mut file = LayoutFile::open(path, &[b, a, a], true, false)?;
        let mut next = workspace(3);
        file.restore(&mut next, area);
        assert!(next.shell.minimized(next.lookup(hidden).unwrap()));
        assert_eq!(
            next.shell
                .placement(next.lookup(Content::Native(WindowId::first(1))).unwrap()),
            Some(Placement::new(rect))
        );
        assert!(!next.expanded());
        file.save(&next)?;
        let late = WindowId {
            client: 1,
            number: 1,
        };
        next.open(late, "Another title".into(), false);
        assert!(file.restore_arrival(&mut next, Content::Native(late)));
        assert_eq!(
            next.shell
                .placement(next.lookup(Content::Native(late)).unwrap()),
            Some(placement)
        );
        assert_eq!(next.guest(), Some(late));
        assert!(next.expanded());
        Ok(())
    }

    #[test]
    fn builtins_opened_from_the_dock_and_tile_reset_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.json");
        let area = Area::new(1400, 840);
        let mut file = LayoutFile::open(path.clone(), &[], true, false)?;
        let mut ws = WindowBindings::new(Mode::Files, App::Files);
        ws.shell.resize(area);
        ws.shell.float(&[]);
        ws.show(Content::Builtin(App::Calendar));
        ws.hide(Content::Builtin(App::Files));
        file.save(&ws)?;
        let mut file = LayoutFile::open(path.clone(), &[], true, false)?;
        let mut next = WindowBindings::new(Mode::Files, App::Files);
        file.restore(&mut next, Area::new(390, 844));
        next.shell.resize(area);
        assert_eq!(next.shown(), [Content::Builtin(App::Calendar)]);
        assert_eq!(
            next.shell
                .placement(next.lookup(Content::Builtin(App::Files)).unwrap()),
            ws.shell
                .placement(ws.lookup(Content::Builtin(App::Files)).unwrap())
        );
        next.tile(App::Calendar);
        file.save(&next)?;
        let file = LayoutFile::open(path, &[], false, false)?;
        let mut restored = WindowBindings::new(Mode::Files, App::Files);
        file.restore(&mut restored, area);
        assert_eq!(next.shown(), restored.shown());
        assert!(!restored.shell.floating());
        Ok(())
    }

    #[test]
    fn legacy_zoom_and_inactive_maximize_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("legacy.json");
        fs::write(
            &path,
            r#"{"version":1,"expanded":true,"windows":[{"window":"calendar","slot":0},{"window":"files","slot":1}]}"#,
        )?;
        let mut store = LayoutFile::open(path.clone(), &[], true, false)?;
        let area = Area::new(1600, 880);
        let mut ws = WindowBindings::new(Mode::Both, App::Calendar);
        store.restore(&mut ws, area);
        assert!(ws.expanded());
        ws.show(Content::Builtin(App::Files));
        assert!(!ws.expanded());
        store.save(&ws)?;
        let mut next = WindowBindings::new(Mode::Both, App::Calendar);
        LayoutFile::open(path, &[], false, false)?.restore(&mut next, area);
        assert_eq!(next.shown(), [Content::Builtin(App::Files)]);
        let calendar = next.lookup(Content::Builtin(App::Calendar)).unwrap();
        assert!(!next.shell.minimized(calendar));
        assert!(next.shell.maximized(calendar));
        next.shell.activate(calendar);
        assert!(next.expanded());
        Ok(())
    }

    #[test]
    fn invalid_files_are_never_overwritten_and_exports_are_read_only() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.json");
        for text in [
            "broken",
            r#"{"version":100,"windows":[],"expanded":false}"#,
            r#"{"version":1,"expanded":false,"windows":[{"window":"files"},{"window":"files"}]}"#,
        ] {
            fs::write(&path, text)?;
            assert!(LayoutFile::open(path.clone(), &[], true, false).is_err());
            assert_eq!(fs::read_to_string(&path)?, text);
        }
        let empty = r#"{"version":1,"windows":[],"expanded":false}"#;
        fs::write(&path, empty)?;
        let mut file = LayoutFile::open(path.clone(), &[], false, false)?;
        file.save(&WindowBindings::new(Mode::Calendar, App::Calendar))?;
        assert_eq!(fs::read_to_string(path)?, empty);
        Ok(())
    }
}
