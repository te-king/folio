use folio_runtime::{
    ActionSpec, FieldSpec, HIGHLIGHT_TARGET, MAX_LABEL, MAX_LIST_ROWS, PANEL_ID, PANEL_PARENT,
    Schema, Type,
};
use std::fmt::Write;

fn feeds<S: Schema>(prefix: &str) -> String {
    S::CAPABILITIES
        .feeds
        .iter()
        .map(|f| format!("{prefix}{} = {}", f.name, f.label))
        .collect::<Vec<_>>()
        .join(", ")
}
fn highlights<S: Schema>(prefix: &str) -> String {
    S::CAPABILITIES
        .feeds
        .iter()
        .filter(|f| f.highlight)
        .map(|f| format!("{prefix}{}", f.name))
        .collect::<Vec<_>>()
        .join(", ")
}
fn buttons<S: Schema>() -> String {
    S::CAPABILITIES
        .actions
        .iter()
        .filter(|a| a.fields.is_none())
        .map(|a| a.name)
        .collect::<Vec<_>>()
        .join(", ")
}

fn field(spec: &FieldSpec) -> String {
    let name = spec.name;
    let (kind, props) = match spec.kind {
        Type::Choice(names) => ("choice", format!(" options: [{}];", names.join(", "))),
        Type::Toggle => ("toggle", String::new()),
        Type::Text if spec.require_value => ("input", " required: true;".to_owned()),
        Type::Text => ("input", String::new()),
    };
    format!(
        "{kind}#field-{name} {{ name: {name}; label: {:?};{props} }}",
        spec.label
    )
}

// Keep form and control IDs stable across changes to labels or adjacent content.
pub(super) fn form<I>(action: &ActionSpec<I>, quoted_caption: &str) -> String {
    let name = action.name;
    let fields = action
        .fields
        .unwrap_or_default()
        .iter()
        .filter(|f| !f.optional)
        .map(field)
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "form#{name} {{ submit: {name}; {fields} button#go {{ label: {quoted_caption}; action: submit; }} }}"
    )
}

pub(super) fn fis<S: Schema>() -> String {
    let caps = S::CAPABILITIES;
    let mut out = format!(
        r#"{} panel designer. Output one FIS directive only, without markdown.
{} If unsupported output exactly UNSUPPORTED
To dismiss output @drop assistant;
For a new or revised panel return the full layer. Keep existing IDs. Include only requested parts.
Feeds: {}.
Example:
@layer assistant {{
  @create panel#{PANEL_ID} in #{PANEL_PARENT} {{ title: "Overview";
"#,
        caps.app,
        caps.restrictions,
        feeds::<S>("$")
    );
    let example = caps.feeds.iter().find(|f| f.feed == caps.items);
    if let Some(f) = example
        && caps.components.contains(&"list")
    {
        writeln!(out, "    list#results {{ items: ${}; limit: 4; }}", f.name).unwrap();
    }
    out.push_str("  }\n}\n");
    writeln!(
        out,
        "Labels up to {MAX_LABEL} characters. List limit 1..{MAX_LIST_ROWS}."
    )
    .unwrap();
    if let Some(f) = caps.feeds.iter().find(|f| f.highlight) {
        writeln!(out, "Only for highlights add this before @create: #{HIGHLIGHT_TARGET} {{ highlight: ${}; }} Allowed: {}.",f.name, highlights::<S>("$")).unwrap();
    }
    writeln!(
        out,
        "Replace or supplement the list inside #{PANEL_ID} with requested controls:"
    )
    .unwrap();
    if let Some(f) = example
        && caps.components.contains(&"metric")
    {
        writeln!(
            out,
            r#"metric#total {{ label: "Count"; value: count(${}); }}"#,
            f.name
        )
        .unwrap();
    }
    for action in caps.actions {
        if let Some(fields) = action.fields {
            writeln!(out, "{}", form(action, &format!("{:?}", action.label))).unwrap();
            for extra in fields.iter().filter(|f| f.optional) {
                writeln!(out, "Optional inside #{}: {}", action.name, field(extra)).unwrap();
            }
        }
    }
    write!(out, "Other button actions: {}.", buttons::<S>()).unwrap();
    out
}

pub(super) fn plan<S: Schema>() -> String {
    let caps = S::CAPABILITIES;
    let mut out = format!(
        r#"You only design {} panels. Reply in raw JSON. No markdown or code fences.
{} For forbidden or unavailable actions return {{"op":"unsupported"}}
To close an existing panel return {{"op":"dismiss"}}
Otherwise return the complete updated panel. Keep unchanged parts. Omit unrequested keys.
Feeds: {}.
"#,
        caps.app,
        caps.restrictions,
        feeds::<S>("")
    );
    // Ollama's schema grammar visits optional properties in key order.
    // Demonstrate the combined object before the final list field closes it.
    if let Some(f) = caps.feeds.iter().find(|f| f.highlight)
        && caps.components.contains(&"metric")
        && caps.components.contains(&"list")
    {
        let name = f.name;
        writeln!(out,r#"Example with count, highlight and list:
{{"op":"show","panel":{{"title":"Overview","count":"{name}","highlight":"{name}","list":{{"feed":"{name}","limit":6}}}}}}"#).unwrap();
    }
    writeln!(out, "Use only needed panel keys in order:").unwrap();
    writeln!(out, "title: short label").unwrap();
    if caps.components.contains(&"button") {
        writeln!(out, "button: separate action only ({})", buttons::<S>()).unwrap();
    }
    if caps.components.contains(&"metric") {
        writeln!(out, "count: feed name for totals only").unwrap();
    }
    if caps.components.contains(&"form") {
        for action in caps.actions {
            if let Some(fields) = action.fields {
                let names = fields
                    .iter()
                    .filter(|f| !f.optional)
                    .map(|f| f.name)
                    .collect::<Vec<_>>()
                    .join(", ");
                writeln!(out,r#""form":{{"action":"{}","caption":"{}"}} includes {names} automatically. Caption is editable."#,action.name,action.label).unwrap();
            }
        }
    }
    if caps.feeds.iter().any(|f| f.highlight) {
        writeln!(
            out,
            "highlight: only when requested ({})",
            highlights::<S>("")
        )
        .unwrap();
    }
    if caps.components.contains(&"list") {
        writeln!(
            out,
            "list: feed and numeric limit (1..{MAX_LIST_ROWS}) for results only"
        )
        .unwrap();
    }
    out
}
