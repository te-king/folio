//! Versioned workspace state. Layout files describe already launched windows.
//! They contain no commands, arguments, document paths or client-supplied titles.
use super::{Area, Placement, Window, Workspace};
use crate::{App, Mode};
use anyhow::{Context, Result, ensure};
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
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Layout {
    version: u32,
    expanded: bool,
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

    fn key(&self, window: Window) -> Identity {
        match window {
            Window::Builtin(App::Calendar) => Identity::Calendar,
            Window::Builtin(App::Files) => Identity::Files,
            Window::Native(id) => {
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

    fn find(&self, window: Window) -> Option<(usize, &Entry)> {
        let key = self.key(window);
        self.initial
            .windows
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.window == key)
    }

    pub fn restore(&self, ws: &mut Workspace, area: Area) {
        if !ws.recent().any(|w| self.find(w).is_some()) {
            return;
        }
        // A dock action may have opened the second built-in after startup.
        for window in [Window::Builtin(App::Calendar), Window::Builtin(App::Files)] {
            if self.find(window).is_some() && !ws.recent().any(|w| w == window) {
                ws.register(window);
                ws.visible.push(window);
            }
        }
        if let Some(count) = self.initial.floating_from {
            ws.float(area, Vec::new());
            ws.floating.as_mut().unwrap().original_count = count;
        }
        for frame in &mut ws.recent {
            if let Some((_, entry)) = self.find(frame.window) {
                frame.placement = entry.placement;
            }
        }
        ws.recent
            .sort_by_key(|f| self.find(f.window).map_or(usize::MAX, |(i, _)| i));
        ws.visible
            .retain(|w| self.find(*w).is_none_or(|(_, entry)| entry.slot.is_some()));
        ws.visible.sort_by_key(|w| {
            self.find(*w)
                .and_then(|(_, e)| e.slot)
                .unwrap_or(usize::MAX)
        });
        ws.active = ws
            .recent
            .iter()
            .map(|f| f.window)
            .find(|w| ws.visible.contains(w));
        ws.expanded = self.initial.expanded
            && ws
                .active
                .is_some_and(|w| self.find(w).is_some_and(|(i, _)| i == 0));
    }

    /// Additional toplevels are announced after the initial launch handshake.
    /// Only the arriving frame is restored, leaving any new user edits alone.
    pub fn restore_arrival(&self, ws: &mut Workspace, window: Window) -> bool {
        let Some((rank, entry)) = self.find(window) else {
            return false;
        };
        if ws.floating.is_some()
            && let Some(p) = entry.placement
        {
            ws.position(window, p);
        }
        if let Some(index) = entry.slot {
            ws.visible.retain(|w| *w != window);
            ws.visible.insert(index.min(ws.visible.len()), window);
            if rank == 0 {
                ws.activate(window);
                ws.expanded = self.initial.expanded;
            }
        } else {
            ws.hide(window);
        }
        true
    }

    pub fn save(&mut self, ws: &Workspace) -> Result<()> {
        if !self.writable {
            return Ok(());
        }
        let next = Layout {
            version: VERSION,
            expanded: ws.expanded,
            floating_from: ws.floating.as_ref().map(|layout| layout.original_count),
            windows: ws
                .recent
                .iter()
                .map(|f| Entry {
                    window: self.key(f.window),
                    slot: ws.visible.iter().position(|&w| w == f.window),
                    placement: f.placement,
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
    use crate::windows::{Rect, geometry::Snap};
    use folio_wayland::WindowId;

    fn workspace(n: usize) -> Workspace {
        let mut ws = Workspace::new(Mode::Calendar, App::Calendar);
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
        ws.float(area, Vec::new());
        let hidden = Window::Native(WindowId::first(2));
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
        ws.position(Window::Native(WindowId::first(0)), Placement::new(rect));
        ws.position(Window::Native(sibling), placement);
        ws.toggle_zoom(Window::Native(sibling));
        file.save(&ws)?;
        let text = fs::read_to_string(&path)?;
        for private in ["Report", "private", "document", "/home/"] {
            assert!(!text.contains(private));
        }
        let mut file = LayoutFile::open(path, &[b, a, a], true, false)?;
        let mut next = workspace(3);
        file.restore(&mut next, area);
        assert!(next.minimized(hidden));
        assert_eq!(
            next.saved(Window::Native(WindowId::first(1))),
            Some(Placement::new(rect))
        );
        assert!(!next.expanded);
        file.save(&next)?;
        let late = WindowId {
            client: 1,
            number: 1,
        };
        next.open(late, "Another title".into(), false);
        assert!(file.restore_arrival(&mut next, Window::Native(late)));
        assert_eq!(next.saved(Window::Native(late)), Some(placement));
        assert_eq!(next.guest(), Some(late));
        assert!(next.expanded);
        Ok(())
    }

    #[test]
    fn builtins_opened_from_the_dock_and_tile_reset_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.json");
        let area = Area::new(1400, 840);
        let mut file = LayoutFile::open(path.clone(), &[], true, false)?;
        let mut ws = Workspace::new(Mode::Files, App::Files);
        ws.float(area, vec![]);
        ws.show(Window::Builtin(App::Calendar));
        ws.hide(Window::Builtin(App::Files));
        file.save(&ws)?;
        let mut file = LayoutFile::open(path.clone(), &[], true, false)?;
        let mut next = Workspace::new(Mode::Files, App::Files);
        file.restore(&mut next, Area::new(390, 844));
        next.set_area(area);
        assert_eq!(next.shown(), [Window::Builtin(App::Calendar)]);
        assert_eq!(
            next.saved(Window::Builtin(App::Files)),
            ws.saved(Window::Builtin(App::Files))
        );
        next.tile(App::Calendar);
        file.save(&next)?;
        let file = LayoutFile::open(path, &[], false, false)?;
        let mut restored = Workspace::new(Mode::Files, App::Files);
        file.restore(&mut restored, area);
        assert_eq!(next.shown(), restored.shown());
        assert!(!restored.floating());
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
        file.save(&Workspace::new(Mode::Calendar, App::Calendar))?;
        assert_eq!(fs::read_to_string(path)?, empty);
        Ok(())
    }
}
