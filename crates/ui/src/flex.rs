//! Flexbox layout for fixed shell regions and content-sized panel trees.
//! Only the host supplies the leaf measurement callback. Taffy owns line
//! breaking between siblings, space distribution and ancestor offsets.
use crate::{Point, Rect, rect};
use taffy::prelude::*;

/// Split a box into fixed and growing children, optionally stacking on narrow screens.
/// None denotes a child that shares the remaining space.
pub fn split(area: Rect, vertical: bool, sizes: &[Option<f64>]) -> Vec<Rect> {
    let mut tree = TaffyTree::<()>::new();
    let nodes: Vec<_> = sizes
        .iter()
        .map(|s| {
            tree.new_leaf(Style {
                flex_basis: length(s.unwrap_or(0.) as f32),
                flex_grow: if s.is_none() { 1. } else { 0. },
                ..Default::default()
            })
            .unwrap()
        })
        .collect();
    let root = tree
        .new_with_children(
            Style {
                flex_direction: if vertical {
                    FlexDirection::Column
                } else {
                    FlexDirection::Row
                },
                size: Size {
                    width: length(area.width() as f32),
                    height: length(area.height() as f32),
                },
                ..Default::default()
            },
            &nodes,
        )
        .unwrap();
    tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
    nodes
        .iter()
        .map(|&n| {
            let l = tree.layout(n).unwrap();
            rect(
                area.x0 + f64::from(l.location.x),
                area.y0 + f64::from(l.location.y),
                l.size.width.into(),
                l.size.height.into(),
            )
        })
        .collect()
}

pub struct Flex<T> {
    content: Content<T>,
    basis: f32,
    grow: f32,
    minimum: f32,
}

enum Content<T> {
    Leaf(T),
    Group {
        row: bool,
        gap: f32,
        children: Vec<Flex<T>>,
    },
}

pub struct Placement<T> {
    pub area: Rect,
    pub item: T,
}

pub struct Measured<T> {
    pub height: f64,
    pub leaves: Vec<Placement<T>>,
}

impl<T> Flex<T> {
    /// The preferred width is a flex basis when this is a child of a row.
    pub fn leaf(item: T, preferred: f32) -> Self {
        Self {
            content: Content::Leaf(item),
            basis: preferred,
            minimum: 0.,
            grow: 1.,
        }
    }

    pub fn group(row: bool, gap: f32, children: Vec<Self>) -> Self {
        let basis = children.iter().map(|child| child.basis).fold(0., f32::max);
        Self {
            minimum: children
                .iter()
                .map(|child| child.minimum)
                .fold(0., f32::max),
            content: Content::Group { row, gap, children },
            basis,
            grow: 1.,
        }
    }

    /// A non-wrapping descendant sets a floor even when an ancestor has
    /// an explicit flex basis. A whole row can still fit the viewport.
    pub fn min_width(mut self, width: f32) -> Self {
        self.minimum = self.minimum.max(width);
        self
    }

    pub fn sizing(mut self, basis: Option<u16>, grow: u8) -> Self {
        if let Some(n) = basis {
            self.basis = n.into();
        }
        self.grow = grow.into();
        self
    }

    fn build(self, tree: &mut TaffyTree<Option<T>>, mut style: Style, width: f32) -> NodeId {
        // A row may itself be narrower than one child's preferred width.
        // Wrap first, then allow that single item to shrink to the line.
        style.min_size.width = length(self.minimum.min(width));
        match self.content {
            Content::Leaf(item) => tree.new_leaf_with_context(style, Some(item)).unwrap(),
            Content::Group { row, gap, children } => {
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
                let ids: Vec<_> = children
                    .into_iter()
                    .map(|child| {
                        let mut style = Style::default();
                        if row {
                            style.flex_basis = length(child.basis);
                            style.flex_grow = child.grow;
                        }
                        child.build(tree, style, width)
                    })
                    .collect();
                tree.new_with_children(style, &ids).unwrap()
            }
        }
    }

    /// Compute once with an unconstrained block axis. Nested offsets are
    /// accumulated into logical coordinates before any scrolling or clipping.
    pub fn layout(self, area: Rect, mut height: impl FnMut(&T, f64) -> f64) -> Measured<T> {
        let mut tree = TaffyTree::new();
        // Vello paints subpixels. Keep exactly the widths Parley measured.
        tree.disable_rounding();
        let width = area.width().max(0.) as f32;
        let mut style = Style::default();
        style.size.width = length(width);
        let root = self.build(&mut tree, style, width);
        let available = Size {
            width: AvailableSpace::Definite(width),
            height: AvailableSpace::MaxContent,
        };
        tree.compute_layout_with_measure(root, available, |known, space, _, item, _| {
            let Some(Some(item)) = item else {
                return Size::ZERO;
            };
            let w = known.width.unwrap_or(match space.width {
                AvailableSpace::Definite(n) => n,
                AvailableSpace::MinContent => 0.,
                AvailableSpace::MaxContent => width,
            });
            Size {
                width: w,
                height: known
                    .height
                    .unwrap_or_else(|| height(item, w.into()) as f32),
            }
        })
        .unwrap();
        let mut leaves = Vec::new();
        collect(&mut tree, root, area.origin(), &mut leaves);
        Measured {
            height: tree.layout(root).unwrap().size.height.into(),
            leaves,
        }
    }
}

fn collect<T>(
    tree: &mut TaffyTree<Option<T>>,
    node: NodeId,
    origin: Point,
    out: &mut Vec<Placement<T>>,
) {
    let layout = tree.layout(node).unwrap();
    let area = rect(
        origin.x + f64::from(layout.location.x),
        origin.y + f64::from(layout.location.y),
        layout.size.width.into(),
        layout.size.height.into(),
    );
    if let Some(item) = tree.get_node_context_mut(node).and_then(Option::take) {
        out.push(Placement { item, area });
    } else {
        for child in tree.children(node).unwrap() {
            collect(tree, child, area.origin(), out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapped_lines_grow_independently_and_follow_the_tallest_sibling() {
        let items = vec![
            Flex::leaf(20, 80.),
            Flex::leaf(40, 80.).sizing(None, 3),
            Flex::leaf(12, 80.),
        ];
        let result =
            Flex::group(true, 8., items).layout(rect(12., 16., 208., 0.), |h, _| f64::from(*h));
        let areas: Vec<_> = result.leaves.iter().map(|p| p.area).collect();
        assert_eq!(
            areas,
            [
                rect(12., 16., 90., 20.),
                rect(110., 16., 110., 40.),
                rect(12., 64., 208., 12.)
            ]
        );
        assert_eq!(result.height, 60.);
    }

    #[test]
    fn nested_offsets_and_measurement_follow_the_final_column_width() {
        let row = Flex::group(
            true,
            10.,
            vec![
                Flex::leaf('a', 170.),
                Flex::group(
                    false,
                    6.,
                    vec![Flex::leaf('b', 140.), Flex::leaf('c', 140.)],
                ),
            ],
        );
        let result = Flex::group(false, 4., vec![Flex::leaf('x', 50.), row]).layout(
            rect(3., 7., 120., 400.),
            |_, w| if w < 130. { 30. } else { 15. },
        );
        assert_eq!(result.height, 140.);
        for (placed, y) in result.leaves.iter().zip([7., 41., 81., 117.]) {
            assert_eq!(placed.area, rect(3., y, 120., 30.));
        }
        assert_eq!(result.leaves.len(), 4);
    }
}
