//! Only executable basenames and optional user-supplied labels cross the
//! storage boundary. A command line and a document title are not identities.
use super::{App, Content};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::Path,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Instance {
    Slot(usize),
    Label(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Key {
    Calendar,
    Files,
    FilesWindow(u8),
    Native {
        program: String,
        instance: Instance,
        toplevel: u32,
    },
}

#[derive(Default)]
pub struct Launches(Vec<(String, Instance)>);

impl Launches {
    pub fn new(clients: &[&[OsString]], labels: &[String]) -> Result<Self> {
        ensure!(
            labels.is_empty() || clients.len() == labels.len(),
            "Supply one --client-id per --embed, or omit all client IDs"
        );
        let mut seen = HashSet::new();
        let mut counts = HashMap::<String, usize>::new();
        let mut launches = Vec::new();
        for (index, args) in clients.iter().enumerate() {
            let program = Path::new(&args[0])
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let instance = if let Some(label) = labels.get(index) {
                ensure!(
                    (1..=64).contains(&label.len())
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
                    "Client IDs must be 1–64 letters, numbers, dots, underscores or hyphens"
                );
                ensure!(seen.insert(label), "Duplicate --client-id");
                Instance::Label(label.clone())
            } else {
                let n = counts.entry(program.clone()).or_default();
                let slot = Instance::Slot(*n);
                *n += 1;
                slot
            };
            launches.push((program, instance));
        }
        Ok(Self(launches))
    }

    pub(super) fn key(&self, content: Content) -> Option<Key> {
        Some(match content {
            Content::Tool(_) | Content::Builtin(App::Guest(_) | App::Local) => return None,
            Content::Builtin(App::Calendar) => Key::Calendar,
            Content::Builtin(App::Files) => Key::Files,
            Content::Builtin(App::FilesWindow(n)) => Key::FilesWindow(n),
            Content::Native(id) => {
                let (program, instance) = &self.0[id.client];
                Key::Native {
                    program: program.clone(),
                    instance: instance.clone(),
                    toplevel: id.number,
                }
            }
        })
    }

    /// Unnamed duplicates have only launch order to distinguish them. A
    /// different number of instances breaks that ordering contract.
    pub(super) fn ambiguous(&self, saved: impl Iterator<Item = Key>) -> HashSet<String> {
        let mut old = HashMap::<String, usize>::new();
        for key in saved {
            if let Key::Native {
                program,
                instance: Instance::Slot(slot),
                ..
            } = key
            {
                let count = old.entry(program).or_default();
                *count = (*count).max(slot.saturating_add(1));
            }
        }
        old.into_iter()
            .filter_map(|(name, total)| {
                let count = self
                    .0
                    .iter()
                    .filter(|(p, i)| *p == name && matches!(i, Instance::Slot(_)))
                    .count();
                (count > 0 && count != total).then_some(name)
            })
            .collect()
    }
}

impl Key {
    pub(super) fn ambiguous(&self, names: &HashSet<String>) -> bool {
        matches!(self, Self::Native {program, instance: Instance::Slot(_),..} if names.contains(program))
    }
}
