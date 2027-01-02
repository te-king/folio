//! Bounded, side-effect-free integer bindings. Identifiers resolve at validation
//! time to existing fields. There are no dynamic lookups.
use super::{Attrs, Block, Panel, clean};
use anyhow::{Context, Result, bail, ensure};
use folio_interaction::{Range, valid_name};
use std::collections::BTreeMap;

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

#[derive(Default, Debug)]
pub struct Values {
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
    Literal(i64),
    Field(String),
    Binary(Box<Self>, &'static str, Box<Self>),
}
impl Expression {
    pub(super) fn parse(text: &str, blocks: &[Block]) -> Result<Self> {
        ensure!(text.len() <= 96 && text.is_ascii(), "Invalid calculation");
        let mut parser = Parser { rest: text, blocks };
        let expr = parser.expression(0, 0)?;
        ensure!(
            parser.rest.trim().is_empty(),
            "Unexpected calculation input"
        );
        Ok(expr)
    }
    pub fn evaluate(&self, values: &Values) -> Option<i64> {
        Some(match self {
            Self::Literal(v) => *v,
            Self::Field(name) => values.get(name)?,
            Self::Binary(left, op, right) => {
                let a = left.evaluate(values)?;
                let b = right.evaluate(values)?;
                match *op {
                    "+" => a.checked_add(b)?,
                    "-" => a.checked_sub(b)?,
                    "*" => a.checked_mul(b)?,
                    "/" => a.checked_div(b)?,
                    "==" => i64::from(a == b),
                    "!=" => i64::from(a != b),
                    "<=" => i64::from(a <= b),
                    ">=" => i64::from(a >= b),
                    "<" => i64::from(a < b),
                    ">" => i64::from(a > b),
                    _ => return None,
                }
            }
        })
    }
}
struct Parser<'a> {
    rest: &'a str,
    blocks: &'a [Block],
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
                Box::new(Literal(0)),
                "-",
                Box::new(self.expression(4, depth + 1)?),
            )
        } else {
            let len = s
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            ensure!(len > 0, "Missing number or binding");
            let token = &s[..len];
            self.rest = &s[len..];
            if let Ok(v) = token.parse() {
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
        assert_eq!(net.evaluate(&state), Some(1000));
        state.adjust(&panel, "price", false)?;
        assert_eq!(net.evaluate(&state), Some(-900));
        assert_eq!(loss.evaluate(&state), Some(1));
        for _ in 0..40 {
            state.adjust(&panel, "price", false)?;
        }
        assert_eq!(state.get("price"), Some(5));
        assert!(state.adjust(&panel, "another", true).is_err());
        for source in [
            "1 / 0",
            "9223372036854775807 + 1",
            "(-9223372036854775807 - 1) / -1",
        ] {
            let e = Expression::parse(source, &panel.blocks)?;
            assert_eq!(e.evaluate(&state), None);
        }
        let expr = Expression::parse("guests * 3 - (price + 1)", &panel.blocks)?;
        assert_eq!(expr.evaluate(&state), Some(1134));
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
