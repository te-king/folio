//! Build the accessibility tree alongside layout, in logical pixels. The
//! root transform converts all nodes (including Parley runs) to screen units.
use crate::{Canvas, Rect};
use accesskit::{Action, Affine, Node, NodeId, Role, Tree, TreeId, TreeUpdate};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
};

const ROOT: NodeId = NodeId(0);
pub fn node_id() -> NodeId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NodeId(NEXT.fetch_add(1, Ordering::Relaxed))
}

pub fn bounds(r: Rect) -> accesskit::Rect {
    accesskit::Rect::new(r.x0, r.y0, r.x1, r.y1)
}

pub struct Accessibility {
    pub(crate) update: TreeUpdate,
    container: Node,
    dialog: Option<NodeId>,
    // Native items live only as long as they appear in consecutive frames.
    // Form controls have their own stronger identity in the layer state.
    previous: HashMap<(String, usize), NodeId>,
    current: HashMap<(String, usize), NodeId>,
}
impl Default for Accessibility {
    fn default() -> Self {
        Self {
            update: TreeUpdate {
                nodes: vec![],
                tree: Some(Tree::new(ROOT)),
                tree_id: TreeId::ROOT,
                focus: ROOT,
            },
            container: Node::new(Role::Window),
            dialog: None,
            previous: HashMap::new(),
            current: HashMap::new(),
        }
    }
}
impl Accessibility {
    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn child(&mut self, parent: &mut Node, id: NodeId, node: Node, focused: bool) {
        parent.push_child(id);
        self.update.nodes.push((id, node));
        if focused {
            self.update.focus = id;
        }
    }
    pub fn push(&mut self, id: NodeId, node: Node, focused: bool) {
        self.container.push_child(id);
        self.update.nodes.push((id, node));
        if focused {
            self.update.focus = id;
        }
    }
    pub fn tree(&self, title: &str, rect: Rect, scale: f64) -> TreeUpdate {
        let mut update = self.update.clone();
        let mut root = if let Some(id) = self.dialog {
            update.nodes.push((id, self.container.clone()));
            let mut window = Node::new(Role::Window);
            window.push_child(id);
            window
        } else {
            self.container.clone()
        };
        root.set_label(title);
        root.set_bounds(bounds(rect));
        root.set_transform(Affine::scale(scale));
        update.nodes.push((ROOT, root));
        update
    }
    fn native_id(&mut self, label: &str, role: Role) -> NodeId {
        self.keyed_id(format!("{:?}/{role:?}/{label}", self.dialog))
    }
    fn keyed_id(&mut self, name: String) -> NodeId {
        let mut key = (name, 0);
        while self.current.contains_key(&key) {
            key.1 += 1;
        }
        let id = self.previous.remove(&key).unwrap_or_else(node_id);
        self.current.insert(key, id);
        id
    }
    fn native(&mut self, id: NodeId, label: &str, role: Role, r: Rect) -> &mut Node {
        let mut node = Node::new(role);
        node.set_bounds(bounds(r));
        if matches!(role, Role::Button | Role::CheckBox) {
            node.set_label(label);
            node.add_action(Action::Click);
        } else {
            node.set_value(label);
        }
        self.push(id, node, false);
        &mut self.update.nodes.last_mut().unwrap().1
    }

    pub fn radio_group(&mut self, label: &str, options: &[(Rect, &str, bool)]) -> Vec<NodeId> {
        let mut ids = Vec::with_capacity(options.len());
        let Some((first, ..)) = options.first() else {
            return ids;
        };
        let id = self.native_id(label, Role::RadioGroup);
        let mut group = Node::new(Role::RadioGroup);
        group.set_label(label);
        let mut area = *first;
        for &(r, text, selected) in options {
            let child = self.native_id(text, Role::RadioButton);
            let mut node = Node::new(Role::RadioButton);
            node.set_label(text);
            node.set_bounds(bounds(r));
            node.set_toggled(selected.into());
            node.add_action(Action::Click);
            ids.push(child);
            self.child(&mut group, child, node, false);
            area = area.union(r);
        }
        group.set_bounds(bounds(area));
        self.push(id, group, false);
        ids
    }

    pub fn toggle(&mut self, label: &str, r: Rect, checked: bool) -> NodeId {
        let id = self.native_id(label, Role::CheckBox);
        self.native(id, label, Role::CheckBox, r)
            .set_toggled(checked.into());
        id
    }
    pub fn status(&mut self, label: &str, r: Rect) {
        let id = self.native_id(label, Role::Status);
        self.native(id, label, Role::Status, r)
            .set_live(accesskit::Live::Polite);
    }
    pub fn button(&mut self, label: &str, r: Rect) -> NodeId {
        let id = self.native_id(label, Role::Button);
        self.native(id, label, Role::Button, r);
        id
    }
    /// An item occurrence is identified by the host, independent of its
    /// accessible name, row number and current bounds.
    pub fn item_button(&mut self, key: String, label: &str, r: Rect) -> NodeId {
        let id = self.keyed_id(format!("item/{key}"));
        self.native(id, label, Role::Button, r);
        id
    }
    pub fn label(&mut self, label: &str, r: Rect) {
        let id = self.native_id(label, Role::Label);
        self.native(id, label, Role::Label, r);
    }
}
impl Canvas {
    pub fn clip_editor(&mut self, viewport: Rect) {
        if let Some((field, caret)) = self.ime {
            let visible = field.intersect(viewport);
            self.ime = (visible.area() > 0.).then_some((visible, caret.intersect(visible)));
        }
    }
    /// Render background content into this scene while keeping its controls,
    /// native node IDs and input method separate from the active surface.
    pub fn decorative(&mut self, draw: impl FnOnce(&mut Canvas)) {
        let access = std::mem::take(&mut self.access);
        let ime = self.ime.take();
        draw(self);
        self.access = access;
        self.ime = ime;
    }
    pub fn begin_frame(&mut self) {
        self.access.previous = std::mem::take(&mut self.access.current);
        self.clear_access();
    }
    /// Drop background actions and any text focus obscured by an overlay.
    pub fn begin_dialog(&mut self, label: &str, r: Rect) {
        self.clear_access();
        let id = self.access.native_id(label, Role::Dialog);
        let mut dialog = Node::new(Role::Dialog);
        dialog.set_label(label);
        dialog.set_bounds(bounds(r));
        dialog.set_modal();
        self.access.dialog = Some(id);
        self.access.container = dialog;
        self.access.update.focus = id;
    }
    fn clear_access(&mut self) {
        self.ime = None;
        self.access.current.clear();
        self.access.container = Node::new(Role::Window);
        self.access.dialog = None;
        self.access.update.nodes.clear();
        self.access.update.focus = ROOT;
    }
}
