//! Headless validation and immutable snapshots of a host-defined FIS profile.
//! A host publishes a candidate only after its own policies have passed.
pub mod assistant;
mod capabilities;
pub use capabilities::*;
mod schema;
pub use schema::*;
pub mod widgets;
pub use widgets::{Fields, MAX_LIST_ROWS, Panel, Type};
mod forms;
use anyhow::Result;
use folio_fis::Sheet;
pub use forms::{Answer, DraftStamp, Drafts, Invocation, Values};
use std::collections::BTreeSet;

/// A profile assigns meaning to a resolved sheet. No window or collection
/// is required. Desktop clients get this implementation through [Schema].
pub trait Profile {
    type Output;
    fn compile(tree: &folio_fis::Tree) -> Result<Self::Output>;
}

impl<S: Schema> Profile for S {
    type Output = Layout<S>;
    fn compile(tree: &folio_fis::Tree) -> Result<Self::Output> {
        schema::compile(tree)
    }
}

pub struct Runtime<P: Profile> {
    sheet: Sheet,
    assistant_source: Option<std::sync::Arc<str>>,
    pub layout: P::Output,
    pub revision: u64,
}

/// Only uninterrupted layer lifetimes can retain presentation state.
pub struct Transition<P: Profile> {
    pub next: Runtime<P>,
    pub retained: BTreeSet<String>,
}

impl<P: Profile> Runtime<P> {
    pub fn new(base: &str) -> Result<Self> {
        let sheet = Sheet::new(base)?;
        Ok(Self {
            layout: P::compile(&sheet.tree)?,
            sheet,
            revision: 0,
            assistant_source: None,
        })
    }

    pub fn with_patches(&self, patches: &[&str]) -> Result<Transition<P>> {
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
            layout: P::compile(&sheet.tree)?,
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

impl<S: Schema> Transition<S> {
    /// Conservative proof for retaining the last frame's targets. Compare
    /// resolved nodes, including order and ownership. Only properties known
    /// to affect neither layout nor behaviour may differ.
    pub fn paint_only(&self, previous: &Runtime<S>) -> bool {
        let old = &previous.sheet.tree;
        let new = &self.next.sheet.tree;
        old.nodes().count() == new.nodes().count()
            && old.nodes().zip(new.nodes()).all(|(a, b)| {
                if a.kind != b.kind
                    || a.id != b.id
                    || a.parent != b.parent
                    || a.owner != b.owner
                    || !self.retained.contains(&a.owner)
                {
                    return false;
                }
                let ignored = match a.kind.as_str() {
                    "button" => "primary",
                    "input" => "placeholder",
                    _ => return a.props == b.props,
                };
                a.props
                    .iter()
                    .filter(|(k, _)| k.as_str() != ignored)
                    .eq(b.props.iter().filter(|(k, _)| k.as_str() != ignored))
            })
    }
}
