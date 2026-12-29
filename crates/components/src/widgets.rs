//! Compile nested content and bind only actions the host understands.
use crate::{Schema, SchemaError, binding, names, properties, schema::label};
use anyhow::{Result, bail, ensure};
use folio_fis::{MAX_DEPTH, Node, Tree, Value};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq)]
pub struct Panel<F, I> {
    pub owner: String,
    pub title: String,
    pub(crate) children: Vec<Widget<F>>,
    pub(crate) controls: Vec<Control<I>>,
    pub(crate) forms: Vec<I>,
}
#[derive(Debug, PartialEq)]
pub(crate) enum Widget<F> {
    Group {
        row: bool,
        gap: u32,
        children: Vec<Self>,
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
#[derive(Debug, PartialEq, Clone, PartialOrd, Ord, Eq)]
pub(crate) struct Identity {
    pub owner: String,
    pub id: String,
}
#[derive(Debug, PartialEq)]
pub(crate) struct Control<I> {
    pub key: Identity,
    pub label: String,
    pub form: Option<usize>,
    pub kind: Kind<I>,
}
#[derive(Debug, PartialEq)]
pub(crate) enum Kind<I> {
    Field { name: String, field: Field },
    Button { action: Action<I>, primary: bool },
}
#[derive(Debug, PartialEq)]
pub(crate) enum Action<I> {
    Submit,
    Reset,
    Invoke(I),
}
#[derive(Debug, PartialEq)]
pub(crate) enum Field {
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
pub struct Fields<'a>(BTreeMap<&'a str, &'a Field>);
impl Fields<'_> {
    pub fn check(&self, required: &[(&str, Type)], optional: &[(&str, Type)]) -> Result<()> {
        for (name, _) in required {
            ensure!(
                self.0.contains_key(name),
                SchemaError::MissingField((*name).into())
            )
        }
        for (&name, field) in &self.0 {
            let &(_, ty) = required
                .iter()
                .chain(optional)
                .find(|(k, _)| *k == name)
                .ok_or_else(|| SchemaError::UnexpectedField(name.into()))?;
            match (field, ty) {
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
        Ok(S::ITEMS)
    } else {
        S::feed(s)
    }
}
impl<F: Copy, I: Copy> Panel<F, I> {
    pub fn is_flow(&self) -> bool {
        use Widget::*;
        !matches!(
            self.children.as_slice(),
            [] | [Metric { .. }] | [List { .. }] | [Metric { .. }, List { .. }]
        )
    }
    pub fn metric(&self) -> Option<(&str, F)> {
        self.children.iter().find_map(|w| {
            if let Widget::Metric { label, feed, .. } = w {
                Some((label.as_str(), *feed))
            } else {
                None
            }
        })
    }
    pub fn singular(&self) -> Option<&str> {
        self.children.iter().find_map(|w| {
            if let Widget::Metric { singular, .. } = w {
                singular.as_deref()
            } else {
                None
            }
        })
    }
    pub fn list(&self) -> Option<(usize, F)> {
        self.children.iter().find_map(|w| {
            if let Widget::List { limit, feed } = w {
                Some((*limit, *feed))
            } else {
                None
            }
        })
    }
    pub fn control(&self, id: &str) -> Option<usize> {
        self.controls.iter().position(|c| c.key.id == id)
    }
    pub(crate) fn compile<S: Schema<Feed = F, Intent = I>>(tree: &Tree, p: &Node) -> Result<Self> {
        properties(p, &["title"], &[])?;
        let mut result = Self {
            owner: p.owner.clone(),
            title: label(p, "title")?,
            children: vec![],
            controls: vec![],
            forms: vec![],
        };
        result.children = result.group::<S>(tree, p, None, 0)?;
        Ok(result)
    }
    fn group<S: Schema<Feed = F, Intent = I>>(
        &mut self,
        tree: &Tree,
        parent: &Node,
        form: Option<usize>,
        depth: usize,
    ) -> Result<Vec<Widget<F>>> {
        ensure!(
            depth <= MAX_DEPTH,
            "layout nesting exceeds {MAX_DEPTH} levels"
        );
        let mut nodes = vec![];
        for n in tree.children(&parent.id) {
            let leaf = || {
                ensure!(
                    tree.children(&n.id).next().is_none(),
                    "unexpected child of #{}",
                    n.id
                );
                Ok(()) as Result<()>
            };
            let widget = match n.kind.as_str() {
                "row" | "column" => {
                    properties(n, &[], &["gap"])?;
                    Widget::Group {
                        row: n.kind == "row",
                        gap: gap(n)?,
                        children: self.group::<S>(tree, n, form, depth + 1)?,
                    }
                }
                "form" => {
                    ensure!(form.is_none(), "forms cannot be nested");
                    properties(n, &["submit"], &["gap"])?;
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
                    self.forms
                        .push(S::intent(name(n, "submit")?, Some(&fields))?);
                    Widget::Group {
                        row: false,
                        gap: gap(n)?,
                        children,
                    }
                }
                "text" => {
                    leaf()?;
                    properties(n, &["value"], &["heading"])?;
                    Widget::Text {
                        value: label(n, "value")?,
                        heading: flag(n, "heading")?,
                    }
                }
                "metric" => {
                    leaf()?;
                    properties(n, &["label", "value"], &["singular"])?;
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
                    properties(n, &["items", "limit"], &[])?;
                    let Value::Number(limit @ 1..=10) = n.props["limit"] else {
                        bail!(SchemaError::invalid(n, "limit", "1 to 10"))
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
                            properties(n, &["label", "action"], &["primary"])?;
                            let action = match name(n, "action")? {
                                "submit" if form.is_some() => Action::Submit,
                                "reset" if form.is_some() => Action::Reset,
                                "submit" | "reset" => bail!("form action outside form"),
                                a => Action::Invoke(S::intent(a, None)?),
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
                                    properties(
                                        n,
                                        &["name", "label"],
                                        &["required", "placeholder"],
                                    )?;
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
                                    properties(n, &["name", "label", "options"], &[])?;
                                    let options = names(n, "options", |s| Ok(s.to_owned()))?;
                                    ensure!(
                                        (2..=4).contains(&options.len()),
                                        SchemaError::invalid(n, "options", "two to four options")
                                    );
                                    Field::Choice(options)
                                }
                                _ => {
                                    properties(n, &["name", "label"], &["checked"])?;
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
                        key: Identity {
                            owner: n.owner.clone(),
                            id: n.id.clone(),
                        },
                        label: label(n, "label")?,
                        form,
                        kind,
                    });
                    Widget::Control(index)
                }
            };
            nodes.push(widget)
        }
        Ok(nodes)
    }
}
