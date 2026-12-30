//! Version 1 interaction protocol. One private channel per launch, scoped
//! to the first toplevel. No app-specific operations or UI markup on the wire.
mod schema;
#[cfg(feature = "transport")]
mod transport;
use anyhow::{Result, ensure};
pub use schema::*;
use serde::{Deserialize, Serialize};

#[cfg(feature = "transport")]
pub use transport::Connection;

pub const VERSION: u32 = 1;
pub const MAX_FRAME: usize = 32 * 1024;
/// Reserved for provider notifications and idle channel failures.
pub const EVENT_ID: u64 = 0;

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
    Inspect {
        pid: u32,
    },
    Refresh {
        revision: String,
    },
    Prepare {
        revision: String,
        values: Values,
    },
    Apply {
        revision: String,
        token: String,
    },
    PrepareAction {
        revision: String,
        action: String,
        arguments: Values,
    },
    ApplyAction {
        revision: String,
        action: String,
        token: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    Snapshot(Snapshot),
    Changed {
        revision: String,
    },
    Executed {
        action: String,
        token: String,
        snapshot: Snapshot,
    },
    Prepared {
        revision: String,
        token: String,
        note: String,
    },
    Error {
        message: String,
    },
}

fn text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= limit
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
impl Reply {
    pub fn validate(&self, request: &Request) -> Result<()> {
        match (request, self) {
            (_, Self::Error { message }) => ensure!(text(message, 240), "Invalid provider error"),
            (Request::Inspect { .. }, Self::Snapshot(s)) => s.validate()?,
            (Request::Refresh { revision }, Self::Snapshot(s)) => {
                s.validate()?;
                ensure!(s.live && s.revision != *revision, "Invalid live refresh");
            }
            (Request::Apply { revision, .. }, Self::Snapshot(s)) => {
                s.validate()?;
                ensure!(
                    s.revision != *revision,
                    "Provider did not advance its revision"
                );
            }
            (
                Request::Prepare { revision, .. } | Request::PrepareAction { revision, .. },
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
            (
                Request::ApplyAction {
                    revision,
                    action,
                    token,
                },
                Self::Executed {
                    action: a,
                    token: t,
                    snapshot,
                },
            ) => {
                snapshot.validate()?;
                ensure!(
                    a == action && t == token && snapshot.revision != *revision,
                    "Mismatched action receipt"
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
            assert!(
                s.prepare(&Values::from([("copies".into(), Value::Integer(n))]))
                    .is_err()
            );
        }
        let mut valid = Values::from([("copies".into(), Value::Integer(5))]);
        assert!(s.prepare(&valid).is_ok());
        valid.insert("other".into(), Value::Integer(3));
        assert!(s.prepare(&valid).is_err());
        s.properties.push(s.properties[0].clone());
        assert!(s.validate().is_err());
        s.properties.pop();
        for key in ["", "0", "query", "x.y", "bad\" onclick", "有"] {
            s.properties[0].name = key.to_owned();
            assert!(s.validate().is_err());
        }
        s.properties[0].name = "x".into();
        if let Kind::Integer { step, .. } = &mut s.properties[0].kind {
            *step = 0;
        }
        assert!(s.validate().is_err());
        s = target();
        s.context = "wrong\u{202e}label".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn replies_are_bound_to_operation_revision_and_target() {
        let mut s = target();
        let req = s
            .prepare(&Values::from([("copies".into(), Value::Integer(5))]))
            .unwrap();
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
        if let Kind::Integer { value, .. } = &mut s.properties[0].kind {
            *value = 5;
        }
        assert!(Reply::Snapshot(s.clone()).validate(&apply).is_ok());
        assert!(target().same_target(&s));
        if let Kind::Integer { max, .. } = &mut s.properties[0].kind {
            *max = 11;
        }
        assert!(!target().same_target(&s));
    }
}
