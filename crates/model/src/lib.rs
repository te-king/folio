//! Turn an app's static catalog into model instructions and decode a proposal.
//! This crate has no transport, shell, evaluator or access to application data.
mod guide;
mod plan;

use anyhow::{Result, bail};
use folio_runtime::{
    HIGHLIGHT_TARGET, MAX_LABEL, MAX_LIST_ROWS, PANEL_ID, PANEL_PARENT, Schema, Type,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Fis,
    Plan,
    Constrained,
}

impl std::str::FromStr for Mode {
    type Err = &'static str;
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "fis" => Ok(Self::Fis),
            "plan" => Ok(Self::Plan),
            "constrained" => Ok(Self::Constrained),
            _ => Err("expected fis, plan or constrained"),
        }
    }
}

#[derive(Serialize)]
pub struct Instructions {
    pub system: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<Value>,
}

impl Mode {
    pub fn instructions<S: Schema>(self) -> Instructions {
        Instructions {
            system: match self {
                Self::Fis => guide::fis::<S>(),
                Self::Plan | Self::Constrained => guide::plan::<S>(),
            },
            format: (self == Self::Constrained).then(plan::schema::<S>),
        }
    }

    /// Only translates the syntax. Callers must still submit the result to
    /// Runtime::resolve for scope, profile, revision and draft checks.
    pub fn decode<S: Schema>(self, response: &str) -> Result<String> {
        match self {
            Self::Fis => Ok(response.trim().to_owned()),
            Self::Plan | Self::Constrained => plan::decode::<S>(response),
        }
    }
}

/// Export just the model-facing vocabulary, never a layout or a resolved value.
pub fn catalog<S: Schema>() -> Value {
    let caps = S::CAPABILITIES;
    let feeds: Vec<_> = caps
        .feeds
        .iter()
        .map(|f| {
            json!({
                "name": f.name, "label": f.label, "highlight": f.highlight,
                "items_alias": f.feed == caps.items
            })
        })
        .collect();
    let actions: Vec<_> = caps
        .actions
        .iter()
        .map(|a| {
            let fields = a
                .fields
                .map(|fields| fields.iter().map(field_schema).collect::<Vec<_>>());
            let kind = if fields.is_some() { "form" } else { "button" };
            json!({"name":a.name, "label":a.label, "kind":kind, "fields":fields})
        })
        .collect();
    json!({
        "app": caps.app, "restrictions":caps.restrictions,
        "layer":"assistant","panel":{"id":PANEL_ID, "parent":PANEL_PARENT, "components":caps.components},
        "highlight_target":HIGHLIGHT_TARGET, "form_buttons":["submit","reset"],
        "limits":{"label":MAX_LABEL,"rows":MAX_LIST_ROWS},
        "feeds":feeds, "actions":actions
    })
}

fn field_schema(field: &folio_runtime::FieldSpec) -> Value {
    let mut spec = json!({"name":field.name, "label":field.label, "optional":field.optional});
    match field.kind {
        Type::Text => {
            spec["kind"] = json!("input");
            spec["default_required"] = json!(field.require_value);
        }
        Type::Toggle => spec["kind"] = json!("toggle"),
        Type::Choice(names) => {
            spec["kind"] = json!("choice");
            spec["options"] = json!(names);
        }
    }
    spec
}

// FIS only supports escaping a quote and a backslash. Once controls are
// rejected, JSON string quoting is exactly that subset, including Unicode.
fn quoted(label: &str) -> Result<String> {
    if label.trim().is_empty()
        || label.chars().count() > MAX_LABEL
        || label.chars().any(char::is_control)
    {
        bail!("expected 1 to {MAX_LABEL} printable characters");
    }
    Ok(serde_json::to_string(label)?)
}
