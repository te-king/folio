//! Only this adapter knows about JSON versions, paths and atomic replacement.
use super::{Key, Snapshot};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const VERSION: u32 = 3;
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize)]
struct Header {
    version: u32,
}

#[derive(Serialize)]
struct Document<'a> {
    version: u32,
    #[serde(flatten)]
    snapshot: &'a Snapshot,
}

fn decode(bytes: &[u8]) -> Result<Snapshot> {
    let version = serde_json::from_slice::<Header>(bytes)?.version;
    ensure!(version == VERSION, "Unsupported layout version {version}");
    let snapshot: Snapshot = serde_json::from_slice(bytes)?;
    let mut keys = HashSet::new();
    for entry in &snapshot.windows {
        if let Key::Files(n) = entry.window {
            ensure!(
                (1..=super::MAX_FILES_WINDOWS).contains(&n),
                "Invalid Files window number"
            );
        }
        ensure!(keys.insert(&entry.window), "Duplicate window in layout");
        if let Some(p) = entry.placement {
            ensure!(p.free.width > 0 && p.free.height > 0, "Invalid window size");
        }
    }
    Ok(snapshot)
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn open(path: PathBuf, writable: bool) -> Result<(Snapshot, Option<Self>)> {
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

    pub fn write(&self, snapshot: &Snapshot) -> Result<()> {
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
