//! A bounded, declarative subset of Folio Interface Sheets.
//! The host validates the resolved tree against its own component schema.
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;

mod expand;
mod parse;
pub use parse::{Diagnostic, ParseError, parse};

pub const MAX_BYTES: usize = 16 * 1024;
pub const MAX_LAYERS: usize = 32;
pub const MAX_DEPTH: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Parameter(String),
    Number(u32),
    Name(String),
    Binding(String),
    Count(String),
    Names(Vec<String>),
}
pub type Properties = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    Define {
        name: String,
        parameters: Vec<String>,
        body: Vec<Rule>,
    },
    Create {
        kind: String,
        id: String,
        parent: Option<String>,
        props: Properties,
    },
    Set(String, Properties),
    Remove(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Patch {
    Layer(String, Vec<Rule>),
    Drop(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub kind: String,
    pub id: String,
    pub parent: Option<String>,
    pub owner: String,
    pub props: Properties,
}
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Tree(Vec<Node>);
impl Tree {
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.0.iter()
    }
    pub fn find(&self, id: &str) -> Option<&Node> {
        self.nodes().find(|n| n.id == id)
    }
    pub fn children<'a>(&'a self, parent: &'a str) -> impl Iterator<Item = &'a Node> {
        self.nodes()
            .filter(move |n| n.parent.as_deref() == Some(parent))
    }
    fn resolve(layers: &[(String, Vec<Rule>)]) -> Result<Self> {
        let mut tree = Tree::default();
        let mut owners = BTreeMap::new();
        let mut definitions = expand::Definitions::default();
        for (owner, rules) in layers {
            for rule in &definitions.expand(rules)? {
                match rule {
                    Rule::Define { .. } => unreachable!("definition in expanded rules"),
                    Rule::Create {
                        kind,
                        id,
                        parent,
                        props,
                    } => {
                        ensure!(
                            owners.insert(id.clone(), owner).is_none(),
                            "duplicate id #{id}"
                        );
                        if let Some(p) = parent {
                            ensure!(
                                tree.find(p).is_some(),
                                "missing parent #{p} in layer {owner}"
                            );
                        } else {
                            ensure!(
                                tree.0.is_empty() && owner == "base",
                                "only base may define a root"
                            );
                        }
                        ensure!(tree.0.len() < 256, "component limit exceeded");
                        tree.0.push(Node {
                            kind: kind.clone(),
                            id: id.clone(),
                            parent: parent.clone(),
                            owner: owner.clone(),
                            props: props.clone(),
                        });
                    }
                    Rule::Set(id, props) => {
                        let target = tree
                            .0
                            .iter_mut()
                            .find(|n| n.id == *id)
                            .with_context(|| format!("missing #{id} in layer {owner}"))?;
                        target.props.extend(props.clone());
                    }
                    Rule::Remove(id) => {
                        let target = tree
                            .find(id)
                            .with_context(|| format!("missing #{id} in layer {owner}"))?;
                        ensure!(target.owner != "base", "cannot remove base component #{id}");
                        // Children always follow their parents in creation order.
                        let mut hidden = std::collections::BTreeSet::from([id.clone()]);
                        tree.0.retain(|n| {
                            if n.parent.as_ref().is_some_and(|p| hidden.contains(p)) {
                                hidden.insert(n.id.clone());
                            }
                            !hidden.contains(&n.id)
                        });
                    }
                }
            }
        }
        ensure!(!tree.0.is_empty(), "empty application");
        Ok(tree)
    }
}

/// Immutable snapshots make failed parses, dependency checks and host
/// validation non-destructive. Commit by replacing the previous snapshot.
#[derive(Debug, Clone)]
pub struct Sheet {
    layers: Vec<(String, Vec<Rule>)>,
    pub tree: Tree,
}
impl Sheet {
    pub fn new(base: &str) -> Result<Self> {
        let Patch::Layer(name, rules) = parse(base)? else {
            bail!("expected base layer")
        };
        ensure!(name == "base", "expected base layer");
        let layers = vec![(name, rules)];
        Ok(Self {
            tree: Tree::resolve(&layers)?,
            layers,
        })
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.layers.iter().map(|l| l.0.as_str())
    }
    pub fn with(&self, source: &str) -> Result<Self> {
        let mut layers = self.layers.clone();
        match parse(source)? {
            Patch::Layer(name, rules) => {
                ensure!(
                    !self.names().any(|n| n == name),
                    "layer {name} already exists"
                );
                ensure!(layers.len() < MAX_LAYERS, "layer limit exceeded");
                layers.push((name, rules));
            }
            Patch::Drop(name) => {
                ensure!(name != "base", "cannot drop base");
                let pos = layers
                    .iter()
                    .position(|l| l.0 == name)
                    .context("unknown layer")?;
                layers.remove(pos);
            }
        }
        Ok(Self {
            tree: Tree::resolve(&layers)?,
            layers,
        })
    }
}

/// Frame complete statements from a byte stream. A model may split UTF-8,
/// nested declarations or quoted punctuation across arbitrary writes.
/// Oversize and malformed frames fail closed instead of executing a suffix.
pub fn read_stream(
    reader: impl std::io::BufRead,
    mut send: impl FnMut(String) -> bool,
) -> Result<()> {
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for byte in reader.bytes() {
        let b = byte?;
        if buf.is_empty() && b.is_ascii_whitespace() {
            continue;
        }
        ensure!(
            buf.len() < MAX_BYTES,
            "streamed patch exceeded {MAX_BYTES} bytes"
        );
        buf.push(b);
        if quoted {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                quoted = false;
            }
            continue;
        }
        if b == b'"' {
            quoted = true;
            continue;
        }
        match b {
            b'{' => depth += 1,
            b'}' => depth = depth.checked_sub(1).context("unmatched }")?,
            _ => {}
        }
        if depth == 0
            && matches!(b, b'}' | b';')
            && !send(String::from_utf8(std::mem::take(&mut buf))?)
        {
            return Ok(());
        }
    }
    ensure!(buf.is_empty(), "truncated FIS statement");
    Ok(())
}
