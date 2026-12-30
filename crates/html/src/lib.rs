//! The untrusted part of a Folio document. Validate tokens before any browser
//! error recovery, then let the host render only typed, app-scoped content.
mod bindings;
mod grants;
mod model;
use anyhow::{Context, Result, bail, ensure};
pub use bindings::{Expression, Number, Values};
pub use grants::{Grant, Inspection};
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
pub use model::{ModelReply, ModelRequest, PanelScope};
use std::{cell::RefCell, collections::BTreeMap};

pub const MAX_ROWS: usize = 10;
pub const MAX_HTML: usize = 4096;

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
/// A closed set of provider grants issued by the host, never by the fragment.
/// Each profile defines readable collections and approved form intents.
pub enum Capabilities {
    Local,
    Calendar,
    Files,
}

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum FileFeed {
    Images,
    Folders,
    Entries,
    Largest,
}

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum Feed {
    Gaps,
    Events,
    Files(FileFeed),
}
impl Feed {
    /// The same key is used in the instructions, markup and review.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Gaps => "gaps",
            Self::Events => "events",
            Self::Files(FileFeed::Images) => "images",
            Self::Files(FileFeed::Folders) => "folders",
            Self::Files(FileFeed::Entries) => "entries",
            Self::Files(FileFeed::Largest) => "largest",
        }
    }

    const fn named(self) -> (&'static str, Self) {
        (self.name(), self)
    }
}

impl Capabilities {
    pub fn feeds(self) -> &'static [(&'static str, Feed)] {
        use FileFeed::*;
        match self {
            Self::Local => &[],
            Self::Calendar => const { &[Feed::Gaps.named(), Feed::Events.named()] },
            Self::Files => {
                const {
                    &[
                        Feed::Files(Images).named(),
                        Feed::Files(Entries).named(),
                        Feed::Files(Folders).named(),
                        Feed::Files(Largest).named(),
                    ]
                }
            }
        }
    }
    fn feed(self, name: &str) -> Result<Feed> {
        self.feeds()
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, v)| *v)
            .context("Unknown collection for this app")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Block {
    Paragraph(String),
    /// A local field declared by the fragment.
    Number(Number),
    /// A writable integer resolved from an explicit app binding.
    BoundNumber(Number),
    Property(String),
    Collection(String),
    Invoke(String),
    Calculation(Expression, String),
    Conditional(Expression, String),
    BoundList(Feed, String),
    Rename {
        start: String,
        initial: String,
        placeholder: String,
        submit: String,
    },
    Count(Feed, String),
    List(Feed, usize),
    Filter {
        placeholder: String,
        submit: String,
    },
    Draft {
        placeholder: String,
        submit: String,
    },
}
#[derive(Debug, PartialEq, Eq)]
pub struct Panel {
    pub title: String,
    pub highlight: Option<Feed>,
    pub blocks: Vec<Block>,
}
impl Panel {
    /// App-provided metrics share the same expression language as data-calc.
    pub fn add_local_metric(&mut self, expression: &str, label: String) -> Result<()> {
        ensure!(self.blocks.len() < 16, "Too many controls");
        let expr = Expression::parse(expression, Capabilities::Local, &self.blocks)?;
        self.blocks
            .push(Block::Calculation(expr, clean(&label, 40)?));
        Ok(())
    }
    pub fn field(&self) -> Option<&'static str> {
        self.blocks.iter().find_map(|b| match b {
            Block::Draft { .. } => Some("title"),
            Block::Rename { .. } => Some("prefix"),
            Block::Filter { .. } => Some("query"),
            _ => None,
        })
    }
}
pub struct Instructions {
    pub system: String,
    pub format: Option<serde_json::Value>,
}
impl Capabilities {
    pub fn instructions(self) -> Instructions {
        let names = self
            .feeds()
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
            .join(", ");
        let Some(&(example, _)) = self.feeds().first() else {
            return Instructions{system:r#"Return a single <aside aria-label="Forecast"> with up to 16 children, or <aside hidden></aside> to dismiss. Local calculator only. No access to app data, files, actions, scripts or styles. REFUSE unsupported requests. Use a short <p>Note</p>, numbers such as <label>Seats<input type="number" name="seats" min="1" max="100" step="1" value="10"></label>, <output data-calc="seats * 50">Cost</output> and <p data-if="seats > 50">Large group</p>. Use earlier numbers and integer arithmetic + - * / and comparisons only. Keep existing controls on edits unless asked to remove them."#.into(),format:None};
        };
        let extras = match self {
            Self::Local => "",
            Self::Calendar => {
                r#"Optional attribute on aside: data-highlight="gaps". To review an event use this form instead of filter:
<form data-action="draft"><input name="title" placeholder="Event title" required><button>Review</button></form>"#
            }
            Self::Files => {
                r#"Optional attribute on aside: data-highlight="images" (or "folders"). To preview numbering up to ten images declare a positive number field called start, then <form data-action="rename" data-start="start"><input name="prefix" placeholder="Prefix" value="Photo"><button>Review names</button></form>. Disk files are read-only."#
            }
        };
        Instructions {
            system: format!(
                r#"Return only a complete HTML aside for {self:?}. Available collections: {names}.
Example: <aside aria-label="Results"><output data-count="{example}">Total</output><ol data-feed="{example}" data-limit="3"></ol></aside>
Use only requested controls. One list, form, plain paragraph and count per panel. Up to 16 children.
<p>Short description</p>
<output data-count="{example}">Label</output>
<ol data-feed="{example}" data-limit="3"></ol>
<form data-action="filter"><input name="query" placeholder="Search"><button>Filter</button></form>
{extras}
For local calculations declare numbers first: <label>Seats<input type="number" name="seats" min="1" max="10" step="1" value="3"></label>
Use earlier numbers or collection counts by name in <output data-calc="seats * 50">Cost</output> or <p data-if="seats > 5">Large group</p>. Integer + - * / and comparisons only. A list limit can also use an earlier number bounded to 1–10.
Use a limit from 1 to {MAX_ROWS}. The app fills the list and count. Never make up records. Keep existing controls on edits unless asked to remove them. No other attributes, links, scripts, styles or markdown. To dismiss return <aside hidden></aside>. For unsupported requests return REFUSE."#
            ),
            format: None,
        }
    }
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
fn only(attrs: Attrs, key: &str) -> Result<String> {
    ensure!(attrs.len() == 1, "Expected only {key}");
    clean(attrs.get(key).context("Missing attribute")?, 48)
}

/// None is an explicit dismissal. Errors leave the current panel intact.
pub fn parse(app: Capabilities, html: &str) -> Result<Option<Panel>> {
    parse_fragment(app, html, &[])
}
/// Bind names only against the capabilities of this specific app snapshot.
/// Labels, defaults and constraints are exclusively supplied by the host.
pub fn parse_bound(html: &str, controls: &[Number]) -> Result<Option<Panel>> {
    ensure!(controls.len() <= 8, "Too many controls");
    let grants = controls
        .iter()
        .cloned()
        .map(Grant::Number)
        .collect::<Vec<_>>();
    parse_granted(html, &grants)
}
pub fn parse_granted(html: &str, grants: &[Grant]) -> Result<Option<Panel>> {
    Grant::validate(grants)?;
    parse_fragment(Capabilities::Local, html, grants)
}
fn parse_fragment(app: Capabilities, html: &str, grants: &[Grant]) -> Result<Option<Panel>> {
    let mut f = Fragment::new(html)?;
    let mut attrs = f.open("aside")?;
    let panel = if attrs.len() == 1 && attrs.get("hidden").is_some_and(String::is_empty) {
        None
    } else {
        let highlight = attrs
            .remove("data-highlight")
            .map(|name| app.feed(&name))
            .transpose()?;
        ensure!(
            matches!(
                highlight,
                None | Some(Feed::Gaps | Feed::Files(FileFeed::Images | FileFeed::Folders))
            ),
            "Unsupported highlight"
        );
        let title = only(attrs, "aria-label")?;
        let mut blocks = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut bound = std::collections::HashSet::new();
        while let Some(Part::Open(tag, _)) = f.0.peek() {
            let tag = tag.clone();
            ensure!(blocks.len() < 16, "Too many controls");
            let mut attrs = f.open(&tag)?;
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
                    ("input", Grant::Number(n)) => Block::BoundNumber(n.clone()),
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
            if tag != "label"
                && tag != "input"
                && !attrs.contains_key("data-calc")
                && !attrs.contains_key("data-if")
            {
                ensure!(seen.insert(tag.clone()), "Repeated <{tag}>");
            }
            blocks.push(match tag.as_str() {
                "label" if attrs.is_empty() => {
                    let Some(Part::Text(text)) = f.0.next() else {
                        bail!("Expected a field label")
                    };
                    let number = Number::parse(clean(&text, 40)?, f.open("input")?, app, &blocks)?;
                    ensure!(
                        !grants.iter().any(|g| g.name() == number.name),
                        "A local field cannot shadow a binding"
                    );
                    f.close("label")?;
                    Block::Number(number)
                }
                "output" if attrs.contains_key("data-calc") => {
                    let expr =
                        Expression::parse(&expression_attr(attrs, "data-calc")?, app, &blocks)?;
                    Block::Calculation(expr, f.label("output", 40)?)
                }
                "p" if attrs.contains_key("data-if") => {
                    let expr =
                        Expression::parse(&expression_attr(attrs, "data-if")?, app, &blocks)?;
                    Block::Conditional(expr, f.label("p", 160)?)
                }
                "p" if attrs.is_empty() => Block::Paragraph(f.label("p", 160)?),
                "output" => Block::Count(
                    app.feed(&only(attrs, "data-count")?)?,
                    f.label("output", 40)?,
                ),
                "ol" => {
                    let limit = attrs.remove("data-limit").context("Missing list limit")?;
                    let feed = app.feed(&only(attrs, "data-feed")?)?;
                    f.close("ol")?;
                    if let Some(n) = bindings::field(&blocks, &limit) {
                        ensure!(
                            n.min >= 1 && n.max <= MAX_ROWS as i64,
                            "Limit field outside row budget"
                        );
                        Block::BoundList(feed, limit)
                    } else {
                        let n = limit.parse()?;
                        ensure!((1..=MAX_ROWS).contains(&n), "Invalid list limit");
                        Block::List(feed, n)
                    }
                }
                "form" if attrs.get("data-action").is_some_and(|a| a == "rename") => {
                    ensure!(app == Capabilities::Files, "Files only");
                    attrs.remove("data-action");
                    let start = only(attrs, "data-start")?;
                    ensure!(
                        bindings::field(&blocks, &start)
                            .is_some_and(|n| n.min >= 1 && n.max <= 9999),
                        "Expected a positive starting number"
                    );
                    let mut input = f.open("input")?;
                    ensure!(
                        input.remove("name").as_deref() == Some("prefix"),
                        "Expected prefix"
                    );
                    let initial = clean(&input.remove("value").context("Missing prefix")?, 32)?;
                    let placeholder = only(input, "placeholder")?;
                    ensure!(f.open("button")?.is_empty(), "Unexpected button attributes");
                    let submit = f.label("button", 24)?;
                    f.close("form")?;
                    Block::Rename {
                        start,
                        initial,
                        placeholder,
                        submit,
                    }
                }
                "form" => {
                    let draft = match only(attrs, "data-action")?.as_str() {
                        "draft" if app == Capabilities::Calendar => true,
                        "filter" if app != Capabilities::Local => false,
                        _ => bail!("Unsupported form"),
                    };
                    let mut input = f.open("input")?;
                    let field = if draft { "title" } else { "query" };
                    ensure!(
                        input.remove("name").as_deref() == Some(field),
                        "Wrong field for this form"
                    );
                    if draft {
                        ensure!(
                            input
                                .remove("required")
                                .is_some_and(|v| v.is_empty() || v == "required"),
                            "Title must be required"
                        );
                    }
                    let placeholder = only(input, "placeholder")?;
                    let button = f.open("button")?;
                    ensure!(
                        button.is_empty() || only(button, "type")? == "submit",
                        "Expected a submit button"
                    );
                    let submit = f.label("button", 24)?;
                    f.close("form")?;
                    if draft {
                        Block::Draft {
                            placeholder,
                            submit,
                        }
                    } else {
                        Block::Filter {
                            placeholder,
                            submit,
                        }
                    }
                }
                _ => bail!("Unsupported panel element"),
            });
        }
        ensure!(!blocks.is_empty(), "Empty panel");
        Some(Panel {
            title,
            highlight,
            blocks,
        })
    };
    f.close("aside")?;
    ensure!(f.0.next().is_none(), "Unexpected markup after panel");
    Ok(panel)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_fragments_and_dismissal() {
        let src = r#"<aside aria-label="Focus &amp; plan"><ol data-limit="2" data-feed="gaps"></ol></aside>"#;
        assert_eq!(
            parse(Capabilities::Calendar, src).unwrap().unwrap(),
            Panel {
                highlight: None,
                title: "Focus & plan".into(),
                blocks: vec![Block::List(Feed::Gaps, 2)]
            }
        );
        assert!(parse(Capabilities::Files, src).is_err());
        assert_eq!(
            parse(Capabilities::Files, "<aside hidden></aside>").unwrap(),
            None
        );
    }
    #[test]
    fn rejects_recovery_and_privileged_markup() {
        for inner in [
            r#"<ol data-feed="gaps" data-feed="events" data-limit="2"></ol>"#,
            "<script>alert(1)</script>",
            "<img src=x>",
            "<folio-surface></folio-surface>",
            "<p style='display:none'>a</p>",
            "<p>hi",
            "<p>a</p><p>b</p>",
            "<ol data-feed=gaps data-limit=11></ol>",
            "<p>a</p></aside><aside hidden>",
            "<form data-action=filter><input name=query placeholder=x><button data-action=delete>Go</button></form>",
        ] {
            assert!(
                parse(
                    Capabilities::Calendar,
                    &format!("<aside aria-label='Hi'>{inner}</aside>")
                )
                .is_err(),
                "{inner}"
            );
        }
        assert!(parse(Capabilities::Calendar, &" ".repeat(MAX_HTML + 1)).is_err());
    }
}

#[cfg(test)]
mod local_tests {
    use super::*;
    #[test]
    fn local_profile_never_acquires_app_data_or_forms() {
        assert!(Capabilities::Local.feeds().is_empty());
        assert!(
            Capabilities::Local
                .instructions()
                .system
                .contains("Local calculator")
        );
        assert!(
            parse(
                Capabilities::Local,
                include_str!("../../../examples/tickets.html")
            )
            .is_ok()
        );
        for src in [
            include_str!("../../../examples/images.html"),
            include_str!("../../../examples/rename.html"),
            include_str!("../../../examples/plan.html"),
            "<aside aria-label='test'><form data-action='filter'><input name='query' placeholder='x'><button>OK</button></form></aside>",
            "<aside aria-label='x'><output data-calc='images'>Photos</output></aside>",
        ] {
            assert!(parse(Capabilities::Local, src).is_err());
        }
    }
}

#[cfg(test)]
mod binding_tests {
    use super::*;

    #[test]
    fn local_numbers_do_not_gain_app_access_by_name() -> Result<()> {
        let local = r#"<aside aria-label="Local"><label>Price<input type="number" name="price" min="1" max="20" step="1" value="5"></label></aside>"#;
        let panel = parse(Capabilities::Local, local)?.unwrap();
        assert!(!panel.has_binding("price"));
        assert_eq!(panel.blocks[0].binding_name(), None);
        Ok(())
    }

    #[test]
    fn bound_names_are_scoped_and_cannot_be_redeclared_or_reconfigured() -> Result<()> {
        let controls = [Number {
            name: "price".into(),
            label: "Price".into(),
            min: 1,
            max: 20,
            step: 1,
            initial: 5,
        }];
        let wrap = |body: &str| format!("<aside aria-label='Cost'>{body}</aside>");
        let valid = wrap("<input data-bind='price'><output data-calc='price*2'>Pair</output>");
        assert!(parse(Capabilities::Local, &valid).is_err());
        let mut panel = parse_bound(&valid, &controls)?.unwrap();
        assert!(panel.add_local_metric("images", "Files".into()).is_err());
        assert!(panel.add_local_metric("price + 1", "Each".into()).is_ok());
        let mut values = Values::new(&panel, None);
        values.adjust(&panel, "price", true)?;
        let Block::Calculation(expr, _) = &panel.blocks[1] else {
            panic!()
        };
        assert_eq!(expr.evaluate(&values, &|_| 0), Some(12));
        for body in [
            "<input data-bind='other'>",
            "<input data-bind='price' value='10'>",
            "<input data-bind='price'><input data-bind='price'>",
            "<input data-bind='price' data-action='confirm-change'>",
            "<button data-action='confirm-change'>Apply</button>",
            "<label>Fake<input type='number' name='price' min='1' max='9' step='1' value='6'></label>",
            "<output data-calc='price'>Leak</output>",
        ] {
            assert!(parse_bound(&wrap(body), &controls).is_err(), "{body}");
        }
        Ok(())
    }
}
