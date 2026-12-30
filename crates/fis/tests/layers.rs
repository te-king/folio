use folio_fis::{MAX_BYTES, Sheet, Value, parse, read_stream};
const ROOT: &str = "@layer base { @create window#win { title: \"Calendar\"; } }";
const FOCUS: &str = "@layer focus { @create panel#panel in #win {} @create text#tip in #panel { label: \"Focus\"; } }";

#[test]
fn overlays_are_non_destructive() {
    let base = Sheet::new(ROOT).unwrap();
    let focus = base.with(FOCUS).unwrap();
    let hidden = focus
        .with("@layer quiet { @remove #panel; #win { title: \"Quiet\"; } }")
        .unwrap();
    assert!(hidden.tree.find("tip").is_none());
    assert_eq!(
        hidden.tree.find("win").unwrap().props["title"],
        Value::Text("Quiet".into())
    );
    let undo = hidden.with("@drop quiet;").unwrap();
    assert_eq!(focus.tree, undo.tree);
    assert_eq!(undo.with("@drop focus;").unwrap().tree, base.tree);
}
#[test]
fn dropping_a_dependency_is_atomic() {
    let s = Sheet::new(ROOT)
        .unwrap()
        .with(FOCUS)
        .unwrap()
        .with("@layer tip { #tip { label: \"Still here\"; } }")
        .unwrap();
    assert!(s.with("@drop focus;").is_err());
    assert_eq!(s.names().collect::<Vec<_>>(), ["base", "focus", "tip"]);
    assert!(s.tree.find("tip").is_some());
}
#[test]
fn invalid_or_ambiguous_rules_fail() {
    let s = Sheet::new(ROOT).unwrap().with(FOCUS).unwrap();
    for bad in [
        "@drop base;",
        "@drop unknown;",
        "@layer q { @remove #win; }",
        FOCUS,
        "@layer q { @create x#win in #panel {} }",
        "@layer q { @remove #tip; @create x#tip in #panel {} }",
        "@layer q { #unknown {} }",
        "@layer x { @create y#z in #unknown {} }",
        "@layer x { @create y#z {} }",
    ] {
        assert!(s.with(bad).is_err(), "{bad}");
    }
}
#[test]
fn parser_rejects_untrusted_syntax() {
    for malformed in [
        "",
        "@layer x {",
        "@layer x { #a { a: 1; a: 2; } }",
        "@drop focus; extra",
        "@layer x { #a { a: shell($x); } }",
        "@layer x { #a { a: 99999999999999999; } }",
        "@layer x { #a { a: \"text; } }",
        "@layer x { #a { a: [today,]; } }",
    ] {
        assert!(parse(malformed).is_err(), "{malformed}");
    }
    assert!(parse(&"x".repeat(MAX_BYTES + 1)).is_err());
}
#[test]
fn frame_stream_on_complete_directives_only() {
    let a = "@layer a { #win { title: \"É;}界\"; } }";
    let b = "@drop a;";
    let mut out = vec![];
    let input = format!(" {a}\n{b}@layer truncated {{");
    let reader = std::io::BufReader::with_capacity(1, input.as_bytes());
    assert!(
        read_stream(reader, |s| {
            out.push(s);
            true
        })
        .is_err()
    );
    assert_eq!(out, [a, b]);
    assert!(read_stream(&b"}"[..], |_| panic!()).is_err());
    assert!(
        read_stream(
            format!("@{}", "a".repeat(MAX_BYTES)).as_bytes(),
            |_| panic!()
        )
        .is_err()
    );
}

#[test]
fn revision_preserves_precedence_and_rechecks_dependants() -> anyhow::Result<()> {
    let sheet = Sheet::new(ROOT)?
        .with(FOCUS)?
        .with(r#"@layer local { #tip { label: "Local"; } }"#)?;
    let revised = sheet.revised(&FOCUS.replace("Focus", "Changed"))?;
    assert_eq!(
        revised.names().collect::<Vec<_>>(),
        ["base", "focus", "local"]
    );
    assert_eq!(revised.tree, sheet.tree);
    assert_eq!(
        revised.through("focus")?.find("tip").unwrap().props["label"],
        Value::Text("Changed".into())
    );
    for invalid in [ROOT, "@drop focus;", "@layer missing {}", "@layer focus {}"] {
        assert!(sheet.revised(invalid).is_err());
    }
    assert_eq!(
        sheet.through("focus")?.find("tip").unwrap().props["label"],
        Value::Text("Focus".into())
    );
    Ok(())
}
