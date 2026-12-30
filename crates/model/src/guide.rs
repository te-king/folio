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
            r#"  @create panel#{PANEL_ID} in #{PANEL_PARENT} {{ title: "Overview";"#
        )
        .unwrap();
        if caps.components.contains(&"metric") {
            writeln!(
                out,
                r#"    metric#total {{ label: "Count"; value: count(${name}); }}"#
            )
            .unwrap();
        }
        if caps.components.contains(&"list") {
            writeln!(out, "    list#results {{ items: ${name}; limit: 4; }}").unwrap();
        }
        out.push_str("  }\n}\n");
        if f.highlight {
            write!(out, "Highlight only {}. ", highlights::<S>("$")).unwrap();
        }
        if caps.components.contains(&"list") {
            write!(out, "List limit 1..{MAX_LIST_ROWS}. ").unwrap();
        }
        writeln!(out, "Labels up to {MAX_LABEL} characters.").unwrap();
    }
    if caps.components.contains(&"form") {
        writeln!(out, "Forms go inside #{PANEL_ID}. Copy as needed:").unwrap();
    }
    for action in caps.actions {
        if let Some(fields) = action.fields
            && caps.components.contains(&"form")
        {
            writeln!(out, "{}", form(action, &format!("{:?}", action.label))).unwrap();
            for extra in fields.iter().filter(|f| f.optional) {
                writeln!(out, "Optional inside #{}: {}", action.name, field(extra)).unwrap();
            }
        }
    }
    if caps.components.contains(&"button") {
        write!(out, "Other button actions: {}.", buttons::<S>()).unwrap();
    }
    out
}

pub(super) fn plan<S: Schema>() -> String {
    let caps = S::CAPABILITIES;
    let mut out = format!(
        r#"Design a {} panel. Reply in raw JSON without markdown.
{} For anything forbidden or unavailable return {{"op":"unsupported"}}
To close an existing panel return {{"op":"dismiss"}}
Otherwise return the full revised panel. Preserve unchanged parts. Use null for every unrequested part.
Feeds: {}.
"#,
        caps.app,
        caps.restrictions,
        feeds::<S>("")
    );
    let mut slots = Vec::new();
    if caps.components.contains(&"button") {
        slots.push((
            "button",
            format!(
                "null unless a separate button is requested ({})",
                buttons::<S>()
            ),
        ));
    }
    if caps.components.contains(&"metric") {
        slots.push((
            "count",
            "feed name only when a count is requested".to_owned(),
        ));
    }
    if caps.components.contains(&"form") {
        let forms = caps
            .actions
            .iter()
            .filter_map(|action| {
                let fields = action.fields?;
                let names = fields
                    .iter()
                    .filter(|f| !f.optional)
                    .map(|f| f.name)
                    .collect::<Vec<_>>()
                    .join(", ");
                Some(format!(
                    r#"{{"action":"{}","caption":"{}"}} includes {names}"#,
                    action.name, action.label
                ))
            })
            .collect::<Vec<_>>();
        if !forms.is_empty() {
            slots.push((
                "form",
                format!("{} (caption is editable)", forms.join(" or ")),
            ));
        }
    }
    if caps.feeds.iter().any(|f| f.highlight) {
        slots.push((
            "highlight",
            format!("only on request ({})", highlights::<S>("")),
        ));
    }
    if caps.components.contains(&"list") {
        slots.push((
            "list",
            format!(r#"{{"feed":"name","limit":4}} for results (1..{MAX_LIST_ROWS} rows)"#),
        ));
    }
    out.push_str(r#"{"op":"show","panel":{"title":"Overview""#);
    for (key, _) in &slots {
        write!(out, r#","{key}":null"#).unwrap();
    }
    out.push_str("}}\n");
    for (key, help) in slots {
        writeln!(out, "{key}: {help}").unwrap();
    }
    out
}
