use folio_fis::{Sheet, Value, parse, read_stream};
const BASE: &str = r#"@layer base {
 @component Label(copy) { text { value:%copy; } }
 @create window#win { title:"Demo"; }
}"#;
const LIB: &str = r#"@layer lib {
 @component Pair(copy,source) {
    column {
        Label#caption {copy:%copy;}
        list#rows {items:%source;limit:3;}
    }
 }
}"#;
const USE: &str = r#"@layer cards {
 @create panel#p in #win {
    Pair#first {copy:"One";source:$a;}
    Pair#second {copy:"Two";source:$b;}
 }
}"#;
#[test]
fn instances_are_scoped_and_definitions_have_dependencies() {
    let s = Sheet::new(BASE)
        .unwrap()
        .with(LIB)
        .unwrap()
        .with(USE)
        .unwrap();
    assert_eq!(
        s.tree.find("first.caption").unwrap().props["value"],
        Value::Text("One".into())
    );
    assert_eq!(
        s.tree.find("second.rows").unwrap().props["items"],
        Value::Binding("b".into())
    );
    assert_eq!(
        s.tree.find("first.caption").unwrap().parent.as_deref(),
        Some("first")
    );
    assert!(s.with("@drop lib;").is_err());
    let o = s
        .with("@layer tweak {#first.rows {limit:1;} @remove #second;}")
        .unwrap();
    assert_eq!(
        o.tree.find("first.rows").unwrap().props["limit"],
        Value::Number(1)
    );
    assert!(o.tree.find("second.caption").is_none());
    assert_eq!(o.with("@drop tweak;").unwrap().tree, s.tree);
    assert_eq!(
        s.with("@drop cards;")
            .unwrap()
            .with("@drop lib;")
            .unwrap()
            .tree,
        Sheet::new(BASE).unwrap().tree
    );
}
#[test]
fn substitution_does_not_execute_text_or_split_frames() {
    let patch = r#"@layer x { @create Label#safe in #win { copy:"É\";} @drop base; \\ "; } }"#;
    let mut out = vec![];
    read_stream(
        std::io::BufReader::with_capacity(1, patch.as_bytes()),
        |x| {
            out.push(x);
            true
        },
    )
    .unwrap();
    assert_eq!(out, [patch]);
    let s = Sheet::new(BASE).unwrap().with(patch).unwrap();
    assert_eq!(
        s.tree.find("safe").unwrap().props["value"],
        Value::Text("É\";} @drop base; \\ ".into())
    );
}
#[test]
fn reject_ambiguous_and_unbounded_definitions() {
    let s = Sheet::new(BASE).unwrap();
    for body in [
        "@component X() { X {} }",
        "@component X() { Missing {} }",
        "@component X(a,a) { text {} }",
        "@component X() { text {value:%missing;} }",
        "@component Label() { text {} }",
        "@component X() { row { text#a {} text#a {} } }",
        "@create Label#one in #win {}",
        "@create Label#one in #win {copy:1; extra:1;}",
        "@create text#one in #win {value:%copy;}",
        "@create text#one.caption in #win {}",
    ] {
        assert!(
            s.with(&format!("@layer bad {{ {body} }}")).is_err(),
            "{body}"
        );
    }
    let deep = format!(
        "@layer deep {{ @create row#r in #win {{ {} {} }} }}",
        "row#inner {".repeat(100),
        "}".repeat(100)
    );
    assert!(parse(&deep).is_err());
    let mut fan = String::from("@layer grow { @component C0() { text {} }");
    for i in 1..=11 {
        let n = i - 1;
        fan.push_str(&format!(
            "@component C{i}() {{ row {{ C{n}#x {{}} C{n}#y {{}} }} }}"
        ))
    }
    fan.push_str("@create C11#big in #win {} }");
    assert!(parse(&fan).unwrap().expanded().is_err());
}

#[test]
fn cumulative_parameter_copies_have_a_budget() {
    let args = (0..160).map(|n| format!("p{n}:%copy;")).collect::<String>();
    let big = "a".repeat(8000);
    let patch = format!(
        "@layer x {{ @component Fan(copy) {{ text {{ {args} }} }} @create Fan#f in #win {{copy:\"{big}\";}} }}"
    );
    assert!(
        parse(&patch)
            .unwrap()
            .expanded()
            .unwrap_err()
            .to_string()
            .contains("too large")
    );
}
