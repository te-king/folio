//! Reconcile stable keys with Taffy nodes and retain local geometry until
//! a layout input changes. The caller supplies the current paint bindings.
use crate::{Point, Rect, rect};
use std::{collections::HashMap, hash::Hash};
use taffy::prelude::*;

/// Per-update counters for checking invalidation independently of GPU timing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutStats {
    pub nodes: usize,
    pub reconciled: bool,
    pub created: usize,
    pub removed: usize,
    pub restyled: usize,
    pub changed_children: usize,
    pub changed_inputs: usize,
    pub measurements: usize,
    pub computed: bool,
}

// A flex line can probe the same child at several widths even when the
// child itself is unchanged. Keep a bounded set of intrinsic heights.
struct Leaf<M> {
    input: M,
    sizes: Vec<(f32, f32)>,
}

impl<M> Leaf<M> {
    fn new(input: M) -> Self {
        Self {
            input,
            sizes: Vec::new(),
        }
    }
    fn height(&mut self, width: f32, measure: impl FnOnce(&M) -> f32) -> f32 {
        if let Some((_, height)) = self.sizes.iter().find(|(w, _)| *w == width) {
            return *height;
        }
        let height = measure(&self.input);
        if self.sizes.len() == 8 {
            self.sizes.remove(0);
        }
        self.sizes.push((width, height));
        height
    }
}

struct Record {
    id: NodeId,
    seen: bool,
}

/// A retained, width-constrained Taffy tree. Keys identify nodes across edits.
/// Contexts contain only the inputs needed to measure a leaf, never live actions.
pub struct FlexTree<K, M> {
    tree: TaffyTree<Leaf<M>>,
    root: Option<(NodeId, f32)>,
    nodes: HashMap<K, Record>,
    rectangles: Vec<(NodeId, Rect)>,
    height: f64,
    stats: LayoutStats,
}

impl<K, M> Default for FlexTree<K, M> {
    fn default() -> Self {
        let mut tree = TaffyTree::new();
        tree.disable_rounding();
        Self {
            tree,
            nodes: HashMap::new(),
            root: None,
            rectangles: vec![],
            height: 0.,
            stats: LayoutStats::default(),
        }
    }
}

/// A child awaiting its parent's flex direction. Descendants are already
/// reconciled, so only one sibling list is needed at each nesting level.
pub struct FlexChild {
    id: NodeId,
    style: Style,
    basis: f32,
    minimum: f32,
    grow: f32,
}

impl FlexChild {
    pub fn min_width(mut self, minimum: f32) -> Self {
        self.minimum = self.minimum.max(minimum);
        self
    }

    pub fn sizing(mut self, basis: Option<u16>, grow: u8) -> Self {
        if let Some(n) = basis {
            self.basis = n.into();
        }
        self.grow = grow.into();
        self
    }
}

pub struct FlexUpdate<'a, K, M> {
    current: &'a mut FlexTree<K, M>,
    width: f32,
}

impl<K: Hash + Eq, M: PartialEq> FlexUpdate<'_, K, M> {
    fn node(&mut self, key: K, input: Option<M>, children: &[NodeId]) -> NodeId {
        let FlexTree {
            tree, nodes, stats, ..
        } = &mut *self.current;
        let record = nodes.entry(key).or_insert_with(|| {
            stats.created += 1;
            Record {
                id: tree.new_leaf(Style::default()).unwrap(),
                seen: false,
            }
        });
        assert!(!record.seen, "duplicate layout key");
        record.seen = true;
        let id = record.id;
        // Taffy's setters invalidate ancestor caches even on equal values.
        if tree.get_node_context(id).map(|leaf| &leaf.input) != input.as_ref() {
            tree.set_node_context(id, input.map(Leaf::new)).unwrap();
            stats.changed_inputs += 1;
        }
        // set_children detaches moved children from their previous parent.
        // This is needed even when the receiving container is itself new.
        if !tree.child_ids(id).eq(children.iter().copied()) {
            tree.set_children(id, children).unwrap();
            stats.changed_children += 1;
        }
        id
    }

    fn style(&mut self, mut child: FlexChild) -> NodeId {
        child.style.min_size.width = length(child.minimum.min(self.width));
        let tree = &mut self.current.tree;
        if tree.style(child.id).unwrap() != &child.style {
            tree.set_style(child.id, child.style).unwrap();
            self.current.stats.restyled += 1;
        }
        child.id
    }

    pub fn leaf(&mut self, key: K, input: M, basis: f32) -> FlexChild {
        FlexChild {
            id: self.node(key, Some(input), &[]),
            style: Style::default(),
            basis,
            minimum: 0.,
            grow: 1.,
        }
    }

    pub fn group(&mut self, key: K, row: bool, gap: f32, children: Vec<FlexChild>) -> FlexChild {
        let mut style = Style::default();
        if row {
            style.flex_wrap = FlexWrap::Wrap;
            style.align_items = Some(AlignItems::FlexStart);
        } else {
            style.flex_direction = FlexDirection::Column;
        }
        style.gap = Size {
            width: length(gap),
            height: length(gap),
        };
        let mut basis = 0f32;
        let mut minimum = 0f32;
        let ids: Vec<_> = children
            .into_iter()
            .map(|mut child| {
                basis = basis.max(child.basis);
                minimum = minimum.max(child.minimum);
                if row {
                    child.style.flex_basis = length(child.basis);
                    child.style.flex_grow = child.grow;
                }
                self.style(child)
            })
            .collect();
        FlexChild {
            id: self.node(key, None, &ids),
            style,
            basis,
            minimum,
            grow: 1.,
        }
    }
}

impl<K: Hash + Eq, M: PartialEq> FlexTree<K, M> {
    /// Forget keys from a terminated lifetime before reconciling a new
    /// description that may reuse their names.
    pub fn retain_keys(&mut self, mut keep: impl FnMut(&K) -> bool) -> usize {
        let before = self.nodes.len();
        self.retain(|key, _| keep(key));
        before - self.nodes.len()
    }

    fn retain(&mut self, mut keep: impl FnMut(&K, &mut Record) -> bool) {
        self.nodes.retain(|key, record| {
            if keep(key, record) {
                return true;
            }
            let id = record.id;
            if let Some(parent) = self.tree.parent(id) {
                self.tree.mark_dirty(parent).unwrap();
            }
            // Taffy 0.9 keeps contexts separately from the node arena.
            self.tree.set_node_context(id, None).unwrap();
            self.tree.remove(id).unwrap();
            self.rectangles.clear();
            self.root = None;
            self.height = 0.;
            self.stats.removed += 1;
            false
        });
    }

    /// Reconcile a validated description by key. Draw-only frames may read
    /// the stored rectangles directly, without visiting Taffy at all.
    pub fn update<C>(
        &mut self,
        width: f64,
        context: &mut C,
        build: impl FnOnce(&mut FlexUpdate<'_, K, M>, &mut C) -> FlexChild,
        mut height: impl FnMut(&mut C, &M, f64) -> f64,
    ) {
        let width = width.max(0.) as f32;
        self.stats = LayoutStats {
            reconciled: true,
            ..Default::default()
        };
        let mut update = FlexUpdate {
            current: self,
            width,
        };
        let mut root = build(&mut update, context);
        root.style.size.width = length(width);
        let root = update.style(root);
        self.retain(|_, record| std::mem::take(&mut record.seen));
        self.root = Some((root, width));
        self.compute(|input, w| height(context, input, w));
    }

    /// Apply a batch of leaf-only edits to an existing topology. The caller
    /// supplies the same measurement function as for the original update.
    pub fn update_inputs(
        &mut self,
        changes: impl IntoIterator<Item = (K, M)>,
        height: impl FnMut(&M, f64) -> f64,
    ) {
        self.stats = LayoutStats::default();
        for (key, input) in changes {
            let id = self.nodes[&key].id;
            let leaf = self
                .tree
                .get_node_context(id)
                .expect("input target must be a live leaf");
            if leaf.input != input {
                self.tree
                    .set_node_context(id, Some(Leaf::new(input)))
                    .unwrap();
                self.stats.changed_inputs += 1;
            }
        }
        self.compute(height);
    }

    fn compute(&mut self, mut height: impl FnMut(&M, f64) -> f64) {
        let (root, width) = self.root.expect("update the tree before editing inputs");
        self.stats.nodes = self.tree.total_node_count();
        if !self.tree.dirty(root).unwrap() {
            return;
        }
        self.stats.computed = true;
        let available = Size {
            width: AvailableSpace::Definite(width),
            height: AvailableSpace::MaxContent,
        };
        self.tree
            .compute_layout_with_measure(root, available, |known, space, _, input, _| {
                let Some(input) = input else {
                    return Size::ZERO;
                };
                let w = known.width.unwrap_or(match space.width {
                    AvailableSpace::Definite(n) => n,
                    AvailableSpace::MinContent => 0.,
                    AvailableSpace::MaxContent => width,
                });
                Size {
                    width: w,
                    height: known.height.unwrap_or_else(|| {
                        input.height(w, |input| {
                            self.stats.measurements += 1;
                            height(input, w.into()) as f32
                        })
                    }),
                }
            })
            .unwrap();
        self.height = self.tree.layout(root).unwrap().size.height.into();
        self.rectangles.clear();
        self.collect(root, Point::ORIGIN);
    }

    fn collect(&mut self, id: NodeId, origin: Point) {
        let layout = self.tree.layout(id).unwrap();
        let area = rect(
            origin.x + f64::from(layout.location.x),
            origin.y + f64::from(layout.location.y),
            layout.size.width.into(),
            layout.size.height.into(),
        );
        if self.tree.get_node_context(id).is_some() {
            self.rectangles.push((id, area));
        } else {
            for i in 0..self.tree.child_count(id) {
                self.collect(self.tree.child_at_index(id, i).unwrap(), area.origin());
            }
        }
    }

    pub fn height(&self) -> f64 {
        self.height
    }

    pub fn leaves(&self) -> impl ExactSizeIterator<Item = (Rect, &M)> {
        self.rectangles
            .iter()
            .map(|(id, r)| (*r, &self.tree.get_node_context(*id).unwrap().input))
    }

    pub fn stats(&self) -> LayoutStats {
        self.stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_edits_keep_sibling_caches_and_match_a_fresh_tree() {
        fn draw(
            tree: &mut FlexTree<u8, u32>,
            width: f64,
            edited: u32,
            extra: bool,
            reverse: bool,
        ) -> Vec<u32> {
            let mut measured = vec![];
            tree.update(
                width,
                &mut measured,
                |tree, _| {
                    let a = tree.leaf(1, edited, 100.);
                    let b = tree.leaf(2, 18, 100.);
                    let mut children = vec![a, b];
                    if extra {
                        children.push(tree.leaf(3, 45, 100.));
                    }
                    if reverse {
                        children.reverse();
                    }
                    let row = tree.group(4, true, 8., children);
                    let other = tree.leaf(5, 60, 95.);
                    tree.group(0, false, 4., vec![row, other])
                },
                |log, &label, w| {
                    log.push(label);
                    f64::from(label) * if w < 120. { 2. } else { 1. }
                },
            );
            measured
        }
        let mut tree = FlexTree::default();
        for (i, (w, h, extra, reverse)) in [
            (320., 30, false, false),
            (320., 30, false, false),
            (320., 90, false, false),
            (320., 90, true, true),
            (140., 30, true, true),
            (140., 30, false, false),
            (320., 30, false, false),
        ]
        .into_iter()
        .enumerate()
        {
            let id = tree.nodes.get(&2).map(|r| r.id);
            let log = draw(&mut tree, w, h, extra, reverse);
            if let Some(id) = id {
                assert_eq!(tree.nodes[&2].id, id);
            }
            if i == 1 {
                assert!(!tree.stats().computed && log.is_empty());
            }
            if i == 2 {
                assert_eq!(tree.stats().created, 0);
                assert_eq!(tree.stats().changed_inputs, 1);
                assert!(!log.is_empty() && log.iter().all(|&n| n == 90), "{log:?}");
            }
            if i == 3 {
                assert_eq!(tree.stats().created, 1);
            }
            if i == 5 {
                assert_eq!(tree.stats().removed, 1);
            }
            let mut cold = FlexTree::default();
            draw(&mut cold, w, h, extra, reverse);
            assert_eq!(tree.stats().nodes, cold.stats().nodes);
            assert_eq!(tree.height(), cold.height());
            assert!(tree.leaves().eq(cold.leaves()), "step {i}");
        }
    }

    #[test]
    fn moving_a_leaf_to_a_new_parent_keeps_invalidation_connected() {
        let mut tree = FlexTree::default();
        for (parent, h) in [(1, 20), (2, 20), (2, 80)] {
            tree.update(
                240.,
                &mut (),
                |tree, _| {
                    let child = tree.leaf(3, h, 120.);
                    let column = tree.group(parent, false, 0., vec![child]);
                    tree.group(0, false, 0., vec![column])
                },
                |_, &height, _| f64::from(height),
            );
            assert_eq!(
                tree.tree.parent(tree.nodes[&3].id),
                Some(tree.nodes[&parent].id)
            );
            assert_eq!(tree.height(), f64::from(h));
            assert_eq!(tree.stats().nodes, 3);
        }
    }
}
