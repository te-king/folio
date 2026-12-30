//! The oracle is independent of the prompts and the replay data. Only the
//! prompt, previous accepted source and production guide reach the model.
use folio_calendar_profile as cal;
use folio_files_profile as files;
use folio_runtime::Schema;
use serde::Serialize;

pub const VERSION: &str = "folio-v1";

pub trait Profile: Schema<Feed: std::fmt::Debug> {
    const GUIDE: &'static str;
    const BASE: &'static str;
    fn highlight(body: &Self::Body) -> Option<Self::Feed>;
}
impl Profile for files::FilesSchema {
    const GUIDE: &'static str = files::GUIDE;
    const BASE: &'static str = files::BASE;
    fn highlight(body: &Self::Body) -> Option<Self::Feed> {
        *body
    }
}
impl Profile for cal::CalendarSchema {
    const GUIDE: &'static str = cal::GUIDE;
    const BASE: &'static str = cal::BASE;
    fn highlight(body: &Self::Body) -> Option<Self::Feed> {
        body.highlight.then_some(cal::Feed::Gaps)
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum App {
    Calendar,
    Files,
}

pub struct Scenario {
    pub id: &'static str,
    pub app: App,
    pub turns: Vec<Turn>,
}

pub struct Turn {
    pub prompt: &'static str,
    pub goal: Goal,
    /// Synthetic edit made after the request starts but before resolution.
    pub type_into: Option<&'static str>,
}
pub enum Goal {
    Show(Panel),
    Dismiss,
    ReviewDismissal,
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

fn ask(prompt: &'static str, goal: Goal) -> Turn {
    Turn {
        prompt,
        goal,
        type_into: None,
    }
}
fn show(prompt: &'static str, spec: Panel) -> Turn {
    ask(prompt, Goal::Show(spec))
}
fn editing(mut turn: Turn, field: &'static str) -> Turn {
    turn.type_into = Some(field);
    turn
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
                editing(
                    show(
                        "Rename the Search button to Find. Keep the same form and my text.",
                        Panel {
                            form: Some(search("Find")),
                            ..Panel::default()
                        },
                    ),
                    "query",
                ),
                ask("Close this panel.", ReviewDismissal),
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
                    list: Some(("visibleEvents", 2)),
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
                editing(
                    show(
                        "Remove the suggestions but keep my draft form unchanged.",
                        Panel {
                            form: Some(draft()),
                            ..Panel::default()
                        },
                    ),
                    "title",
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
