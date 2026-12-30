//! Only provider keys enter model-facing HTML. The host keeps values, labels,
//! row IDs and review tokens out of the source definition.
use super::{Block, Instructions, Number, Panel, PanelScope, bindings};
use anyhow::{Context, Result, ensure};
use folio_interaction::{Kind, SelectionMode, Snapshot};
use std::collections::HashSet;

pub enum Grant {
    Number(Number),
    Property { name: String, kind: &'static str },
    Collection { name: String, mode: &'static str },
    Action { name: String, inputs: Vec<String> },
}
impl Grant {
    /// Project a validated provider snapshot. Integer constraints and defaults
    /// stay available locally for the expression engine and widget rendering.
    pub fn from_snapshot(snapshot: &Snapshot) -> Vec<Self> {
        let mut grants = Vec::with_capacity(
            snapshot.properties.len() + snapshot.collections.len() + snapshot.actions.len(),
        );
        for p in &snapshot.properties {
            let name = p.name.clone();
            let kind = match &p.kind {
                _ if p.readonly => "read-only",
                Kind::Integer {
                    min,
                    max,
                    step,
                    value,
                } => {
                    grants.push(Grant::Number(Number {
                        name,
                        label: p.label.clone(),
                        min: *min,
                        max: *max,
                        step: *step,
                        initial: *value,
                    }));
                    continue;
                }
                Kind::Boolean { .. } => "boolean",
                Kind::Choice { .. } => "choice",
                Kind::Text { .. } => "text",
            };
            grants.push(Grant::Property { name, kind });
        }
        for c in &snapshot.collections {
            let mode = match c.selection.as_ref().map(|s| s.mode) {
                None => "read-only",
                Some(SelectionMode::Single) => "single selection",
                Some(SelectionMode::Multiple) => "multiple selection",
            };
            grants.push(Grant::Collection {
                name: c.name.clone(),
                mode,
            });
        }
        for a in &snapshot.actions {
            grants.push(Grant::Action {
                name: a.name.clone(),
                inputs: a.inputs.clone(),
            });
        }
        grants
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Number(n) => &n.name,
            Self::Property { name, .. }
            | Self::Collection { name, .. }
            | Self::Action { name, .. } => name,
        }
    }
    pub fn markup(&self) -> String {
        let key = self.name();
        match self {
            Self::Number(_) | Self::Property { .. } => format!("<input data-bind=\"{key}\">"),
            Self::Collection { .. } => format!("<ol data-bind=\"{key}\"></ol>"),
            Self::Action { .. } => format!("<button data-invoke=\"{key}\"></button>"),
        }
    }
    pub(crate) fn validate(grants: &[Self]) -> Result<()> {
        let mut names = HashSet::new();
        ensure!(
            grants.len() <= 16
                && grants.iter().all(|g| bindings::valid_name(g.name())
                    && names.insert(g.name())
                    && !matches!(g,Self::Number(n) if !n.valid())),
            "Invalid controls"
        );
        Ok(())
    }
}
/// A newly inspected native panel. Only `source` is model-visible. The
/// rendered panel includes private labels, values and provider metrics.
pub struct Inspection {
    pub scope: PanelScope,
    pub source: String,
    pub panel: Panel,
}

impl Inspection {
    pub fn new(snapshot: &Snapshot) -> Result<Self> {
        snapshot.validate()?;
        let grants = Grant::from_snapshot(snapshot);
        let mut source = String::from("<aside aria-label=\"App controls\">");
        if grants.is_empty() {
            source.push_str("<p>Read-only view</p>");
        }
        for grant in &grants {
            source.push_str(&grant.markup());
        }
        source.push_str("</aside>");
        let scope = PanelScope::Inspected(grants);
        let mut panel = scope.parse(&source)?.context("Missing panel")?;
        panel.title.clone_from(&snapshot.title);
        for metric in &snapshot.metrics {
            panel.add_local_metric(&metric.expression, metric.label.clone())?;
        }
        Ok(Self {
            scope,
            source,
            panel,
        })
    }
}
impl Panel {
    /// A replacement without a granted widget releases access to the app.
    pub fn uses_grants(&self) -> bool {
        self.blocks.iter().any(|b| b.binding_name().is_some())
    }

    pub fn has_binding(&self, key: &str) -> bool {
        self.blocks.iter().any(|b| b.binding_name() == Some(key))
    }
}
impl Block {
    pub fn binding_name(&self) -> Option<&str> {
        match self {
            Self::BoundNumber(n) => Some(&n.name),
            Self::Property(key) | Self::Collection(key) | Self::Invoke(key) => Some(key),
            _ => None,
        }
    }
}
impl Instructions {
    pub fn for_grants(grants: &[Grant]) -> Self {
        let mut system = String::from(
            r#"Return one complete <aside aria-label="Estimate"> with at most 16 children. Use the exact bindings below, each at most once. Keep existing bindings unless asked to remove them. Put every required action input before its button. The host supplies labels, values, constraints and review. Never provide literal arguments or commands. Return REFUSE if asked to run an action.
"#,
        );
        for grant in grants {
            let hint = match grant {
                Grant::Number(_) => "integer".to_string(),
                Grant::Property { kind, .. } => kind.to_string(),
                Grant::Collection { mode, .. } => format!("{mode} list"),
                Grant::Action { inputs, .. } => {
                    format!("reviewed action requiring [{}]", inputs.join(", "))
                }
            };
            system.push_str(&format!("{} ({hint})\n", grant.markup()));
        }
        system.push_str(r#"You may add one short <p>Note</p>. Removing every binding ends app access.
For a local number use a new name outside the bindings, e.g. <label>Factor<input type="number" name="factor" min="1" max="10" step="1" value="2"></label>. Local numbers cannot supply action inputs.
Use earlier integer fields in <output data-calc="NAME * 2">Double</output> or <p data-if="NAME > 50">Large</p>. Integer + - * / and comparisons only. No scripts, links, styles or Markdown. Return <aside hidden></aside> to dismiss or REFUSE for unsupported requests."#);
        Self {
            system,
            format: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Capabilities, parse, parse_granted};

    #[test]
    fn model_can_only_place_widgets_granted_to_its_window() {
        let grants = [
            Grant::Property {
                name: "paper".into(),
                kind: "choice",
            },
            Grant::Collection {
                name: "pages".into(),
                mode: "multiple selection",
            },
            Grant::Action {
                name: "proof".into(),
                inputs: vec!["paper".into(), "pages".into()],
            },
        ];
        let wrap = |s: &str| format!("<aside aria-label='Proof'>{s}</aside>");
        let body = grants.iter().map(Grant::markup).collect::<String>();
        let src = wrap(&body);
        assert!(parse(Capabilities::Local, &src).is_err());
        assert!(parse_granted(&src, &grants[..2]).is_err());
        let p = parse_granted(&src, &grants).unwrap().unwrap();
        assert_eq!(
            p.blocks,
            vec![
                Block::Property("paper".into()),
                Block::Collection("pages".into()),
                Block::Invoke("proof".into())
            ]
        );
        let system = Instructions::for_grants(&grants).system;
        for g in &grants {
            assert!(system.contains(&g.markup()));
        }
        for bad in [
            "<input data-bind='pages'>",
            "<ol data-bind='paper'></ol>",
            "<input data-bind='proof'>",
            "<button data-invoke='proof'></button>",
            "<input data-bind='paper'><button data-invoke='proof'></button>",
            "<ol data-bind='pages' data-selected='b'></ol>",
            "<ol data-bind='pages'><li>Hidden</li></ol>",
            "<input data-bind='paper'><output data-calc='paper * 2'>Cost</output>",
            "<label>Fake<input type='number' name='pages' min='0' max='2' step='1' value='1'></label>",
        ] {
            assert!(parse_granted(&wrap(bad), &grants).is_err(), "{bad}");
        }
        for bad in [
            "<input data-bind='paper'>",
            "<button data-invoke='proof'></button>",
            "<button data-invoke='delete'></button>",
        ] {
            assert!(parse_granted(&wrap(&(body.clone() + bad)), &grants).is_err());
        }
        assert!(
            parse_granted(
                &src.replace("data-invoke=", "data-action='confirm-change' data-invoke="),
                &grants
            )
            .is_err()
        );
        assert!(parse_granted(&src.replace("</button>", "Print</button>"), &grants).is_err());
    }
}
