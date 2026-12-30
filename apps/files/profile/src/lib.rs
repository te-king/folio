//! Only these display bindings are available to a Files layer.
use anyhow::{Result, bail};
use folio_fis::Node;
use folio_runtime::{ActionSpec, Capabilities, FeedSpec, FieldSpec, PANEL_COMPONENTS, Type};
use folio_runtime::{Schema, binding, expect_binding, names, properties};

pub const FORM: &str = include_str!("../../fis/refine.fis");
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Filter,
    Clear,
    View(View),
}
pub const BASE: &str = include_str!("../../fis/files.fis");
pub const IMAGES: &str = include_str!("../../fis/01-images.fis");
pub const COMPACT: &str = include_str!("../../fis/02-compact.fis");
pub const RESTORE: &str = include_str!("../../fis/03-restore.fis");
pub const LARGEST: &str = include_str!("../../fis/largest.fis");

pub const GUIDE: &str = r#"Reply with a single complete FIS directive without Markdown.
Return the entire layer each time. Use this grammar.
@layer assistant {
  #grid { highlight: $images; }
  @create panel#info in #workspace { title: "Images"; }
  @create metric#count in #info { label: "Images"; value: count($images); }
  @create list#items in #info { items: $images; limit: 5; }
}
Feeds in the current filtered folder are $images (JPEG or PNG), $folders (subdirectories),
$entries (all items), $largest (files by descending size). Choose one for list and count.
The highlight is optional and only accepts $images or $folders. Omit metric or list if asked.
You can change label, title and limit (1 to 10). To dismiss use @drop assistant;
Button actions are grid, list and clearFilter. A form may submit filter with input named query
and optionally choice#mode { name: view; label: "View"; options: [grid, list]; }
You cannot see names, read files, change folders, or perform file operations.
For unsupported requests return UNSUPPORTED."#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Grid,
    List,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    View(View),
    Search,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Recents,
    Home,
    Documents,
    Downloads,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    Images,
    Folders,
    Entries,
    Largest,
}
#[derive(Debug, PartialEq)]
pub struct FilesSchema;

impl Schema for FilesSchema {
    type Tool = Tool;
    type Intent = Intent;
    type Sidebar = Vec<Place>;
    type Body = Option<Feed>;
    type Feed = Feed;
    const CHROME_LAYERS: &'static [&'static str] = &["compact", "images", "refine", "largest"];
    const CAPABILITIES: &'static Capabilities<Feed, Intent> = &Capabilities {
        app: "Files",
        restrictions: "Current filtered folder only. No file contents, names, navigation or file operations.",
        components: PANEL_COMPONENTS,
        items: Feed::Entries,
        feeds: &[
            FeedSpec {
                name: "images",
                label: "Images (JPEG or PNG)",
                feed: Feed::Images,
                highlight: true,
            },
            FeedSpec {
                name: "folders",
                label: "Subfolders",
                feed: Feed::Folders,
                highlight: true,
            },
            FeedSpec {
                name: "entries",
                label: "All visible items",
                feed: Feed::Entries,
                highlight: false,
            },
            FeedSpec {
                name: "largest",
                label: "Largest files by size",
                feed: Feed::Largest,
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
                name: "grid",
                label: "Grid view",
                intent: Intent::View(View::Grid),
                fields: None,
            },
            ActionSpec {
                name: "list",
                label: "List view",
                intent: Intent::View(View::List),
                fields: None,
            },
            ActionSpec {
                name: "filter",
                label: "Search",
                intent: Intent::Filter,
                fields: Some(&[
                    FieldSpec {
                        name: "query",
                        label: "Query",
                        kind: Type::Text,
                        optional: false,
                        require_value: false,
                    },
                    FieldSpec {
                        name: "view",
                        label: "Display as",
                        kind: Type::Choice(&["grid", "list"]),
                        optional: true,
                        require_value: false,
                    },
                ]),
            },
        ],
    };
    const NAVIGATION: &'static str = "path";
    const CONTENT: &'static str = "collection";
    fn tool(name: &str) -> Result<Tool> {
        Ok(match name {
            "grid" => Tool::View(View::Grid),
            "list" => Tool::View(View::List),
            "search" => Tool::Search,
            _ => bail!("unknown Files action {name}"),
        })
    }
    fn sidebar(n: &Node) -> Result<Self::Sidebar> {
        properties(n, &["places", "selected", "pinned"], &[])?;
        expect_binding(n, "selected", "path")?;
        expect_binding(n, "pinned", "pins")?;
        names(n, "places", |name| {
            Ok(match name {
                "recents" => Place::Recents,
                "home" => Place::Home,
                "documents" => Place::Documents,
                "downloads" => Place::Downloads,
                _ => bail!("unknown place {name}"),
            })
        })
    }
    fn body(n: &Node) -> Result<Self::Body> {
        properties(n, &["items", "view", "selection"], &["highlight"])?;
        expect_binding(n, "items", "entries")?;
        expect_binding(n, "view", "view")?;
        expect_binding(n, "selection", "selection")?;
        if !n.props.contains_key("highlight") {
            return Ok(None);
        }
        Ok(Some(
            Self::CAPABILITIES.highlight(binding(n, "highlight")?)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_runtime::{Runtime, assistant::Change};
    const SEARCH: &str = include_str!("../../../../examples/assistant-search.fis");

    #[test]
    fn catalog_checks_the_same_bindings_as_the_builtin_layers() -> Result<()> {
        let base = Runtime::<FilesSchema>::new(BASE)?;
        let caps = FilesSchema::CAPABILITIES;
        assert_eq!(caps.binding("entries")?.feed, caps.items);
        for source in [IMAGES, LARGEST, FORM] {
            base.with_patches(&[source])?;
        }
        for bad in [
            FORM.replace("options: [grid, list]", "options: [grid, unknown]"),
            FORM.replace("name: query;", "name: other;"),
            FORM.replace("submit: filter;", "submit: clearFilter;"),
            FORM.replace("name: view;", "name: query;"),
            IMAGES.replace("highlight: $images", "highlight: $entries"),
        ] {
            assert!(base.with_patches(&[&bad]).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn desktop_profile_requires_its_extension_targets() -> Result<()> {
        for id in ["#workspace", "#grid"] {
            assert!(Runtime::<FilesSchema>::new(&BASE.replace(id, "#other")).is_err());
        }
        let base = Runtime::<FilesSchema>::new(BASE)?;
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
    fn complete_definitions_can_refine_or_start_over() -> Result<()> {
        let base = Runtime::<FilesSchema>::new(BASE)?;
        let created = base.propose(SEARCH)?;
        assert_eq!(created.change, Change::Started);
        let runtime = created.transition.next;
        let update = runtime.propose(&SEARCH.replace("Search", "Find"))?;
        assert_eq!(update.change, Change::Refined);
        assert!(update.transition.retained.contains("assistant"));
        let new = runtime.start_task(SEARCH)?;
        assert_eq!(new.change, Change::Replaced);
        assert!(!new.transition.retained.contains("assistant"));
        for changed in [
            SEARCH.replace("#lookup", "#other"),
            SEARCH.replace("#term", "#other"),
            SEARCH.replace("name: query;", "name: query; required: true;"),
            SEARCH.replace(
                "button#go",
                "choice#mode { name: view; label: \"View\"; options: [grid, list]; } button#go",
            ),
        ] {
            assert_eq!(runtime.propose(&changed)?.change, Change::Replaced);
        }
        let dropped = runtime.propose("@drop assistant;")?;
        assert_eq!(dropped.change, Change::Dismissed);
        assert!(dropped.transition.next.assistant_source().is_none());
        // A local layer with the same name has no model history.
        let local = runtime.with_patches(&["@drop assistant;", SEARCH])?.next;
        assert!(local.assistant_source().is_none());
        assert_eq!(local.propose(SEARCH)?.change, Change::Replaced);
        Ok(())
    }

    #[test]
    fn an_edit_and_reset_during_a_request_still_require_review() -> Result<()> {
        use folio_runtime::{Answer, Drafts, assistant::Resolution};
        let base = Runtime::<FilesSchema>::new(BASE)?;
        let transition = base.propose(SEARCH)?.transition;
        let runtime = transition.next;
        let panel = runtime.layout.panel.as_ref().unwrap();
        let mut drafts = Drafts::default();
        drafts.reconcile(Some(panel), &transition.retained);
        let request = runtime.begin_request(drafts.stamp(false))?;
        drafts.set(&panel.controls[0], Answer::Text("private".into()));
        drafts.reset(panel, 0);
        let result = runtime.resolve(request, drafts.stamp(false), "@drop assistant;")?;
        assert!(matches!(result, Resolution::Review(_)));
        assert_eq!(runtime.assistant_source(), Some(SEARCH));
        let next = runtime.begin_request(drafts.stamp(false))?;
        let result = runtime.resolve(next, drafts.stamp(false), "@drop assistant;")?;
        assert!(matches!(result, Resolution::Publish(_)));
        Ok(())
    }
}
