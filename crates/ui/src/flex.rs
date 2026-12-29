//! Flexbox layout for fixed shell regions and content-sized panel trees.
//! Only the host supplies the leaf measurement callback. Taffy owns line
//! breaking between siblings, space distribution and ancestor offsets.
mod retained;
use crate::{Rect, rect};
pub use retained::{FlexChild, FlexTree, FlexUpdate, LayoutStats};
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

/// Convenience description for one-shot layout. Use [FlexTree] across frames.
pub struct Flex<T> {
    content: Content<T>,
    basis: Option<u16>,
    grow: u8,
    minimum: f32,
}

enum Content<T> {
    Leaf(T, f32),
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
            content: Content::Leaf(item, preferred),
            basis: None,
            minimum: 0.,
            grow: 1,
        }
    }

    pub fn group(row: bool, gap: f32, children: Vec<Self>) -> Self {
        Self {
            minimum: 0.,
            content: Content::Group { row, gap, children },
            basis: None,
            grow: 1,
        }
    }

    /// A non-wrapping descendant sets a floor even when an ancestor has
    /// an explicit flex basis. A whole row can still fit the viewport.
    pub fn min_width(mut self, width: f32) -> Self {
        self.minimum = self.minimum.max(width);
        self
    }

    pub fn sizing(mut self, basis: Option<u16>, grow: u8) -> Self {
        self.basis = basis.or(self.basis);
        self.grow = grow;
        self
    }

    fn build(
        self,
        tree: &mut FlexUpdate<'_, usize, usize>,
        items: &mut Vec<Option<T>>,
        serial: &mut usize,
    ) -> FlexChild {
        let key = *serial;
        *serial += 1;
        let node = match self.content {
            Content::Leaf(item, preferred) => {
                items.push(Some(item));
                tree.leaf(key, items.len() - 1, preferred)
            }
            Content::Group { row, gap, children } => {
                let children = children
                    .into_iter()
                    .map(|child| child.build(tree, items, serial))
                    .collect();
                tree.group(key, row, gap, children)
            }
        };
        node.min_width(self.minimum).sizing(self.basis, self.grow)
    }

    /// One-shot layout for callers without a persistent tree.
    pub fn layout(self, area: Rect, mut height: impl FnMut(&T, f64) -> f64) -> Measured<T> {
        let mut tree = FlexTree::default();
        let mut items = vec![];
        tree.update(
            area.width(),
            &mut items,
            |tree, items| self.build(tree, items, &mut 0),
            |items, &i, w| height(items[i].as_ref().unwrap(), w),
        );
        Measured {
            height: tree.height(),
            leaves: tree
                .leaves()
                .map(|(r, &i)| Placement {
                    area: r + area.origin().to_vec2(),
                    item: items[i].take().unwrap(),
                })
                .collect(),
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
