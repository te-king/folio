//! The untrusted part of a Folio document. Validate tokens before any browser
//! error recovery, then let the host render only typed, app-scoped content.
use anyhow::{Context, Result, bail, ensure};
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use std::{cell::RefCell, collections::BTreeMap};

pub const MAX_ROWS: usize = 10;
pub const MAX_HTML: usize = 4096;

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
/// A closed set of provider grants issued by the host, never by the fragment.
/// Each profile defines readable collections and approved form intents.
pub enum Capabilities {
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
impl Capabilities {
    pub fn feeds(self) -> &'static [(&'static str, Feed)] {
        use FileFeed::*;
        match self {
            Self::Calendar => &[("gaps", Feed::Gaps), ("events", Feed::Events)],
            Self::Files => &[
                ("images", Feed::Files(Images)),
                ("entries", Feed::Files(Entries)),
                ("folders", Feed::Files(Folders)),
                ("largest", Feed::Files(Largest)),
            ],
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
    Count(Feed, String),
    List(Feed, usize),
    Filter { placeholder: String, submit: String },
    Draft { placeholder: String, submit: String },
}
#[derive(Debug, PartialEq, Eq)]
pub struct Panel {
    pub title: String,
    pub highlight: Option<Feed>,
    pub blocks: Vec<Block>,
}
impl Panel {
    pub fn field(&self) -> Option<&'static str> {
        self.blocks.iter().find_map(|b| match b {
            Block::Draft { .. } => Some("title"),
            Block::Filter { .. } => Some("query"),
            _ => None,
        })
    }
}
pub struct Instructions {
    pub system: String,
    pub format: Option<serde_json::Value>,
}
pub fn prompt(request: &str, current: Option<&str>) -> String {
    let current = current.unwrap_or("none");
    format!("Current panel definition: {current}\nRequest: {request}")
}
impl Capabilities {
    pub fn instructions(self) -> Instructions {
        let names = self
            .feeds()
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
            .join(", ");
        let example = self.feeds()[0].0;
        let extras = match self {
            Self::Calendar => {
                r#"Optional attribute on aside: data-highlight="gaps". To review an event use this form instead of filter:
<form data-action="draft"><input name="title" placeholder="Event title" required><button>Review</button></form>"#
            }
            Self::Files => {
                r#"Optional attribute on aside: data-highlight="images" (or "folders")."#
            }
        };
        Instructions {
            system: format!(
                r#"Return only a complete HTML aside for {self:?}. Available collections: {names}.
Example: <aside aria-label="Results"><output data-count="{example}">Total</output><ol data-feed="{example}" data-limit="3"></ol></aside>
Use any of these children once each, in any order. Use only the requested controls.
<p>Short description</p>
<output data-count="{example}">Label</output>
<ol data-feed="{example}" data-limit="3"></ol>
<form data-action="filter"><input name="query" placeholder="Search"><button>Filter</button></form>
{extras}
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
fn only(attrs: Attrs, key: &str) -> Result<String> {
    ensure!(attrs.len() == 1, "Expected only {key}");
    clean(attrs.get(key).context("Missing attribute")?, 48)
}

/// None is an explicit dismissal. Errors leave the current panel intact.
pub fn parse(app: Capabilities, html: &str) -> Result<Option<Panel>> {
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
        while let Some(Part::Open(tag, _)) = f.0.peek() {
            let tag = tag.clone();
            ensure!(seen.insert(tag.clone()), "Repeated <{tag}>");
            let mut attrs = f.open(&tag)?;
            blocks.push(match tag.as_str() {
                "p" if attrs.is_empty() => Block::Paragraph(f.label("p", 160)?),
                "output" => Block::Count(
                    app.feed(&only(attrs, "data-count")?)?,
                    f.label("output", 40)?,
                ),
                "ol" => {
                    let n = attrs
                        .remove("data-limit")
                        .context("Missing list limit")?
                        .parse()?;
                    ensure!((1..=MAX_ROWS).contains(&n), "Invalid list limit");
                    let feed = app.feed(&only(attrs, "data-feed")?)?;
                    f.close("ol")?;
                    Block::List(feed, n)
                }
                "form" => {
                    let draft = match only(attrs, "data-action")?.as_str() {
                        "draft" if app == Capabilities::Calendar => true,
                        "filter" => false,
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
