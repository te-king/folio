//! Resolve physical input against the last frame and semantic requests against
//! the live field. A native editing session belongs to its view, never the app.
use crate::{Interface, Invocation, Schema};
use anyhow::Result;
use folio_ui::accesskit::{Action, NodeId};
use folio_ui::{Command, Edit, Input, Key, NamedKey, Rect, TextEditor};
use std::collections::HashMap;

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
    Redraw,
    Ignore,
}

/// Opaque host identity. A snapshot generation distinguishes reused slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemId(pub u64, pub u64);

/// Pointer stacking order and accessible actions describe the same frame.
/// An AccessKit node points straight at a typed action slot, never a rectangle.
pub struct HitMap<A> {
    hits: Vec<(Rect, A)>,
    nodes: HashMap<NodeId, usize>,
    item: fn(&A) -> Option<ItemId>,
}
impl<A> Default for HitMap<A> {
    fn default() -> Self {
        Self::new(|_| None)
    }
}
impl<A> HitMap<A> {
    pub fn new(item: fn(&A) -> Option<ItemId>) -> Self {
        Self {
            hits: Vec::new(),
            nodes: HashMap::new(),
            item,
        }
    }
    pub(crate) fn item(&self, action: &A) -> Option<ItemId> {
        (self.item)(action)
    }
    pub fn is_empty(&self) -> bool {
        self.hits.is_empty()
    }
    pub fn clear(&mut self) {
        self.hits.clear();
        self.nodes.clear();
    }
    pub(crate) fn push(&mut self, hit: (Rect, A)) {
        self.hits.push(hit)
    }
    pub fn bind(&mut self, id: NodeId, r: Rect, action: A) {
        self.nodes.insert(id, self.hits.len());
        self.push((r, action));
    }
    pub fn iter(&self) -> std::slice::Iter<'_, (Rect, A)> {
        self.hits.iter()
    }
    pub fn finish<M>(&mut self, command: Command<M>) -> Command<M> {
        if command.requests_redraw() {
            self.clear();
        }
        command
    }
}

impl<A: Copy> HitMap<A> {
    /// Resolve a host control without handing focus or text input to it.
    pub fn activation(&self, event: &Input) -> Option<A> {
        match event {
            Input::Click(p) | Input::Touch(p) => self
                .iter()
                .rev()
                .find(|(r, _)| r.contains(*p))
                .map(|(_, action)| *action),
            Input::Access(request) if request.action == Action::Click => self
                .nodes
                .get(&request.target_node)
                .map(|&slot| self.hits[slot].1),
            _ => None,
        }
    }

    pub fn route<S: Schema>(
        &self,
        ui: &mut Interface<S>,
        scope: InputScope<'_>,
        event: Input,
    ) -> Route<A, S::Intent> {
        use InputScope::*;
        let modal = matches!(scope, Modal(_));
        if let Some(action) = self.activation(&event) {
            return Route::Action(action);
        }
        match event {
            Input::Click(_) | Input::Touch(_) if self.hits.is_empty() => Route::Ignore,
            Input::Click(_) | Input::Touch(_) => {
                ui.forms.blur();
                Route::Redraw
            }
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
