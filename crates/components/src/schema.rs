//! A host supplies only its vocabulary. The window hierarchy, panel schema,
//! property validation and transaction boundary are common to all clients.
use crate::{Fields, Panel};
use anyhow::{Context, Result, bail, ensure};
use folio_fis::{Node, Sheet, Tree, Value};

pub trait Schema: Sized {
    type Tool;
    type Intent: Copy;
    fn intent(name: &str, form: Option<&Fields>) -> Result<Self::Intent>;
    type Sidebar;
    type Body;
    type Feed: Copy + Eq;
    /// Every app exposes its current visible collection as $items.
    const ITEMS: Self::Feed;
    const NAVIGATION: &'static str;
    const CONTENT: &'static str;
    fn tool(name: &str) -> Result<Self::Tool>;
    fn sidebar(node: &Node) -> Result<Self::Sidebar>;
    fn body(node: &Node) -> Result<Self::Body>;
    fn feed(name: &str) -> Result<Self::Feed>;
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
    for &k in required {
        ensure!(n.props.contains_key(k), "missing {k} on #{}", n.id);
    }
    for k in n.props.keys() {
        ensure!(
            required.contains(&k.as_str()) || optional.contains(&k.as_str()),
            "unknown {k} on #{}",
            n.id
        );
    }
    Ok(())
}
pub fn names<T>(n: &Node, key: &str, parse: impl Fn(&str) -> Result<T>) -> Result<Vec<T>> {
    let Some(Value::Names(v)) = n.props.get(key) else {
        bail!("expected list for {key} on #{}", n.id)
    };
    let mut seen = std::collections::BTreeSet::new();
    v.iter()
        .map(|x| {
            ensure!(seen.insert(x), "duplicate {x} in {key}");
            parse(x)
        })
        .collect()
}
pub fn binding<'a>(n: &'a Node, key: &str) -> Result<&'a str> {
    let Some(Value::Binding(s)) = n.props.get(key) else {
        bail!("expected binding for {key} on #{}", n.id)
    };
    Ok(s)
}
pub fn expect_binding(n: &Node, key: &str, expected: &str) -> Result<()> {
    ensure!(
        binding(n, key)? == expected,
        "expected ${expected} for {key} on #{}",
        n.id
    );
    Ok(())
}
pub(crate) fn label(n: &Node, k: &str) -> Result<String> {
    let Some(Value::Text(s)) = n.props.get(k) else {
        bail!("expected {k} text on #{}", n.id)
    };
    ensure!(
        !s.trim().is_empty() && s.chars().count() <= 48,
        "invalid {k} on #{}",
        n.id
    );
    Ok(s.clone())
}

fn compile<S: Schema>(tree: &Tree) -> Result<Layout<S>> {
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
    properties(row, &["surface"], &[])?;
    ensure!(
        row.props["surface"] == Value::Name("paper".into()),
        "expected paper surface"
    );
    children(row, &[S::CONTENT, "panel"])?;
    let body = single(row, S::CONTENT)?;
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

/// The old layout and its revision survive any failed parse or validation.
pub struct Interface<S: Schema> {
    pub revision: u64,
    pub forms: crate::FormState,
    sheet: Sheet,
    pub layout: Layout<S>,
}
impl<S: Schema> Interface<S> {
    pub fn new(base: &str) -> Result<Self> {
        let sheet = Sheet::new(base)?;
        Ok(Self {
            revision: 0,
            forms: Default::default(),
            layout: compile(&sheet.tree)?,
            sheet,
        })
    }
    pub fn apply(&mut self, patch: &str) -> Result<()> {
        self.transaction(&[patch])
    }
    pub fn transaction(&mut self, patches: &[&str]) -> Result<()> {
        if patches.is_empty() {
            return Ok(());
        }
        // Track uninterrupted layer lifetimes even when a transaction
        // drops and reintroduces the same layer name.
        let mut retained: std::collections::BTreeSet<_> =
            self.sheet.names().map(str::to_owned).collect();
        let mut sheet = self.sheet.clone();
        for source in patches {
            sheet = sheet.with(source)?;
            retained.retain(|name| sheet.names().any(|live| live == name));
        }
        let layout = compile(&sheet.tree)?;
        self.forms.reconcile(layout.panel.as_ref(), &retained);
        self.sheet = sheet;
        self.layout = layout;
        self.revision += 1;
        Ok(())
    }
    pub fn has(&self, name: &str) -> bool {
        self.sheet.names().any(|s| s == name)
    }
    pub fn layers(&self) -> String {
        self.sheet.names().collect::<Vec<_>>().join(" → ")
    }
    /// Swap a panel and its optional built-in modifier in one transaction.
    /// A user-created dependent layer prevents the swap until removed.
    pub fn panel(
        &mut self,
        target: Option<(&str, &str)>,
        modifier: Option<(&str, &str)>,
    ) -> Result<()> {
        let current = self.layout.panel.as_ref().map(|p| p.owner.as_str());
        let mut steps = Vec::new();
        let (undo, drop);
        if let Some(owner) = current {
            if let Some((parent, name)) = modifier
                && owner == parent
                && self.has(name)
            {
                undo = format!("@drop {name};");
                steps.push(undo.as_str());
            }
            drop = format!("@drop {owner};");
            steps.push(drop.as_str());
        }
        if let Some((name, patch)) = target
            && current != Some(name)
        {
            steps.push(patch);
        }
        self.transaction(&steps)
    }
}
