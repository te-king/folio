//! The untrusted part of a Folio document. Validate tokens before any browser
//! error recovery, then let the host render only typed content.
mod bindings;
mod grants;
mod number;
use anyhow::{Context, Result, bail, ensure};
pub use bindings::{Expression, Live, Number, Text, Values};
pub use grants::{Grant, Instructions};
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
pub use number::{Decimal, numbers};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

pub const MAX_HTML: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
pub enum Block {
    Paragraph(String),
    Number(Number),
    Text(Text),
    Property(String),
    Collection(String),
    Invoke(String),
    Calculation(Expression, String),
    Conditional(Expression, String),
    /// What an element of the window shows, and a caption.
    Live(u32, String),
    /// Offer to do something with an element of the window.
    Act {
        element: u32,
        /// What to put into it. Otherwise it is pressed.
        with: Option<Source>,
        caption: String,
    },
}
/// Where a value for the window comes from.
#[derive(Debug, PartialEq, Eq)]
pub enum Source {
    /// A text field of the panel.
    Field(String),
    Calculation(Expression),
}
/// What a panel can do with an element, besides showing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Show,
    Press,
    /// Replace its text.
    Write,
    /// Set its number.
    Set,
}
pub type Elements = BTreeMap<u32, Use>;
#[derive(Debug, PartialEq, Eq)]
pub struct Panel {
    pub title: String,
    pub blocks: Vec<Block>,
}
impl Panel {
    /// App-provided metrics share the same expression language as data-calc.
    pub fn add_local_metric(&mut self, expression: &str, label: String) -> Result<()> {
        ensure!(self.blocks.len() < 16, "Too many controls");
        let expr = Expression::parse(expression, &self.blocks, &Elements::new())?;
        self.blocks
            .push(Block::Calculation(expr, clean(&label, 40)?));
        Ok(())
    }
    /// The elements of the window that this panel refers to.
    pub fn links(&self) -> BTreeSet<u32> {
        let mut links = BTreeSet::new();
        for block in &self.blocks {
            match block {
                Block::Live(id, _) => {
                    links.insert(*id);
                }
                Block::Act { element, with, .. } => {
                    links.insert(*element);
                    if let Some(Source::Calculation(e)) = with {
                        e.links(&mut links);
                    }
                }
                Block::Calculation(e, _) | Block::Conditional(e, _) => e.links(&mut links),
                _ => {}
            }
        }
        links
    }
}
/// The request when nobody asked for anything.
pub const SUGGEST: &str = "Suggest one small panel that helps the user with what this window shows now. Return the current panel unchanged if it still helps. Return <aside hidden></aside> unless a panel would save real work.";

/// `window` is a description of what the window shows, if the user lets Folio
/// watch it.
pub fn prompt(request: &str, current: Option<&str>, window: Option<&str>) -> String {
    let current = current.unwrap_or("none");
    let window = window.map_or_else(String::new, |w| {
        format!("What the window shows, one element per line:\n{w}\n")
    });
    format!("{window}Current panel definition: {current}\nRequest: {request}")
}

type Attrs = BTreeMap<String, String>;
#[derive(Debug, PartialEq)]
enum Part {
    Open(String, Attrs),
    Close(String),
    Text(String),
    Invalid,
}
#[derive(Default)]
struct Sink(RefCell<Vec<Part>>);
impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut out = self.0.borrow_mut();
        match token {
            Token::TagToken(t)
                if t.kind == StartTag && (!t.self_closing || &*t.name == "input") =>
            {
                out.push(Part::Open(
                    t.name.to_string(),
                    t.attrs
                        .into_iter()
                        .map(|a| (a.name.local.to_string(), a.value.to_string()))
                        .collect(),
                ))
            }
            Token::TagToken(t) if t.kind != StartTag && !t.self_closing && t.attrs.is_empty() => {
                out.push(Part::Close(t.name.to_string()))
            }
            Token::CharacterTokens(s) => match out.last_mut() {
                Some(Part::Text(prev)) => prev.push_str(&s),
                _ => out.push(Part::Text(s.to_string())),
            },
            Token::EOFToken => {}
            _ => out.push(Part::Invalid),
        }
        TokenSinkResult::Continue
    }
}
struct Fragment(std::iter::Peekable<std::vec::IntoIter<Part>>);
impl Fragment {
    fn new(html: &str) -> Result<Self> {
        ensure!(html.len() <= MAX_HTML, "Panel is too long");
        let input = BufferQueue::default();
        input.push_back(html.into());
        let tokenizer = Tokenizer::new(Sink::default(), Default::default());
        let _ = tokenizer.feed(&input);
        tokenizer.end();
        let mut tokens = tokenizer.sink.0.into_inner();
        tokens.retain(|t| !matches!(t,Part::Text(s) if s.trim().is_empty()));
        Ok(Self(tokens.into_iter().peekable()))
    }
    fn open(&mut self, expected: &str) -> Result<Attrs> {
        match self.0.next() {
            Some(Part::Open(name, attrs)) if name == expected => Ok(attrs),
            _ => bail!("Expected <{expected}>"),
        }
    }
    fn close(&mut self, tag: &str) -> Result<()> {
        ensure!(
            self.0.next() == Some(Part::Close(tag.into())),
            "Expected </{tag}>"
        );
        Ok(())
    }
    fn label(&mut self, tag: &str, max: usize) -> Result<String> {
        let Some(Part::Text(text)) = self.0.next() else {
            bail!("Expected plain text in <{tag}>")
        };
        self.close(tag)?;
        clean(&text, max)
    }
}
fn clean(s: &str, max: usize) -> Result<String> {
    let s = s.trim();
    ensure!(
        !s.is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control),
        "Invalid panel text"
    );
    Ok(s.to_owned())
}
fn expression_attr(mut attrs: Attrs, key: &str) -> Result<String> {
    ensure!(attrs.len() == 1, "Expected only {key}");
    attrs.remove(key).context("Missing expression")
}
/// From its number, such as #12.
fn element(text: &str, elements: &Elements) -> Result<(u32, Use)> {
    let id = text.strip_prefix('#').and_then(|id| id.parse().ok());
    let found = id.and_then(|id| Some((id, *elements.get(&id)?)));
    found.context("No such element in the window")
}
fn only(attrs: Attrs, key: &str) -> Result<String> {
    ensure!(attrs.len() == 1, "Expected only {key}");
    clean(attrs.get(key).context("Missing attribute")?, 48)
}

/// Names bind only against the grants of one app snapshot, and the host alone
/// supplies labels, defaults and constraints. Without grants a panel can hold
/// only its own text and fields.
/// None is an explicit dismissal. Errors leave the current panel intact.
pub fn parse(html: &str, grants: &[Grant]) -> Result<Option<Panel>> {
    parse_live(html, grants, &Elements::new())
}
/// The same for a panel that can also refer to these elements of its window.
pub fn parse_live(html: &str, grants: &[Grant], elements: &Elements) -> Result<Option<Panel>> {
    Grant::validate(grants)?;
    let mut f = Fragment::new(html)?;
    let attrs = f.open("aside")?;
    let panel = if attrs.len() == 1 && attrs.get("hidden").is_some_and(String::is_empty) {
        None
    } else {
        let title = only(attrs, "aria-label")?;
        let mut blocks = Vec::new();
        let mut bound = std::collections::HashSet::new();
        while let Some(Part::Open(tag, _)) = f.0.peek() {
            let tag = tag.clone();
            ensure!(blocks.len() < 16, "Too many controls");
            let attrs = f.open(&tag)?;
            if attrs.contains_key("data-bind") || attrs.contains_key("data-invoke") {
                let key = only(
                    attrs,
                    if tag == "button" {
                        "data-invoke"
                    } else {
                        "data-bind"
                    },
                )?;
                ensure!(!bound.contains(&key), "Repeated binding");
                let grant = grants
                    .iter()
                    .find(|g| g.name() == key)
                    .context("No grant for this binding")?;
                let block = match (tag.as_str(), grant) {
                    ("input", Grant::Number(n)) => Block::Number(n.clone()),
                    ("input", Grant::Property { .. }) => Block::Property(key.clone()),
                    ("ol", Grant::Collection { .. }) => {
                        f.close("ol")?;
                        Block::Collection(key.clone())
                    }
                    ("button", Grant::Action { inputs, .. }) => {
                        ensure!(
                            inputs.iter().all(|k| bound.contains(k)),
                            "Missing action input"
                        );
                        f.close("button")?;
                        Block::Invoke(key.clone())
                    }
                    _ => bail!("Wrong element for grant"),
                };
                bound.insert(key);
                blocks.push(block);
                continue;
            }
            blocks.push(match tag.as_str() {
                "label" if attrs.is_empty() => {
                    let Some(Part::Text(text)) = f.0.next() else {
                        bail!("Expected a field label")
                    };
                    let field = bindings::parse_field(clean(&text, 40)?, f.open("input")?)?;
                    let name = bindings::field_name(&field).expect("a field has a name");
                    ensure!(
                        !blocks.iter().any(|b| bindings::field_name(b) == Some(name)),
                        "Duplicate name"
                    );
                    ensure!(
                        !grants.iter().any(|g| g.name() == name),
                        "A local field cannot shadow a binding"
                    );
                    f.close("label")?;
                    field
                }
                "output" if attrs.contains_key("data-live") => {
                    let (id, _) = element(&expression_attr(attrs, "data-live")?, elements)?;
                    Block::Live(id, f.label("output", 40)?)
                }
                "button" if attrs.contains_key("data-press") => {
                    let (id, can) = element(&expression_attr(attrs, "data-press")?, elements)?;
                    ensure!(can == Use::Press, "This element cannot be pressed");
                    Block::Act {
                        element: id,
                        with: None,
                        caption: f.label("button", 40)?,
                    }
                }
                "button" if attrs.contains_key("data-fill") => {
                    let mut attrs = attrs;
                    let target = attrs.remove("data-fill").expect("checked above");
                    let (id, can) = element(&target, elements)?;
                    let with = expression_attr(attrs, "data-with")?;
                    let text = blocks
                        .iter()
                        .any(|b| matches!(b, Block::Text(t) if t.name == with));
                    let with = match can {
                        Use::Write if text => Source::Field(with),
                        Use::Write | Use::Set => {
                            Source::Calculation(Expression::parse(&with, &blocks, elements)?)
                        }
                        Use::Show | Use::Press => bail!("This element cannot be filled"),
                    };
                    Block::Act {
                        element: id,
                        with: Some(with),
                        caption: f.label("button", 40)?,
                    }
                }
                "output" => {
                    let expr = expression_attr(attrs, "data-calc")?;
                    let expr = Expression::parse(&expr, &blocks, elements)?;
                    Block::Calculation(expr, f.label("output", 40)?)
                }
                "p" if attrs.contains_key("data-if") => {
                    let expr = expression_attr(attrs, "data-if")?;
                    let expr = Expression::parse(&expr, &blocks, elements)?;
                    Block::Conditional(expr, f.label("p", 160)?)
                }
                "p" if attrs.is_empty() => Block::Paragraph(f.label("p", 160)?),
                _ => bail!("Unsupported panel element"),
            });
        }
        ensure!(!blocks.is_empty(), "Empty panel");
        Some(Panel { title, blocks })
    };
    f.close("aside")?;
    ensure!(f.0.next().is_none(), "Unexpected markup after panel");
    Ok(panel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragments_and_dismissal() {
        let src = r#"<aside aria-label="Focus &amp; plan"><p>One</p><p>Two</p></aside>"#;
        assert_eq!(
            parse(src, &[]).unwrap().unwrap(),
            Panel {
                title: "Focus & plan".into(),
                blocks: vec![
                    Block::Paragraph("One".into()),
                    Block::Paragraph("Two".into())
                ]
            }
        );
        assert_eq!(parse("<aside hidden></aside>", &[]).unwrap(), None);
        assert!(
            Instructions::new(&[], false)
                .system
                .contains("has no access to app data")
        );
    }
    #[test]
    fn rejects_recovery_and_privileged_markup() {
        for inner in [
            "<p data-if='1' data-if='2'>a</p>",
            "<script>alert(1)</script>",
            "<img src=x>",
            "<folio-surface></folio-surface>",
            "<p style='display:none'>a</p>",
            "<p>hi",
            "<ol></ol>",
            "<p>a</p></aside><aside hidden>",
            "<form><input name=query><button>Go</button></form>",
            "<button data-action=delete>Go</button>",
            "<label>A<input type=text name=a onclick=x></label>",
            "<label>A<input type=text name=Bad></label>",
            "<label>A<input type=password name=a></label>",
            "<label>A<input type=text name=a></label><label>B<input type=text name=a></label>",
            "<label>A<input type=text name=a></label><output data-calc='a + 1'>B</output>",
        ] {
            assert!(
                parse(&format!("<aside aria-label='Hi'>{inner}</aside>"), &[]).is_err(),
                "{inner}"
            );
        }
        assert!(parse(&" ".repeat(MAX_HTML + 1), &[]).is_err());
    }

    #[test]
    fn bound_names_are_scoped_and_cannot_be_redeclared_or_reconfigured() -> Result<()> {
        let grants = [Grant::Number(Number {
            name: "price".into(),
            label: "Price".into(),
            min: 1,
            max: 20,
            step: 1,
            initial: 5,
        })];
        let wrap = |body: &str| format!("<aside aria-label='Cost'>{body}</aside>");
        let valid = wrap("<input data-bind='price'><output data-calc='price*2'>Pair</output>");
        assert!(parse(&valid, &[]).is_err());
        let mut panel = parse(&valid, &grants)?.unwrap();
        assert!(panel.add_local_metric("images", "Files".into()).is_err());
        assert!(panel.add_local_metric("price + 1", "Each".into()).is_ok());
        let mut values = Values::new(&panel, None);
        values.adjust(&panel, "price", true)?;
        let Block::Calculation(expr, _) = &panel.blocks[1] else {
            panic!()
        };
        assert_eq!(expr.evaluate(&values), Decimal::whole(12));
        for body in [
            "<input data-bind='other'>",
            "<input data-bind='price' value='10'>",
            "<input data-bind='price'><input data-bind='price'>",
            "<input data-bind='price' data-action='confirm-change'>",
            "<button data-action='confirm-change'>Apply</button>",
            "<label>Fake<input type='number' name='price' min='1' max='9' step='1' value='6'></label>",
            "<label>Fake<input type='text' name='price'></label>",
            "<output data-calc='price'>Leak</output>",
        ] {
            assert!(parse(&wrap(body), &grants).is_err(), "{body}");
        }
        Ok(())
    }
}
