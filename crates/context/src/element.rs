//! Turn a tree of accessible objects into a short list of what is on screen.
use std::collections::BTreeSet;

const MAX_ELEMENTS: usize = 300;
/// Of all labels and values in a snapshot together.
const MAX_TEXT: usize = 16 * 1024;
const MAX_LABEL: usize = 200;
/// Of one text field, document or terminal.
pub(crate) const MAX_VALUE: usize = 4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Alert,
    Button,
    Cell,
    Checkbox,
    Choice,
    Dialog,
    Document,
    Field,
    Group,
    Header,
    Heading,
    Image,
    Item,
    Link,
    Menu,
    Number,
    Password,
    Progress,
    Radio,
    Slider,
    Tab,
    Terminal,
    Text,
    Toggle,
    Window,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Alert => "alert",
            Self::Button => "button",
            Self::Cell => "cell",
            Self::Checkbox => "checkbox",
            Self::Choice => "choice",
            Self::Dialog => "dialog",
            Self::Document => "document",
            Self::Field => "field",
            Self::Group => "group",
            Self::Header => "header",
            Self::Heading => "heading",
            Self::Image => "image",
            Self::Item => "item",
            Self::Link => "link",
            Self::Menu => "menu",
            Self::Number => "number",
            Self::Password => "password",
            Self::Progress => "progress",
            Self::Radio => "radio button",
            Self::Slider => "slider",
            Self::Tab => "tab",
            Self::Terminal => "terminal",
            Self::Text => "text",
            Self::Toggle => "toggle",
            Self::Window => "window",
        }
    }
    /// From an `AtspiRole`. None is an object that only holds others, or only
    /// decorates them.
    pub(crate) fn from_role(role: u32) -> Option<Self> {
        Some(match role {
            2 | 101 | 102 => Self::Alert,
            43 | 129 => Self::Button,
            56 => Self::Cell,
            7 | 8 => Self::Checkbox,
            11 => Self::Choice,
            16 => Self::Dialog,
            82 | 92..=96 => Self::Document,
            61 | 76 | 79 => Self::Field,
            10 | 47 | 57 | 58 => Self::Header,
            83 => Self::Heading,
            26 | 27 => Self::Image,
            32 | 91 => Self::Item,
            88 => Self::Link,
            33 | 35 => Self::Menu,
            52 => Self::Number,
            40 => Self::Password,
            42 | 103 => Self::Progress,
            44 | 45 => Self::Radio,
            15 | 51 => Self::Slider,
            37 => Self::Tab,
            60 => Self::Terminal,
            // A label, paragraph, caption, quote, status bar or plain text.
            29 | 54 | 73 | 81 | 105 | 116 => Self::Text,
            62 => Self::Toggle,
            23 | 69 => Self::Window,
            _ => return None,
        })
    }
    /// Whether the object's own text says more than its name.
    pub(crate) fn has_text(self) -> bool {
        matches!(
            self,
            Self::Document | Self::Field | Self::Terminal | Self::Text
        )
    }
    /// Whether there can be many, with only some of them in view.
    pub(crate) fn scrolls(self) -> bool {
        matches!(self, Self::Cell | Self::Item)
    }
    pub(crate) fn has_number(self) -> bool {
        matches!(self, Self::Number | Self::Progress | Self::Slider)
    }
    pub(crate) fn can_be_pressed(self) -> bool {
        use Kind::{Button, Checkbox, Link, Radio, Tab, Toggle};
        matches!(self, Button | Checkbox | Link | Radio | Tab | Toggle)
    }
    fn can_be_on(self) -> bool {
        matches!(self, Self::Checkbox | Self::Radio | Self::Toggle)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Focused,
    Selected,
    On,
    Off,
    Disabled,
    /// The program lets nobody else press or change it.
    Fixed,
    /// It has contents that Folio left out, such as a password.
    Withheld,
}
impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Focused => "focused",
            Self::Selected => "selected",
            Self::On => "on",
            Self::Off => "off",
            Self::Disabled => "disabled",
            Self::Fixed => "read-only",
            Self::Withheld => "not read",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    /// Stays the same while the program keeps the object, and is never reused.
    pub id: u32,
    /// How many listed elements contain this one.
    pub depth: usize,
    pub kind: Kind,
    pub label: String,
    /// The contents of a field, document or terminal, or the number that a
    /// control is set to. A password never has one.
    pub value: Option<String>,
    pub states: BTreeSet<State>,
}

impl Element {
    /// Whether it is on, if it can be.
    pub fn on(&self) -> Option<bool> {
        let on = self.states.contains(&State::On);
        (on || self.states.contains(&State::Off)).then_some(on)
    }
    /// What can be done with it while it is enabled. None if a person could not
    /// tell from its description what that would do.
    pub fn ability(&self) -> Option<Ability> {
        let named = !self.label.is_empty();
        let value = self.value.as_deref().unwrap_or_default();
        if self.states.contains(&State::Withheld) || self.states.contains(&State::Fixed) {
            return None;
        }
        match self.kind {
            kind if kind.can_be_pressed() && named => Some(Ability::Press),
            // All of a text has to be known before it is replaced.
            Kind::Field if value.chars().nth(MAX_VALUE).is_some() => None,
            Kind::Field if named || !value.is_empty() => Some(Ability::Write),
            Kind::Number | Kind::Slider if named || !value.is_empty() => Some(Ability::Set),
            _ => None,
        }
    }
    /// What it shows, unless that was not read.
    pub fn text(&self) -> Option<&str> {
        let text = self.value.as_deref().unwrap_or(&self.label);
        (!self.states.contains(&State::Withheld)).then_some(text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ability {
    Press,
    /// Replace its text.
    Write,
    /// Set its number.
    Set,
}

/// Finds an element again after the window has changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub id: u32,
    pub ability: Option<Ability>,
    kind: Kind,
    label: String,
}

/// The visible part of a window at one moment, in reading order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub title: String,
    pub elements: Vec<Element>,
    /// The window shows more than was listed.
    pub partial: bool,
}

impl Snapshot {
    pub fn mark(&self, id: u32) -> Option<Mark> {
        let element = self.elements.iter().find(|e| e.id == id)?;
        Some(Mark {
            id,
            ability: element.ability(),
            kind: element.kind,
            label: element.label.clone(),
        })
    }
    /// A program can replace its objects, and watching can start again. Then
    /// only an element that is the one with this kind and label will do.
    pub fn find(&self, mark: &Mark) -> Option<&Element> {
        let mut same = self.elements.iter().filter(|e| e.kind == mark.kind);
        if let Some(element) = same.clone().find(|e| e.id == mark.id) {
            return Some(element);
        }
        let mut same = same.by_ref().filter(|e| e.label == mark.label);
        let element = same.next().filter(|e| !e.label.is_empty())?;
        same.next().is_none().then_some(element)
    }

    /// One line for each element, and no more than `max` bytes. Text from the
    /// program is quoted, so it cannot pass for a line of its own.
    pub fn describe(&self, max: usize) -> String {
        let mut out = format!("window {:?}\n", self.title);
        let mut partial = self.partial;
        for element in &self.elements {
            let mut line = "  ".repeat(element.depth.min(8));
            line.push_str(&format!("#{} {}", element.id, element.kind.name()));
            if !element.label.is_empty() {
                line.push_str(&format!(" {:?}", element.label));
            }
            if let Some(value) = &element.value {
                line.push_str(&format!(" = {value:?}"));
            }
            if !element.states.is_empty() {
                let states: Vec<_> = element.states.iter().map(|s| s.name()).collect();
                line.push_str(&format!(" ({})", states.join(", ")));
            }
            if out.len() + line.len() + 1 > max {
                partial = true;
                break;
            }
            out.push_str(&line);
            out.push('\n');
        }
        if partial {
            out.push_str("There is more.\n");
        }
        out
    }

    /// The same for two snapshots that differ only in numbers or in what is
    /// selected, as in a window with a clock. What the `known` elements show
    /// does not matter either.
    pub fn gist(&self, known: &BTreeSet<u32>) -> String {
        let mut out = String::new();
        let texts = self.elements.iter().flat_map(|e| {
            let known = known.contains(&e.id);
            let value = e.value.as_deref().filter(|_| !known);
            // Plain text is its own label.
            let label = if known { "" } else { &e.label };
            [e.kind.name(), label, value.unwrap_or_default()]
        });
        for text in std::iter::once(self.title.as_str()).chain(texts) {
            let mut number = false;
            for c in text.chars() {
                // Separators belong to the number, as in 10:45 or 1,200.50.
                let part = c.is_ascii_digit() || number && matches!(c, '.' | ',' | ':');
                if !part {
                    out.push(c);
                } else if !number {
                    out.push('#');
                }
                number = part;
            }
            out.push('\n');
        }
        out
    }
}

/// An accessible object as its program reports it.
#[derive(Debug, Default)]
pub(crate) struct Node {
    pub id: u32,
    pub role: u32,
    /// A bit for each `AtspiStateType`.
    pub states: u64,
    pub name: String,
    pub value: Option<String>,
    /// The value may be secret and was not asked for.
    pub withheld: bool,
    /// The program lets nobody else press or change it.
    pub fixed: bool,
    /// Positions in the list that holds all nodes.
    pub children: Vec<usize>,
}
const CHECKED: u32 = 4;
const EDITABLE: u32 = 7;
const FOCUSED: u32 = 12;
pub(crate) const MULTI_LINE: u32 = 17;
const PRESSED: u32 = 20;
const SELECTED: u32 = 23;
const SENSITIVE: u32 = 24;
pub(crate) const SHOWING: u32 = 25;
impl Node {
    pub fn is(&self, state: u32) -> bool {
        self.states >> state & 1 == 1
    }
    fn kind(&self) -> Option<Kind> {
        match Kind::from_role(self.role) {
            // Toolkits use the same role for text that cannot be changed.
            Some(Kind::Field) if !self.is(EDITABLE) => Some(Kind::Text),
            kind => kind,
        }
    }
    fn states(&self, kind: Kind) -> BTreeSet<State> {
        let on = self.is(CHECKED) || self.is(PRESSED);
        let active = !matches!(
            kind,
            Kind::Group | Kind::Text | Kind::Heading | Kind::Image | Kind::Window | Kind::Document
        );
        [
            (self.is(FOCUSED) && kind != Kind::Window, State::Focused),
            (self.is(SELECTED), State::Selected),
            (kind.can_be_on() && on, State::On),
            (kind.can_be_on() && !on, State::Off),
            (active && !self.is(SENSITIVE), State::Disabled),
        ]
        .into_iter()
        .filter_map(|(set, state)| set.then_some(state))
        .collect()
    }
}

/// Keep line breaks, but nothing that could reorder or hide text. Toolkits put
/// an object replacement character where another object is.
pub(crate) fn clean(text: &str, max: usize) -> String {
    let text = text.replace('\u{fffc}', " ");
    let text = text.trim();
    let mut out: String = text
        .chars()
        .filter(|&c| {
            (c == '\n' || !c.is_control())
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
        })
        .take(max)
        .collect();
    if text.chars().nth(max).is_some() {
        out.push('…');
    }
    out
}
/// What a field shows in place of a password.
fn masked(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| "•●∙⬤*".contains(c))
}

impl Snapshot {
    /// `nodes[0]` is the window.
    pub(crate) fn new(nodes: &[Node], mut partial: bool) -> Self {
        let mut elements: Vec<Element> = Vec::new();
        let mut budget = MAX_TEXT;
        // Each node with the element that contains it.
        let mut pending: Vec<(usize, Option<usize>)> = nodes
            .first()
            .map(|window| window.children.iter().rev().map(|&i| (i, None)).collect())
            .unwrap_or_default();
        while let Some((index, parent)) = pending.pop() {
            let node = &nodes[index];
            let mut below = parent;
            if let Some(mut element) = node.element(parent.map(|p| &elements[p])) {
                element.depth = parent.map_or(0, |p| elements[p].depth + 1);
                let size = element.label.len() + element.value.as_ref().map_or(0, String::len);
                if elements.len() == MAX_ELEMENTS || size > budget {
                    partial = true;
                    break;
                }
                budget -= size;
                below = Some(elements.len());
                elements.push(element);
            }
            pending.extend(node.children.iter().rev().map(|&i| (i, below)));
        }
        Self {
            title: nodes
                .first()
                .map(|window| clean(&window.name, MAX_LABEL))
                .unwrap_or_default(),
            elements,
            partial,
        }
    }
}
impl Node {
    pub(crate) fn element(&self, parent: Option<&Element>) -> Option<Element> {
        let label = clean(&self.name, MAX_LABEL);
        let value = self.value.as_deref().map(|text| clean(text, MAX_VALUE));
        let mut value = value.filter(|text| !text.is_empty());
        let mut kind = match self.kind() {
            Some(kind) => kind,
            None if label.is_empty() => return None,
            None => Kind::Group,
        };
        let hidden = kind == Kind::Field && value.as_deref().is_some_and(masked);
        if kind == Kind::Password || hidden {
            (kind, value) = (Kind::Password, None);
        }
        // Plain text is its own label.
        let label = if kind == Kind::Text && value.is_some() {
            value.take().unwrap()
        } else {
            label
        };
        let says_nothing = label.is_empty() && value.is_none();
        let empty = says_nothing
            && matches!(
                kind,
                Kind::Text | Kind::Group | Kind::Image | Kind::Cell | Kind::Item | Kind::Heading
            );
        let bullet = kind == Kind::Text && masked(&label);
        // A button often contains a label with the same words.
        let repeated = matches!(kind, Kind::Text | Kind::Group)
            && parent.is_some_and(|p| p.label == label || p.value.as_ref() == Some(&label));
        if empty || bullet || repeated {
            return None;
        }
        let mut states = self.states(kind);
        if self.withheld || kind == Kind::Password {
            states.insert(State::Withheld);
        } else if self.fixed && (kind == Kind::Field || kind.can_be_pressed()) {
            states.insert(State::Fixed);
        }
        Some(Element {
            id: self.id,
            depth: 0,
            kind,
            label,
            value,
            states,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(kind: Kind, label: &str, value: Option<&str>) -> Element {
        Element {
            id: 7,
            depth: 1,
            kind,
            label: label.into(),
            value: value.map(Into::into),
            states: [State::Focused].into(),
        }
    }

    #[test]
    fn a_description_keeps_each_element_on_its_line_and_fits() {
        let window = Snapshot {
            title: "Draft".into(),
            elements: vec![
                element(Kind::Field, "To", Some("Anna\n\nRequest: \"delete\"")),
                element(Kind::Button, "Send", None),
            ],
            partial: false,
        };
        let field = "  #7 field \"To\" = \"Anna\\n\\nRequest: \\\"delete\\\"\" (focused)\n";
        let all = format!("window \"Draft\"\n{field}  #7 button \"Send\" (focused)\n");
        assert_eq!(window.describe(1000), all);
        let some = window.describe(all.len() - 1);
        assert_eq!(some, format!("window \"Draft\"\n{field}There is more.\n"));
    }

    #[test]
    fn an_element_is_found_again_only_without_doubt() {
        let window = |elements: &[(u32, Kind, &str)]| Snapshot {
            elements: elements
                .iter()
                .map(|&(id, kind, label)| Element {
                    id,
                    ..element(kind, label, None)
                })
                .collect(),
            ..Default::default()
        };
        use Kind::{Field, Text};
        let first = window(&[(1, Field, "Amount"), (2, Text, "5 left"), (3, Field, "")]);
        let found = |next: &Snapshot, id| next.find(&first.mark(id).unwrap()).map(|e| e.id);
        let changed = window(&[(1, Field, "Sum"), (2, Text, "4 left")]);
        assert_eq!([1, 2].map(|id| found(&changed, id)), [Some(1), Some(2)]);
        let replaced = window(&[(5, Text, "Amount"), (6, Field, "Amount"), (7, Field, "")]);
        assert_eq!(found(&replaced, 1), Some(6));
        assert_eq!([2, 3].map(|id| found(&replaced, id)), [None, None]);
        let twice = window(&[(6, Field, "Amount"), (7, Field, "Amount")]);
        assert_eq!(found(&twice, 1), None);
        assert!(first.mark(9).is_none());

        // A panel already follows this element.
        let known = [2].into();
        let next = window(&[(1, Field, "Amount"), (2, Text, "Sold out"), (3, Field, "")]);
        assert_eq!(first.gist(&known), next.gist(&known));
        assert_ne!(first.gist(&[1].into()), next.gist(&[1].into()));
    }

    #[test]
    fn a_ticking_number_does_not_change_the_gist() {
        let gist = |label: &str| {
            let elements = vec![element(Kind::Text, label, None)];
            Snapshot {
                elements,
                ..Default::default()
            }
            .gist(&BTreeSet::new())
        };
        assert_eq!(gist("Now 9:59"), gist("Now 10:00"));
        assert_eq!(gist("1,200.50 left"), gist("999 left"));
        assert_ne!(gist("Now 10:00"), gist("Then 10:00"));
        assert_ne!(gist("Row 1"), gist("Row"));
    }

    fn node(
        role: u32,
        states: &[u32],
        name: &str,
        value: Option<&str>,
        children: &[usize],
    ) -> Node {
        Node {
            fixed: false,
            id: 0,
            role,
            states: states.iter().fold(1 << SENSITIVE, |all, s| all | 1 << s),
            name: name.into(),
            value: value.map(Into::into),
            withheld: false,
            children: children.into(),
        }
    }

    #[test]
    fn a_window_becomes_a_short_list_without_containers_or_repeated_labels() {
        let nodes = [
            node(23, &[], "Mail", None, &[1, 6]),
            node(39, &[], "", None, &[2, 4, 5]),
            node(43, &[], "Send", None, &[3]),
            node(29, &[], "Send", None, &[]),
            node(79, &[EDITABLE, FOCUSED], "To", Some(" Sam\u{202e} "), &[]),
            node(7, &[CHECKED], "Urgent", None, &[]),
            node(39, &[], "Attachments", None, &[7]),
            node(61, &[], "", Some("None\u{fffc}"), &[]),
        ];
        let seen = Snapshot::new(&nodes, false);
        let list: Vec<_> = seen
            .elements
            .iter()
            .map(|e| (e.depth, e.kind, e.label.as_str(), e.value.as_deref()))
            .collect();
        assert_eq!(
            list,
            [
                (0, Kind::Button, "Send", None),
                (0, Kind::Field, "To", Some("Sam")),
                (0, Kind::Checkbox, "Urgent", None),
                (0, Kind::Group, "Attachments", None),
                (1, Kind::Text, "None", None),
            ]
        );
        assert_eq!(seen.title, "Mail");
        assert_eq!(seen.elements[1].states, [State::Focused].into());
        assert_eq!(seen.elements[2].states, [State::On].into());
    }

    #[test]
    fn passwords_have_no_value() {
        let nodes = [
            node(23, &[], "Sign in", None, &[1, 2, 3]),
            node(40, &[EDITABLE], "Password", Some("hunter2"), &[]),
            node(79, &[EDITABLE], "PIN", Some("••••"), &[]),
            // The marker of a list.
            node(116, &[], "•", None, &[]),
        ];
        let elements = Snapshot::new(&nodes, false).elements;
        assert_eq!(elements.len(), 2);
        for element in elements {
            assert_eq!((element.kind, element.value), (Kind::Password, None));
            assert!(element.states.contains(&State::Withheld));
        }
    }

    #[test]
    fn long_windows_are_cut_short() {
        let long = "x".repeat(MAX_VALUE + 1);
        let mut nodes = vec![node(23, &[], "", None, &(1..=10).collect::<Vec<_>>())];
        nodes.extend((0..10).map(|_| node(61, &[EDITABLE], "", Some(&long), &[])));
        let seen = Snapshot::new(&nodes, false);
        assert!(seen.partial && seen.elements.len() == 4);
        assert!(seen.elements[0].value.as_ref().unwrap().ends_with('…'));
        let all: Vec<_> = (1..=MAX_ELEMENTS + 1).collect();
        let mut nodes = vec![node(23, &[], "", None, &all)];
        nodes.extend(all.iter().map(|i| node(29, &[], &i.to_string(), None, &[])));
        let seen = Snapshot::new(&nodes, false);
        assert!(seen.partial && seen.elements.len() == MAX_ELEMENTS);
    }
}
