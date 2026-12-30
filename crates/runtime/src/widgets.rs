//! Compile nested content and bind only actions the host understands.
use crate::{Schema, SchemaError, binding, names, properties, schema::label};
use anyhow::{Result, bail, ensure};
use folio_fis::{MAX_DEPTH, Node, Tree, Value};
use std::collections::BTreeMap;

/// Maximum number of rows any FIS list can request from a host feed.
pub const MAX_LIST_ROWS: u32 = 10;

#[derive(Debug, PartialEq)]
pub struct Panel<F, I> {
    pub owner: String,
    pub title: String,
    pub children: Vec<Element<F>>,
    pub controls: Vec<Control<I>>,
    pub requests: Vec<(F, usize)>,
    pub forms: Vec<Form<I>>,
}

#[derive(Debug, PartialEq)]
pub struct Form<I> {
    pub key: Identity,
    pub name: String,
    pub submit: I,
}
#[derive(Debug, PartialEq)]
pub struct Element<F> {
    pub key: Identity,
    pub widget: Widget<F>,
    pub basis: Option<u16>,
    pub grow: u8,
}

#[derive(Debug, PartialEq)]
pub enum Widget<F> {
    Group {
        row: bool,
        gap: u32,
        children: Vec<Element<F>>,
    },
    Text {
        value: String,
        heading: bool,
    },
    Metric {
        label: String,
        singular: Option<String>,
        feed: F,
    },
    List {
        limit: usize,
        feed: F,
    },
    Control(usize),
}
#[derive(Debug, PartialEq, Clone, PartialOrd, Ord, Eq, Hash)]
pub struct Identity {
    pub owner: String,
    pub id: String,
}
impl From<&Node> for Identity {
    fn from(node: &Node) -> Self {
        Self {
            owner: node.owner.clone(),
            id: node.id.clone(),
        }
    }
}
#[derive(Debug, PartialEq)]
pub struct Control<I> {
    pub key: Identity,
    pub label: String,
    pub form: Option<usize>,
    pub kind: Kind<I>,
}
#[derive(Debug, PartialEq)]
pub enum Kind<I> {
    Field { name: String, field: Field },
    Button { action: Action<I>, primary: bool },
}
#[derive(Debug, PartialEq)]
pub enum Action<I> {
    Submit,
    Reset,
    Invoke(I),
}
#[derive(Debug, PartialEq)]
pub enum Field {
    Input { placeholder: String, required: bool },
    Choice(Vec<String>),
    Toggle(bool),
}

/// An action signature is checked before publication, including every choice.
/// Names here are semantic keys scoped to the form, independent of visual IDs.
#[derive(Clone, Copy, Debug)]
pub enum Type<'a> {
    Text,
    Choice(&'a [&'a str]),
    Toggle,
}
#[derive(Default)]
pub(crate) struct Fields<'a>(BTreeMap<&'a str, &'a Field>);
impl Fields<'_> {
    pub(crate) fn check(&self, signature: &[crate::FieldSpec]) -> Result<()> {
        for spec in signature.iter().filter(|s| !s.optional) {
            let name = spec.name;
            ensure!(
                self.0.contains_key(name),
                SchemaError::MissingField(name.into())
            )
        }
        for (&name, field) in &self.0 {
            let spec = signature
                .iter()
                .find(|s| s.name == name)
                .ok_or_else(|| SchemaError::UnexpectedField(name.into()))?;
            match (field, spec.kind) {
                (Field::Input { .. }, Type::Text) | (Field::Toggle(_), Type::Toggle) => {}
                (Field::Choice(options), Type::Choice(allowed))
                    if options.iter().all(|k| allowed.contains(&k.as_str())) => {}
                _ => bail!(SchemaError::InvalidField(name.into())),
            }
        }
        Ok(())
    }
}

fn name<'a>(n: &'a Node, k: &str) -> Result<&'a str> {
    match n.props.get(k) {
        Some(Value::Name(v)) => Ok(v),
        _ => bail!(SchemaError::invalid(n, k, "name")),
    }
}
fn flag(n: &Node, k: &str) -> Result<bool> {
    if !n.props.contains_key(k) {
        return Ok(false);
    }
    match name(n, k)? {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => bail!(SchemaError::invalid(n, k, "boolean")),
    }
}
fn gap(n: &Node) -> Result<u32> {
    match n.props.get("gap") {
        None => Ok(10),
        Some(Value::Number(x @ 0..=24)) => Ok(*x),
        _ => bail!(SchemaError::invalid(n, "gap", "0 to 24")),
    }
}
fn feed<S: Schema>(s: &str) -> Result<S::Feed> {
    if s == "items" {
        Ok(S::CAPABILITIES.items)
    } else {
        S::feed(s)
    }
}
impl<F: Copy, I: Copy> Panel<F, I> {
    pub fn is_flow(&self) -> bool {
        use Widget::*;
        let mut items = self.children.iter().map(|e| &e.widget).peekable();
        if matches!(items.peek(), Some(Metric { .. })) {
            items.next();
        }
        if matches!(items.peek(), Some(List { .. })) {
            items.next();
        }
        items.next().is_some()
    }
    pub fn metric(&self) -> Option<(&str, F)> {
        self.children.iter().find_map(|e| {
            if let Widget::Metric { label, feed, .. } = &e.widget {
                Some((label.as_str(), *feed))
            } else {
                None
            }
        })
    }
    pub fn singular(&self) -> Option<&str> {
        self.children.iter().find_map(|e| {
            if let Widget::Metric { singular, .. } = &e.widget {
                singular.as_deref()
            } else {
                None
            }
        })
    }
    pub fn list(&self) -> Option<(usize, F)> {
        self.children.iter().find_map(|e| {
            if let Widget::List { limit, feed } = &e.widget {
                Some((*limit, *feed))
            } else {
                None
            }
        })
    }
    pub fn control(&self, id: &str) -> Option<usize> {
        self.controls.iter().position(|c| c.key.id == id)
    }
}
impl<F: Copy + 'static, I: Copy + 'static> Panel<F, I> {
    pub(crate) fn compile<S: Schema<Feed = F, Intent = I>>(tree: &Tree, p: &Node) -> Result<Self>
    where
        F: Eq,
    {
        properties(p, &["title"], &[])?;
        let mut result = Self {
            owner: p.owner.clone(),
            title: label(p, "title")?,
            children: vec![],
            controls: vec![],
            requests: vec![],
            forms: vec![],
        };
        result.children = result.group::<S>(tree, p, None, 0)?;
        result.requests = feed_requests(&result.children);
        Ok(result)
    }
    fn group<S: Schema<Feed = F, Intent = I>>(
        &mut self,
        tree: &Tree,
        parent: &Node,
        form: Option<usize>,
        depth: usize,
    ) -> Result<Vec<Element<F>>> {
        ensure!(
            depth <= MAX_DEPTH,
            "layout nesting exceeds {MAX_DEPTH} levels"
        );
        let mut nodes = vec![];
        for n in tree.children(&parent.id) {
            ensure!(
                S::CAPABILITIES.components.contains(&n.kind.as_str()),
                SchemaError::Unsupported {
                    node: n.id.clone(),
                    kind: n.kind.clone()
                }
            );
            let leaf = || {
                ensure!(
                    tree.children(&n.id).next().is_none(),
                    "unexpected child of #{}",
                    n.id
                );
                Ok(()) as Result<()>
            };
            // Only direct children of a row participate in horizontal flex sizing.
            let sizing: &[&str] = if parent.kind == "row" {
                &["basis", "grow"]
            } else {
                &[]
            };
            let check = |required: &[&str], optional: &[&str]| {
                crate::schema::check_properties(n, required, optional, sizing)
            };
            let basis = match n.props.get("basis") {
                None => None,
                Some(Value::Number(v @ 80..=640)) => Some(*v as u16),
                _ => bail!(SchemaError::invalid(n, "basis", "80 to 640")),
            };
            let grow = match n.props.get("grow") {
                None => 1,
                Some(Value::Number(v @ 1..=12)) => *v as u8,
                _ => bail!(SchemaError::invalid(n, "grow", "1 to 12")),
            };
            let widget = match n.kind.as_str() {
                "row" | "column" => {
                    check(&[], &["gap"])?;
                    Widget::Group {
                        row: n.kind == "row",
                        gap: gap(n)?,
                        children: self.group::<S>(tree, n, form, depth + 1)?,
                    }
                }
                "form" => {
                    ensure!(form.is_none(), "forms cannot be nested");
                    check(&["submit"], &["gap"])?;
                    let index = self.forms.len();
                    let start = self.controls.len();
                    let children = self.group::<S>(tree, n, Some(index), depth + 1)?;
                    let mut fields = Fields::default();
                    let mut submits = false;
                    for control in &self.controls[start..] {
                        match &control.kind {
                            Kind::Field { name, field } => ensure!(
                                fields.0.insert(name, field).is_none(),
                                SchemaError::DuplicateField(name.clone())
                            ),
                            Kind::Button {
                                action: Action::Submit,
                                ..
                            } => submits = true,
                            _ => {}
                        }
                    }
                    ensure!(submits, SchemaError::MissingSubmit(n.id.clone()));
                    self.forms.push(Form {
                        key: Identity::from(n),
                        name: name(n, "submit")?.to_owned(),
                        submit: S::CAPABILITIES.intent(name(n, "submit")?, Some(&fields))?,
                    });
                    Widget::Group {
                        row: false,
                        gap: gap(n)?,
                        children,
                    }
                }
                "text" => {
                    leaf()?;
                    check(&["value"], &["heading"])?;
                    Widget::Text {
                        value: label(n, "value")?,
                        heading: flag(n, "heading")?,
                    }
                }
                "metric" => {
                    leaf()?;
                    check(&["label", "value"], &["singular"])?;
                    let Value::Count(s) = &n.props["value"] else {
                        bail!("expected count binding")
                    };
                    let singular = n
                        .props
                        .contains_key("singular")
                        .then(|| label(n, "singular"))
                        .transpose()?;
                    Widget::Metric {
                        label: label(n, "label")?,
                        singular,
                        feed: feed::<S>(s)?,
                    }
                }
                "list" => {
                    leaf()?;
                    check(&["items", "limit"], &[])?;
                    let Value::Number(limit @ 1..=MAX_LIST_ROWS) = n.props["limit"] else {
                        bail!(SchemaError::invalid(
                            n,
                            "limit",
                            format!("1 to {MAX_LIST_ROWS}")
                        ))
                    };
                    Widget::List {
                        limit: limit as usize,
                        feed: feed::<S>(binding(n, "items")?)?,
                    }
                }
                _ => {
                    leaf()?;
                    let kind = match n.kind.as_str() {
                        "button" => {
                            check(&["label", "action"], &["primary"])?;
                            let action = match name(n, "action")? {
                                "submit" if form.is_some() => Action::Submit,
                                "reset" if form.is_some() => Action::Reset,
                                "submit" | "reset" => bail!("form action outside form"),
                                a => Action::Invoke(S::CAPABILITIES.intent(a, None)?),
                            };
                            Kind::Button {
                                action,
                                primary: flag(n, "primary")?,
                            }
                        }
                        "input" | "choice" | "toggle" => {
                            ensure!(form.is_some(), "field outside form");
                            let field = match n.kind.as_str() {
                                "input" => {
                                    check(&["name", "label"], &["required", "placeholder"])?;
                                    let placeholder = if n.props.contains_key("placeholder") {
                                        label(n, "placeholder")?
                                    } else {
                                        String::new()
                                    };
                                    Field::Input {
                                        placeholder,
                                        required: flag(n, "required")?,
                                    }
                                }
                                "choice" => {
                                    check(&["name", "label", "options"], &[])?;
                                    let options = names(n, "options", |s| Ok(s.to_owned()))?;
                                    ensure!(
                                        (2..=4).contains(&options.len()),
                                        SchemaError::invalid(n, "options", "two to four options")
                                    );
                                    Field::Choice(options)
                                }
                                _ => {
                                    check(&["name", "label"], &["checked"])?;
                                    Field::Toggle(flag(n, "checked")?)
                                }
                            };
                            Kind::Field {
                                name: name(n, "name")?.into(),
                                field,
                            }
                        }
                        _ => bail!(SchemaError::Unsupported {
                            node: n.id.clone(),
                            kind: n.kind.clone()
                        }),
                    };
                    let index = self.controls.len();
                    self.controls.push(Control {
                        key: Identity::from(n),
                        label: label(n, "label")?,
                        form,
                        kind,
                    });
                    Widget::Control(index)
                }
            };
            nodes.push(Element {
                key: Identity::from(n),
                widget,
                basis,
                grow,
            })
        }
        Ok(nodes)
    }
}

// Plan requests once at validation. Redraws only fetch current data.
pub fn feed_requests<F: Copy + Eq>(children: &[Element<F>]) -> Vec<(F, usize)> {
    fn requests<F: Copy + Eq>(children: &[Element<F>], out: &mut Vec<(F, usize)>) {
        for child in children {
            let (key, limit) = match &child.widget {
                Widget::Group { children, .. } => {
                    requests(children, out);
                    continue;
                }
                Widget::List { feed, limit } => (*feed, *limit),
                Widget::Metric { feed, .. } => (*feed, 0),
                _ => continue,
            };
            if let Some((_, n)) = out.iter_mut().find(|(f, _)| *f == key) {
                *n = (*n).max(limit);
            } else {
                out.push((key, limit));
            }
        }
    }

    let mut out = vec![];
    requests(children, &mut out);
    out
}
