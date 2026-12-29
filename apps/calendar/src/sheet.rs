//! Calendar registers its own actions, bindings and primary content.
use crate::model::View;
use anyhow::{Result, bail, ensure};
use folio_components::{Fields, Type};
use folio_components::{Schema, expect_binding, names, properties};
use folio_fis::Node;

pub const FORM: &str = include_str!("../fis/plan.fis");
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Filter,
    Clear,
    Today,
    Draft,
}
pub const BASE: &str = include_str!("../fis/calendar.fis");
pub const AGENDA: &str = include_str!("../fis/agenda.fis");
pub const FOCUS: &str = include_str!("../fis/01-focus.fis");
pub const COMPACT: &str = include_str!("../fis/02-compact.fis");
pub const RESTORE: &str = include_str!("../fis/03-restore.fis");
#[cfg(test)]
pub const DISMISS: &str = include_str!("../fis/04-dismiss.fis");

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
pub type Interface = folio_components::Interface<CalendarSchema>;
pub type Layout = folio_components::Layout<CalendarSchema>;
pub type Panel = folio_components::Panel<Feed, Intent>;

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
