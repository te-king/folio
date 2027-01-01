//! Preview sequential names for the images in a listing. Files is read-only,
//! so nothing here changes a file.
use crate::model::{Browser, EntryId, Feed, Location, MAX_ROWS};
use anyhow::{Context, Result, ensure};

#[derive(Debug, PartialEq, Eq)]
pub struct ProposedName {
    pub id: EntryId,
    pub from: String,
    pub to: Option<String>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct RenamePlan {
    rows: Vec<ProposedName>,
    total: usize,
}
impl RenamePlan {
    pub fn rows(&self) -> &[ProposedName] {
        &self.rows
    }
    pub fn total(&self) -> usize {
        self.total
    }
    pub fn changes(&self) -> usize {
        self.rows.iter().filter(|r| r.to.is_some()).count()
    }
}
impl Browser {
    pub fn plan_names(&self, prefix: &str, start: i64, excluded: &[EntryId]) -> Result<RenamePlan> {
        ensure!(
            matches!(self.location, Location::Dir(_)),
            "Choose a single folder"
        );
        let prefix = prefix.trim();
        ensure!(
            (1..=32).contains(&prefix.len())
                && prefix
                    .chars()
                    .all(|c| c.is_alphanumeric() || " -_".contains(c)),
            "Use a short prefix with letters, numbers, spaces, - or _"
        );
        ensure!((1..=9999).contains(&start), "Invalid starting number");
        let feed = self.feed(Feed::Images, MAX_ROWS);
        let mut next = start;
        let mut rows = Vec::new();
        for &index in feed.ids {
            let id = self.id(index);
            let entry = &self.entries()[index];
            let to = if excluded.contains(&id) {
                None
            } else {
                let ext = entry
                    .path
                    .extension()
                    .and_then(|s| s.to_str())
                    .context("Missing image extension")?;
                let name = format!("{prefix}-{next:03}.{ext}");
                next += 1;
                ensure!(
                    !self
                        .entries()
                        .iter()
                        .enumerate()
                        .any(|(i, e)| i != index && e.name.eq_ignore_ascii_case(&name)),
                    "Name already in use: {name}"
                );
                Some(name)
            };
            rows.push(ProposedName {
                id,
                from: entry.name.clone(),
                to,
            });
        }
        Ok(RenamePlan {
            rows,
            total: feed.count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbering_skips_excluded_photos_and_rejects_collisions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for name in ["a.jpg", "b.jpg", "Taken-001.jpg"] {
            std::fs::write(dir.path().join(name), "")?;
        }
        let b = Browser::new(crate::storage::Source::open(dir.path())?)?;
        let id = b.id(b.feed(Feed::Images, 1).ids[0]);
        let p = b.plan_names("Spring", 7, &[id])?;
        assert_eq!(p.rows()[0].to, None);
        assert_eq!(p.rows()[1].to.as_deref(), Some("Spring-007.jpg"));
        assert_eq!(p.changes(), 2);
        assert!(b.plan_names("../x", 1, &[]).is_err());
        assert!(b.plan_names("taken", 1, &[]).is_err());
        Ok(())
    }
}
