//! A proposal is tied to an exact listing and filter. Providers never accept
//! paths from panels. The only mutation available is a demo display-name map.
use crate::{
    model::{Browser, EntryId, Feed, Location, MAX_ROWS},
    storage::Source,
};
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct ProposedName {
    pub id: EntryId,
    pub from: String,
    pub to: Option<String>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct RenamePlan {
    rows: Vec<ProposedName>,
    revision: u64,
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
#[derive(Default)]
pub(super) struct DemoNames {
    names: BTreeMap<PathBuf, String>,
    undo: Option<(u64, Vec<(usize, String)>)>,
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
            revision: self.query_revision,
            total: feed.count,
        })
    }
    pub fn demo(&self) -> bool {
        matches!(self.source, Source::Demo)
    }
    pub fn apply_names(&mut self, plan: &RenamePlan) -> Result<()> {
        ensure!(self.demo(), "This folder is read-only");
        ensure!(plan.changes() > 0, "Choose at least one image");
        ensure!(
            self.query_revision == plan.revision
                && plan
                    .rows
                    .iter()
                    .all(|r| self.entry(r.id).is_some_and(|e| e.name == r.from)),
            "Listing changed. Review again"
        );
        let undo = plan
            .rows
            .iter()
            .filter(|r| r.to.is_some())
            .map(|r| (r.id.index, r.from.clone()))
            .collect();
        self.rename(
            plan.rows
                .iter()
                .filter_map(|r| Some((r.id.index, r.to.clone()?))),
        );
        self.demo_names.undo = Some((self.snapshot, undo));
        Ok(())
    }
    pub fn can_undo_names(&self) -> bool {
        self.demo()
            && self
                .demo_names
                .undo
                .as_ref()
                .is_some_and(|(s, _)| *s == self.snapshot)
    }
    pub fn undo_names(&mut self) -> Result<()> {
        ensure!(self.can_undo_names(), "Nothing to undo in this listing");
        let (_, undo) = self.demo_names.undo.take().unwrap();
        self.rename(undo);
        Ok(())
    }
    fn rename(&mut self, changes: impl IntoIterator<Item = (usize, String)>) {
        for (i, name) in changes {
            let entry = &mut self.entries[i];
            self.demo_names
                .names
                .insert(entry.path.clone(), name.clone());
            entry.name = name;
        }
        self.snapshot += 1;
        self.matches.take();
    }
    pub(super) fn restore_names(&self, entries: &mut [crate::storage::Entry]) {
        for e in entries {
            if let Some(name) = self.demo_names.names.get(&e.path) {
                e.name.clone_from(name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_is_reversible_and_checked_at_commit() -> Result<()> {
        let mut b = Browser::new(Source::Demo)?;
        let id = b.id(b.feed(Feed::Images, 1).ids[0]);
        let p = b.plan_names("Spring", 7, &[id])?;
        assert_eq!(p.rows()[0].to, None);
        assert_eq!(p.rows()[1].to.as_deref(), Some("Spring-007.jpg"));
        assert!(b.plan_names("../x", 1, &[]).is_err());
        b.apply_names(&p)?;
        assert!(b.apply_names(&p).is_err());
        assert!(b.plan_names("Spring", 7, &[]).is_err());
        b.undo_names()?;
        assert_eq!(b.entries()[p.rows()[1].id.index].name, p.rows()[1].from);
        let p = b.plan_names("Spring", 1, &[])?;
        b.set_query("Fern".into());
        assert!(b.apply_names(&p).is_err());
        Ok(())
    }
}
