//! Compare a sheet to a small independent model of last-writer-wins properties.
use folio_fis::{ExpansionError, LayerError, Sheet, Value, read_stream};
use proptest::{prelude::*, test_runner::TestCaseResult};

const BASE: &str = r#"@layer base { @create window#win { title:"Base"; } }"#;

proptest! {
    #[test]
    fn layers_are_reversible_and_fail_atomically(
        ops in prop::collection::vec((0u8..5, 0u8..6, 0u16..1000), 1..32)
    ) {
        check_layers(ops)?;
    }

    #[test]
    fn streamed_statements_survive_escaped_unicode_and_arbitrary_buffers(
        text in prop::collection::vec(prop::sample::select(
            vec!['é', '界', '👩', '"', '\\', ';', '{', '}']
        ), 0..60),
        capacity in 1usize..17,
    ) {
        check_stream(text, capacity)?;
    }
}

fn check_layers(ops: Vec<(u8, u8, u16)>) -> TestCaseResult {
    let mut sheet = Sheet::new(BASE).unwrap();
    let mut model = Vec::<(u8, u16)>::new();
    for (op, id, n) in ops {
        let at = model.iter().position(|&(key, _)| key == id);
        let (source, valid) = match op {
            0 | 1 => (
                format!(
                    r#"@layer l{id} {{ #win {{title:"{n}";}} @create text#item{id} in #win {{value:"{n}";}} }}"#
                ),
                at.is_none(),
            ),
            2 => (format!("@drop l{id};"), at.is_some()),
            3 => (
                format!("@layer bad {{ @create text#t{id} in #missing {{}} }}"),
                false,
            ),
            _ => ("@layer bad { @remove #win; }".to_owned(), false),
        };
        let old = sheet.tree.clone();
        let result = sheet.with(&source);
        prop_assert_eq!(result.is_ok(), valid, "input {}", source);
        if let Ok(next) = result {
            match at {
                Some(i) => {
                    model.remove(i);
                }
                None => model.push((id, n)),
            }
            sheet = next;
        } else {
            prop_assert_eq!(&sheet.tree, &old);
        }
        let title = model
            .last()
            .map_or("Base".to_owned(), |(_, n)| n.to_string());
        prop_assert_eq!(
            &sheet.tree.find("win").unwrap().props["title"],
            &Value::Text(title)
        );
        prop_assert_eq!(sheet.tree.nodes().count(), model.len() + 1);
        for &(key, value) in &model {
            let node = sheet.tree.find(&format!("item{key}")).unwrap();
            prop_assert_eq!(&node.owner, &format!("l{key}"));
            prop_assert_eq!(&node.props["value"], &Value::Text(value.to_string()));
        }
    }
    for (key, _) in model {
        sheet = sheet.with(&format!("@drop l{key};")).unwrap();
    }
    prop_assert_eq!(sheet.tree, Sheet::new(BASE).unwrap().tree);
    Ok(())
}

fn check_stream(text: Vec<char>, capacity: usize) -> TestCaseResult {
    let text: String = text.into_iter().collect();
    let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
    let patch = format!(r#"@layer live {{ #win {{ title:"{escaped}"; }} }}"#);
    let stream = format!("{patch}\n@drop live;");
    let mut out = vec![];
    read_stream(
        std::io::BufReader::with_capacity(capacity, stream.as_bytes()),
        |s| {
            out.push(s);
            true
        },
    )
    .unwrap();
    prop_assert_eq!(&out, &[patch, "@drop live;".to_string()]);
    let updated = Sheet::new(BASE).unwrap().with(&out[0]).unwrap();
    prop_assert_eq!(
        &updated.tree.find("win").unwrap().props["title"],
        &Value::Text(text)
    );
    Ok(())
}

#[test]
fn callers_can_distinguish_expansion_from_resolution() {
    let sheet = Sheet::new(BASE).unwrap();
    let creation = sheet
        .with("@layer a { @create Unknown#demo in #win {} }")
        .unwrap_err();
    assert_eq!(
        creation.downcast_ref(),
        Some(&ExpansionError::Undefined("Unknown".into()))
    );
    let dependency = sheet.with("@layer a { @remove #missing; }").unwrap_err();
    assert_eq!(
        dependency.downcast_ref(),
        Some(&LayerError::MissingTarget {
            id: "missing".into(),
            layer: "a".into()
        })
    );
}
