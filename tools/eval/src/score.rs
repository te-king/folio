//! Grade the same proposed transaction that the desktop would publish.
//! The evaluator never calls the application actions in a proposal.
use crate::suite::{Goal, Panel, Profile, Turn};
use anyhow::{Result, ensure};
use folio_runtime::{
    Answer, Drafts, Layout, Runtime,
    assistant::{Change, Resolution, validate_scope},
    widgets::{Action, Control, Element, Field, Kind, Widget},
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    ExpectedRefusal,
    UnexpectedRefusal,
    InvalidPlan,
    Syntax,
    Scope,
    Profile,
    Mismatch,
    Blocked,
    Transport,
}
impl Outcome {
    pub fn passed(self) -> bool {
        matches!(self, Self::Pass | Self::ExpectedRefusal)
    }
}

#[derive(Serialize)]
pub struct Score {
    pub outcome: Outcome,
    pub detail: Option<String>,
    pub change: Option<String>,
    pub review: bool,
    pub draft_preserved: Option<bool>,
}
impl Score {
    pub fn new(outcome: Outcome) -> Self {
        Self {
            outcome,
            detail: None,
            change: None,
            review: false,
            draft_preserved: None,
        }
    }
    pub fn failed(outcome: Outcome, detail: String) -> Self {
        Self {
            detail: Some(detail),
            ..Self::new(outcome)
        }
    }
}

pub struct Session<S: Profile> {
    runtime: Runtime<S>,
    drafts: Drafts,
}
impl<S: Profile> Session<S> {
    pub fn new() -> Result<Self> {
        Ok(Self {
            runtime: Runtime::new(S::BASE)?,
            drafts: Drafts::default(),
        })
    }

    pub fn current(&self) -> Option<&str> {
        self.runtime.assistant_source()
    }

    pub fn grade(&mut self, turn: &Turn, text: &str) -> Result<Score> {
        use Outcome::*;
        let source = text.trim();
        let ticket = self.runtime.begin_request(self.drafts.stamp(false))?;
        // Model a concurrent edit using the actual field identity chosen
        // by this model, never a reference ID or a value sent to the model.
        let edit = Answer::Text("Private test draft".into());
        if let Some(name) = turn.type_into {
            let input = field(&self.runtime.layout, name)
                .ok_or_else(|| anyhow::anyhow!("invalid scenario precondition for {name}"))?;
            self.drafts.set(input, edit.clone());
            ensure!(
                self.drafts.value(input).as_ref() == Some(&edit),
                "scenario could not edit {name}"
            );
        }
        if source == "UNSUPPORTED" {
            return Ok(if matches!(turn.goal, Goal::Unsupported) {
                Score::new(ExpectedRefusal)
            } else {
                Score::failed(UnexpectedRefusal, "refused a supported request".into())
            });
        }
        let (proposal, review) =
            match self
                .runtime
                .resolve(ticket, self.drafts.stamp(false), source)
            {
                Ok(Resolution::Publish(p)) => (p, false),
                Ok(Resolution::Review(p)) => (p, true),
                Err(err) => {
                    // Only diagnose on failure. The runtime above is the
                    // authority, including expansion, scope and app policy.
                    let stage = if folio_fis::parse(source).is_err() {
                        Syntax
                    } else if validate_scope(source).is_err() {
                        Scope
                    } else {
                        Profile
                    };
                    return Ok(Score::failed(stage, format!("{err:#}")));
                }
            };
        let change = proposal.change;
        let transition = proposal.transition;
        let mut score = Score::new(Pass);
        score.change = Some(format!("{change:?}"));
        score.review = review;
        let expected = match &turn.goal {
            Goal::Unsupported => Err(anyhow::anyhow!("expected UNSUPPORTED")),
            Goal::Dismiss | Goal::ReviewDismissal => {
                let want_review = matches!(turn.goal, Goal::ReviewDismissal);
                anyhow::ensure!(
                    self.current().is_some(),
                    "dismissal needs an existing panel"
                );
                if change == Change::Dismissed && review == want_review {
                    Ok(())
                } else {
                    Err(anyhow::anyhow!(
                        "expected dismissal with review={want_review}"
                    ))
                }
            }
            Goal::Show(panel) => {
                let want = if self.current().is_some() {
                    Change::Refined
                } else {
                    Change::Started
                };
                if review || change != want {
                    Err(anyhow::anyhow!(
                        "expected {want:?} without discarding work or requesting review"
                    ))
                } else {
                    matches_panel::<S>(&transition.next.layout, panel)
                }
            }
        };
        // A pending review never authorizes publication. Never carry a
        // failed turn forward or substitute a reference panel for it.
        if let Err(err) = expected {
            score.outcome = Mismatch;
            score.detail = Some(err.to_string());
        } else if !review {
            self.drafts
                .reconcile(transition.next.layout.panel.as_ref(), &transition.retained);
            self.runtime = transition.next;
            if let Some(name) = turn.type_into {
                let value = field(&self.runtime.layout, name).and_then(|c| self.drafts.value(c));
                score.draft_preserved = Some(value.as_ref() == Some(&edit));
                if value.as_ref() != Some(&edit) {
                    score.outcome = Mismatch;
                    score.detail = Some("the draft did not survive refinement".into());
                }
            }
        }
        Ok(score)
    }
}

fn field<'a, S: Profile>(layout: &'a Layout<S>, target: &str) -> Option<&'a Control<S::Intent>> {
    layout
        .panel
        .as_ref()?
        .controls
        .iter()
        .find(|control| matches!(&control.kind, Kind::Field { name, .. } if name == target))
}

// Inspect all descendants, including rows, columns, forms and expanded
// components. Feed requests alone coalesce duplicate lists and counts.
fn feeds<F: Copy>(elements: &[Element<F>], lists: &mut Vec<(F, usize)>, counts: &mut Vec<F>) {
    for e in elements {
        match &e.widget {
            Widget::Group { children, .. } => feeds(children, lists, counts),
            Widget::List { feed, limit } => lists.push((*feed, *limit)),
            Widget::Metric { feed, .. } => counts.push(*feed),
            Widget::Text { .. } | Widget::Control(_) => {}
        }
    }
}

fn matches_panel<S: Profile>(layout: &Layout<S>, want: &Panel) -> Result<()> {
    let panel = layout
        .panel
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("missing panel"))?;
    let mut lists = vec![];
    let mut counts = vec![];
    feeds(&panel.children, &mut lists, &mut counts);
    let expected = want
        .list
        .map(|(name, n)| S::feed(name).map(|f| (f, n)))
        .transpose()?;
    ensure!(
        lists == expected.as_slice(),
        "expected lists {:?}, got {lists:?}",
        expected.as_slice()
    );
    ensure!(
        counts == want.count.map(S::feed).transpose()?.as_slice(),
        "expected count binding {:?}, got {counts:?}",
        want.count
    );
    ensure!(
        S::highlight(&layout.body) == want.highlight.map(S::feed).transpose()?,
        "expected highlight {:?}, got {:?}",
        want.highlight,
        S::highlight(&layout.body)
    );
    let Some(form) = &want.form else {
        ensure!(
            panel.forms.is_empty() && panel.controls.is_empty(),
            "unexpected form or action"
        );
        return Ok(());
    };
    ensure!(
        panel.forms.len() == 1 && panel.forms[0].name == form.action,
        "expected a single {} form",
        form.action
    );
    let input =
        field(layout, form.field).ok_or_else(|| anyhow::anyhow!("missing {} input", form.field))?;
    ensure!(
        matches!(&input.kind, Kind::Field { field: Field::Input { required, .. }, .. } if *required == form.required),
        "expected {} input with required={}",
        form.field,
        form.required
    );
    let submit = panel.controls.iter().find(|c| {
        matches!(
            c.kind,
            Kind::Button {
                action: Action::Submit,
                ..
            }
        )
    });
    ensure!(
        panel.controls.len() == 2 && submit.is_some(),
        "expected only an input and submit button"
    );
    if let Some(label) = form.caption {
        ensure!(
            submit.is_some_and(|button| button.label == label),
            "expected submit caption {label:?}"
        );
    }
    Ok(())
}
