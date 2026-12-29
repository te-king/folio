use folio_fis::{MAX_BYTES, MAX_DEPTH, Patch, Rule, Sheet, Value, parse};

#[test]
fn tokens_preserve_contextual_words_escapes_and_order() {
    let source = r#"@ layer in {
        @create column#some-id_2 in #instance.body {
            text#title { value: "É界 \"x\" \\ {;}"; }
            count: count;
            total: count ( $items );
            value: 00042;
            options: [count, in, create];
        }
    }"#;
    let Patch::Layer(name, rules) = parse(source).unwrap() else {
        panic!()
    };
    assert_eq!(name, "in");
    let [
        Rule::Create {
            id, parent, props, ..
        },
        Rule::Create {
            parent: child_parent,
            props: child,
            ..
        },
    ] = rules.as_slice()
    else {
        panic!("expected a parent and one child")
    };
    assert_eq!(id, "some-id_2");
    assert_eq!(parent.as_deref(), Some("instance.body"));
    assert_eq!(child_parent.as_ref(), Some(id));
    assert_eq!(props["count"], Value::Name("count".into()));
    assert_eq!(props["total"], Value::Count("items".into()));
    assert_eq!(props["value"], Value::Number(42));
    assert_eq!(
        props["options"],
        Value::Names(vec!["count".into(), "in".into(), "create".into()])
    );
    assert_eq!(child["value"], Value::Text("É界 \"x\" \\ {;}".into()));
}

#[test]
fn recovery_collects_diagnostics_and_rejects_the_whole_layer() {
    let source = "@layer bad {\n  #win { title: \"É界\"; limit: ; items: ; }\n}";
    let err = parse(source).unwrap_err();
    let [first, second] = err.diagnostics.as_slice() else {
        panic!("{err}")
    };
    assert_eq!(first.span.start, source.find("; items").unwrap());
    assert_eq!(&source[first.span.clone()], ";");
    assert_eq!(first.line, 2);
    assert_eq!(
        first.column,
        "  #win { title: \"É界\"; limit: ".chars().count() + 1
    );
    assert_eq!(first.found.as_deref(), Some(";"));
    assert!(first.expected.iter().any(|item| item == "property value"));
    assert_eq!(second.span.start, source.rfind(';').unwrap());
    let sheet = Sheet::new(r#"@layer base { @create window#win {title:"Original";} }"#).unwrap();
    let rejected = sheet.with(source).unwrap_err();
    assert_eq!(rejected.downcast_ref(), Some(&err));
    assert_eq!(
        sheet.tree.find("win").unwrap().props["title"],
        Value::Text("Original".into())
    );
}

#[test]
fn diagnostics_identify_the_offending_token_or_property() {
    for (source, bad) in [
        (r#"@layer x { #win { title: "bad\q"; } }"#, "q"),
        ("@layer x { #win {a: 1; a: 2;} }", "a: 2;"),
        ("@layer x { #win {v: 4294967296;} }", "4294967296"),
        ("@layer x { #win {v: 🌱;} }", "🌱"),
        ("@layer x { @component A(a, a) { text {} } }", "a"),
        (
            "@layer x { @component A() { text {value:%bad;} } }",
            "value:%bad;",
        ),
    ] {
        let err = parse(source).unwrap_err();
        let span = err.diagnostics[0].span.clone();
        assert_eq!(span.start, source.rfind(bad).unwrap(), "{err}");
        assert_eq!(&source[span], bad, "{err}");
    }
    let truncated = "@layer x { #win { title: \"A\";";
    let err = parse(truncated).unwrap_err();
    assert_eq!(err.diagnostics[0].span, truncated.len()..truncated.len());
}

#[test]
fn syntax_is_bounded_before_expansion() {
    let nested = |depth: usize| {
        format!(
            "@layer x {{ @create row#main {{ {} {} }} }}",
            "row#child {".repeat(depth - 1),
            "}".repeat(depth - 1)
        )
    };
    assert!(parse(&nested(MAX_DEPTH)).is_ok());
    for depth in [MAX_DEPTH + 1, 1200] {
        let source = nested(depth);
        assert!(source.len() < MAX_BYTES);
        assert!(
            parse(&source)
                .unwrap_err()
                .to_string()
                .contains("nesting limit")
        );
    }
    let many = format!("@layer x {{ #win {{ {} }} }}", "bad: ;".repeat(2000));
    assert_eq!(parse(&many).unwrap_err().diagnostics.len(), 8);
    let large = format!("{}É", " ".repeat(MAX_BYTES - 1));
    let err = parse(&large).unwrap_err();
    assert_eq!(err.diagnostics[0].span.start, MAX_BYTES - 1);
    assert_eq!(parse("@drop ok;").unwrap(), Patch::Drop("ok".to_owned()));
}
