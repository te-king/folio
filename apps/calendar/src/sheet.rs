//! Host-side capability boundary. Only calendar components and bindings exist.
use crate::model::View;
use anyhow::{Context, Result, bail, ensure};
use folio_fis::{Node, Sheet, Tree, Value};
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
impl Feed {
    fn parse(name: &str) -> Result<Self> {
        match name {
            "gaps" => Ok(Self::Gaps),
            "visibleEvents" => Ok(Self::Events),
            _ => bail!("unsupported feed {name}"),
        }
    }
}
#[derive(Debug, PartialEq)]
pub struct Panel {
    pub owner: String,
    pub title: String,
    pub metric: Option<(String, Feed)>,
    pub list: Option<(usize, Feed)>,
}
#[derive(Debug, PartialEq)]
pub struct Layout {
    pub title: String,
    pub views: Vec<View>,
    pub tools: Vec<Tool>,
    pub highlight: bool,
    pub panel: Option<Panel>,
}
fn props(n: &Node, keys: &[&str]) -> Result<()> {
    ensure!(
        n.props.len() == keys.len() && keys.iter().all(|k| n.props.contains_key(*k)),
        "expected {keys:?} on #{}",
        n.id
    );
    Ok(())
}
fn names<'a>(n: &'a Node, k: &str) -> Result<&'a [String]> {
    let Some(Value::Names(v)) = n.props.get(k) else {
        bail!("expected list for {k}")
    };
    for (i, x) in v.iter().enumerate() {
        ensure!(!v[..i].contains(x), "duplicate {x}")
    }
    Ok(v)
}
fn label(n: &Node, k: &str) -> Result<String> {
    let Some(Value::Text(s)) = n.props.get(k) else {
        bail!("expected {k} text")
    };
    ensure!(
        !s.trim().is_empty() && s.chars().count() <= 48,
        "invalid label"
    );
    Ok(s.clone())
}
fn binding(n: &Node, k: &str, name: &str) -> Result<()> {
    ensure!(
        n.props.get(k) == Some(&Value::Binding(name.into())),
        "expected ${name} for {k}"
    );
    Ok(())
}
fn compile(tree: &Tree) -> Result<Layout> {
    let node = |kind: &str, parent: Option<&str>| -> Result<&Node> {
        let mut iter = tree
            .nodes()
            .filter(|n| n.kind == kind && n.parent.as_deref() == parent);
        let n = iter.next().with_context(|| format!("missing {kind}"))?;
        ensure!(
            iter.next().is_none() && n.owner == "base",
            "expected a single base {kind}"
        );
        Ok(n)
    };
    let window = node("window", None)?;
    props(window, &["title", "frame"])?;
    ensure!(
        window.props["frame"] == Value::Name("glass".into()),
        "unknown frame"
    );
    let bar = node("header", Some(&window.id))?;
    props(bar, &["navigation", "actions"])?;
    binding(bar, "navigation", "date")?;
    let tools = names(bar, "actions")?
        .iter()
        .map(|t| {
            Ok(match t.as_str() {
                "newEvent" => Tool::NewEvent,
                "search" => Tool::Search,
                "today" => Tool::Today,
                _ => bail!("unknown action {t}"),
            })
        })
        .collect::<Result<_>>()?;
    let nav = node("sidebar", Some(&window.id))?;
    props(nav, &["views", "selected", "filters"])?;
    binding(nav, "filters", "calendars")?;
    binding(nav, "selected", "view")?;
    let views = names(nav, "views")?
        .iter()
        .map(|v| {
            Ok(match v.as_str() {
                "day" => View::Day,
                "week" => View::Week,
                "month" => View::Month,
                _ => bail!("unknown view {v}"),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(views.len() == 3, "all three calendar views required");
    let row = node("row", Some(&window.id))?;
    props(row, &["surface"])?;
    ensure!(
        row.props["surface"] == Value::Name("paper".into()),
        "expected paper surface"
    );
    let grid = node("calendar", Some(&row.id))?;
    let highlight = grid.props.contains_key("highlight");
    if highlight {
        props(grid, &["date", "view", "events", "highlight"])?;
        binding(grid, "highlight", "gaps")?
    } else {
        props(grid, &["date", "view", "events"])?
    }
    binding(grid, "events", "visibleEvents")?;
    binding(grid, "date", "date")?;
    binding(grid, "view", "view")?;
    let mut panel = None;
    let mut count = 5;
    for p in tree.children(&row.id).filter(|n| n.kind == "panel") {
        ensure!(panel.is_none(), "only one side panel fits");
        props(p, &["title"])?;
        let (mut metric, mut list) = (None, None);
        count += 1;
        for child in tree.children(&p.id) {
            count += 1;
            match child.kind.as_str() {
                "metric" => {
                    props(child, &["label", "value"])?;
                    ensure!(metric.is_none(), "duplicate panel metric");
                    let Value::Count(feed) = &child.props["value"] else {
                        bail!("expected count binding")
                    };
                    metric = Some((label(child, "label")?, Feed::parse(feed)?));
                }
                "list" => {
                    props(child, &["items", "limit"])?;
                    ensure!(list.is_none(), "duplicate panel list");
                    let Value::Binding(feed) = &child.props["items"] else {
                        bail!("expected list binding")
                    };
                    let Value::Number(limit @ 1..=10) = child.props["limit"] else {
                        bail!("limit must be 1 to 10")
                    };
                    list = Some((limit as usize, Feed::parse(feed)?));
                }
                other => bail!("unsupported panel child {other}"),
            }
        }

        panel = Some(Panel {
            title: label(p, "title")?,
            owner: p.owner.clone(),
            metric,
            list,
        });
    }
    ensure!(
        tree.nodes().count() == count,
        "unexpected component or parent"
    );
    Ok(Layout {
        title: label(window, "title")?,
        views,
        tools,
        highlight,
        panel,
    })
}
pub struct Interface {
    pub revision: u64,
    sheet: Sheet,
    pub layout: Layout,
}
impl Interface {
    pub fn new(base: &str) -> Result<Self> {
        let sheet = Sheet::new(base)?;
        Ok(Self {
            revision: 0,
            layout: compile(&sheet.tree)?,
            sheet,
        })
    }
    pub fn apply(&mut self, patch: &str) -> Result<()> {
        self.transaction(&[patch])
    }
    pub fn transaction(&mut self, patches: &[&str]) -> Result<()> {
        let sheet = patches
            .iter()
            .try_fold(self.sheet.clone(), |s, p| s.with(p))?;
        let layout = compile(&sheet.tree)?;
        *self = Self {
            sheet,
            layout,
            revision: self.revision + 1,
        };
        Ok(())
    }
    pub fn has(&self, name: &str) -> bool {
        self.sheet.names().any(|s| s == name)
    }
    pub fn layers(&self) -> String {
        self.sheet.names().collect::<Vec<_>>().join(" → ")
    }
}
