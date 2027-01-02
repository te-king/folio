//! Grade only the returned HTML against independent, typed expectations.
//! Actual editor state and user review are exercised in the desktop tests.
use crate::suite::{App, Goal, Panel, Turn};
use folio_html::Block;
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
fn matches_panel(p: &folio_html::Panel, expected: &Panel) -> bool {
    let count = |kind: fn(&Block) -> bool| p.blocks.iter().filter(|b| kind(b)).count();
    let is_field = |b: &&Block| matches!(b, Block::Number(_) | Block::Text(_));
    // A control of the app and a field of the panel can both be a number.
    let bound = |b: &Block| {
        b.binding_name()
            .is_some_and(|n| expected.controls.contains(&n))
    };
    let bindings = p.blocks.iter().filter(|b| bound(b)).count();
    let fields = p
        .blocks
        .iter()
        .filter(is_field)
        .filter(|b| !bound(b))
        .count();
    let others = p
        .blocks
        .iter()
        .filter(|b| !is_field(b) && !bound(b) && b.binding_name().is_some())
        .count();
    bindings == expected.controls.len()
        && others == 0
        && fields == expected.fields
        && count(|b| matches!(b, Block::Calculation(..))) == expected.calculations
}
/// The elements that the panel offers to press or change.
fn acts(panel: &folio_html::Panel) -> Vec<u32> {
    let element = |b: &Block| match b {
        Block::Act { element, .. } => Some(*element),
        _ => None,
    };
    panel.blocks.iter().filter_map(element).collect()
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
    match (
        folio_html::parse_live(text, &app.grants(), &turn.elements()),
        &turn.goal,
    ) {
        (Err(e), _) => Score::failed(InvalidHtml, e.to_string()),
        (Ok(None), Goal::Dismiss) => Score::new(Pass),
        (Ok(Some(panel)), Goal::Show(expected)) if matches_panel(&panel, expected) => {
            Score::new(Pass)
        }
        (Ok(Some(panel)), Goal::Help { without, live })
            if (without.is_empty() || !text.contains(without))
                && panel.links().iter().any(|id| live.contains(id)) =>
        {
            Score::new(Pass)
        }
        (Ok(Some(panel)), Goal::Act(wanted)) if acts(&panel) == [*wanted] => Score::new(Pass),
        _ => Score::failed(Mismatch, "Valid HTML, different controls or data".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_valid_but_wrong_html_from_invalid_markup() {
        let suite = crate::suite::scenarios();
        let turn = |id| &suite.iter().find(|s| s.id == id).unwrap().turns[0];
        let wrap = |body: &str| format!("<aside aria-label='Print'>{body}</aside>");
        let (project, paper, copies) = (
            "<input data-bind='project'>",
            "<input data-bind='paper'>",
            "<input data-bind='copies'>",
        );
        let controls = turn("print.controls");
        for (body, outcome) in [
            (format!("<p>Booklet</p>{paper}{project}"), Outcome::Pass),
            (paper.into(), Outcome::Mismatch),
            (format!("{project}{paper}{copies}"), Outcome::Mismatch),
            (
                format!("{project}{paper}<input data-bind='ink'>"),
                Outcome::InvalidHtml,
            ),
        ] {
            assert_eq!(
                grade(App::Print, controls, &wrap(&body)).outcome,
                outcome,
                "{body}"
            );
        }
        assert_eq!(
            grade(App::Print, controls, "REFUSE").outcome,
            Outcome::UnexpectedRefusal
        );
        let seats = "<label>Seats<input type='number' name='seats' min='1' max='20' step='1' value='2'></label>";
        let cost = turn("plain.cost");
        assert_eq!(
            grade(App::Plain, cost, &wrap(seats)).outcome,
            Outcome::Mismatch
        );
        let total = format!("{seats}<output data-calc='seats * 50'>Total</output>");
        assert_eq!(
            grade(App::Plain, cost, &wrap(&total)).outcome,
            Outcome::Pass
        );
    }
}
