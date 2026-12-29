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
    clicks: HashMap<NodeId, Rect>,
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
            clicks: HashMap::new(),
        }
    }
}
impl Accessibility {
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
    pub(crate) fn click(&self, id: NodeId) -> Option<Rect> {
        self.clicks.get(&id).copied()
    }

    fn native_id(&mut self, label: &str, role: Role) -> NodeId {
        let mut key = (format!("{role:?}/{label}"), 0);
        while self.current.contains_key(&key) {
            key.1 += 1;
        }
        let id = self.previous.remove(&key).unwrap_or_else(node_id);
        self.current.insert(key, id);
        id
    }
    fn native(&mut self, label: &str, role: Role, r: Rect) -> &mut Node {
        let id = self.native_id(label, role);
        let mut node = Node::new(role);
        node.set_bounds(bounds(r));
        if matches!(role, Role::Button | Role::CheckBox) {
            node.set_label(label);
            node.add_action(Action::Click);
            self.clicks.insert(id, r);
        } else {
            node.set_value(label);
        }
        self.push(id, node, false);
        &mut self.update.nodes.last_mut().unwrap().1
    }

    pub fn radio_group(&mut self, label: &str, options: &[(Rect, &str, bool)]) {
        let Some((first, ..)) = options.first() else {
            return;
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
            self.clicks.insert(child, r);
            self.child(&mut group, child, node, false);
            area = area.union(r);
        }
        group.set_bounds(bounds(area));
        self.push(id, group, false);
    }

    pub fn toggle(&mut self, label: &str, r: Rect, checked: bool) {
        self.native(label, Role::CheckBox, r)
            .set_toggled(checked.into());
    }
    pub fn status(&mut self, label: &str, r: Rect) {
        self.native(label, Role::Status, r)
            .set_live(accesskit::Live::Polite);
    }
    pub fn button(&mut self, label: &str, r: Rect) {
        self.native(label, Role::Button, r);
    }
    pub fn label(&mut self, label: &str, r: Rect) {
        self.native(label, Role::Label, r);
    }
}
impl Canvas {
    pub fn clip_editor(&mut self, viewport: Rect) {
        if let Some((field, caret)) = self.ime {
            let visible = field.intersect(viewport);
            self.ime = (visible.area() > 0.).then_some((visible, caret.intersect(visible)));
        }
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
        self.access.clicks.clear();
        self.access.container = Node::new(Role::Window);
        self.access.dialog = None;
        self.access.update.nodes.clear();
        self.access.update.focus = ROOT;
    }
}
