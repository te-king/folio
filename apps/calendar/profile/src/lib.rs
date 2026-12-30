//! Calendar registers its own actions, bindings and primary content.
use anyhow::{Result, bail, ensure};
use folio_fis::Node;
use folio_runtime::{Fields, Type};
use folio_runtime::{Schema, expect_binding, names, properties};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Day,
    Week,
    Month,
}
impl View {
    pub fn name(self) -> &'static str {
        match self {
            Self::Day => "Day",
            Self::Week => "Week",
            Self::Month => "Month",
        }
    }
}

pub const FORM: &str = include_str!("../../fis/plan.fis");
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Filter,
    Clear,
    Today,
    Draft,
}
pub const BASE: &str = include_str!("../../fis/calendar.fis");
pub const AGENDA: &str = include_str!("../../fis/agenda.fis");
pub const FOCUS: &str = include_str!("../../fis/01-focus.fis");
pub const COMPACT: &str = include_str!("../../fis/02-compact.fis");
pub const RESTORE: &str = include_str!("../../fis/03-restore.fis");
pub const DISMISS: &str = include_str!("../../fis/04-dismiss.fis");

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tool {
    Today,
    NewEvent,
    Search,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    Gaps,
    Events,
}

#[derive(Debug, PartialEq)]
pub struct CalendarSchema;

pub type Layout = folio_runtime::Layout<CalendarSchema>;
pub type Panel = folio_runtime::Panel<Feed, Intent>;

#[derive(Debug, PartialEq)]
pub struct Grid {
    pub highlight: bool,
}
impl Schema for CalendarSchema {
    type Tool = Tool;
    type Intent = Intent;
    fn intent(name: &str, fields: Option<&Fields>) -> Result<Intent> {
        Ok(match (name, fields) {
            ("clearFilter", None) => Intent::Clear,
            ("today", None) => Intent::Today,
            ("filter", Some(form)) => {
                form.check(&[("query", Type::Text)], &[])?;
                Intent::Filter
            }
            ("draft", Some(form)) => {
                form.check(
                    &[("title", Type::Text)],
                    &[
                        ("group", Type::Choice(&["work", "personal", "studio"])),
                        ("long", Type::Toggle),
                    ],
                )?;
                Intent::Draft
            }

            _ => bail!("unsupported action or form binding: {name}"),
        })
    }
    type Feed = Feed;
    type Sidebar = Vec<View>;
    type Body = Grid;
    const CHROME_LAYERS: &'static [&'static str] = &["compact", "focus", "plan", "agenda"];
    const ITEMS: Feed = Feed::Events;
    const NAVIGATION: &'static str = "date";
    const CONTENT: &'static str = "calendar";
    fn tool(name: &str) -> Result<Tool> {
        Ok(match name {
            "newEvent" => Tool::NewEvent,
            "search" => Tool::Search,
            "today" => Tool::Today,
            _ => bail!("unknown action {name}"),
        })
    }
    fn sidebar(nav: &Node) -> Result<Self::Sidebar> {
        properties(nav, &["views", "selected", "filters"], &[])?;
        expect_binding(nav, "filters", "calendars")?;
        expect_binding(nav, "selected", "view")?;
        let views = names(nav, "views", |v| {
            Ok(match v {
                "day" => View::Day,
                "week" => View::Week,
                "month" => View::Month,
                _ => bail!("unknown view {v}"),
            })
        })?;
        ensure!(views.len() == 3, "all three calendar views required");
        Ok(views)
    }
    fn body(grid: &Node) -> Result<Grid> {
        properties(grid, &["date", "view", "events"], &["highlight"])?;
        expect_binding(grid, "events", "visibleEvents")?;
        expect_binding(grid, "date", "date")?;
        expect_binding(grid, "view", "view")?;
        let highlight = grid.props.contains_key("highlight");
        if highlight {
            expect_binding(grid, "highlight", "gaps")?;
        }
        Ok(Grid { highlight })
    }
    fn feed(name: &str) -> Result<Feed> {
        match name {
            "gaps" => Ok(Feed::Gaps),
            "visibleEvents" => Ok(Feed::Events),
            _ => bail!("unsupported feed {name}"),
        }
    }
}

pub const GUIDE: &str = r#"Return only a single complete FIS interface definition, no markdown.
Build or refine a panel for the requested view. Return the full layer each time.
For free time the only supported feed is $gaps (open two-hour blocks).
@layer assistant {
  #grid { highlight: $gaps; }
  @create panel#info in #workspace { title: "Focus time"; }
  @create metric#count in #info { label: "Open blocks"; value: count($gaps); }
  @create list#items in #info { items: $gaps; limit: 5; }
}
For scheduled events the feed is $visibleEvents. Do not highlight.
@layer assistant {
  @create panel#info in #workspace { title: "Agenda"; }
  @create metric#count in #info { label: "Events"; value: count($visibleEvents); }
  @create list#items in #info { items: $visibleEvents; limit: 5; }
}
List limit is 1 through 10. Button actions include today and clearFilter.
A form may submit filter (input named query) or draft (review only, never save).
For draft include input#name { name: title; label: "Event"; required: true; }
and optionally choice#group { name: group; label: "Calendar"; options: [work, personal, studio]; }
and toggle#length { name: long; label: "Two hours"; checked: false; }
Omit the metric for a list only or omit the list for a count only.
To close your panel return @drop assistant;
You cannot modify events or access their details. For unsupported requests return UNSUPPORTED."#;

#[cfg(test)]
mod tests {
    use super::*;
    use folio_runtime::{Runtime, assistant::Change};
    const SEARCH: &str = include_str!("../../../../examples/assistant-search.fis");

    #[test]
    fn suggested_draft_fields_can_coexist_with_the_calendar_base() -> Result<()> {
        // Exercise the literal snippets that the model can copy from its guide.
        let mut fields = String::new();
        for kind in ["input#", "choice#", "toggle#"] {
            let start = GUIDE.find(kind).expect("missing draft field example");
            fields.push_str(GUIDE[start..].lines().next().unwrap());
            fields.push('\n');
        }
        let source = format!(
            r#"@layer assistant {{
            @create panel#info in #workspace {{
                title: "Plan";
                form#draft {{
                    submit: draft;
                    {fields}
                    button#review {{ label: "Review"; action: submit; }}
                }}
            }}
        }}"#
        );
        let layout = Runtime::<CalendarSchema>::new(BASE)?
            .propose(&source)?
            .transition
            .next
            .layout;
        assert_eq!(layout.panel.unwrap().forms[0].submit, Intent::Draft);
        Ok(())
    }

    #[test]
    fn desktop_profile_requires_its_extension_targets() -> Result<()> {
        for id in ["#workspace", "#grid"] {
            assert!(Runtime::<CalendarSchema>::new(&BASE.replace(id, "#other")).is_err());
        }
        let base = Runtime::<CalendarSchema>::new(BASE)?;
        for source in [
            FORM,
            include_str!("../../../../examples/search.fis"),
            include_str!("../../../../examples/responsive.fis"),
        ] {
            let candidate = base.with_patches(&[source])?;
            assert!(candidate.next.layout.panel.is_some());
        }
        assert_eq!(base.revision, 0);
        Ok(())
    }

    #[test]
    fn hidden_controls_still_require_compatible_bindings() -> Result<()> {
        let base = Runtime::<CalendarSchema>::new(BASE)?;
        let runtime = base.propose(SEARCH)?.transition.next;
        let masked = runtime
            .with_patches(&["@layer mask { @remove #lookup; }"])?
            .next;
        let presentation = SEARCH.replace("Search", "Find");
        assert_eq!(masked.propose(&presentation)?.change, Change::Refined);
        let rebind = SEARCH
            .replace("submit: filter", "submit: draft")
            .replace("name: query", "name: title");
        assert_eq!(runtime.propose(&rebind)?.change, Change::Replaced);
        // A dependency on the previous form blocks starting a new task.
        assert!(masked.propose(&rebind).is_err());
        assert!(masked.propose(&SEARCH.replace("filter", "save")).is_err());
        assert!(runtime.propose(&SEARCH.replace("query", "path")).is_err());
        assert_eq!(masked.assistant_source(), Some(SEARCH));
        Ok(())
    }
}
