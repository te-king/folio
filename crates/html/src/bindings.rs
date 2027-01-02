//! Bounded, side-effect-free calculations. Identifiers resolve at validation
//! time to existing fields, or to elements of the window. There are no dynamic lookups.
use super::{Attrs, Block, Decimal, Elements, Panel, clean, numbers};
use anyhow::{Context, Result, bail, ensure};
use folio_interaction::{Range, valid_name};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Number {
    pub label: String,
    pub name: String,
    pub min: i64,
    pub max: i64,
    pub step: i64,
    pub initial: i64,
}
impl Number {
    pub fn valid(&self) -> bool {
        valid_name(&self.name)
            && !self.label.trim().is_empty()
            && self.label.chars().count() <= 40
            && !self.label.chars().any(char::is_control)
            && self.accepts(self.initial)
    }
    fn accepts(&self, v: i64) -> bool {
        Range {
            min: self.min,
            max: self.max,
            step: self.step,
        }
        .accepts(v)
    }
}
/// A field for the user's own words. Nothing in a calculation can read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    pub label: String,
    pub name: String,
    pub initial: String,
}
pub(super) fn parse_field(label: String, mut attrs: Attrs) -> Result<Block> {
    let kind = attrs.remove("type").context("Missing field type")?;
    let name = attrs.remove("name").context("Missing name")?;
    let field = match kind.as_str() {
        "number" => {
            let mut read = |key: &str| -> Result<i64> {
                Ok(attrs
                    .remove(key)
                    .with_context(|| format!("Missing {key}"))?
                    .parse()?)
            };
            let n = Number {
                label,
                name,
                min: read("min")?,
                max: read("max")?,
                step: read("step")?,
                initial: read("value")?,
            };
            ensure!(n.valid(), "Invalid number control");
            Block::Number(n)
        }
        "text" => {
            ensure!(valid_name(&name), "Invalid field name");
            let initial = match attrs.remove("value") {
                Some(text) if !text.is_empty() => clean(&text, 160)?,
                _ => String::new(),
            };
            Block::Text(Text {
                label,
                name,
                initial,
            })
        }
        _ => bail!("Expected a number or text field"),
    };
    ensure!(attrs.is_empty(), "Unsupported field attributes");
    Ok(field)
}
/// The name of a field that the panel itself declares.
pub(super) fn field_name(block: &Block) -> Option<&str> {
    match block {
        Block::Number(n) => Some(&n.name),
        Block::Text(t) => Some(&t.name),
        _ => None,
    }
}
fn number<'a>(blocks: &'a [Block], name: &str) -> Option<&'a Number> {
    blocks.iter().find_map(|b| match b {
        Block::Number(n) if n.name == name => Some(n),
        _ => None,
    })
}

/// What an element of the window shows now, or last did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    pub text: String,
    numbers: Vec<Decimal>,
}
impl Live {
    /// `comma` says how the user's language writes decimals.
    pub fn text(text: &str, comma: bool) -> Self {
        Self {
            text: text.to_owned(),
            numbers: numbers(text, comma),
        }
    }
    /// A checkbox, which counts as one or zero.
    pub fn switch(on: bool) -> Self {
        Self {
            text: if on { "on" } else { "off" }.into(),
            numbers: vec![on.into()],
        }
    }
}

#[derive(Default, Debug)]
pub struct Values {
    /// By the number of the element.
    pub live: BTreeMap<u32, Live>,
    numbers: BTreeMap<String, i64>,
    texts: BTreeMap<String, String>,
}
impl Values {
    /// Fields keep what the user entered when a new panel still has them.
    pub fn new(panel: &Panel, previous: Option<&Self>) -> Self {
        let mut values = Self::default();
        for block in &panel.blocks {
            match block {
                Block::Number(n) => {
                    let value = previous
                        .and_then(|p| p.get(&n.name))
                        .filter(|&v| n.accepts(v))
                        .unwrap_or(n.initial);
                    values.numbers.insert(n.name.clone(), value);
                }
                Block::Text(t) => {
                    let text = previous.and_then(|p| p.text(&t.name)).unwrap_or(&t.initial);
                    values.texts.insert(t.name.clone(), text.to_owned());
                }
                _ => {}
            }
        }
        values
    }
    pub fn get(&self, name: &str) -> Option<i64> {
        self.numbers.get(name).copied()
    }
    pub fn text(&self, name: &str) -> Option<&str> {
        self.texts.get(name).map(String::as_str)
    }
    /// Ignores a field that the panel does not have.
    pub fn set_text(&mut self, name: &str, value: String) {
        if let Some(text) = self.texts.get_mut(name) {
            *text = value;
        }
    }
    pub fn adjust(&mut self, panel: &Panel, name: &str, up: bool) -> Result<()> {
        let n = number(&panel.blocks, name).context("Missing control")?;
        let value = self.numbers.get_mut(name).context("Missing value")?;
        *value = (*value + if up { n.step } else { -n.step }).clamp(n.min, n.max);
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Expression {
    Literal(Decimal),
    Field(String),
    /// An element, and which number in its text.
    Live(u32, usize),
    Binary(Box<Self>, &'static str, Box<Self>),
}
impl Expression {
    pub(super) fn parse(text: &str, blocks: &[Block], elements: &Elements) -> Result<Self> {
        ensure!(text.len() <= 96 && text.is_ascii(), "Invalid calculation");
        let mut parser = Parser {
            rest: text,
            blocks,
            elements,
        };
        let expr = parser.expression(0, 0)?;
        ensure!(
            parser.rest.trim().is_empty(),
            "Unexpected calculation input"
        );
        Ok(expr)
    }
    pub fn evaluate(&self, values: &Values) -> Option<Decimal> {
        Some(match self {
            Self::Literal(v) => *v,
            Self::Field(name) => Decimal::whole(values.get(name)?)?,
            Self::Live(id, nth) => *values.live.get(id)?.numbers.get(*nth)?,
            Self::Binary(left, op, right) => {
                let a = left.evaluate(values)?;
                let b = right.evaluate(values)?;
                match *op {
                    "+" => a.add(b)?,
                    "-" => a.subtract(b)?,
                    "*" => a.multiply(b)?,
                    "/" => a.divide(b)?,
                    "==" => Decimal::from(a == b),
                    "!=" => Decimal::from(a != b),
                    "<=" => Decimal::from(a <= b),
                    ">=" => Decimal::from(a >= b),
                    "<" => Decimal::from(a < b),
                    ">" => Decimal::from(a > b),
                    _ => return None,
                }
            }
        })
    }
}
impl Expression {
    pub(super) fn links(&self, into: &mut BTreeSet<u32>) {
        match self {
            Self::Live(id, _) => {
                into.insert(*id);
            }
            Self::Binary(left, _, right) => {
                left.links(into);
                right.links(into);
            }
            Self::Literal(_) | Self::Field(_) => {}
        }
    }
}
struct Parser<'a> {
    rest: &'a str,
    blocks: &'a [Block],
    elements: &'a Elements,
}
impl Parser<'_> {
    fn expression(&mut self, minimum: u8, depth: u8) -> Result<Expression> {
        use Expression::*;
        ensure!(depth <= 12, "Expression is too deep");
        let s = self.rest.trim_start();
        let mut left = if let Some(s) = s.strip_prefix('(') {
            self.rest = s;
            let value = self.expression(0, depth + 1)?;
            self.rest = self
                .rest
                .trim_start()
                .strip_prefix(')')
                .context("Unclosed parentheses")?;
            value
        } else if let Some(s) = s.strip_prefix('-') {
            self.rest = s;
            Binary(
                Box::new(Literal(Decimal::ZERO)),
                "-",
                Box::new(self.expression(4, depth + 1)?),
            )
        } else if let Some(s) = s.strip_prefix('#') {
            let len = s.bytes().take_while(|b| b"0123456789.".contains(b)).count();
            self.rest = &s[len..];
            let (id, nth) = s[..len].split_once('.').unwrap_or((&s[..len], "1"));
            let id = id.parse()?;
            let nth: usize = nth.parse()?;
            ensure!(
                self.elements.contains_key(&id) && (1..=20).contains(&nth),
                "No such element in the window"
            );
            Live(id, nth - 1)
        } else {
            let literal = s.starts_with(|c: char| c.is_ascii_digit());
            let len = s
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || literal && *b == b'.')
                .count();
            ensure!(len > 0, "Missing number or binding");
            let token = &s[..len];
            self.rest = &s[len..];
            if let Some(v) = Decimal::parse(token) {
                Literal(v)
            } else if number(self.blocks, token).is_some() {
                Field(token.into())
            } else {
                bail!("Unknown binding {token}")
            }
        };
        loop {
            self.rest = self.rest.trim_start();
            let Some(op) = ["==", "!=", "<=", ">=", "<", ">", "+", "-", "*", "/"]
                .into_iter()
                .find(|o| self.rest.starts_with(o))
            else {
                break;
            };
            let precedence = match op {
                "*" | "/" => 3,
                "+" | "-" => 2,
                _ => 1,
            };
            if precedence < minimum {
                break;
            }
            self.rest = &self.rest[op.len()..];
            left = Binary(
                Box::new(left),
                op,
                Box::new(self.expression(precedence + 1, depth + 1)?),
            );
        }
        Ok(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;
    #[test]
    fn scoped_reactive_inputs_and_checked_arithmetic() -> Result<()> {
        let panel = parse(include_str!("../../../examples/panel.html"), &[])?.unwrap();
        let mut state = Values::new(&panel, None);
        let Block::Calculation(net, _) = &panel.blocks[4] else {
            panic!()
        };
        let Block::Conditional(loss, _) = &panel.blocks[5] else {
            panic!()
        };
        let whole = Decimal::whole;
        assert_eq!(net.evaluate(&state), whole(1000));
        state.adjust(&panel, "price", false)?;
        assert_eq!(net.evaluate(&state), whole(-900));
        assert_eq!(loss.evaluate(&state), whole(1));
        for _ in 0..40 {
            state.adjust(&panel, "price", false)?;
        }
        assert_eq!(state.get("price"), Some(5));
        assert!(state.adjust(&panel, "another", true).is_err());
        for source in [
            "1 / 0",
            "999999999999999 + 2",
            "999999999999999 * -999999999999999",
        ] {
            let e = Expression::parse(source, &panel.blocks, &Elements::new())?;
            assert_eq!(e.evaluate(&state), None);
        }
        let expr = Expression::parse(
            "guests * 3 - (price + 1.5)",
            &panel.blocks,
            &Elements::new(),
        )?;
        assert_eq!(
            expr.evaluate(&state),
            numbers("1133.5", false).first().copied()
        );
        Ok(())
    }
    #[test]
    fn rejects_unknown_bindings_and_invalid_ranges() {
        for input in [
            "<output data-calc='count + 1'>x</output>",
            "<p data-if='run()'>x</p>",
            "<p data-if='1' onclick='x'>x</p>",
            "<output data-calc='1 2'>x</output>",
            "<label>X<input name=t type=number min=0 max=5 step=0 value=4></label>",
        ] {
            assert!(
                parse(&format!("<aside aria-label='test'>{input}</aside>"), &[]).is_err(),
                "{input}"
            );
        }
    }

    #[test]
    fn a_panel_follows_the_elements_it_was_given() -> Result<()> {
        let src = r##"<aside aria-label="Order"><output data-live="#7">Chairs</output><output data-calc="#7 * #9 / #9.2">Price</output><p data-if="#12">Gift</p></aside>"##;
        let shown =
            |ids: &[u32]| -> Elements { ids.iter().map(|&id| (id, crate::Use::Show)).collect() };
        let elements = shown(&[7, 9, 12]);
        assert!(parse(src, &[]).is_err());
        assert!(crate::parse_live(src, &[], &shown(&[7, 12])).is_err());
        let panel = crate::parse_live(src, &[], &elements)?.unwrap();
        assert_eq!(panel.links(), [7, 9, 12].into());
        let mut values = Values::new(&panel, None);
        let Block::Calculation(price, _) = &panel.blocks[1] else {
            panic!()
        };
        let Block::Conditional(gift, _) = &panel.blocks[2] else {
            panic!()
        };
        assert_eq!(price.evaluate(&values), None);
        values.live.insert(7, Live::text("30", false));
        values.live.insert(9, Live::text("12.50 for 4", false));
        values.live.insert(12, Live::switch(true));
        assert_eq!(price.evaluate(&values).unwrap().show(false), "93.75");
        assert_eq!(gift.evaluate(&values), Some(true.into()));
        values.live.insert(7, Live::text("", false));
        assert_eq!(price.evaluate(&values), None);
        for bad in [
            "<output data-live='7'>A</output>",
            "<output data-live='#8'>A</output>",
            "<output data-live='#7' data-calc='1'>A</output>",
            "<output data-calc='#'>A</output>",
            "<output data-calc='#7.0'>A</output>",
            "<output data-calc='#7.1.1'>A</output>",
            "<output data-calc='7.'>A</output>",
        ] {
            let src = format!("<aside aria-label='A'>{bad}</aside>");
            assert!(crate::parse_live(&src, &[], &elements).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn a_panel_can_only_offer_what_an_element_can_do() -> Result<()> {
        use crate::{Source, Use, parse_live};
        let elements = [
            (1, Use::Show),
            (2, Use::Press),
            (3, Use::Write),
            (4, Use::Set),
        ]
        .into();
        let wrap = |body: &str| {
            format!(
                "<aside aria-label='Reply'><label>Text<input type='text' name='reply' value='Yes'></label>{body}</aside>"
            )
        };
        let src = wrap(
            "<button data-fill='#3' data-with='reply'>Use</button><button data-fill='#3' data-with='#1 * 2'>Double</button><button data-fill='#4' data-with='5'>Five</button><button data-press='#2'>Send</button>",
        );
        let panel = parse_live(&src, &[], &elements)?.unwrap();
        assert_eq!(panel.links(), [1, 2, 3, 4].into());
        let Block::Act { element, with, .. } = &panel.blocks[1] else {
            panic!()
        };
        assert_eq!((*element, with), (3, &Some(Source::Field("reply".into()))));
        for bad in [
            "<button data-press='#1'>A</button>",
            "<button data-press='#3'>A</button>",
            "<button data-press='#5'>A</button>",
            "<button data-press='#2'></button>",
            "<button data-press='#2' data-with='1'>A</button>",
            "<button data-fill='#2' data-with='1'>A</button>",
            "<button data-fill='#3'>A</button>",
            "<button data-fill='#3' data-with='Hello there'>A</button>",
            "<button data-fill='#4' data-with='reply'>A</button>",
            "<button data-fill='#3' data-with='reply' data-press='#2'>A</button>",
        ] {
            assert!(parse_live(&wrap(bad), &[], &elements).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn entered_text_and_numbers_survive_a_new_panel() -> Result<()> {
        let src = include_str!("../../../examples/panel.html");
        let panel = parse(src, &[])?.unwrap();
        let mut values = Values::new(&panel, None);
        values.set_text("note", "Ask Sam".into());
        values.set_text("other", "ignored".into());
        values.adjust(&panel, "price", true)?;
        let next = parse(&src.replace("max=\"120\"", "max=\"55\""), &[])?.unwrap();
        let values = Values::new(&next, Some(&values));
        assert_eq!(values.text("note"), Some("Ask Sam"));
        assert_eq!(values.text("other"), None);
        assert_eq!(values.get("price"), Some(55), "60 no longer fits");
        Ok(())
    }
}
