//! Resolve physical input against the last frame and semantic requests against
//! the live field. A native editing session belongs to its view, never the app.
use crate::{Interface, Invocation, Schema};
use anyhow::Result;
use folio_ui::{Command, Edit, Input, Key, NamedKey, Rect, TextEditor};

/// An inline editor shares the workspace with forms. A modal hides them.
#[derive(Clone, Copy)]
pub enum InputScope<'a> {
    Workspace,
    Inline(&'a TextEditor),
    Modal(Option<&'a TextEditor>),
}
impl InputScope<'_> {
    fn editor(&self) -> Option<&TextEditor> {
        match self {
            Self::Inline(editor) | Self::Modal(Some(editor)) => Some(editor),
            _ => None,
        }
    }
}

pub enum Route<A, I> {
    Action(A),
    Form(Result<Option<Invocation<I>>>),
    NativeEdit(Edit),
    Key(Key),
    Scroll(f64),
    Patch(String),
    Reply(Result<String>),
    Redraw,
    Ignore,
}

/// Painting publishes actions in stacking order. Their indices are only
/// valid until a change schedules another frame.
pub struct HitMap<A>(Vec<(Rect, A)>);
impl<A> Default for HitMap<A> {
    fn default() -> Self {
        Self(Vec::new())
    }
}
impl<A> HitMap<A> {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub(crate) fn push(&mut self, hit: (Rect, A)) {
        self.0.push(hit);
    }
    pub fn iter(&self) -> std::slice::Iter<'_, (Rect, A)> {
        self.0.iter()
    }
    pub fn finish(&mut self, command: Command) -> Command {
        if command.requests_redraw() {
            self.clear();
        }
        command
    }
}

impl<A: Copy> HitMap<A> {
    pub fn route<S: Schema>(
        &self,
        ui: &mut Interface<S>,
        scope: InputScope<'_>,
        event: Input,
    ) -> Route<A, S::Intent> {
        use InputScope::*;
        let modal = matches!(scope, Modal(_));
        match event {
            Input::Click(p) => match self.iter().rev().find(|(r, _)| r.contains(p)) {
                Some((_, action)) => Route::Action(*action),
                None if self.0.is_empty() => Route::Ignore,
                None => {
                    ui.forms.blur();
                    Route::Redraw
                }
            },
            Input::Activate(area) => self
                .iter()
                .rev()
                .find(|(r, _)| *r == area)
                .map_or(Route::Ignore, |(_, action)| Route::Action(*action)),
            Input::Access(request) => {
                if !modal && let Some(target) = ui.form_target(request.target_node) {
                    Route::Form(ui.form_access(target, &request))
                } else if let Some(edit) = scope.editor().and_then(|e| e.access_edit(&request)) {
                    Route::NativeEdit(edit)
                } else {
                    Route::Ignore
                }
            }
            Input::Edit(edit) => match scope {
                Workspace if ui.forms.focused_id().is_some() => {
                    ui.form_edit(edit);
                    Route::Redraw
                }
                Workspace | Modal(None) => Route::Ignore,
                _ => Route::NativeEdit(edit),
            },
            Input::Key(key) if matches!(scope, Workspace) && ui.takes_key(&key) => {
                Route::Form(ui.form_key(&key))
            }
            Input::Key(key) => {
                if let Some(editor) = scope.editor() {
                    if editor.composing() {
                        return if matches!(key, Key::Named(NamedKey::Escape)) {
                            Route::NativeEdit(Edit::Preedit(String::new(), None))
                        } else {
                            Route::Ignore
                        };
                    }
                    if let Some(edit) = Edit::key(&key) {
                        return Route::NativeEdit(edit);
                    }
                }
                Route::Key(key)
            }
            Input::Scroll(_, _) if modal => Route::Ignore,
            Input::Scroll(pos, rows) if ui.forms.scroll_at(pos, rows) => Route::Redraw,
            Input::Scroll(_, rows) => Route::Scroll(rows),
            Input::Patch(source) => Route::Patch(source),
            Input::Reply(reply) => Route::Reply(reply),
        }
    }
}

impl<'a, A> IntoIterator for &'a HitMap<A> {
    type Item = &'a (Rect, A);
    type IntoIter = std::slice::Iter<'a, (Rect, A)>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
