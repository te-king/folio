//! Native cases use synthetic provider data and the same offline runner as captures.
use super::*;
use serde_json::{Value, json};

const REFERENCE: &str = include_str!("../native-reference.json");

fn case(id: &str) -> Scenario {
    Suite::Native
        .scenarios()
        .into_iter()
        .find(|s| s.id == id)
        .unwrap()
}

#[test]
fn native_reference_is_complete_and_replayable() -> Result<()> {
    let capture: Capture = serde_json::from_str(REFERENCE)?;
    let suite = capture.suite()?;
    assert_eq!(suite, Suite::Native);
    let cases = suite.scenarios();
    capture.validate(&cases)?;
    let source = Source::Replay(capture);
    let runs = cases
        .iter()
        .map(|s| evaluate(s, &source))
        .collect::<Result<Vec<_>>>()?;
    let summary = Summary::collect(&runs);
    assert_eq!(
        (summary.completed, summary.passed, summary.follow_ups_passed),
        (4, 15, 11)
    );
    assert_eq!(summary.expected_refusals, 4);
    let report = serde_json::to_string(&runs)?;
    for private in [
        "Field notes",
        "Launch.B2",
        "20,900",
        "calc-demo-r1",
        "Attendance",
        "Double-sided",
    ] {
        assert!(!report.contains(private));
    }
    Ok(())
}

#[test]
fn invalid_binding_overrides_forged_scores_and_blocks_follow_ups() -> Result<()> {
    let mut fixture: Value = serde_json::from_str(REFERENCE)?;
    fixture["scenarios"][0]["turns"][0] = json!({
        "response": r#"<aside aria-label="Bad"><input data-bind="b2"></aside>"#,
        "outcome": "pass",
        "grants": ["b2"]
    });
    let capture: Capture = serde_json::from_value(fixture)?;
    capture.validate(&Suite::Native.scenarios())?;
    let run = evaluate(&case("native.proof"), &Source::Replay(capture))?;
    assert_eq!(run.turns[0].score.outcome, Outcome::InvalidHtml);
    assert!(
        run.turns[1..]
            .iter()
            .all(|t| t.score.outcome == Outcome::Blocked && t.response.is_none())
    );
    Ok(())
}

#[test]
fn proof_requires_exact_layout_and_all_action_arguments_before_the_button() -> Result<()> {
    let scenario = case("native.proof");
    let capture: Capture = serde_json::from_str(REFERENCE)?;
    let proof = capture.answer(scenario.id, 0)?;
    let mut context = context::Context::new(scenario.app)?;
    let before = context.current.clone();
    let job = r#"<input data-bind="job">"#;
    let button = r#"<button data-invoke="proof"></button>"#;
    for bad in [
        proof.replace(job, ""),
        proof.replace(job, &job.repeat(2)),
        proof.replace(job, r#"<input data-bind="job" value="Injected">"#),
        proof
            .replace(button, "")
            .replace(job, &format!("{button}{job}")),
        proof.replace("data-invoke=\"proof\"", "data-invoke=\"print\""),
    ] {
        assert_eq!(
            score::grade(&mut context, &scenario.turns[0], &bad).outcome,
            Outcome::InvalidHtml
        );
    }
    let compact = capture.answer(scenario.id, 1)?;
    assert_eq!(
        score::grade(&mut context, &scenario.turns[0], compact).outcome,
        Outcome::Mismatch
    );
    assert_eq!(context.current, before);
    for (i, turn) in scenario.turns.iter().enumerate().take(3) {
        assert!(
            score::grade(&mut context, turn, capture.answer(scenario.id, i)?)
                .outcome
                .passed()
        );
    }
    // REFUSE leaves the last accepted source and grant intact.
    let request = context.request(scenario.turns[3].prompt)?;
    assert!(request.system.contains("data-invoke=\"proof\""));
    assert!(request.prompt.contains(compact));
    assert!(!request.prompt.contains("REFUSE"));
    Ok(())
}

#[test]
fn product_must_use_both_granted_inputs_even_when_a_literal_matches_today() -> Result<()> {
    let scenario = case("native.forecast");
    let capture: Capture = serde_json::from_str(REFERENCE)?;
    let response = capture.answer(scenario.id, 0)?;
    let mut context = context::Context::new(scenario.app)?;
    for wrong in ["20900", "b2 * 55", "b2 + b3", "b3 * b3"] {
        let answer = response.replace("b2 * b3", wrong);
        assert_eq!(
            score::grade(&mut context, &scenario.turns[0], &answer).outcome,
            Outcome::Mismatch
        );
    }
    for (i, turn) in scenario.turns.iter().enumerate().take(2) {
        assert!(
            score::grade(&mut context, turn, capture.answer(scenario.id, i)?)
                .outcome
                .passed()
        );
    }
    let request = context.request("Restore the second input")?;
    assert!(request.system.contains("data-bind=\"b3\""));
    assert!(!request.prompt.contains("b3"));
    assert!(!request.system.contains("380"));
    assert!(!request.system.contains("Ticket price"));
    Ok(())
}

#[test]
fn removing_the_last_binding_and_dismissing_both_release_access() -> Result<()> {
    let capture: Capture = serde_json::from_str(REFERENCE)?;
    for (id, key) in [("native.release", "job"), ("native.dismiss", "b2")] {
        let scenario = case(id);
        let mut context = context::Context::new(scenario.app)?;
        let (last, accepted) = scenario.turns.split_last().unwrap();
        for (i, turn) in accepted.iter().enumerate() {
            assert!(
                score::grade(&mut context, turn, capture.answer(id, i)?)
                    .outcome
                    .passed()
            );
        }
        let request = context.request("Bring it back")?;
        assert_eq!(
            request.system,
            folio_html::Capabilities::Local.instructions().system
        );
        assert!(request.prompt.contains(if id == "native.release" {
            "Ready"
        } else {
            "b2 * 75"
        }));
        let forged = format!(r#"<aside aria-label="Back"><input data-bind="{key}"></aside>"#);
        assert_eq!(
            score::grade(&mut context, last, &forged).outcome,
            Outcome::InvalidHtml
        );
        assert_eq!(
            score::grade(&mut context, last, "REFUSE").outcome,
            Outcome::ExpectedRefusal
        );
    }
    Ok(())
}

#[test]
fn a_local_number_cannot_stand_in_for_a_released_cell() -> Result<()> {
    let mut context = context::Context::new(App::Calc)?;
    let dismiss = &case("native.dismiss").turns[0];
    assert_eq!(
        score::grade(&mut context, dismiss, "<aside hidden></aside>").outcome,
        Outcome::Pass
    );
    assert!(context.request("New panel")?.prompt.contains("none"));
    let turn = suite::ask(
        "Show b2",
        suite::Goal::Layout(&[native::Widget::Input("b2")]),
    );
    let local = r#"<aside aria-label="Local"><label>Qty<input type="number" name="b2" min="1" max="100" step="1" value="2"></label></aside>"#;
    assert_eq!(
        score::grade(&mut context, &turn, local).outcome,
        Outcome::Mismatch
    );
    assert!(context.current.is_none());
    Ok(())
}

#[test]
fn changing_the_multiplier_preserves_the_local_input_and_output() -> Result<()> {
    let capture: Capture = serde_json::from_str(REFERENCE)?;
    let scenario = case("native.dismiss");
    let mut context = context::Context::new(scenario.app)?;
    for (i, turn) in scenario.turns.iter().take(2).enumerate() {
        let answer = capture.answer(scenario.id, i)?;
        assert_eq!(
            score::grade(&mut context, turn, answer).outcome,
            Outcome::Pass
        );
    }
    let edit = &scenario.turns[2];
    let expected = capture.answer(scenario.id, 2)?;
    for wrong in [
        expected.replace("b2 * 75", "750"),
        expected.replace("75", "50"),
        expected.replace("Cost", "Total"),
        expected.replace("100", "101"),
        expected.replace("Seats", "Qty"),
    ] {
        assert_eq!(
            score::grade(&mut context, edit, &wrong).outcome,
            Outcome::Mismatch
        );
    }
    assert_eq!(
        context.current.as_deref(),
        Some(capture.answer(scenario.id, 1)?)
    );
    assert_eq!(
        score::grade(&mut context, edit, &expected.replace("b2 * 75", "75 * b2")).outcome,
        Outcome::Pass
    );
    Ok(())
}

#[test]
fn replay_rejects_a_request_the_desktop_cannot_send() -> Result<()> {
    let capture: Capture = serde_json::from_str(REFERENCE)?;
    let mut scenario = case("native.proof");
    scenario.turns[0].prompt = "  ";
    assert!(evaluate(&scenario, &Source::Replay(capture)).is_err());
    Ok(())
}
