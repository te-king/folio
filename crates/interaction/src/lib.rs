//! Version 1 interaction protocol. One private channel per launch, scoped
//! to the first toplevel. No app-specific operations or UI markup on the wire.
mod transport;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
pub use transport::Connection;

pub const VERSION: u32 = 1;
pub const MAX_FRAME: usize = 32 * 1024;
pub type Values = BTreeMap<String, i64>;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope<T> {
    pub version: u32,
    pub id: u64,
    pub body: T,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Inspect { pid: u32 },
    Prepare { revision: String, values: Values },
    Apply { revision: String, token: String },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    Snapshot(Snapshot),
    Prepared {
        revision: String,
        token: String,
        note: String,
    },
    Error {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub title: String,
    pub context: String,
    pub revision: String,
    #[serde(default)]
    pub controls: Vec<Control>,
    #[serde(default)]
    pub facts: Vec<String>,
    #[serde(default)]
    pub reversible: bool,
    #[serde(default)]
    pub metrics: Vec<Metric>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metric {
    pub label: String,
    pub expression: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub name: String,
    pub label: String,
    pub min: i64,
    pub max: i64,
    pub step: i64,
    pub value: i64,
}
fn text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= limit
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
impl Control {
    fn accepts(&self, v: i64) -> bool {
        (self.min..=self.max).contains(&v)
            && self.step > 0
            && v.checked_sub(self.min).is_some_and(|d| d % self.step == 0)
    }
}
impl Snapshot {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            text(&self.title, 48) && text(&self.context, 128) && text(&self.revision, 128),
            "Invalid interaction target"
        );
        ensure!(
            self.controls.len() <= 8
                && self.metrics.len() <= 4
                && self
                    .metrics
                    .iter()
                    .all(|m| text(&m.label, 40) && text(&m.expression, 96))
                && self.facts.len() <= 8
                && self.facts.iter().all(|f| text(f, 120)),
            "Invalid interaction size"
        );
        let mut names = HashSet::new();
        for c in &self.controls {
            let key = &c.name;
            ensure!(
                (1..=24).contains(&key.len())
                    && key.as_bytes()[0].is_ascii_lowercase()
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                    && !matches!(key.as_str(), "query" | "prefix" | "title")
                    && names.insert(key),
                "Invalid or duplicate binding"
            );
            ensure!(
                text(&c.label, 40)
                    && -1_000_000 <= c.min
                    && c.min < c.max
                    && c.max <= 1_000_000
                    && c.accepts(c.max)
                    && c.accepts(c.value),
                "Invalid control range"
            );
        }
        Ok(())
    }
    pub fn values(&self) -> Values {
        self.controls
            .iter()
            .map(|c| (c.name.clone(), c.value))
            .collect()
    }
    /// A complete vector prevents partial updates and unknown arguments.
    pub fn prepare(&self, values: &Values) -> Result<Request> {
        self.validate()?;
        ensure!(
            values.len() == self.controls.len()
                && self
                    .controls
                    .iter()
                    .all(|c| values.get(&c.name).is_some_and(|v| c.accepts(*v))),
            "Values outside interaction grant"
        );
        ensure!(self.values() != *values, "Change at least one value");
        Ok(Request::Prepare {
            revision: self.revision.clone(),
            values: values.clone(),
        })
    }
    pub fn same_target(&self, next: &Self) -> bool {
        self.title == next.title
            && self.context == next.context
            && self.metrics == next.metrics
            && self.controls.len() == next.controls.len()
            && self.controls.iter().zip(&next.controls).all(|(a, b)| {
                a.name == b.name
                    && a.label == b.label
                    && (a.min, a.max, a.step) == (b.min, b.max, b.step)
            })
    }
}
impl Reply {
    pub fn validate(&self, request: &Request) -> Result<()> {
        match (request, self) {
            (_, Self::Error { message }) => ensure!(text(message, 240), "Invalid provider error"),
            (Request::Inspect { .. }, Self::Snapshot(s)) => s.validate()?,
            (Request::Apply { revision, .. }, Self::Snapshot(s)) => {
                s.validate()?;
                ensure!(
                    s.revision != *revision,
                    "Provider did not advance its revision"
                );
            }
            (
                Request::Prepare { revision, .. },
                Self::Prepared {
                    revision: r,
                    token,
                    note,
                },
            ) => {
                ensure!(
                    r == revision && text(token, 128) && text(note, 240),
                    "Stale or invalid review"
                );
            }
            _ => anyhow::bail!("Unexpected provider reply"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Snapshot {
        serde_json::from_str(
            r#"{"title":"Page","context":"Print","revision":"v1",
            "controls":[{"name":"copies","label":"Copies","min":1,"max":9,"step":2,"value":3}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn grants_require_complete_bounded_inputs_and_unique_names() {
        let mut s = target();
        assert!(s.prepare(&s.values()).is_err());
        for n in [0, 2, 10, i64::MIN, i64::MAX] {
            assert!(s.prepare(&Values::from([("copies".into(), n)])).is_err());
        }
        let mut valid = Values::from([("copies".into(), 5)]);
        assert!(s.prepare(&valid).is_ok());
        valid.insert("other".into(), 3);
        assert!(s.prepare(&valid).is_err());
        s.controls.push(s.controls[0].clone());
        assert!(s.validate().is_err());
        s.controls.pop();
        for key in ["", "0", "query", "x.y", "bad\" onclick", "有"] {
            s.controls[0].name = key.to_owned();
            assert!(s.validate().is_err());
        }
        s.controls[0].name = "x".into();
        s.controls[0].step = 0;
        assert!(s.validate().is_err());
        s.controls[0].step = 2;
        s.context = "wrong\u{202e}label".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn replies_are_bound_to_operation_revision_and_target() {
        let mut s = target();
        let req = s.prepare(&Values::from([("copies".into(), 5)])).unwrap();
        let response = Reply::Prepared {
            revision: "expired".into(),
            token: "ok".into(),
            note: "Print".into(),
        };
        assert!(response.validate(&req).is_err());
        assert!(response.validate(&Request::Inspect { pid: 1 }).is_err());
        let apply = Request::Apply {
            revision: "v1".into(),
            token: "ok".into(),
        };
        assert!(Reply::Snapshot(s.clone()).validate(&apply).is_err());
        s.revision = "v2".into();
        s.controls[0].value = 5;
        assert!(Reply::Snapshot(s.clone()).validate(&apply).is_ok());
        assert!(target().same_target(&s));
        s.controls[0].max = 11;
        assert!(!target().same_target(&s));
    }
}
