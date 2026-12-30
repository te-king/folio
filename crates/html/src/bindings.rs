//! Bounded, side-effect-free integer bindings. Identifiers resolve at validation
//! time to existing fields or provider counts. There are no dynamic lookups.
use super::{Attrs, Block, Capabilities, Feed, Panel};
use anyhow::{Context, Result, bail, ensure};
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
pub(super) fn valid_name(n: &str) -> bool {
    (1..=24).contains(&n.len())
        && n.as_bytes()[0].is_ascii_lowercase()
        && n.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !matches!(n, "prefix" | "title" | "query")
}
impl Number {
    pub fn valid(&self) -> bool {
        valid_name(&self.name)
            && !self.label.trim().is_empty()
            && self.label.chars().count() <= 40
            && !self.label.chars().any(char::is_control)
            && self.min >= -1_000_000
            && self.min < self.max
            && self.max <= 1_000_000
            && self.step > 0
            && self.accepts(self.max)
            && self.accepts(self.initial)
    }
    pub(super) fn parse(
        label: String,
        mut attrs: Attrs,
        profile: Capabilities,
        blocks: &[Block],
    ) -> Result<Self> {
        ensure!(
            attrs.remove("type").as_deref() == Some("number"),
            "Expected a number field"
        );
        let name = attrs.remove("name").context("Missing name")?;
        ensure!(
            field(blocks, &name).is_none() && profile.feed(&name).is_err(),
            "Duplicate or reserved name"
        );
        let mut read = |key: &str| -> Result<i64> {
            Ok(attrs
                .remove(key)
                .with_context(|| format!("Missing {key}"))?
                .parse()?)
        };
        let (min, max, step, initial) = (read("min")?, read("max")?, read("step")?, read("value")?);
        ensure!(attrs.is_empty(), "Unsupported number attributes");
        let n = Self {
            label,
            name,
            min,
            max,
            step,
            initial,
        };
        ensure!(n.valid(), "Invalid number control");
        Ok(n)
    }
    fn accepts(&self, v: i64) -> bool {
        (self.min..=self.max).contains(&v) && (v - self.min) % self.step == 0
    }
}
pub(super) fn field<'a>(blocks: &'a [Block], name: &str) -> Option<&'a Number> {
    blocks.iter().find_map(|b| match b {
        Block::Number(n) | Block::BoundNumber(n) if n.name == name => Some(n),
        _ => None,
    })
}

#[derive(Default, Debug)]
pub struct Values(BTreeMap<String, i64>);
impl Values {
    pub fn new(panel: &Panel, previous: Option<&Self>) -> Self {
        let mut values = Self::default();
        for block in &panel.blocks {
            if let Block::Number(n) | Block::BoundNumber(n) = block {
                let value = previous
                    .and_then(|p| p.get(&n.name))
                    .filter(|&v| n.accepts(v))
                    .unwrap_or(n.initial);
                values.0.insert(n.name.clone(), value);
            }
        }
        values
    }
    pub fn get(&self, name: &str) -> Option<i64> {
        self.0.get(name).copied()
    }
    pub fn adjust(&mut self, panel: &Panel, name: &str, up: bool) -> Result<()> {
        let n = field(&panel.blocks, name).context("Missing control")?;
        let value = self.0.get_mut(name).context("Missing value")?;
        *value = (*value + if up { n.step } else { -n.step }).clamp(n.min, n.max);
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Expression {
    Literal(i64),
    Field(String),
    Count(Feed),
    Binary(Box<Self>, &'static str, Box<Self>),
}
/// Show the parsed formula without consulting any host values. Explicit
/// grouping preserves the arithmetic even when the source omitted brackets.
impl std::fmt::Display for Expression {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Literal(n) => write!(f, "{n}"),
            Self::Field(key) => f.write_str(key),
            Self::Count(feed) => f.write_str(feed.name()),
            Self::Binary(left, op, right) => write!(f, "({left} {op} {right})"),
        }
    }
}

impl Expression {
    pub(super) fn parse(text: &str, profile: Capabilities, blocks: &[Block]) -> Result<Self> {
        ensure!(text.len() <= 96 && text.is_ascii(), "Invalid calculation");
        let mut parser = Parser {
            rest: text,
            profile,
            blocks,
        };
        let expr = parser.expression(0, 0)?;
        ensure!(
            parser.rest.trim().is_empty(),
            "Unexpected calculation input"
        );
        Ok(expr)
    }
    pub fn evaluate(&self, values: &Values, count: &impl Fn(Feed) -> usize) -> Option<i64> {
        Some(match self {
            Self::Literal(v) => *v,
            Self::Field(name) => values.get(name)?,
            Self::Count(feed) => i64::try_from(count(*feed)).ok()?,
            Self::Binary(left, op, right) => {
                let a = left.evaluate(values, count)?;
                let b = right.evaluate(values, count)?;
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
    profile: Capabilities,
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
            } else if field(self.blocks, token).is_some() {
                Field(token.into())
            } else if let Ok(feed) = self.profile.feed(token) {
                Count(feed)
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
        let panel = parse(
            Capabilities::Files,
            include_str!("../../../examples/tickets.html"),
        )?
        .unwrap();
        let mut state = Values::new(&panel, None);
        let Block::Calculation(net, _) = &panel.blocks[3] else {
            panic!()
        };
        let Block::Conditional(loss, _) = &panel.blocks[4] else {
            panic!()
        };
        assert_eq!(net.evaluate(&state, &|_| 0), Some(1000));
        state.adjust(&panel, "price", false)?;
        assert_eq!(net.evaluate(&state, &|_| 0), Some(-900));
        assert_eq!(loss.evaluate(&state, &|_| 0), Some(1));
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
            let e = Expression::parse(source, Capabilities::Files, &panel.blocks)?;
            assert_eq!(e.evaluate(&state, &|_| 0), None);
        }
        let expr = Expression::parse(
            "images * 3 - (price + 1)",
            Capabilities::Files,
            &panel.blocks,
        )?;
        assert_eq!(expr.evaluate(&state, &|_| 10), Some(24));
        Ok(())
    }
    #[test]
    fn rejects_unknown_bindings_and_invalid_ranges() {
        for input in [
            "<output data-calc='events + 1'>x</output>",
            "<p data-if='run()'>x</p>",
            "<p data-if='1' onclick='x'>x</p>",
            "<output data-calc='1 2'>x</output>",
            "<label>X<input name=t type=number min=0 max=5 step=0 value=4></label>",
            "<label>X<input name=images type=number min=0 max=5 step=1 value=4></label>",
            "<label>X<input name=x type=number min=0 max=5 step=1 value=4></label><ol data-limit=x data-feed=images></ol>",
        ] {
            assert!(
                parse(
                    Capabilities::Files,
                    &format!("<aside aria-label='test'>{input}</aside>")
                )
                .is_err(),
                "{input}"
            );
        }
        assert!(
            parse(
                Capabilities::Calendar,
                include_str!("../../../examples/rename.html")
            )
            .is_err()
        );
        assert!(
            parse(
                Capabilities::Files,
                include_str!("../../../examples/collection.html")
            )
            .is_ok()
        );
    }
}
