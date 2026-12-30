//! Reconcile each validated panel with its retained Taffy tree. Project the
//! local geometry into the current viewport and bind fresh host actions.
use super::*;
use crate::{
    Panel,
    forms::{ControlLayout, ControlShape},
    widgets::{Element, Identity, Widget},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Scroll,
    Pages,
    CompactPages,
}

impl Mode {
    pub fn metric_size(self) -> u16 {
        match self {
            Self::Scroll => 13,
            Self::Pages => 14,
            Self::CompactPages => 12,
        }
    }
}

pub(super) enum Item<'a, A> {
    Control(usize),
    Text(&'a str, bool),
    Metric(&'a str),
    Entry(&'a str, &'a str, &'static str, A, &'a Identity),
}

pub(super) fn feeds<F: Copy, A>(
    requests: &[(F, usize)],
    mut resolve: impl FnMut(F, usize) -> FeedData<A>,
) -> Vec<(F, FeedData<A>)> {
    requests
        .iter()
        .copied()
        .map(|(f, n)| (f, resolve(f, n)))
        .collect()
}

#[derive(Hash, PartialEq, Eq)]
enum Key {
    Root,
    Element(Identity),
    Row(Identity, usize),
}

#[derive(PartialEq)]
enum MeasureInput {
    Text(String, bool),
    Control(String, ControlShape),
    Metric(String, Mode),
    Entry(String, Mode),
}

impl MeasureInput {
    fn height(&self, canvas: &mut Canvas, w: f64) -> f64 {
        match self {
            Self::Control(label, shape) => shape.height(canvas, label, w),
            Self::Text(s, heading) => {
                let (size, min) = if *heading { (15, 24.) } else { (13, 20.) };
                canvas.paragraph_height(s, size, *heading, w).max(min)
            }
            Self::Metric(s, mode) => {
                let (min, padding) = match mode {
                    Mode::Scroll => (44., 18.),
                    Mode::Pages => (48., 12.),
                    Mode::CompactPages => (22., 4.),
                };
                (canvas.paragraph_height(s, mode.metric_size(), true, w - 18.) + padding).max(min)
            }
            Self::Entry(title, mode) => match mode {
                Mode::Scroll => (canvas.paragraph_height(title, 13, true, w - 24.) + 26.).max(46.),
                Mode::CompactPages => 30.,
                Mode::Pages => 55.,
            },
        }
    }
}

// Slots bind the current validated panel and current host rows to the flattened
// geometry. Their indices can change without invalidating a measured leaf.
enum Binding {
    Static,
    Control(usize),
    Entry(usize, usize, Identity),
}

struct FeedShape {
    count: usize,
    len: usize,
    titles: Vec<String>,
}
impl FeedShape {
    fn matches<A>(&self, data: &FeedData<A>, mode: Mode) -> bool {
        self.count == data.count
            && self.len == data.rows.len()
            && (mode != Mode::Scroll || self.titles.iter().eq(data.rows.iter().map(|row| &row.0)))
    }
    fn new<A>(data: &FeedData<A>, mode: Mode) -> Self {
        let titles = if mode == Mode::Scroll {
            data.rows.iter().map(|row| row.0.clone()).collect()
        } else {
            vec![]
        };
        Self {
            count: data.count,
            len: data.rows.len(),
            titles,
        }
    }
}

/// Retained geometry belongs to a single interface, separate from draft
/// values, scroll offsets, actions, and the clipped projection of each frame.
#[derive(Default)]
pub struct PanelLayout {
    tree: FlexTree<Key, MeasureInput>,
    pending: std::collections::HashMap<Key, MeasureInput>,
    constraints: Option<(f64, Mode)>,
    bindings: Vec<Binding>,
    feeds: Vec<FeedShape>,
    stats: LayoutStats,
}

impl PanelLayout {
    /// Work performed for the most recent panel frame, excluding host chrome.
    pub fn stats(&self) -> LayoutStats {
        self.stats
    }

    /// Called only after the entire transaction validates. Interrupted layer
    /// lifetimes must not reuse nodes even if a name is immediately recycled.
    pub(crate) fn committed<F: Eq, I>(
        &mut self,
        previous: Option<&Panel<F, I>>,
        panel: Option<&Panel<F, I>>,
        retained: &std::collections::BTreeSet<String>,
    ) {
        let Some(panel) = panel.filter(|p| retained.contains(&p.owner)) else {
            *self = Self::default();
            return;
        };
        let retired = self.tree.retain_keys(|key| match key {
            Key::Root => true,
            Key::Element(id) | Key::Row(id, _) => retained.contains(&id.owner),
        });
        // Control labels live outside the element tree. A paint or label
        // change with identical structure can go straight to its leaf.
        if retired == 0
            && self.constraints.is_some()
            && let Some(old) = previous
            && old.owner == panel.owner
            && old.children == panel.children
            && old.controls.len() == panel.controls.len()
            && old
                .controls
                .iter()
                .zip(&panel.controls)
                .all(|(a, b)| a.key == b.key && ControlShape::same_sizing(a, b))
        {
            for (a, b) in old.controls.iter().zip(&panel.controls) {
                if a.label != b.label {
                    self.pending.insert(
                        Key::Element(b.key.clone()),
                        MeasureInput::Control(b.label.clone(), ControlShape::of(b)),
                    );
                }
            }
            return;
        }
        self.pending.clear();
        self.constraints = None;
    }

    pub(super) fn prepare<F: Eq, I, A>(
        &mut self,
        canvas: &mut Canvas,
        area: Rect,
        mode: Mode,
        panel: &Panel<F, I>,
        feeds: &[(F, FeedData<A>)],
    ) {
        let constraints = (area.width(), mode);
        if self.constraints != Some(constraints)
            || self.feeds.len() != feeds.len()
            || !self
                .feeds
                .iter()
                .zip(feeds)
                .all(|(shape, (_, data))| shape.matches(data, mode))
        {
            self.pending.clear();
            self.bindings.clear();
            let mut builder = Builder {
                panel,
                mode,
                feeds,
                bindings: &mut self.bindings,
            };
            self.tree.update(
                area.width(),
                canvas,
                |tree, canvas| {
                    let children = builder.children(tree, canvas, &panel.children);
                    let gap = if mode == Mode::Scroll { 12. } else { 4. };
                    tree.group(Key::Root, false, gap, children)
                },
                |canvas, input, w| input.height(canvas, w),
            );
            let before = self.stats.nodes;
            self.stats = self.tree.stats();
            self.stats.removed = before + self.stats.created - self.stats.nodes;
            self.constraints = Some(constraints);
            self.feeds = feeds
                .iter()
                .map(|(_, data)| FeedShape::new(data, mode))
                .collect();
        } else if !self.pending.is_empty() {
            self.tree
                .update_inputs(self.pending.drain(), |input, w| input.height(canvas, w));
            self.stats = self.tree.stats();
        } else {
            self.stats = LayoutStats {
                nodes: self.stats.nodes,
                ..Default::default()
            };
        }
    }

    pub(super) fn project<'a, F, A: Copy>(
        &'a self,
        area: Rect,
        feeds: &'a [(F, FeedData<A>)],
    ) -> Measured<Item<'a, A>> {
        // Translation, pagination and clipping never change stored rectangles.
        debug_assert_eq!(self.bindings.len(), self.tree.leaves().len());
        let origin = area.origin().to_vec2();
        let leaves = self
            .tree
            .leaves()
            .zip(&self.bindings)
            .map(|((rect, input), binding)| {
                let item = match (binding, input) {
                    (Binding::Static, MeasureInput::Text(s, h)) => Item::Text(s, *h),
                    (Binding::Static, MeasureInput::Metric(s, _)) => Item::Metric(s),
                    (Binding::Control(i), _) => Item::Control(*i),
                    (Binding::Entry(feed, row, list), _) => {
                        let data = &feeds[*feed].1;
                        let (title, detail, action) = &data.rows[*row];
                        Item::Entry(title, detail, data.icon, *action, list)
                    }
                    _ => unreachable!("binding must match the measured leaf"),
                };
                Placement {
                    area: rect + origin,
                    item,
                }
            })
            .collect();
        Measured {
            height: self.tree.height(),
            leaves,
        }
    }
}

struct Builder<'a, F, I, A> {
    panel: &'a Panel<F, I>,
    mode: Mode,
    feeds: &'a [(F, FeedData<A>)],
    bindings: &'a mut Vec<Binding>,
}

impl<F: Eq, I, A> Builder<'_, F, I, A> {
    fn feed(&self, key: &F) -> usize {
        self.feeds
            .iter()
            .position(|(f, _)| f == key)
            .expect("requested feed")
    }

    fn children(
        &mut self,
        tree: &mut FlexUpdate<'_, Key, MeasureInput>,
        canvas: &mut Canvas,
        nodes: &[Element<F>],
    ) -> Vec<FlexChild> {
        nodes
            .iter()
            .map(|element| {
                let key = Key::Element(element.key.clone());
                let node = match &element.widget {
                    Widget::Group { row, gap, children } => {
                        let children = self.children(tree, canvas, children);
                        tree.group(key, *row, *gap as f32, children)
                    }
                    Widget::Control(i) => {
                        let control = &self.panel.controls[*i];
                        let shape = ControlShape::of(control);
                        let basis = if shape == ControlShape::Button {
                            78.
                        } else {
                            180.
                        };
                        self.bindings.push(Binding::Control(*i));
                        tree.leaf(
                            key,
                            MeasureInput::Control(control.label.clone(), shape),
                            basis,
                        )
                        .min_width(ControlLayout::min_width(canvas, control))
                    }
                    Widget::Text { value, heading } => {
                        self.bindings.push(Binding::Static);
                        tree.leaf(key, MeasureInput::Text(value.clone(), *heading), 95.)
                    }
                    Widget::Metric {
                        label,
                        singular,
                        feed,
                    } => {
                        let count = self.feeds[self.feed(feed)].1.count;
                        let label = if count == 1 {
                            singular.as_ref().unwrap_or(label)
                        } else {
                            label
                        };
                        self.bindings.push(Binding::Static);
                        tree.leaf(
                            key,
                            MeasureInput::Metric(format!("{count}  {label}"), self.mode),
                            95.,
                        )
                    }
                    Widget::List { limit, feed } => {
                        let index = self.feed(feed);
                        let data = &self.feeds[index].1;
                        if data.rows.is_empty() {
                            self.bindings.push(Binding::Static);
                            tree.leaf(key, MeasureInput::Text("No matches".into(), false), 180.)
                        } else {
                            let entries = data
                                .rows
                                .iter()
                                .take(*limit)
                                .enumerate()
                                .map(|(i, row)| {
                                    self.bindings.push(Binding::Entry(
                                        index,
                                        i,
                                        element.key.clone(),
                                    ));
                                    let title = if self.mode == Mode::Scroll {
                                        row.0.clone()
                                    } else {
                                        String::new()
                                    };
                                    tree.leaf(
                                        Key::Row(element.key.clone(), i),
                                        MeasureInput::Entry(title, self.mode),
                                        180.,
                                    )
                                })
                                .collect();
                            tree.group(key, false, 0., entries)
                        }
                    }
                };
                node.sizing(element.basis, element.grow)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
