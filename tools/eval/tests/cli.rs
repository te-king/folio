//! Exercise suite selection and offline replay through the public CLI.
use serde_json::Value;
use std::process::{Command, Output};

fn eval(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_folio-eval"))
        .args(args)
        .output()
        .unwrap()
}

fn json(args: &[&str]) -> Value {
    let output = eval(args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn replay_infers_the_suite_and_rejects_an_explicit_mismatch() {
    let report = json(&[
        "replay",
        "native-reference.json",
        "--case",
        "native.proof",
        "--json",
        "-",
    ]);
    assert_eq!(report["suite"], "folio-native-v1");
    assert_eq!(report["summary"]["passed"], 4);
    assert_eq!(report["scenarios"][0]["app"], "print-studio");

    let wrong = eval(&["replay", "native-reference.json", "--suite", "html"]);
    assert!(!wrong.status.success());
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("does not match --suite"));
    assert!(!eval(&["list", "--case", "native.proof"]).status.success());
    assert!(
        eval(&["list", "--suite", "native", "--case", "native.proof"])
            .status
            .success()
    );
    assert!(eval(&["list", "--case", "files.largest"]).status.success());
}

#[test]
fn capabilities_prints_the_model_view_of_a_native_inspection() {
    let view = json(&["capabilities", "calc"]);
    assert_eq!(
        view["current"],
        r#"<aside aria-label="App controls"><input data-bind="b2"><input data-bind="b3"></aside>"#
    );
    let system = view["instructions"].as_str().unwrap();
    assert!(system.contains(r#"<input data-bind="b2"> (integer)"#));
    let encoded = view.to_string();
    for private in [
        "Launch.B2",
        "Ticket forecast",
        "380",
        "calc-demo-r1",
        "Attendance",
        "Projected revenue",
    ] {
        assert!(!encoded.contains(private));
    }
}
