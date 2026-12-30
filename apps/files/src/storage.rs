//! Two read-only providers. All disk access starts at an explicitly supplied
//! directory descriptor. Paths never come from generated HTML.
use anyhow::{Context, Result, ensure};
use rustix::fs::{self, AtFlags, FileType, Mode, OFlags, ResolveFlags};
use std::{
    ffi::OsStr,
    fs::File,
    io::Read,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub enum Source {
    Demo,
    Disk(Arc<File>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Image,
    Text,
    Pdf,
    Other,
}
impl Kind {
    fn for_path(path: &Path) -> Self {
        match path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase()
            .as_str()
        {
            "jpg" | "jpeg" | "png" => Self::Image,
            "md" | "txt" | "rs" | "toml" | "csv" | "json" | "html" | "css" | "log" => Self::Text,
            "pdf" => Self::Pdf,
            _ => Self::Other,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Image => "Image",
            Self::Text => "Text",
            Self::Pdf => "PDF",
            Self::Other => "File",
        }
    }
}

pub fn display(name: &OsStr) -> String {
    name.to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                '�'
            } else {
                c
            }
        })
        .collect()
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub bytes: u64,
    pub modified: i64,
}
impl Entry {
    fn new(path: PathBuf, folder: bool, bytes: u64, modified: i64) -> Self {
        Self {
            name: display(path.file_name().unwrap_or_default()),
            kind: if folder {
                Kind::Folder
            } else {
                Kind::for_path(&path)
            },
            path,
            bytes,
            modified,
        }
    }
    pub fn size(&self) -> String {
        if self.kind == Kind::Folder {
            return "Folder".into();
        }
        let mut size = self.bytes as f64;
        for unit in ["B", "KB", "MB", "GB", "TB"] {
            if size < 1000. || unit == "TB" {
                return if unit == "B" {
                    format!("{size:.0} B")
                } else {
                    format!("{size:.1} {unit}")
                };
            }
            size /= 1000.;
        }
        unreachable!()
    }
    pub fn date(&self) -> String {
        jiff::Timestamp::from_second(self.modified)
            .map(|d| d.strftime("%b %-d, %Y").to_string())
            .unwrap_or_else(|_| "—".into())
    }
}

const BRIEF:&[u8]=b"Spring launch\n\nA quiet visual identity for the new season.\n\nChoose one landscape and one studio image for the cover. Keep room for a short headline.\n\nDeliverables\nWeb gallery, print brief and social crops.";
const DEMO: &[(&str, Option<&[u8]>)] = &[
    ("Documents", None),
    ("Downloads", None),
    ("Studio", None),
    ("Pictures", None),
    ("Archive", None),
    ("Studio/Spring launch", None),
    ("Studio/Spring launch/Assets", None),
    ("Studio/Spring launch/Exports", None),
    ("Studio/Spring launch/Brief.md", Some(BRIEF)),
    (
        "Studio/Spring launch/Schedule.pdf",
        Some(b"Sample schedule"),
    ),
    (
        "Studio/Spring launch/Hills.jpg",
        Some(include_bytes!("../assets/Hills.jpg")),
    ),
    (
        "Studio/Spring launch/Studio.jpg",
        Some(include_bytes!("../assets/Studio.jpg")),
    ),
    (
        "Studio/Spring launch/Fern.jpg",
        Some(include_bytes!("../assets/Fern.jpg")),
    ),
    (
        "Studio/Spring launch/Coast.jpg",
        Some(include_bytes!("../assets/Coast.jpg")),
    ),
    (
        "Studio/Spring launch/Assets/Palette.txt",
        Some(b"Lavender   #BABCF6\nCoral      #FF7466\nInk        #202644"),
    ),
    (
        "Documents/Notes.md",
        Some(b"Review the launch brief with the design team."),
    ),
    (
        "Pictures/Fern.jpg",
        Some(include_bytes!("../assets/Fern.jpg")),
    ),
    (
        "Downloads/Coast.jpg",
        Some(include_bytes!("../assets/Coast.jpg")),
    ),
    ("Archive/Winter.txt", Some(b"Winter collection, archived.")),
];

fn open(root: &File, path: &Path, flags: OFlags) -> Result<File> {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    let fd = fs::openat2(
        root,
        path,
        flags | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )
    .with_context(|| format!("Cannot open {}", display(path.as_os_str())))?;
    Ok(File::from(fd))
}
impl Source {
    pub fn disk(root: &Path) -> Result<Self> {
        let f = File::from(
            fs::open(
                root,
                OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::RDONLY,
                Mode::empty(),
            )
            .context("Cannot open Files root")?,
        );
        ensure!(f.metadata()?.is_dir(), "--root must name a directory");
        Ok(Self::Disk(Arc::new(f)))
    }
    pub fn entries(&self, dir: &Path) -> Result<Vec<Entry>> {
        let Self::Disk(root) = self else {
            return Ok(DEMO
                .iter()
                .enumerate()
                .filter(|(_, (name, _))| Path::new(name).parent() == Some(dir))
                .map(|(i, (name, bytes))| {
                    Entry::new(
                        name.into(),
                        bytes.is_none(),
                        bytes.map_or(0, |b| b.len() as u64),
                        1778673600 - i as i64 * 86400,
                    )
                })
                .collect());
        };
        let fd = open(root, dir, OFlags::RDONLY | OFlags::DIRECTORY)?;
        let mut out = vec![];
        for item in fs::Dir::read_from(&fd)? {
            let item = item?;
            let name = item.file_name();
            if name.to_bytes().starts_with(b".") {
                continue;
            }
            let Ok(st) = fs::statat(&fd, name, AtFlags::SYMLINK_NOFOLLOW) else {
                continue;
            };
            let ty = FileType::from_raw_mode(st.st_mode);
            if !matches!(ty, FileType::Directory | FileType::RegularFile) {
                continue;
            }
            let path = dir.join(OsStr::from_bytes(name.to_bytes()));
            out.push(Entry::new(
                path,
                ty == FileType::Directory,
                st.st_size.max(0) as u64,
                st.st_mtime,
            ));
        }
        out.sort_by_cached_key(|entry| (entry.kind != Kind::Folder, entry.name.to_lowercase()));
        Ok(out)
    }
    pub fn read(&self, path: &Path, max: usize) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        match self {
            Self::Demo => bytes.extend_from_slice(
                DEMO.iter()
                    .find(|(p, _)| path == Path::new(p))
                    .and_then(|(_, b)| *b)
                    .context("Missing demo file")?,
            ),
            Self::Disk(root) => {
                let f = open(root, path, OFlags::RDONLY)?;
                let meta = f.metadata()?;
                ensure!(
                    meta.is_file() && meta.len() <= max as u64,
                    "File not available for preview"
                );
                f.take(max as u64 + 1).read_to_end(&mut bytes)?;
            }
        }
        ensure!(bytes.len() <= max, "File too large for preview");
        Ok(bytes)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_are_confined_and_previews_bounded() -> Result<()> {
        use std::{fs, os::unix::fs::symlink};
        let dir = std::env::temp_dir().join(format!("folio-html-store-{}", std::process::id()));
        fs::create_dir(&dir)?;
        fs::write(dir.join("sample.txt"), b"hello")?;
        symlink("sample.txt", dir.join("link"))?;
        let s = Source::disk(&dir)?;
        assert!(s.entries(Path::new("..")).is_err());
        assert_eq!(s.entries(Path::new(""))?.len(), 1);
        assert!(s.read(Path::new("link"), 10).is_err());
        assert!(s.read(Path::new("sample.txt"), 4).is_err());
        assert_eq!(s.read(Path::new("sample.txt"), 5)?, b"hello");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
