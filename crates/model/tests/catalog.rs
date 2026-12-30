use anyhow::Result;
use folio_calendar_profile::{self as cal, CalendarSchema};
use folio_files_profile::{self as files, FilesSchema};
use folio_model::{Mode, catalog};
use folio_runtime::{Runtime, Schema};
use serde_json::json;

fn exercise<S: Schema>(base: &str) -> Result<()> {
    let runtime = Runtime::<S>::new(base)?;
    let guide = Mode::Fis.instructions::<S>();
    assert!(guide.format.is_none());
    let text = &guide.system;
    let start = text.find("@layer").unwrap();
    let example = &text[start..text.find("\nLabels up to").unwrap()];
    runtime.propose(example)?;
    let metric = text.lines().find(|s| s.starts_with("metric#")).unwrap();
    let highlight = text
        .split_once("before @create: ")
        .unwrap()
        .1
        .split_once(" Allowed:")
        .unwrap()
        .0;
    runtime.propose(
        &example
            .replace("@create", &format!("{highlight} @create"))
            .replace("list#", &format!("{metric} list#")),
    )?;
    let plan = Mode::Plan.instructions::<S>();
    let constrained = Mode::Constrained.instructions::<S>();
    assert!(plan.format.is_none());
    let example = plan.system.lines().find(|s| s.starts_with('{')).unwrap();
    runtime.propose(&Mode::Constrained.decode::<S>(example)?)?;
    assert_eq!(plan.system, constrained.system);
    let schema = constrained.format.unwrap();
    let keys = &schema["oneOf"][1]["properties"]["panel"]["properties"];
    let vocab = catalog::<S>();
    assert_eq!(vocab["app"], S::CAPABILITIES.app);
    let show = |panel| {
        let source =
            Mode::Constrained.decode::<S>(&json!({"op":"show","panel":panel}).to_string())?;
        runtime.propose(&source)
    };
    for spec in S::CAPABILITIES.feeds {
        let name = spec.name;
        assert!(text.contains(&format!("${name}")));
        assert!(
            keys["count"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!(name))
        );
        let proposal =
            show(json!({"title":"Collection","count":name,"list":{"feed":name,"limit":10}}))?;
        let panel = proposal.transition.next.layout.panel.unwrap();
        assert!(panel.requests == [(spec.feed, 10)]);
        assert_eq!(
            show(json!({"title":"Highlight","highlight":name})).is_ok(),
            spec.highlight
        );
        assert_eq!(
            keys["highlight"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!(name)),
            spec.highlight
        );
    }
    for spec in S::CAPABILITIES.actions {
        let name = spec.name;
        assert!(text.contains(name));
        if spec.fields.is_some() {
            // Compile the exact examples with every optional field to catch ID collisions.
            let prefix = format!("form#{name} ");
            let snippet = text.lines().find(|s| s.starts_with(&prefix)).unwrap();
            let extras = text
                .lines()
                .filter_map(|line| line.strip_prefix(&format!("Optional inside #{name}: ")))
                .collect::<Vec<_>>()
                .join(" ");
            let full = snippet.replace("button#go", &format!("{extras} button#go"));
            let source = format!(
                r#"@layer assistant {{ @create panel#info in #workspace {{ title: "Test"; {full} }} }}"#
            );
            let result = runtime.propose(&source)?;
            assert!(result.transition.next.layout.panel.unwrap().forms[0].submit == spec.intent);
            let result = show(json!({"title":"Form","form":{"action":name,"caption":spec.label}}))?;
            assert!(result.transition.next.layout.panel.unwrap().forms[0].submit == spec.intent);
        } else {
            show(json!({"title":"Actions","button":name}))?;
        }
    }
    Ok(())
}

#[test]
fn every_advertised_example_compiles_in_the_app_that_owns_it() -> Result<()> {
    exercise::<CalendarSchema>(cal::BASE)?;
    exercise::<FilesSchema>(files::BASE)
}

#[test]
fn schema_conformance_is_never_trusted() {
    for bad in [
        r#"{"op":"dismiss","panel":{}}"#,
        r#"{"op":"unsupported","command":"save"}"#,
        r#"{"op":"unsupported","op":"dismiss"}"#,
        r#"{"op":"dismiss"} {}"#,
        r#"{"op":"show","panel":{"title":"x","count":null}}"#,
        r#"{"op":"show","panel":{"title":"x","count":"gaps"}}"#,
        r#"{"op":"show","panel":{"title":"x","highlight":"largest"}}"#,
        r#"{"op":"show","panel":{"title":"x","button":"filter"}}"#,
        r#"{"op":"show","panel":{"title":"x","button":"today"}}"#,
        r#"{"op":"show","panel":{"title":"x","form":{"action":"grid","caption":"Apply"}}}"#,
        r#"{"op":"show","panel":{"title":"x","form":{"action":"filter","caption":"ok","query":"data"}}}"#,
        r#"{"op":"show","panel":{"title":"x","list":{"feed":"images","limit":11}}}"#,
        r#"{"op":"show","panel":{"title":"x","list":{"feed":"images","limit":0}}}"#,
        r#"{"op":"show","panel":{"title":"x","title":"y"}}"#,
        r#"{"op":"show","panel":{"title":"  "}}"#,
        r#"{"op":"show","panel":{"title":"a\nb"}}"#,
        "@drop assistant;",
    ] {
        for mode in [Mode::Plan, Mode::Constrained] {
            assert!(mode.decode::<FilesSchema>(bad).is_err(), "{bad}");
        }
    }
}

#[test]
fn untrusted_text_can_only_be_a_label() -> Result<()> {
    let label = r#"\"; } @drop base; { 🎵"#;
    let plan =
        json!({"op":"show","panel":{"title":label, "form":{"action":"filter","caption":label}}});
    let source = Mode::Constrained.decode::<FilesSchema>(&plan.to_string())?;
    let proposal = Runtime::<FilesSchema>::new(files::BASE)?.propose(&source)?;
    let panel = proposal.transition.next.layout.panel.unwrap();
    assert_eq!(panel.title, label);
    assert_eq!(panel.controls[1].label, label);
    assert!(
        Mode::Plan
            .decode::<FilesSchema>(&plan.to_string().replace('🎵', &"x".repeat(49)))
            .is_err()
    );
    Ok(())
}
