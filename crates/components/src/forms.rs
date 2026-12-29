//! Local form drafts outlive a layout pass. Values are never evaluated as FIS.
use crate::{Interface, Schema, widgets::*};
use anyhow::{Context, Result, bail, ensure};
use folio_ui::{Edit, TextEditor};
mod access;

/// Changes to the field value, placeholder or action do not affect height.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ControlShape {
    Button,
    Toggle,
    Field,
}
impl ControlShape {
    pub fn of<I>(control: &Control<I>) -> Self {
        match control.kind {
            Kind::Button { .. } => Self::Button,
            Kind::Field {
                field: Field::Toggle(_),
                ..
            } => Self::Toggle,
            Kind::Field { .. } => Self::Field,
        }
    }
    pub fn same_sizing<I>(a: &Control<I>, b: &Control<I>) -> bool {
        Self::of(a) == Self::of(b) && a.options() == b.options()
    }
    pub fn height(self, canvas: &mut folio_ui::Canvas, label: &str, width: f64) -> f64 {
        match self {
            Self::Button => (canvas.paragraph_height(label, 13, true, width - 18.) + 12.).max(36.),
            Self::Toggle => (canvas.paragraph_height(label, 13, true, width - 55.) + 12.).max(32.),
            Self::Field => {
                canvas.paragraph_height(label, 13, true, width).max(21.)
                    + ControlLayout::GAP
                    + ControlLayout::FIELD
            }
        }
    }
}

/// One placement for painting, hit testing and the AT-SPI tree. The field
/// starts below its label. A toggle or button uses the whole control.
#[derive(Clone, Copy)]
pub(crate) struct ControlLayout {
    pub area: Rect,
    pub visible: Rect,
}

impl ControlLayout {
    const FIELD: f64 = 36.;
    const GAP: f64 = 3.;
    pub fn option_name(name: &str) -> String {
        let mut label = name.to_owned();
        if let Some(initial) = label.get_mut(..1) {
            initial.make_ascii_uppercase();
        }
        label
    }

    /// Allow any option to become selected without changing the layout.
    pub fn min_width<I>(canvas: &mut folio_ui::Canvas, c: &Control<I>) -> f32 {
        match &c.kind {
            Kind::Field {
                field: Field::Choice(options),
                ..
            } => {
                let widest = options
                    .iter()
                    .map(|name| {
                        let label = Self::option_name(name);
                        let width = canvas
                            .line_width(&label, 12, true)
                            .max(canvas.line_width(&label, 12, false));
                        (width.ceil() + 12.) as f32
                    })
                    .fold(44., f32::max);
                widest * options.len() as f32
            }
            Kind::Field {
                field: Field::Toggle(_),
                ..
            } => 110.,
            _ => 0.,
        }
    }
    pub fn label(self) -> Rect {
        Rect::new(
            self.area.x0,
            self.area.y0,
            self.area.x1,
            self.area.y1 - Self::FIELD - Self::GAP,
        )
    }

    pub fn field(self) -> Rect {
        folio_ui::rect(
            self.area.x0,
            self.area.y1 - Self::FIELD,
            self.area.width(),
            Self::FIELD,
        )
    }
    pub fn visible_option(self, index: usize, count: usize) -> Option<Rect> {
        let visible = self.option(index, count).intersect(self.visible);
        (visible.area() > 0.).then_some(visible)
    }

    pub fn option(self, index: usize, count: usize) -> Rect {
        let field = self.field();
        let width = field.width() / count as f64;
        folio_ui::rect(
            field.x0 + index as f64 * width,
            field.y0,
            width,
            field.height(),
        )
    }
}
use folio_ui::{Key, NamedKey, Point, Rect};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Control(usize),
    Option(usize, usize),
    Scroll(i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Text(String),
    Choice(String),
    Toggle(bool),
}
pub type Values = BTreeMap<String, Answer>;
#[derive(Debug, PartialEq)]
pub struct Invocation<I> {
    pub action: I,
    pub values: Values,
}
impl<I> Invocation<I> {
    pub fn text(&self, name: &str) -> &str {
        match self.values.get(name) {
            Some(Answer::Text(s)) => s.trim(),
            _ => "",
        }
    }
    pub fn choice(&self, name: &str) -> Option<&str> {
        match self.values.get(name) {
            Some(Answer::Choice(s)) => Some(s),
            _ => None,
        }
    }
    pub fn checked(&self, name: &str) -> bool {
        matches!(self.values.get(name), Some(Answer::Toggle(true)))
    }
}

#[derive(Default)]
pub struct FormState {
    access: access::Nodes,
    edits: BTreeMap<Identity, Answer>,
    focus: Option<Identity>,
    option: Option<String>,
    pub(crate) editor: TextEditor,
    pub(crate) reveal: bool,
    pub(crate) offset: f64,
    pub(crate) step: f64,
    pub(crate) viewport: Option<Rect>,
}
impl FormState {
    pub(crate) fn reconcile<F: Copy, I: Copy>(
        &mut self,
        panel: Option<&Panel<F, I>>,
        retained: &BTreeSet<String>,
    ) {
        self.access.reconcile(panel, retained);
        self.edits.retain(|key, _| retained.contains(&key.owner));
        if let Some(panel) = panel {
            for control in &panel.controls {
                if let Some(value) = self.edits.get(&control.key)
                    && !control.accepts(value)
                {
                    self.edits.remove(&control.key);
                }
            }
        }
        if let Some(key) = &self.focus {
            let focused = panel.and_then(|p| p.controls.iter().find(|c| &c.key == key));
            if !retained.contains(&key.owner) || focused.is_none() {
                self.blur();
            } else if let Some(name) = &self.option
                && !focused
                    .and_then(Control::options)
                    .is_some_and(|options| options.contains(name))
            {
                self.option = None;
            }
        }
        // Keep a reader's place through edits to a surviving panel. A real
        // reflow will clamp the offset and reveal the focused field.
        if panel.is_none_or(|p| !retained.contains(&p.owner)) {
            self.viewport = None;
            self.offset = 0.;
            self.reveal = true;
        }
    }
    /// Consume wheel motion over the panel without scrolling the host view.
    pub fn scroll_at(&mut self, point: Point, rows: f64) -> bool {
        if !self.viewport.is_some_and(|r| r.contains(point)) {
            return false;
        }
        self.offset = (self.offset + rows * 48.).max(0.);
        self.reveal = false;
        true
    }
    pub fn blur(&mut self) {
        self.editor.blur();
        self.focus = None;
        self.option = None;
    }
    pub fn focused_id(&self) -> Option<&str> {
        self.focus.as_ref().map(|k| k.id.as_str())
    }
    pub(crate) fn focused<I>(&self, c: &Control<I>) -> bool {
        self.focus.as_ref() == Some(&c.key)
    }
    fn focus<I>(&mut self, c: &Control<I>) {
        if !self.focused(c) {
            self.editor.blur();
        }
        self.option = None;
        self.focus = Some(c.key.clone());
        self.reveal = true;
    }
    pub(crate) fn value<I>(&self, c: &Control<I>) -> Option<Answer> {
        if let Some(v) = self.edits.get(&c.key) {
            return Some(v.clone());
        }
        let Kind::Field { field, .. } = &c.kind else {
            return None;
        };
        Some(match field {
            Field::Input { .. } => Answer::Text(String::new()),
            Field::Choice(opts) => Answer::Choice(opts[0].clone()),
            Field::Toggle(checked) => Answer::Toggle(*checked),
        })
    }
    fn submit<F, I: Copy>(
        &mut self,
        panel: &Panel<F, I>,
        form: usize,
    ) -> Result<Option<Invocation<I>>> {
        let mut values = Values::new();
        for c in panel.controls.iter().filter(|c| c.form == Some(form)) {
            if let Kind::Field { name, field } = &c.kind {
                let v = self.value(c).context("missing field")?;
                if matches!(field, Field::Input { required: true, .. })
                    && matches!(&v,Answer::Text(s) if s.trim().is_empty())
                {
                    self.focus(c);
                    bail!("{} is required", c.label);
                }
                values.insert(name.clone(), v);
            }
        }
        self.blur();
        Ok(Some(Invocation {
            action: panel.forms[form],
            values,
        }))
    }
}
impl<I> Control<I> {
    fn options(&self) -> Option<&[String]> {
        match &self.kind {
            Kind::Field {
                field: Field::Choice(values),
                ..
            } => Some(values),
            _ => None,
        }
    }

    fn accepts(&self, value: &Answer) -> bool {
        let Kind::Field { field, .. } = &self.kind else {
            return false;
        };
        match (field, value) {
            (Field::Choice(opts), Answer::Choice(v)) => opts.contains(v),
            (Field::Input { .. }, Answer::Text(_)) | (Field::Toggle(_), Answer::Toggle(_)) => true,
            _ => false,
        }
    }
}

impl<S: Schema> Interface<S> {
    pub fn answer(&self, id: &str) -> Option<Answer> {
        let panel = self.layout.panel.as_ref()?;
        self.forms.value(&panel.controls[panel.control(id)?])
    }
    pub fn activate(&mut self, target: Target) -> Result<Option<Invocation<S::Intent>>> {
        let panel = self.layout.panel.as_ref().context("panel dismissed")?;
        let state = &mut self.forms;
        let index = match target {
            Target::Scroll(n) => {
                state.offset = (state.offset + f64::from(n) * state.step).max(0.);
                state.reveal = false;
                return Ok(None);
            }
            Target::Control(i) | Target::Option(i, _) => i,
        };
        let c = panel.controls.get(index).context("unknown control")?;
        match &c.kind {
            Kind::Button { action, .. } => match *action {
                Action::Submit => return state.submit(panel, c.form.context("missing form")?),
                Action::Reset => {
                    for item in panel.controls.iter().filter(|item| item.form == c.form) {
                        state.edits.remove(&item.key);
                    }
                    state.blur();
                }
                Action::Invoke(action) => {
                    state.blur();
                    return Ok(Some(Invocation {
                        action,
                        values: Values::new(),
                    }));
                }
            },
            Kind::Field { field, .. } => {
                state.focus(c);
                match field {
                    Field::Input { .. } => {}
                    Field::Toggle(_) => {
                        let old = matches!(state.value(c), Some(Answer::Toggle(true)));
                        state.edits.insert(c.key.clone(), Answer::Toggle(!old));
                    }
                    Field::Choice(opts) => {
                        let Some(Answer::Choice(old)) = state.value(c) else {
                            unreachable!()
                        };
                        let next = if let Target::Option(_, j) = target {
                            j
                        } else {
                            (opts.iter().position(|s| s == &old).unwrap_or(0) + 1) % opts.len()
                        };
                        ensure!(next < opts.len(), "unknown option");
                        state
                            .edits
                            .insert(c.key.clone(), Answer::Choice(opts[next].clone()));
                    }
                }
            }
        }
        Ok(None)
    }
    pub fn takes_key(&self, k: &Key) -> bool {
        self.forms.focus.is_some()
            || (matches!(k, Key::Named(NamedKey::Tab))
                && self
                    .layout
                    .panel
                    .as_ref()
                    .is_some_and(|p| !p.controls.is_empty()))
    }
    pub fn form_edit(&mut self, edit: Edit) {
        let Some(panel) = &self.layout.panel else {
            return;
        };
        let state = &mut self.forms;
        let Some(c) = panel.controls.iter().find(|c| state.focused(c)) else {
            return;
        };
        let Some(Answer::Text(mut text)) = state.value(c) else {
            return;
        };
        if matches!(&edit,Edit::Preedit(s,_) if s.is_empty()) && !state.editor.composing() {
            return;
        }
        if state.editor.apply(&mut text, 120, edit) {
            state.edits.insert(c.key.clone(), Answer::Text(text));
        }
        state.reveal = true;
    }
    pub fn form_key(&mut self, k: &Key) -> Result<Option<Invocation<S::Intent>>> {
        use NamedKey::*;
        let panel = self.layout.panel.as_ref().context("panel dismissed")?;
        let state = &mut self.forms;
        let current = panel.controls.iter().position(|c| state.focused(c));
        if state.editor.composing() {
            if matches!(k, Key::Named(Escape)) {
                self.form_edit(Edit::Preedit(String::new(), None));
            }
            return Ok(None);
        }
        if matches!(k, Key::Named(Tab)) {
            if !panel.controls.is_empty() {
                let index = current.map_or(0, |i| (i + 1) % panel.controls.len());
                state.focus(&panel.controls[index]);
            }
            return Ok(None);
        }
        let Some(i) = current else { return Ok(None) };
        let c = &panel.controls[i];
        match k {
            Key::Named(Escape) => state.blur(),
            Key::Named(PageUp | PageDown) => {
                return self.activate(Target::Scroll(if matches!(k, Key::Named(PageUp)) {
                    -1
                } else {
                    1
                }));
            }
            _ => match &c.kind {
                Kind::Field {
                    field: Field::Input { .. },
                    ..
                } => {
                    if matches!(k, Key::Named(Enter)) {
                        return state.submit(panel, c.form.context("missing form")?);
                    }
                    if let Some(edit) = Edit::key(k) {
                        self.form_edit(edit);
                    }
                }
                Kind::Field {
                    field: Field::Choice(opts),
                    ..
                } if matches!(k, Key::Named(ArrowLeft | ArrowRight)) => {
                    let Some(Answer::Choice(old)) = state.value(c) else {
                        unreachable!()
                    };
                    let at = opts
                        .iter()
                        .position(|s| s == state.option.as_ref().unwrap_or(&old))
                        .unwrap_or(0);
                    let delta = if matches!(k, Key::Named(ArrowLeft)) {
                        opts.len() - 1
                    } else {
                        1
                    };
                    return self.activate(Target::Option(i, (at + delta) % opts.len()));
                }
                Kind::Field {
                    field: Field::Choice(opts),
                    ..
                } if matches!(k, Key::Named(Space | Enter)) && state.option.is_some() => {
                    let j = opts
                        .iter()
                        .position(|s| Some(s) == state.option.as_ref())
                        .context("missing option")?;
                    return self.activate(Target::Option(i, j));
                }
                _ if matches!(k, Key::Named(Space | Enter)) => {
                    return self.activate(Target::Control(i));
                }
                _ => {}
            },
        }
        Ok(None)
    }
}
