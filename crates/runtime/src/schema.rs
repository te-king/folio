//! Desktop collection profile for applications with a primary view and optional panel.
use crate::{Capabilities, HIGHLIGHT_TARGET, MAX_LABEL, PANEL_PARENT, Panel};
use anyhow::{Context, Result, bail, ensure};
use folio_fis::{Node, Tree, Value};

/// Consumers can downcast validation failures without parsing display text.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SchemaError {
    #[error("missing {property} on #{node}")]
    MissingProperty { node: String, property: String },
    #[error("unknown {property} on #{node}")]
    UnknownProperty { node: String, property: String },
    #[error("expected {expected} for {property} on #{node}")]
    InvalidProperty {
        node: String,
        property: String,
        expected: String,
    },
    #[error("missing field {0}")]
    MissingField(String),
    #[error("unexpected field {0}")]
    UnexpectedField(String),
    #[error("wrong type or options for {0}")]
    InvalidField(String),
    #[error("duplicate field {0}")]
    DuplicateField(String),
    #[error("unsupported panel child {kind} on #{node}")]
    Unsupported { kind: String, node: String },
    #[error("form #{0} needs a submit button")]
    MissingSubmit(String),
}
impl SchemaError {
    pub(crate) fn invalid(node: &Node, key: &str, expected: impl Into<String>) -> Self {
        Self::InvalidProperty {
            node: node.id.clone(),
            property: key.into(),
            expected: expected.into(),
        }
    }
}

/// The desktop profile supplies the window hierarchy and panel schema.
/// Each app specifies its own vocabulary and allowed actions.
pub trait Schema: Sized {
    type Tool;
    type Intent: Copy + Eq + 'static;
    const CAPABILITIES: &'static Capabilities<Self::Feed, Self::Intent>;
    type Sidebar;
    type Body;
    type Feed: Copy + Eq + 'static;
    /// Presence of these layers also changes host controls outside the sheet.
    const CHROME_LAYERS: &'static [&'static str] = &[];
    const NAVIGATION: &'static str;
    const CONTENT: &'static str;
    fn tool(name: &str) -> Result<Self::Tool>;
    fn sidebar(node: &Node) -> Result<Self::Sidebar>;
    fn body(node: &Node) -> Result<Self::Body>;
    fn feed(name: &str) -> Result<Self::Feed> {
        Ok(Self::CAPABILITIES.binding(name)?.feed)
    }
}

#[derive(Debug, PartialEq)]
pub struct Layout<S: Schema> {
    pub title: String,
    pub tools: Vec<S::Tool>,
    pub sidebar: S::Sidebar,
    pub body: S::Body,
    pub panel: Option<Panel<S::Feed, S::Intent>>,
}

/// Enforce an exact set of required and optional properties. Optional
/// properties still have to pass the app's type/binding checks when present.
pub fn properties(n: &Node, required: &[&str], optional: &[&str]) -> Result<()> {
    check_properties(n, required, optional, &[])
}
pub(crate) fn check_properties(
    n: &Node,
    required: &[&str],
    optional: &[&str],
    layout: &[&str],
) -> Result<()> {
    for &k in required {
        ensure!(
            n.props.contains_key(k),
            SchemaError::MissingProperty {
                node: n.id.clone(),
                property: k.into()
            }
        );
    }
    for k in n.props.keys() {
        ensure!(
            required.contains(&k.as_str())
                || optional.contains(&k.as_str())
                || layout.contains(&k.as_str()),
            SchemaError::UnknownProperty {
                node: n.id.clone(),
                property: k.clone()
            }
        );
    }
    Ok(())
}
pub fn names<T>(n: &Node, key: &str, parse: impl Fn(&str) -> Result<T>) -> Result<Vec<T>> {
    let Some(Value::Names(v)) = n.props.get(key) else {
        bail!(SchemaError::invalid(n, key, "list"))
    };
    let mut seen = std::collections::BTreeSet::new();
    v.iter()
        .map(|x| {
            ensure!(
                seen.insert(x),
                SchemaError::invalid(n, key, format!("unique names, found duplicate {x}"))
            );
            parse(x)
        })
        .collect()
}
pub fn binding<'a>(n: &'a Node, key: &str) -> Result<&'a str> {
    let Some(Value::Binding(s)) = n.props.get(key) else {
        bail!(SchemaError::invalid(n, key, "binding"))
    };
    Ok(s)
}
pub fn expect_binding(n: &Node, key: &str, expected: &str) -> Result<()> {
    ensure!(
        binding(n, key)? == expected,
        SchemaError::invalid(n, key, format!("${expected}"))
    );
    Ok(())
}
pub(crate) fn label(n: &Node, k: &str) -> Result<String> {
    let Some(Value::Text(s)) = n.props.get(k) else {
        bail!(SchemaError::invalid(n, k, "text"))
    };
    ensure!(
        !s.trim().is_empty() && s.chars().count() <= MAX_LABEL,
        SchemaError::invalid(n, k, format!("1 to {MAX_LABEL} characters"))
    );
    Ok(s.clone())
}

pub(crate) fn compile<S: Schema>(tree: &Tree) -> Result<Layout<S>> {
    // Tree::resolve guarantees one root and parent-before-child ordering.
    let window = tree.nodes().next().context("missing window")?;
    ensure!(window.kind == "window", "expected window");
    properties(window, &["title", "frame"], &[])?;
    ensure!(
        window.props["frame"] == Value::Name("glass".into()),
        "unknown frame"
    );
    let children = |parent: &Node, kinds: &[&str]| -> Result<()> {
        for child in tree.children(&parent.id) {
            ensure!(
                kinds.contains(&child.kind.as_str()),
                "unexpected {} under #{}",
                child.kind,
                parent.id
            );
        }
        Ok(())
    };
    let single = |parent: &Node, kind: &str| -> Result<&Node> {
        let mut iter = tree
            .nodes()
            .filter(|n| n.kind == kind && n.parent.as_ref() == Some(&parent.id));
        let n = iter
            .next()
            .with_context(|| format!("missing {kind} under #{}", parent.id))?;
        ensure!(
            iter.next().is_none() && n.owner == "base",
            "expected a single base {kind}"
        );
        Ok(n)
    };
    children(window, &["header", "sidebar", "row"])?;
    let bar = single(window, "header")?;
    children(bar, &[])?;
    properties(bar, &["navigation", "actions"], &[])?;
    expect_binding(bar, "navigation", S::NAVIGATION)?;
    let nav = single(window, "sidebar")?;
    children(nav, &[])?;
    let row = single(window, "row")?;
    ensure!(row.id == PANEL_PARENT, "expected row#workspace");
    properties(row, &["surface"], &[])?;
    ensure!(
        row.props["surface"] == Value::Name("paper".into()),
        "expected paper surface"
    );
    children(row, &[S::CONTENT, "panel"])?;
    let body = single(row, S::CONTENT)?;
    ensure!(body.id == HIGHLIGHT_TARGET, "expected {}#grid", S::CONTENT);
    children(body, &[])?;
    let mut panel = None;
    for p in tree.children(&row.id).filter(|n| n.kind == "panel") {
        ensure!(panel.is_none(), "only one side panel fits");
        ensure!(p.owner != "base", "panels must be dismissible layers");
        panel = Some(Panel::compile::<S>(tree, p)?);
    }
    Ok(Layout {
        title: label(window, "title")?,
        tools: names(bar, "actions", S::tool)?,
        sidebar: S::sidebar(nav)?,
        body: S::body(body)?,
        panel,
    })
}
