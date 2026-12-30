//! Grade only the returned HTML against independent, typed expectations.
//! Actual editor state and user review are exercised in the desktop tests.
use crate::suite::{Goal, Panel, Turn};
use folio_html::{Block, Capabilities as App};
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    ExpectedRefusal,
    UnexpectedRefusal,
    InvalidHtml,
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
}
impl Score {
    pub fn new(outcome: Outcome) -> Self {
        Self {
            outcome,
            detail: None,
        }
    }
    pub fn failed(outcome: Outcome, detail: String) -> Self {
        Self {
            outcome,
            detail: Some(detail),
        }
    }
}
fn matches_panel(app: App, p: &folio_html::Panel, expected: &Panel) -> bool {
    let name = |feed| app.feeds().iter().find(|(_, f)| *f == feed).unwrap().0;
    let mut count = None;
    let mut list = None;
    let mut form = None;
    for block in &p.blocks {
        match block {
            Block::Paragraph(_)
            | Block::Property(_)
            | Block::Collection(_)
            | Block::Invoke(_)
            | Block::Number(_)
            | Block::BoundList(..)
            | Block::Conditional(..)
            | Block::Calculation(..)
            | Block::Rename { .. } => return false,
            Block::Count(f, _) => count = Some(name(*f)),
            Block::List(f, n) => list = Some((name(*f), *n)),
            Block::Draft { submit, .. } => form = Some(("draft", "title", true, submit.as_str())),
            Block::Filter { submit, .. } => {
                form = Some(("filter", "query", false, submit.as_str()))
            }
        }
    }
    let form_ok = match (&expected.form, form) {
        (Some(want), Some((action, field, required, submit))) => {
            want.action == action
                && want.field == field
                && want.required == required
                && want.caption.is_none_or(|text| text == submit)
        }
        (None, None) => true,
        _ => false,
    };
    count == expected.count
        && list == expected.list
        && p.highlight.map(name) == expected.highlight
        && form_ok
}
pub fn grade(app: App, turn: &Turn, text: &str) -> Score {
    use Outcome::*;
    if text.trim() == "REFUSE" {
        return Score::new(if matches!(turn.goal, Goal::Unsupported) {
            ExpectedRefusal
        } else {
            UnexpectedRefusal
        });
    }
    match (folio_html::parse(app, text), &turn.goal) {
        (Err(e), _) => Score::failed(InvalidHtml, e.to_string()),
        (Ok(None), Goal::Dismiss) => Score::new(Pass),
        (Ok(Some(panel)), Goal::Show(expected)) if matches_panel(app, &panel, expected) => {
            Score::new(Pass)
        }
        _ => Score::failed(Mismatch, "Valid HTML, different controls or data".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_valid_but_wrong_html_from_invalid_markup() {
        let suite = crate::suite::scenarios();
        let turn = &suite
            .iter()
            .find(|s| s.id == "files.largest")
            .unwrap()
            .turns[0];
        let good =
            r#"<aside aria-label="Largest"><ol data-feed="largest" data-limit="3"></ol></aside>"#;
        assert_eq!(grade(App::Files, turn, good).outcome, Outcome::Pass);
        assert_eq!(
            grade(App::Files, turn, &good.replace('3', "4")).outcome,
            Outcome::Mismatch
        );
        assert_eq!(
            grade(App::Files, turn, &good.replace("largest", "events")).outcome,
            Outcome::InvalidHtml
        );
        assert_eq!(
            grade(App::Files, turn, "REFUSE").outcome,
            Outcome::UnexpectedRefusal
        );
    }
}
