//! Only this adapter knows about JSON versions, paths and atomic replacement.
use super::{Entry, Key, Layout, Mode, Snapshot};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const VERSION: u32 = 2;
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize)]
struct Header {
    version: u32,
}

#[derive(Deserialize)]
struct Legacy {
    expanded: bool,
    #[serde(default)]
    solo: bool,
    floating_from: Option<usize>,
    windows: Vec<Entry>,
}

#[derive(Serialize)]
struct Document<'a> {
    version: u32,
    #[serde(flatten)]
    snapshot: &'a Snapshot,
}

fn decode(bytes: &[u8]) -> Result<Snapshot> {
    let version = serde_json::from_slice::<Header>(bytes)?.version;
    let mut snapshot: Snapshot = match version {
        VERSION => serde_json::from_slice(bytes)?,
        1 => {
            let mut old: Legacy = serde_json::from_slice(bytes)?;
            let floating = old.floating_from.is_some();
            ensure!(
                old.windows
                    .iter()
                    .all(|w| w.placement.is_some() == floating),
                "Incomplete floating layout"
            );
            if old.expanded
                && let Some(first) = old.windows.first_mut()
            {
                first.maximized = true;
            }
            let layout = if floating {
                Layout::Floating
            } else if old.solo {
                Layout::Solo
            } else {
                Layout::Tiled
            };
            Snapshot {
                layout,
                windows: old.windows,
                closed: vec![],
            }
        }
        _ => anyhow::bail!("Unsupported layout version {version}"),
    };
    let mut keys = HashSet::new();
    let mut slots = HashSet::new();
    for key in &snapshot.closed {
        ensure!(
            matches!(key, Key::Calendar | Key::Files) && keys.insert(key),
            "Invalid closed built-in"
        );
    }
    for entry in &snapshot.windows {
        if let Key::FilesWindow(n) = entry.window {
            ensure!(
                (2..=crate::MAX_FILES_WINDOWS).contains(&n),
                "Invalid Files window slot"
            );
        }
        ensure!(keys.insert(&entry.window), "Duplicate window in layout");
        if let Some(slot) = entry.slot {
            ensure!(slots.insert(slot), "Duplicate visible slot in layout");
        }
        if let Some(p) = entry.placement {
            ensure!(
                snapshot.layout == Layout::Floating,
                "Unexpected floating placement"
            );
            ensure!(p.free.width > 0 && p.free.height > 0, "Invalid window size");
        }
    }
    // Old profiles may contain gaps. The order, never the numeric magnitude,
    // determines where a later window should go.
    let mut visible: Vec<_> = snapshot
        .windows
        .iter_mut()
        .filter_map(|e| e.slot.as_mut())
        .collect();
    visible.sort_unstable();
    for (i, slot) in visible.into_iter().enumerate() {
        *slot = i;
    }
    Ok(snapshot)
}

pub(super) struct Store {
    path: PathBuf,
}

impl Store {
    pub(super) fn default_path(mode: Mode, embedded: bool, include_app: bool) -> Option<PathBuf> {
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

    pub(super) fn open(path: PathBuf, writable: bool) -> Result<(Snapshot, Option<Self>)> {
        let snapshot = match File::open(&path) {
            Ok(file) => {
                let mut buf = Vec::new();
                file.take(MAX_BYTES + 1).read_to_end(&mut buf)?;
                ensure!(buf.len() <= MAX_BYTES as usize, "Layout file is too large");
                decode(&buf).with_context(|| format!("Cannot load {}", path.display()))?
            }
            Err(e) if writable && e.kind() == ErrorKind::NotFound => Snapshot::default(),
            Err(e) => return Err(e).with_context(|| format!("Cannot load {}", path.display())),
        };
        Ok((snapshot, writable.then_some(Self { path })))
    }

    pub(super) fn write(&self, snapshot: &Snapshot) -> Result<()> {
        self.replace(snapshot)
            .with_context(|| format!("Cannot save {}", self.path.display()))
    }

    fn replace(&self, snapshot: &Snapshot) -> Result<()> {
        let dir = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let data = serde_json::to_vec_pretty(&Document {
            version: VERSION,
            snapshot,
        })?;
        ensure!(
            data.len() < MAX_BYTES as usize,
            "Layout exceeds storage limit"
        );
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(&data)?;
        tmp.write_all(b"\n")?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.path)?;
        File::open(dir)?.sync_all()?;
        Ok(())
    }
}
