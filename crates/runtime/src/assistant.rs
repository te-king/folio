//! The model can describe a single panel. Only a host can publish a
//! validated proposal, start a new task or authorize discarding local work.
use crate::{Layout, Runtime, Schema, Transition, schema, widgets::*};
use anyhow::{Result, bail, ensure};
use folio_fis::{Patch, Rule, parse};
use std::collections::BTreeSet;

/// Expand without host definitions before checking ancestry. Only the
/// application's schema can authorize the resulting feeds and actions.
pub fn validate_scope(source: &str) -> Result<Patch> {
    ensure!(
        source != "UNSUPPORTED",
        "That request needs a component outside this demo"
    );
    let patch = parse(source)?.expanded()?;
    match &patch {
        Patch::Drop(name) if name == "assistant" => {}
        Patch::Layer(name, ops) if name == "assistant" => {
            let mut subtree = BTreeSet::new();
            for op in ops {
                match op {
                    Rule::Set(id, props)
                        if id == "grid" && props.len() == 1 && props.contains_key("highlight") => {}
                    Rule::Create {
                        kind,
                        id,
                        parent: Some(p),
                        ..
                    } if kind == "panel" && p == "workspace" && id == "info" => {
                        ensure!(subtree.insert(id), "duplicate panel");
                    }
                    Rule::Create {
                        kind,
                        id,
                        parent: Some(p),
                        ..
                    } if subtree.contains(p)
                        && matches!(
                            kind.as_str(),
                            "row"
                                | "column"
                                | "form"
                                | "input"
                                | "toggle"
                                | "choice"
                                | "text"
                                | "metric"
                                | "list"
                                | "button"
                        ) =>
                    {
                        ensure!(subtree.insert(id), "duplicate panel child");
                    }
                    _ => bail!("Model output outside the panel scope"),
                }
            }
            ensure!(!subtree.is_empty(), "Expected a panel");
        }
        _ => bail!("Expected an assistant layer"),
    }
    Ok(patch)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Started,
    Refined,
    Replaced,
    Dismissed,
}

pub struct Proposal<S: Schema> {
    pub change: Change,
    pub transition: Transition<S>,
}

impl<F, I: Eq> Panel<F, I> {
    /// Require the same controls in the same tab order and the same form
    /// identities. Presentation, including button emphasis, may change.
    fn same_task(&self, next: &Self) -> bool {
        self.owner == next.owner
            && self.forms == next.forms
            && self.controls.len() == next.controls.len()
            && self.controls.iter().zip(&next.controls).all(|(a, b)| {
                a.key == b.key
                    && a.form == b.form
                    && match (&a.kind, &b.kind) {
                        (Kind::Button { action: a, .. }, Kind::Button { action: b, .. }) => a == b,
                        (
                            Kind::Field {
                                name: a,
                                field: Field::Input { required: x, .. },
                            },
                            Kind::Field {
                                name: b,
                                field: Field::Input { required: y, .. },
                            },
                        ) => a == b && x == y,
                        (a, b) => a == b,
                    }
            })
    }
}

impl<S: Schema> Layout<S> {
    fn same_task(&self, next: &Self) -> bool {
        matches!((&self.panel, &next.panel), (Some(old), Some(new)) if old.same_task(new))
    }
}

impl<S: Schema> Runtime<S> {
    /// Only definitions from an accepted model proposal may go back to a
    /// model. Never substitute local patches, the resolved tree or drafts.
    pub fn assistant_source(&self) -> Option<&str> {
        self.assistant_source.as_deref()
    }

    /// Interpret a complete response as a refinement when compatible.
    pub fn propose(&self, source: &str) -> Result<Proposal<S>> {
        match validate_scope(source)? {
            Patch::Drop(_) => Ok(Proposal {
                change: Change::Dismissed,
                transition: self.with_patches(&[source])?,
            }),
            Patch::Layer(..) if self.assistant_source.is_some() => {
                let sheet = self.sheet.revised(source)?;
                let layout = schema::compile::<S>(&sheet.tree)?;
                // A local overlay can temporarily mask a form or override a
                // binding. Also check the task as it will appear on unmask.
                let unchanged = self.layout.same_task(&layout)
                    && (sheet.names().last() == Some("assistant")
                        || schema::compile::<S>(&self.sheet.through("assistant")?)?
                            .same_task(&schema::compile(&sheet.through("assistant")?)?));
                if !unchanged {
                    return self.replace(source);
                }
                let next = Self {
                    sheet,
                    layout,
                    revision: self.revision + 1,
                    assistant_source: Some(source.into()),
                };
                let retained = self.sheet.names().map(str::to_owned).collect();
                Ok(Proposal {
                    change: Change::Refined,
                    transition: Transition { next, retained },
                })
            }
            Patch::Layer(..) => self.replace(source),
        }
    }

    /// A host can deliberately start over even with an identical definition.
    pub fn start_task(&self, source: &str) -> Result<Proposal<S>> {
        ensure!(
            matches!(validate_scope(source)?, Patch::Layer(..)),
            "Expected a new panel"
        );
        self.replace(source)
    }

    fn replace(&self, source: &str) -> Result<Proposal<S>> {
        let (change, mut transition) = if self.has("assistant") {
            (
                Change::Replaced,
                self.with_patches(&["@drop assistant;", source])?,
            )
        } else {
            (Change::Started, self.with_patches(&[source])?)
        };
        transition.next.assistant_source = Some(source.into());
        Ok(Proposal { change, transition })
    }
}

/// A response belongs to one snapshot. Personal values never enter this token.
pub struct Request {
    revision: u64,
    edits: u64,
}

pub enum Resolution<S: Schema> {
    Publish(Proposal<S>),
    Review(Proposal<S>),
}

impl<S: Schema> Runtime<S> {
    pub fn begin_request(&self, drafts: crate::DraftStamp) -> Result<Request> {
        ensure!(
            self.layout
                .panel
                .as_ref()
                .is_none_or(|p| p.owner == "assistant"),
            "Dismiss the current panel before asking for a new one"
        );
        Ok(Request {
            revision: self.revision,
            edits: drafts.edits,
        })
    }

    pub fn resolve(
        &self,
        request: Request,
        drafts: crate::DraftStamp,
        source: &str,
    ) -> Result<Resolution<S>> {
        ensure!(
            request.revision == self.revision,
            "Layers changed. Discarded the stale response."
        );
        let proposal = self.propose(source)?;
        let destructive = matches!(proposal.change, Change::Dismissed | Change::Replaced);
        Ok(
            if destructive && (drafts.occupied || drafts.edits != request.edits) {
                Resolution::Review(proposal)
            } else {
                Resolution::Publish(proposal)
            },
        )
    }
}
