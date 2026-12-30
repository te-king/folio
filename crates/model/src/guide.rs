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
        r#"You design {} panels. Reply ONLY with FIS. No markdown.
{} For any unsupported request reply exactly UNSUPPORTED
To close reply exactly @drop assistant;
Otherwise output the entire layer. Keep unchanged parts and IDs. Include only requested elements.
Feeds: {}.
"#,
        caps.app,
        caps.restrictions,
        feeds::<S>("$")
    );
    if let Some(f) = caps
        .feeds
        .iter()
        .find(|f| f.highlight)
        .or(caps.feeds.first())
    {
        let name = f.name;
        writeln!(
            out,
            "Example (omit highlight, metric or list unless requested):\n@layer assistant {{"
        )
        .unwrap();
        if f.highlight {
            writeln!(out, "  #{HIGHLIGHT_TARGET} {{ highlight: ${name}; }}").unwrap();
        }
        writeln!(
            out,
            r#"  @create panel#{PANEL_ID} in #{PANEL_PARENT} {{ title: "Overview";
    metric#total {{ label: "Count"; value: count(${name}); }}
    list#results {{ items: ${name}; limit: 4; }}
  }}
}}
Highlight only {}. List limit 1..{MAX_LIST_ROWS}. Labels up to {MAX_LABEL} characters.
Forms go inside #{PANEL_ID}. Copy as needed:"#,
            highlights::<S>("$")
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
    let forms = caps
        .actions
        .iter()
        .filter_map(|a| {
            let fields = a
                .fields?
                .iter()
                .filter(|f| !f.optional)
                .map(|f| f.name)
                .collect::<Vec<_>>()
                .join(", ");
            Some(format!("{} = {} ({fields})", a.name, a.label))
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"Design a {} panel. Reply with ONE JSON object only.
{} For unsupported requests: {{"op":"unsupported"}}
To close the panel: {{"op":"dismiss"}}
Otherwise: {{"op":"show","panel":{{"title":"Short title"}}}}
Add ONLY requested keys inside panel. Omit unused keys. Keep unchanged parts on edits.
Feeds: {}.
"list":{{"feed":"feed name","limit":4}} (1..{MAX_LIST_ROWS} rows)
"count":"feed name" only for a count
"highlight":"feed name" only to highlight {}
"form":{{"action":"action name","caption":"Submit label"}} automatically includes inputs. Actions: {}.
"button":"action name" only for a separate button: {}."#,
        caps.app,
        caps.restrictions,
        feeds::<S>(""),
        highlights::<S>(""),
        forms,
        buttons::<S>()
    )
}
