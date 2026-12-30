//! A layout for review, deliberately independent of Desktop, Layer and the
//! interactive PanelBlock renderer. Never resolve feeds, drafts or actions.
//! Bound integers carry private provider metadata, so use only their keys.
use crate::icons::glyph;
use folio_html::{Block, Panel};
use maud::{Markup, html};

pub(super) fn drafts(changes: &crate::state::DraftChanges) -> Markup {
    html! {
        @if !changes.is_empty() {
            div.draft-impact role="group" aria-label="Draft changes" {
                @if !changes.discarded.is_empty() {
                    div.loss { strong{"Discard edits to"} " " (changes.discarded.join(", ")) }
                }
                @if !changes.reset.is_empty() {
                    div.loss { strong{"Reset to default"} " · " (changes.reset.join(", ")) }
                }
                @if changes.clears_undo {
                    div.loss { strong{"Lose the option to undo the last app change"} }
                }
                @if changes.clears_exclusions {
                    div.loss { strong{"Clear photo exclusions"} }
                }
                @if !changes.kept.is_empty() {
                    div.keep { strong{"Keep edits to"} " " (changes.kept.join(", ")) }
                }
            }
        }
    }
}

pub(super) fn layout(panel: &Panel) -> Markup {
    html! {
        div.panel-preview role="group" aria-label="Read-only layout preview" {
            strong.preview-title{(panel.title)}
            @if let Some(feed) = panel.highlight {
                (row("spark", feed.name(), "Highlight"))
            }
            @for item in &panel.blocks { (block(item)) }
        }
    }
}

fn row(icon: &str, title: &str, detail: impl std::fmt::Display) -> Markup {
    html! {
        div.preview-row {
            (glyph(icon, "#62689d"))
            span{(title)}
            small{(detail)}
        }
    }
}

fn form(kind: &str, placeholder: &str, submit: &str) -> Markup {
    html! {
        div.preview-form {
            small{(kind)}
            div{span{(placeholder)} strong{(submit)}}
        }
    }
}

fn block(item: &Block) -> Markup {
    match item {
        Block::Paragraph(text) => html! {p{(text)}},
        Block::Number(n) => html! {
            div.preview-row {
                span{(n.label) small{(n.name)" · "(n.min)" to "(n.max)" · step "(n.step)}}
                strong{"Default "(n.initial)}
            }
        },
        Block::BoundNumber(n) => row("grid", &n.name, "App number"),
        Block::Property(key) => row("application", key, "App field"),
        Block::Collection(key) => row("list", key, "App list"),
        Block::Invoke(key) => row("next", key, "Needs approval"),
        Block::Calculation(expr, label) => html! {
            div.preview-result {strong{(label)} code{(expr)}}
        },
        Block::Conditional(expr, text) => html! {
            div.preview-note {small{"When "(expr)} span{(text)}}
        },
        Block::Count(feed, label) => row("grid", label, format_args!("Count · {}", feed.name())),
        Block::List(feed, limit) => row("list", feed.name(), format_args!("Up to {limit}")),
        Block::BoundList(feed, field) => row("list", feed.name(), format_args!("Limit · {field}")),
        Block::Filter {
            placeholder,
            submit,
        } => form("Filter", placeholder, submit),
        Block::Draft {
            placeholder,
            submit,
        } => form("Event draft", placeholder, submit),
        Block::Rename {
            start,
            initial,
            placeholder,
            submit,
        } => html! {
            (form("Photo names", placeholder, submit))
            small{"Prefix “"(initial)"” · start field “"(start)"”"}
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;
    use folio_html::{Capabilities, Inspection, parse};

    fn inspected(snapshot: &str, proposal: &str) -> Result<String> {
        let scope = Inspection::new(&serde_json::from_str(snapshot)?)?.scope;
        Ok(layout(&scope.parse(proposal)?.unwrap()).into_string())
    }

    #[test]
    fn app_numbers_are_symbolic_and_local_defaults_are_explicit() -> Result<()> {
        let preview = inspected(
            include_str!("../../../../../examples/calc-interaction.json"),
            include_str!("../../../../../examples/attendance.html"),
        )?;
        for text in [
            "App number",
            "Default 2",
            "(b2 * shows)",
            "Total attendance",
        ] {
            assert!(preview.contains(text), "{text}");
        }
        for private in [
            "380",
            "1000000",
            "Attendance · B2",
            "Ticket price",
            "Launch.B2",
            "calc-demo-r1",
        ] {
            assert!(!preview.contains(private), "{private}");
        }
        Ok(())
    }

    #[test]
    fn native_lists_and_actions_have_no_options_rows_or_commands() -> Result<()> {
        let preview = inspected(
            include_str!("../../../../../examples/interaction.json"),
            include_str!("../../../../../examples/proof.html"),
        )?;
        for key in [
            "job", "duplex", "paper", "copies", "sections", "proof", "proofs",
        ] {
            assert!(preview.contains(&format!(">{key}<")), "{key}");
        }
        for private in [
            "Field notes",
            "A5",
            "cover",
            "pages",
            "Create proof",
            "<button",
            "data-action",
            "data-invoke",
            "data-bind",
        ] {
            assert!(!preview.contains(private), "{private}");
        }
        Ok(())
    }

    #[test]
    fn model_text_stays_text_and_expressions_keep_their_grouping() -> Result<()> {
        let source = r#"<aside aria-label="&lt;input&gt;"><p>&lt;button&gt;Apply&lt;/button&gt;</p><p data-if="events * (gaps + 2) &lt; 6">Few events</p></aside>"#;
        let preview = layout(&parse(Capabilities::Calendar, source)?.unwrap()).into_string();
        assert!(preview.contains("&lt;input&gt;"));
        assert!(preview.contains("&lt;button&gt;Apply&lt;/button&gt;"));
        assert!(preview.contains("When ((events * (gaps + 2)) &lt; 6)"));
        Ok(())
    }
}
