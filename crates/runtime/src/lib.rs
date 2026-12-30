//! Headless validation and immutable snapshots of the desktop FIS profile.
//! A host publishes a candidate only after its own policies have passed.
pub mod assistant;
mod schema;
pub use schema::*;
pub mod widgets;
pub use widgets::{Fields, MAX_LIST_ROWS, Panel, Type};
mod forms;
use anyhow::Result;
use folio_fis::Sheet;
pub use forms::{Answer, DraftStamp, Drafts, Invocation, Values};
use std::collections::BTreeSet;

pub struct Runtime<S: Schema> {
    sheet: Sheet,
    assistant_source: Option<std::sync::Arc<str>>,
    pub layout: Layout<S>,
    pub revision: u64,
}

/// Only uninterrupted layer lifetimes can retain presentation state.
pub struct Transition<S: Schema> {
    pub next: Runtime<S>,
    pub retained: BTreeSet<String>,
}

impl<S: Schema> Runtime<S> {
    pub fn new(base: &str) -> Result<Self> {
        let sheet = Sheet::new(base)?;
        Ok(Self {
            layout: schema::compile(&sheet.tree)?,
            sheet,
            revision: 0,
            assistant_source: None,
        })
    }

    pub fn with_patches(&self, patches: &[&str]) -> Result<Transition<S>> {
        // Track uninterrupted layer lifetimes even when a transaction
        // drops and reintroduces the same layer name.
        let mut retained: BTreeSet<_> = self.sheet.names().map(str::to_owned).collect();
        let mut sheet = self.sheet.clone();
        for source in patches {
            sheet = sheet.with(source)?;
            retained.retain(|name| sheet.names().any(|live| live == name));
        }
        let next = Self {
            assistant_source: self
                .assistant_source
                .clone()
                .filter(|_| retained.contains("assistant")),
            layout: schema::compile(&sheet.tree)?,
            sheet,
            revision: self.revision + u64::from(!patches.is_empty()),
        };
        Ok(Transition { next, retained })
    }
    pub fn has(&self, name: &str) -> bool {
        self.sheet.names().any(|s| s == name)
    }
    pub fn layers(&self) -> String {
        self.sheet.names().collect::<Vec<_>>().join(" → ")
    }
}
