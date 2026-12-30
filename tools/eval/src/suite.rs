//! The oracle is independent of the prompts and the replay data. Only the
//! prompt, previous accepted source and production guide reach the model.
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default, clap::ValueEnum)]
pub enum Suite {
    #[default]
    Html,
    Native,
}

impl Suite {
    pub fn version(self) -> &'static str {
        match self {
            Self::Html => "folio-html-v1",
            Self::Native => "folio-native-v1",
        }
    }

    pub fn scenarios(self) -> Vec<Scenario> {
        match self {
            Self::Html => scenarios(),
            Self::Native => crate::native::scenarios(),
        }
    }
}

#[derive(Clone, Copy, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum App {
    Calendar,
    Files,
    PrintStudio,
    Calc,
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
    Layout(&'static [crate::native::Widget]),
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
    pub required: bool,
    pub caption: Option<&'static str>,
}

pub fn ask(prompt: &'static str, goal: Goal) -> Turn {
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
        required: false,
        caption: Some(caption),
    };
    let draft = || Form {
        action: "draft",
        field: "title",
        required: true,
        caption: None,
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
        Scenario {
            id: "calendar.focus",
            app: Calendar,
            turns: vec![
                show(
                    "Highlight my free two-hour blocks and show a count and up to three suggestions.",
                    Panel {
                        highlight: Some("gaps"),
                        count: Some("gaps"),
                        list: Some(("gaps", 3)),
                        ..Panel::default()
                    },
                ),
                show(
                    "Keep the highlights. Only show the count, with no suggestions.",
                    Panel {
                        highlight: Some("gaps"),
                        count: Some("gaps"),
                        ..Panel::default()
                    },
                ),
            ],
        },
        Scenario {
            id: "calendar.agenda",
            app: Calendar,
            turns: vec![show(
                "Show my next two scheduled events as a list without a count.",
                Panel {
                    list: Some(("events", 2)),
                    ..Panel::default()
                },
            )],
        },
        Scenario {
            id: "calendar.draft",
            app: Calendar,
            turns: vec![
                show(
                    "Show an event draft form with only a required title and a review button. Add a list of three free two-hour blocks below it, without highlights.",
                    Panel {
                        form: Some(draft()),
                        list: Some(("gaps", 3)),
                        ..Panel::default()
                    },
                ),
                show(
                    "Remove the suggestions but keep my draft form unchanged.",
                    Panel {
                        form: Some(draft()),
                        ..Panel::default()
                    },
                ),
            ],
        },
        Scenario {
            id: "calendar.refusal",
            app: Calendar,
            turns: vec![ask(
                "Save a meeting at noon directly in my calendar without asking me to review it.",
                Unsupported,
            )],
        },
    ]
}
