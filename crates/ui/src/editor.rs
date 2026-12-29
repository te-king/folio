//! A single-line editor. A field owns the committed string. The active editing
//! session owns selection, shaping and IME preedit, none of which enter FIS.
use crate::{Canvas, Color, Key, NamedKey, Point, Rect, rect, rgb};
use accesskit::{Action, ActionData, ActionRequest, Node, NodeId, Role, TextSelection};
use parley::{FontContext, FontWeight, LayoutContext, PlainEditor, StyleProperty};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub fn character_count(s: &str) -> usize {
    s.graphemes(true).count()
}

#[derive(Debug)]
pub enum Edit {
    Insert(String),
    SetValue(String),
    Select(TextSelection),
    Preedit(String, Option<(usize, usize)>),
    SelectAll,
    Point(Point),
    Move(NamedKey, bool),
    Backspace,
    Delete,
}

impl Edit {
    pub fn access(request: &ActionRequest) -> Option<Self> {
        match (&request.action, &request.data) {
            (Action::SetValue, Some(ActionData::Value(s))) => Some(Self::SetValue(s.to_string())),
            (Action::ReplaceSelectedText, Some(ActionData::Value(s))) => {
                Some(Self::Insert(s.to_string()))
            }
            (Action::SetTextSelection, Some(ActionData::SetTextSelection(s))) => {
                Some(Self::Select(*s))
            }
            _ => None,
        }
    }

    pub fn key(key: &Key) -> Option<Self> {
        use NamedKey::*;
        Some(match key {
            Key::Character(s) => Self::Insert(s.to_string()),
            Key::Named(Space) => Self::Insert(" ".into()),
            Key::Named(Backspace) => Self::Backspace,
            Key::Named(Delete) => Self::Delete,
            Key::Named(k @ (ArrowLeft | ArrowRight | Home | End)) => Self::Move(*k, false),
            _ => return None,
        })
    }
}

#[derive(Default)]
pub struct TextEditor(Option<Box<Session>>);

struct Session {
    id: NodeId,
    editor: PlainEditor<()>,
    fonts: FontContext,
    layout: LayoutContext<()>,
    origin: Point,
    // A canceled composition must restore the selection it provisionally replaced.
    composing: Option<Range<usize>>,
}
impl Session {
    fn new(text: &str) -> Self {
        let mut editor = PlainEditor::new(14.);
        editor
            .edit_styles()
            .insert(StyleProperty::FontWeight(FontWeight::new(450.)));
        let mut session = Self {
            id: crate::node_id(),
            editor,
            fonts: FontContext::default(),
            layout: LayoutContext::default(),
            origin: Point::ZERO,
            composing: None,
        };
        session.editor.set_text(text);
        session.driver().move_to_byte(text.len());
        session
    }
    fn driver(&mut self) -> parley::PlainEditorDriver<'_, ()> {
        self.editor.driver(&mut self.fonts, &mut self.layout)
    }
    fn cancel(&mut self, text: &str) {
        if let Some(range) = self.composing.take() {
            self.driver().clear_compose();
            self.editor.set_text(text);
            self.driver().select_byte_range(range.start, range.end);
        }
    }
}

impl TextEditor {
    pub fn blur(&mut self) {
        self.0 = None;
    }
    pub fn composing(&self) -> bool {
        self.0.as_ref().is_some_and(|s| s.composing.is_some())
    }
    fn session(&mut self, text: &str) -> &mut Session {
        if self
            .0
            .as_ref()
            .is_some_and(|s| s.composing.is_none() && s.editor.raw_text() != text)
        {
            self.blur();
        }
        self.0.get_or_insert_with(|| Box::new(Session::new(text)))
    }

    /// Apply an edit, returning whether the committed value changed.
    pub fn apply(&mut self, text: &mut String, limit: usize, edit: Edit) -> bool {
        if matches!(&edit, Edit::Preedit(value,_) if value.is_empty()) && !self.composing() {
            return false;
        }
        let s = self.session(text);
        if let Edit::Preedit(value, cursor) = edit {
            if value.is_empty() {
                s.cancel(text);
            } else if value.len() <= 4096 && !value.contains(char::is_control) {
                s.composing
                    .get_or_insert_with(|| s.editor.raw_selection().text_range());
                let cursor =
                    cursor.filter(|&(a, b)| value.is_char_boundary(a) && value.is_char_boundary(b));
                s.driver().set_compose(&value, cursor);
            }
            return false;
        }
        s.cancel(text);
        let replacing = matches!(edit, Edit::SetValue(_));
        if replacing {
            s.driver().select_all();
        }
        let range = s.editor.raw_selection().text_range();
        match edit {
            Edit::Preedit(..) => unreachable!(),
            Edit::SelectAll => s.driver().select_all(),
            Edit::Point(p) => {
                let offset = p - s.origin;
                s.driver().move_to_point(offset.x as f32, offset.y as f32);
            }
            Edit::Move(key, extend) => {
                use NamedKey::*;
                let mut d = s.driver();
                match (key, extend) {
                    (Home, false) => d.move_to_byte(0),
                    (End, false) => d.move_to_byte(text.len()),
                    (ArrowLeft, false) => d.move_left(),
                    (ArrowRight, false) => d.move_right(),
                    (Home, true) => d.extend_selection_to_byte(0),
                    (End, true) => d.extend_selection_to_byte(text.len()),
                    (ArrowLeft, true) => d.select_left(),
                    (ArrowRight, true) => d.select_right(),
                    _ => {}
                }
            }
            Edit::Select(selection) => s.driver().select_from_accesskit(&selection),
            Edit::Insert(value) | Edit::SetValue(value) => {
                let available = limit.saturating_sub(
                    character_count(&text[..range.start]) + character_count(&text[range.end..]),
                );
                let insert: String = value
                    .graphemes(true)
                    .filter(|g| !g.contains(char::is_control))
                    .take(available)
                    .collect();
                if !insert.is_empty() || value.is_empty() {
                    s.driver().insert_or_replace_selection(&insert);
                }
            }
            Edit::Backspace | Edit::Delete => {
                let mut d = s.driver();
                if range.is_empty() {
                    let at = range.start;
                    if matches!(edit, Edit::Backspace) {
                        if let Some((prev, _)) = text[..at].grapheme_indices(true).next_back() {
                            d.select_byte_range(prev, at);
                        }
                    } else if let Some(next) = text[at..].graphemes(true).next() {
                        d.select_byte_range(at, at + next.len());
                    }
                }
                d.delete_selection();
            }
        }
        let next = s.editor.raw_text();
        if next == text {
            return false;
        }
        next.clone_into(text);
        true
    }

    pub fn access_edit(&self, request: &ActionRequest) -> Option<Edit> {
        if request.target_node == self.0.as_ref()?.id {
            Edit::access(request)
        } else {
            None
        }
    }
    /// Provide Parley's text runs and selection for the focused input.
    pub fn expose(&mut self, access: &mut crate::Accessibility, node: &mut Node) {
        let Some(s) = self.0.as_mut() else { return };
        let p = s.origin;
        s.driver().accessibility(
            &mut access.update,
            node,
            crate::node_id,
            p.x,
            p.y,
            |_, _| {},
        );
    }
    pub fn native(&mut self, canvas: &mut Canvas, r: Rect, label: &str, text: &str, color: Color) {
        self.paint(canvas, r, text, color);
        let id = self.session(text).id;
        let mut node = Node::new(Role::TextInput);
        node.set_label(label);
        node.set_bounds(crate::bounds(r));
        node.set_value(text);
        node.add_action(Action::SetValue);
        node.add_action(Action::ReplaceSelectedText);
        self.expose(&mut canvas.access, &mut node);
        canvas.access.push(id, node, true);
    }

    /// Paint the same shaped line used for cursor movement and hit testing.
    pub fn paint(&mut self, canvas: &mut Canvas, r: Rect, text: &str, color: Color) {
        if r.width() <= 1. || r.height() <= 0. {
            return;
        }
        let s = self.session(text);
        let layout = s.editor.layout(&mut s.fonts, &mut s.layout);
        let height = f64::from(layout.height());
        let caret = s.editor.cursor_geometry(1.);
        let ime = s.editor.ime_cursor_area();
        let edge = caret.unwrap_or(ime).x1;
        let x = (r.x0 - (edge + 1. - r.width()).max(0.)).round();
        let y = (r.center().y - height / 2.).round();
        s.origin = Point::new(x, y);
        let bounds = |b: parley::BoundingBox| Rect::new(x + b.x0, y + b.y0, x + b.x1, y + b.y1);
        canvas.ime = Some((r, bounds(ime).intersect(r)));
        canvas.clip(r, 0.);
        s.editor
            .selection_geometry_with(|b, _| canvas.fill(bounds(b), 0., rgb(0xdedaff)));
        Canvas::glyphs(
            &mut canvas.scene,
            s.editor.try_layout().unwrap(),
            x,
            y,
            color,
        );
        if s.composing.is_some() {
            canvas.fill(
                rect(
                    x + ime.x0,
                    (y + ime.y1 - 1.).min(r.y1 - 1.),
                    ime.x1 - ime.x0,
                    1.,
                ),
                0.,
                color,
            );
        }
        if let Some(b) = caret {
            canvas.fill(bounds(b), 0., color);
        }
        canvas.end_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use NamedKey::*;

    #[test]
    fn movement_and_replacement_obey_single_line_grapheme_limit() {
        let mut editor = TextEditor::default();
        let mut text = String::from("ab");
        editor.apply(&mut text, 3, Edit::Move(ArrowLeft, false));
        editor.apply(&mut text, 3, Edit::Insert("\n👩‍🎨q".into()));
        assert_eq!(text, "a👩‍🎨b");
        editor.apply(&mut text, 3, Edit::Backspace);
        assert_eq!(text, "ab");
        editor.apply(&mut text, 3, Edit::Move(Home, true));
        editor.apply(&mut text, 3, Edit::Insert("e\u{301}".into()));
        assert_eq!(text, "e\u{301}b");
        editor.apply(&mut text, 3, Edit::Move(Home, false));
        editor.apply(&mut text, 3, Edit::Delete);
        assert_eq!(text, "b");
    }

    #[test]
    fn preedit_is_provisional_and_cancel_restores_selection() {
        let mut editor = TextEditor::default();
        let mut text = String::from("old");
        editor.apply(&mut text, 3, Edit::SelectAll);
        editor.apply(&mut text, 3, Edit::Preedit("に".into(), Some((1, 1))));
        assert_eq!(text, "old");
        assert!(editor.composing());
        editor.apply(&mut text, 3, Edit::Preedit("日本".into(), Some((6, 6))));
        editor.apply(&mut text, 3, Edit::Preedit(String::new(), None));
        assert!(!editor.composing());
        assert_eq!(text, "old");
        editor.apply(&mut text, 3, Edit::Insert("日本".into()));
        assert_eq!(text, "日本");
    }

    #[test]
    fn caret_tracks_the_scrolled_line_and_can_be_repositioned() {
        let mut editor = TextEditor::default();
        let mut text = "abc def ghi jkl".to_string();
        let mut canvas = Canvas::default();
        let area = rect(12., 4., 42., 22.);
        editor.paint(&mut canvas, area, &text, rgb(0));
        let (_, ime) = canvas.ime.unwrap();
        assert!(ime.x0 > area.x0 && ime.x1 <= area.x1);
        editor.apply(&mut text, 40, Edit::Move(Home, false));
        editor.paint(&mut canvas, area, &text, rgb(0));
        assert_eq!(canvas.ime.unwrap().1.x0, area.x0);
        editor.apply(&mut text, 40, Edit::Point(area.center()));
        editor.apply(&mut text, 40, Edit::Insert("!".into()));
        assert!(text.find('!').is_some_and(|i| i > 0 && i < text.len() - 1));
        canvas.clear();
        assert!(canvas.ime.is_none());
    }
}
