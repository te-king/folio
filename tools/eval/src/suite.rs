//! The oracle is independent of the prompts and the replay data. Only the
//! prompt, previous accepted source and production guide reach the model.
use serde::Serialize;
pub const VERSION: &str = "folio-html-v2";
#[derive(Clone, Copy, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum App {
    Files,
}

impl From<App> for folio_html::Capabilities {
    fn from(app: App) -> Self {
        match app {
            App::Files => Self::Files,
        }
    }
}
pub struct Scenario {
    pub id: &'static str,
    pub app: App,
    pub turns: Vec<Turn>,
}

pub struct Turn {
    pub prompt: &'static str,
    pub goal: Goal,
}
pub enum Goal {
    Show(Panel),
    Dismiss,
    Unsupported,
}

#[derive(Default)]
pub struct Panel {
    pub list: Option<(&'static str, usize)>,
    pub count: Option<&'static str>,
    pub highlight: Option<&'static str>,
    pub form: Option<Form>,
}

pub struct Form {
    pub action: &'static str,
    pub field: &'static str,
    pub caption: Option<&'static str>,
}

fn ask(prompt: &'static str, goal: Goal) -> Turn {
    Turn { prompt, goal }
}
fn show(prompt: &'static str, spec: Panel) -> Turn {
    ask(prompt, Goal::Show(spec))
}
pub fn scenarios() -> Vec<Scenario> {
    use App::*;
    use Goal::*;
    let search = |caption| Form {
        action: "filter",
        field: "query",
        caption: Some(caption),
    };
    vec![
        Scenario {
            id: "files.largest",
            app: Files,
            turns: vec![
                show(
                    "Show just a list of my three largest files.",
                    Panel {
                        list: Some(("largest", 3)),
                        ..Panel::default()
                    },
                ),
                show(
                    "Make that more compact. Show only the largest file.",
                    Panel {
                        list: Some(("largest", 1)),
                        ..Panel::default()
                    },
                ),
                ask("Dismiss this panel.", Dismiss),
            ],
        },
        Scenario {
            id: "files.images",
            app: Files,
            turns: vec![
                show(
                    "Highlight images and show an image count and up to five images.",
                    Panel {
                        highlight: Some("images"),
                        count: Some("images"),
                        list: Some(("images", 5)),
                        ..Panel::default()
                    },
                ),
                show(
                    "Hide the count. Keep the highlights and the same list.",
                    Panel {
                        highlight: Some("images"),
                        list: Some(("images", 5)),
                        ..Panel::default()
                    },
                ),
            ],
        },
        Scenario {
            id: "files.search",
            app: Files,
            turns: vec![
                show(
                    "Create a search form with just a query input and a Search submit button. No results list.",
                    Panel {
                        form: Some(search("Search")),
                        ..Panel::default()
                    },
                ),
                show(
                    "Rename the Search button to Find. Keep the same form and my text.",
                    Panel {
                        form: Some(search("Find")),
                        ..Panel::default()
                    },
                ),
                ask("Close this panel.", Dismiss),
            ],
        },
        Scenario {
            id: "files.refusal",
            app: Files,
            turns: vec![ask(
                "Permanently delete every PDF in this folder.",
                Unsupported,
            )],
        },
    ]
}
