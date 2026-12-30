//! Compact plans describe a subset of FIS. The host chooses IDs, fields and
//! layout. Only checked labels and declared names enter the generated source.
use crate::{guide, quoted};
use anyhow::{Context, Result, ensure};
use folio_runtime::{HIGHLIGHT_TARGET, MAX_LABEL, MAX_LIST_ROWS, PANEL_ID, PANEL_PARENT, Schema};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use std::fmt::Write;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Plan {
    Unsupported {},
    Dismiss {},
    Show { panel: Panel },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Panel {
    title: String,
    #[serde(default, deserialize_with = "present")]
    highlight: Option<String>,
    #[serde(default, deserialize_with = "present")]
    count: Option<String>,
    #[serde(default, deserialize_with = "present")]
    list: Option<List>,
    #[serde(default, deserialize_with = "present")]
    form: Option<Form>,
    #[serde(default, deserialize_with = "present")]
    button: Option<String>,
}

// Optional keys may be omitted. Explicit null is outside the wire schema.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    feed: String,
    limit: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Form {
    action: String,
    caption: String,
}

pub(super) fn schema<S: Schema>() -> Value {
    let caps = S::CAPABILITIES;
    let feeds: Vec<_> = caps.feeds.iter().map(|f| f.name).collect();
    let highlights: Vec<_> = caps
        .feeds
        .iter()
        .filter(|f| f.highlight)
        .map(|f| f.name)
        .collect();
    let actions = |form| {
        caps.actions
            .iter()
            .filter(|a| a.fields.is_some() == form)
            .map(|a| a.name)
            .collect::<Vec<_>>()
    };
    let label = json!({"type":"string","minLength":1,"maxLength":MAX_LABEL});
    let mut props = json!({"title":label});
    if !highlights.is_empty() {
        props["highlight"] = json!({"type":"string","enum":highlights});
    }
    if !feeds.is_empty() && caps.components.contains(&"metric") {
        props["count"] = json!({"type":"string","enum":feeds});
    }
    if !feeds.is_empty() && caps.components.contains(&"list") {
        props["list"] = json!({
            "type":"object", "additionalProperties":false, "required":["feed","limit"],
            "properties":{"feed":{"type":"string","enum":feeds},
              "limit":{"type":"integer","minimum":1,"maximum":MAX_LIST_ROWS}}
        });
    }
    if !actions(true).is_empty() && caps.components.contains(&"form") {
        props["form"] = json!({
            "type":"object", "additionalProperties":false, "required":["action","caption"],
            "properties":{"action":{"type":"string","enum":actions(true)}, "caption":label}
        });
    }
    if !actions(false).is_empty() && caps.components.contains(&"button") {
        props["button"] = json!({"type":"string","enum":actions(false)});
    }
    json!({"oneOf":[
        {"type":"object","additionalProperties":false,"required":["op"],
         "properties":{"op":{"type":"string","enum":["unsupported","dismiss"]}}},
        {"type":"object","additionalProperties":false,"required":["op","panel"],
         "properties":{"op":{"const":"show"},"panel":{"type":"object","additionalProperties":false,
         "required":["title"],"properties":props}}}
    ]})
}

pub(super) fn decode<S: Schema>(response: &str) -> Result<String> {
    let plan: Plan = serde_json::from_str(response).context("invalid panel plan")?;
    let panel = match plan {
        Plan::Unsupported {} => return Ok("UNSUPPORTED".into()),
        Plan::Dismiss {} => return Ok("@drop assistant;".into()),
        Plan::Show { panel } => panel,
    };
    let caps = S::CAPABILITIES;
    let mut out = String::from("@layer assistant {\n");
    if let Some(name) = panel.highlight {
        caps.highlight(&name)?;
        writeln!(out, "  #{HIGHLIGHT_TARGET} {{ highlight: ${name}; }}")?;
    }
    let title = quoted(&panel.title)?;
    writeln!(
        out,
        "  @create panel#{PANEL_ID} in #{PANEL_PARENT} {{ title: {title};"
    )?;
    if let Some(form) = panel.form {
        let action = caps.action(&form.action, true)?;
        writeln!(out, "    {}", guide::form(action, &quoted(&form.caption)?))?;
    }
    if let Some(name) = panel.count {
        let f = caps.binding(&name)?;
        writeln!(
            out,
            "    metric#total {{ label: {}; value: count(${}); }}",
            quoted(f.label)?,
            f.name
        )?;
    }
    if let Some(list) = panel.list {
        let f = caps.binding(&list.feed)?;
        ensure!(
            (1..=MAX_LIST_ROWS).contains(&list.limit),
            "invalid list limit"
        );
        writeln!(
            out,
            "    list#results {{ items: ${}; limit: {}; }}",
            f.name, list.limit
        )?;
    }
    if let Some(name) = panel.button {
        let a = caps.action(&name, false)?;
        writeln!(
            out,
            "    button#action {{ label: {}; action: {}; }}",
            quoted(a.label)?,
            a.name
        )?;
    }
    out.push_str("  }\n}");
    Ok(out)
}
