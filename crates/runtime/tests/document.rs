//! A complete headless host with one editable document and no desktop schema.
use anyhow::{Context, Result, ensure};
use folio_fis::{Tree, Value};
use folio_runtime::{Profile, Runtime, expect_binding, properties};

const BASE: &str = r#"@layer base {
    @create document#note { value: $draft; wrap: on; }
}"#;

struct Document;
struct Presentation {
    wrap: bool,
    hint: Option<String>,
}

impl Profile for Document {
    type Output = Presentation;

    fn compile(tree: &Tree) -> Result<Presentation> {
        let mut nodes = tree.nodes();
        let root = nodes.next().context("missing document")?;
        ensure!(root.kind == "document" && root.id == "note" && root.owner == "base");
        properties(root, &["value", "wrap"], &[])?;
        expect_binding(root, "value", "draft")?;
        let wrap = match &root.props["wrap"] {
            Value::Name(name) if name == "on" || name == "off" => name == "on",
            _ => anyhow::bail!("expected on or off"),
        };
        let hint = if let Some(child) = nodes.next() {
            ensure!(child.kind == "hint" && child.parent.as_deref() == Some("note"));
            properties(child, &["text"], &[])?;
            let Value::Text(text) = &child.props["text"] else {
                anyhow::bail!("expected a literal hint")
            };
            Some(text.clone())
        } else {
            None
        };
        ensure!(nodes.next().is_none(), "only one hint is allowed");
        Ok(Presentation { wrap, hint })
    }
}

struct Editor {
    ui: Runtime<Document>,
    draft: String,
}

impl Editor {
    fn apply(&mut self, changes: &[&str]) -> Result<()> {
        self.ui = self.ui.with_patches(changes)?.next;
        Ok(())
    }
}

#[test]
fn editing_survives_adding_and_dropping_a_hint() -> Result<()> {
    let mut editor = Editor {
        ui: Runtime::new(BASE)?,
        draft: "Notes".into(),
    };
    editor.apply(&[r#"@layer writing {
        #note { wrap: off; }
        @create hint#tip in #note { text: "Keep the first line short"; }
    }"#])?;
    assert!(!editor.ui.layout.wrap);
    assert_eq!(
        editor.ui.layout.hint.as_deref(),
        Some("Keep the first line short")
    );
    editor.draft.push_str(" for tomorrow");
    editor.apply(&["@drop writing;"])?;
    assert!(editor.ui.layout.wrap);
    assert!(editor.ui.layout.hint.is_none());
    assert_eq!(editor.ui.revision, 2);
    assert_eq!(editor.draft, "Notes for tomorrow");
    Ok(())
}

#[test]
fn invalid_composition_cannot_redirect_or_replace_the_draft() -> Result<()> {
    let mut editor = Editor {
        ui: Runtime::new(BASE)?,
        draft: "Private".into(),
    };
    for bad in [
        "@layer bad { #note { value: $items; } }",
        "@layer bad { #note { value: \"replace\"; } }",
        "@layer bad { @create button#send in #note { action: $send; } }",
    ] {
        assert!(
            editor
                .apply(&["@layer nowrap { #note { wrap: off; } }", bad])
                .is_err()
        );
        assert_eq!(editor.ui.layers(), "base");
        assert_eq!(editor.ui.revision, 0);
        assert!(editor.ui.layout.wrap);
        assert_eq!(editor.draft, "Private");
    }
    Ok(())
}
