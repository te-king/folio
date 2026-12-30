//! Exercise the packaged CLI and its machine-readable contract offline.
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

const BIN: &str = env!("CARGO_BIN_EXE_folio-eval");
fn reference() -> Value {
    serde_json::from_str(include_str!("../reference.json")).unwrap()
}

fn replay(data: &Value) -> Output {
    static ID: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "folio-replay-{}-{}.json",
        std::process::id(),
        ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, data.to_string()).unwrap();
    let result = Command::new(BIN)
        .arg("replay")
        .arg(&path)
        .args(["--json", "-"])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap();
    fs::remove_file(&path).unwrap();
    result
}

fn report(data: &Value, code: i32) -> Value {
    let output = replay(data);
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn turn<'a>(data: &'a mut Value, id: &str, i: usize) -> &'a mut Value {
    &mut data["scenarios"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|v| v["id"] == id)
        .unwrap()["turns"][i]
}

#[test]
fn reference_checks_every_goal_and_keeps_draft_values_local() {
    let mut result = report(&reference(), 0);
    assert_eq!(result["mode"], "replay");
    let s = &result["summary"];
    assert_eq!(s["completed"], 8);
    assert_eq!(s["planned"], 15);
    assert_eq!(s["passed"], 15);
    assert_eq!(s["valid"], 13);
    assert_eq!(s["follow_ups_passed"], 7);
    assert_eq!(s["expected_refusals"], 2);
    assert_eq!(s["median_ms"], Value::Null);
    for id in ["calendar.draft", "files.search"] {
        assert_eq!(turn(&mut result, id, 1)["draft_preserved"], true);
    }
    let close = turn(&mut result, "files.search", 2);
    assert_eq!(close["review"], true);
    assert_eq!(close["change"], "Dismissed");
    assert!(!result.to_string().contains("Private test draft"));
    assert_eq!(report(&result, 0), result);
}

#[test]
fn invalid_outputs_are_classified_and_only_dependent_turns_are_blocked() {
    let mut input = reference();
    for (id, response) in [
        ("files.largest", "Here you go: @layer assistant {}"),
        ("files.images", "@drop base;"),
        (
            "calendar.agenda",
            r#"@layer assistant { @create panel#info in #workspace { title:"Wrong"; list#wrong {items:$images; limit:2;} } }"#,
        ),
        ("calendar.focus", "UNSUPPORTED"),
    ] {
        turn(&mut input, id, 0)["response"] = response.into();
    }
    let mut result = report(&input, 2);
    for (id, reason) in [
        ("files.largest", "syntax"),
        ("files.images", "scope"),
        ("calendar.agenda", "profile"),
        ("calendar.focus", "unexpected_refusal"),
        ("files.search", "pass"),
    ] {
        assert_eq!(turn(&mut result, id, 0)["outcome"], reason);
    }
    assert_eq!(turn(&mut result, "files.largest", 1)["outcome"], "blocked");
    assert_eq!(result["summary"]["blocked"], 4);
    assert_eq!(
        result["summary"]["parsed"],
        result["summary"]["valid"].as_u64().unwrap() + 2
    );
}

#[test]
fn replay_ignores_claimed_success_and_checks_nested_widgets_and_limits() {
    let mut input = report(&reference(), 0);
    for (id, i, from, to) in [
        ("files.largest", 0, "$largest", "$entries"),
        (
            "files.images",
            1,
            "highlight: $images",
            "highlight: $folders",
        ),
        ("calendar.agenda", 0, "limit: 2", "limit: 3"),
        ("calendar.focus", 1, "count($gaps)", "count($items)"),
        ("calendar.draft", 1, "input#what", "input#other"),
        ("files.search", 1, "Find", "Go"),
    ] {
        let row = turn(&mut input, id, i);
        row["response"] = row["response"].as_str().unwrap().replace(from, to).into();
        row["elapsed_ms"] = 99.into();
    }
    let mut result = report(&input, 2);
    assert_eq!(result["summary"]["completed"], 2);
    assert!(result["summary"]["p95_ms"].is_null());
    assert_eq!(
        turn(&mut result, "calendar.agenda", 0)["outcome"],
        "mismatch"
    );
    let lost = turn(&mut result, "calendar.draft", 1);
    assert_eq!(lost["outcome"], "mismatch");
    assert_eq!(lost["change"], "Replaced");
    assert_eq!(lost["review"], true);
    assert_eq!(turn(&mut result, "files.search", 2)["outcome"], "blocked");
}

#[test]
fn equivalent_structure_and_arbitrary_ids_are_accepted_but_extra_lists_are_not() {
    let mut input = reference();
    let row = turn(&mut input, "calendar.agenda", 0);
    row["response"] = json!(
        r#"@layer assistant {
        @create panel#info in #workspace { title:"Calendar";
          row#r { column#c { list#any { items:$visibleEvents; limit:2; } } }
        }
    }"#
    );
    report(&input, 0);
    let row = turn(&mut input, "calendar.agenda", 0);
    row["response"] = row["response"]
        .as_str()
        .unwrap()
        .replace("row#r", "list#more { items:$items; limit:2; } row#r")
        .into();
    let mut result = report(&input, 2);
    assert_eq!(
        turn(&mut result, "calendar.agenda", 0)["outcome"],
        "mismatch"
    );
}

#[test]
fn replay_rejects_partial_or_ambiguous_transcripts() {
    let mut data = reference();
    data["scenarios"].as_array_mut().unwrap().pop();
    assert_eq!(replay(&data).status.code(), Some(1));
    let mut data = reference();
    data["scenarios"][0]["id"] = "files.images".into();
    assert_eq!(replay(&data).status.code(), Some(1));
    let mut data = reference();
    turn(&mut data, "calendar.draft", 0)["prompt"] = "A different request".into();
    assert_eq!(replay(&data).status.code(), Some(1));
    assert_eq!(
        replay(&json!({"suite":"v0","scenarios":[]})).status.code(),
        Some(1)
    );
}

#[test]
fn case_selection_is_explicit() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("reference.json");
    let run = |case: &str| {
        Command::new(BIN)
            .arg("replay")
            .arg(&path)
            .args(["--case", case, "--json", "-"])
            .output()
            .unwrap()
    };
    assert!(!run("unknown").status.success());
    let out = run("files.largest");
    assert!(out.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["summary"]["planned"],
        3
    );
}

#[test]
fn disallowed_remote_models_never_count_as_bad_fis() {
    let out = Command::new(BIN)
        .args([
            "run",
            "--ollama",
            "test:CLOUD",
            "--case",
            "files.search",
            "--json",
            "-",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["summary"]["transport_errors"], 1);
    assert_eq!(data["summary"]["blocked"], 2);
    assert_eq!(data["summary"]["fis_replies"], 0);
    assert!(data["summary"]["median_ms"].is_null());
}

#[test]
fn plan_replay_recompiles_the_raw_reply_and_preserves_the_same_drafts() {
    let mut input: Value = serde_json::from_str(include_str!("../reference-plan.json")).unwrap();
    for mode in ["plan", "constrained"] {
        input["generation"] = mode.into();
        let mut result = report(&input, 0);
        assert_eq!(result["generation"], mode);
        assert_eq!(result["summary"]["passed"], 15);
        assert_eq!(result["summary"]["expected_refusals"], 2);
        for id in ["calendar.draft", "files.search"] {
            assert_eq!(turn(&mut result, id, 1)["draft_preserved"], true);
        }
        let close = turn(&mut result, "files.search", 2);
        assert_eq!(close["review"], true);
        assert_eq!(close["decoded"], "@drop assistant;");
        assert!(!result.to_string().contains("Private test draft"));

        // A successful decoded proposal and score in a capture grant no authority.
        turn(&mut result, "files.search", 0)["response"] =
            r#"{"op":"show","panel":{"title":"Delete","button":"delete"}}"#.into();
        let mut rejected = report(&result, 2);
        let first = turn(&mut rejected, "files.search", 0);
        assert_eq!(first["outcome"], "invalid_plan");
        assert!(first.get("decoded").is_none());
        assert_eq!(rejected["summary"]["invalid_plans"], 1);
        assert_eq!(rejected["summary"]["blocked"], 2);
        assert_eq!(rejected["summary"]["transport_errors"], 0);
    }
    input["generation"] = "other".into();
    assert_eq!(replay(&input).status.code(), Some(1));
}

#[test]
fn discovery_is_app_specific_and_offline() {
    let inspect = |app, generation| {
        let output = Command::new(BIN)
            .args(["capabilities", app, "--generation", generation])
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap();
        assert!(output.status.success());
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let files = inspect("files", "constrained");
    assert_eq!(files["capabilities"]["panel"]["parent"], "workspace");
    assert_eq!(files["capabilities"]["limits"]["rows"], 10);
    assert!(files["instructions"]["format"].is_object());
    assert!(!files.to_string().contains("visibleEvents"));
    let calendar = inspect("calendar", "fis");
    assert!(calendar["instructions"].get("format").is_none());
    assert!(
        calendar["instructions"]["system"]
            .as_str()
            .unwrap()
            .contains("$visibleEvents")
    );
    assert!(!calendar.to_string().contains("largest"));
}
