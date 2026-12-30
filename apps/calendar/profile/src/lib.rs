//! Calendar registers its own actions, bindings and primary content.
use anyhow::{Result, bail, ensure};
use folio_fis::Node;
use folio_runtime::{ActionSpec, Capabilities, FeedSpec, FieldSpec, PANEL_COMPONENTS, Type};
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
    type Feed = Feed;
    type Sidebar = Vec<View>;
    type Body = Grid;
    const CHROME_LAYERS: &'static [&'static str] = &["compact", "focus", "plan", "agenda"];
    const CAPABILITIES: &'static Capabilities<Feed, Intent> = &Capabilities {
        app: "Calendar",
        restrictions: "No event details, saving or modifying events. Drafts require review.",
        components: PANEL_COMPONENTS,
        items: Feed::Events,
        feeds: &[
            FeedSpec {
                name: "gaps",
                label: "Free two-hour blocks",
                feed: Feed::Gaps,
                highlight: true,
            },
            FeedSpec {
                name: "visibleEvents",
                label: "Scheduled events",
                feed: Feed::Events,
                highlight: false,
            },
        ],
        actions: &[
            ActionSpec {
                name: "clearFilter",
                label: "Clear filter",
                intent: Intent::Clear,
                fields: None,
            },
            ActionSpec {
                name: "today",
                label: "Go to today",
                intent: Intent::Today,
                fields: None,
            },
            ActionSpec {
                name: "filter",
                label: "Search",
                intent: Intent::Filter,
                fields: Some(&[FieldSpec {
                    name: "query",
                    label: "Query",
                    kind: Type::Text,
                    optional: false,
                    require_value: false,
                }]),
            },
            ActionSpec {
                name: "draft",
                label: "Review",
                intent: Intent::Draft,
                fields: Some(&[
                    FieldSpec {
                        name: "title",
                        label: "Event title",
                        kind: Type::Text,
                        optional: false,
                        require_value: true,
                    },
                    FieldSpec {
                        name: "group",
                        label: "Calendar",
                        kind: Type::Choice(&["work", "personal", "studio"]),
                        optional: true,
                        require_value: false,
                    },
                    FieldSpec {
                        name: "long",
                        label: "Two hours",
                        kind: Type::Toggle,
                        optional: true,
                        require_value: false,
                    },
                ]),
            },
        ],
    };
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
            Self::CAPABILITIES.highlight(folio_runtime::binding(grid, "highlight")?)?;
        }
        Ok(Grid { highlight })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_runtime::{Runtime, assistant::Change};
    const SEARCH: &str = include_str!("../../../../examples/assistant-search.fis");

    #[test]
    fn catalog_checks_the_same_bindings_as_the_builtin_layers() -> Result<()> {
        let base = Runtime::<CalendarSchema>::new(BASE)?;
        let caps = CalendarSchema::CAPABILITIES;
        assert_eq!(caps.binding("visibleEvents")?.feed, caps.items);
        for source in [FOCUS, AGENDA, FORM] {
            base.with_patches(&[source])?;
        }
        for bad in [
            FORM.replace(
                "options: [work, personal, studio]",
                "options: [work, unknown]",
            ),
            FORM.replace("name: title;", "name: other;"),
            FORM.replace("submit: draft;", "submit: clearFilter;"),
            FORM.replace("name: group;", "name: title;"),
            FOCUS.replace("highlight: $gaps", "highlight: $visibleEvents"),
        ] {
            assert!(base.with_patches(&[&bad]).is_err(), "{bad}");
        }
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
