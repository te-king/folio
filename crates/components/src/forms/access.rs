//! AccessKit actions resolve against the currently validated control tree.
//! Slot indices may move, and a dropped layer can reuse its old name.
use super::*;
use folio_ui::{
    Accessibility,
    accesskit::{Action as Request, ActionRequest, Node, NodeId, Role},
    bounds, node_id,
};

#[derive(Default)]
pub(super) struct Nodes {
    controls: BTreeMap<Identity, NodeId>,
    options: BTreeMap<(Identity, String), NodeId>,
}

impl Nodes {
    pub(super) fn reconcile<F, I>(
        &mut self,
        panel: Option<&Panel<F, I>>,
        retained: &BTreeSet<String>,
    ) {
        self.controls.retain(|key, _| {
            retained.contains(&key.owner)
                && panel.is_some_and(|p| p.controls.iter().any(|c| c.key == *key))
        });
        self.options.retain(|(key,name),_| {
            if !self.controls.contains_key(key) {return false;}
            let control=panel.and_then(|p|p.controls.iter().find(|c| c.key==*key));
            matches!(control.map(|c| &c.kind),Some(Kind::Field{field:Field::Choice(opts),..}) if opts.contains(name))
        });
    }

    fn target<F, I>(&self, panel: &Panel<F, I>, id: NodeId) -> Option<Target> {
        for (i, c) in panel.controls.iter().enumerate() {
            if self.controls.get(&c.key) == Some(&id) {
                return Some(Target::Control(i));
            }
            if let Kind::Field {
                field: Field::Choice(opts),
                ..
            } = &c.kind
            {
                for (j, name) in opts.iter().enumerate() {
                    if self.options.get(&(c.key.clone(), name.clone())) == Some(&id) {
                        return Some(Target::Option(i, j));
                    }
                }
            }
        }
        None
    }
}

impl FormState {
    /// Include offscreen controls so a focus request can scroll them into view.
    pub(crate) fn expose<I>(
        &mut self,
        access: &mut Accessibility,
        c: &Control<I>,
        area: Rect,
        viewport: Rect,
    ) {
        let id = *self
            .access
            .controls
            .entry(c.key.clone())
            .or_insert_with(node_id);
        let focused = self.focused(c);
        let visible = area.intersect(viewport);
        let on_screen = visible.area() > 0.;
        let field = Rect::new(area.x0, area.y0 + 24., area.x1, area.y0 + 60.);
        let mut node = match &c.kind {
            Kind::Button { .. } => Node::new(Role::Button),
            Kind::Field { field: kind, .. } => match kind {
                Field::Input {
                    placeholder,
                    required,
                } => {
                    let mut n = Node::new(Role::TextInput);
                    if *required {
                        n.set_required()
                    }
                    n.set_placeholder(placeholder.as_str());
                    if let Some(Answer::Text(text)) = self.value(c) {
                        n.set_value(text);
                    }
                    n.add_action(Request::SetValue);
                    n.add_action(Request::ReplaceSelectedText);
                    if focused && on_screen {
                        self.editor.expose(access, &mut n);
                    }
                    n
                }
                Field::Toggle(_) => {
                    let mut n = Node::new(Role::Switch);
                    n.set_toggled(matches!(self.value(c), Some(Answer::Toggle(true))).into());
                    n
                }
                Field::Choice(opts) => {
                    let mut n = Node::new(Role::RadioGroup);
                    let Some(Answer::Choice(current)) = self.value(c) else {
                        unreachable!()
                    };
                    let width = field.width() / opts.len() as f64;
                    for (j, name) in opts.iter().enumerate() {
                        let child = *self
                            .access
                            .options
                            .entry((c.key.clone(), name.clone()))
                            .or_insert_with(node_id);
                        let mut option = Node::new(Role::RadioButton);
                        option.set_label(name.as_str());
                        option.set_toggled((name == &current).into());
                        option.add_action(Request::Focus);
                        option.add_action(Request::Click);
                        let b = folio_ui::rect(
                            field.x0 + j as f64 * width,
                            field.y0,
                            width,
                            field.height(),
                        )
                        .intersect(viewport);
                        if b.area() > 0. {
                            option.set_bounds(bounds(b));
                        }
                        access.child(
                            &mut n,
                            child,
                            option,
                            focused && name == self.option.as_ref().unwrap_or(&current),
                        );
                    }
                    n
                }
            },
        };
        let group = node.role() == Role::RadioGroup;
        node.set_label(c.label.as_str());
        if on_screen {
            node.set_bounds(bounds(visible));
        }
        node.add_action(Request::ScrollIntoView);
        if !group {
            node.add_action(Request::Focus);
            node.add_action(Request::Click);
        }
        access.push(id, node, focused && !group);
    }
}

impl<S: Schema> Interface<S> {
    pub fn is_form_target(&self, id: NodeId) -> bool {
        self.layout
            .panel
            .as_ref()
            .is_some_and(|p| self.forms.access.target(p, id).is_some())
    }
    pub fn form_access(
        &mut self,
        request: &ActionRequest,
    ) -> Result<Option<Invocation<S::Intent>>> {
        let Some(panel) = self.layout.panel.as_ref() else {
            return Ok(None);
        };
        let Some(target) = self.forms.access.target(panel, request.target_node) else {
            return Ok(None);
        };
        let index = match target {
            Target::Control(i) | Target::Option(i, _) => i,
            Target::Scroll(_) => unreachable!(),
        };
        let c = &panel.controls[index];
        match request.action {
            Request::Focus | Request::ScrollIntoView => {
                self.forms.focus(c);
                if let Target::Option(_, j) = target
                    && let Kind::Field {
                        field: Field::Choice(opts),
                        ..
                    } = &c.kind
                {
                    self.forms.option = Some(opts[j].clone());
                }
            }
            Request::Click => return self.activate(target),
            _ if matches!(
                &c.kind,
                Kind::Field {
                    field: Field::Input { .. },
                    ..
                }
            ) =>
            {
                if let Some(edit) = Edit::access(request) {
                    self.forms.focus(c);
                    self.form_edit(edit);
                }
            }
            _ => {}
        }
        Ok(None)
    }
}
