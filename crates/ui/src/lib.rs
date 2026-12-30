//! The small shared renderer. All layout and input coordinates are logical pixels.
mod canvas;
mod gpu;
mod platform;
pub use canvas::*;
pub use gpu::snapshot;
pub use platform::{App, Command, Decorations, Input, Source, run};
pub use vello::kurbo::{Point, Rect, Vec2};
pub use vello::peniko::Color;
pub use winit::keyboard::{Key, NamedKey};
mod editor;
pub use editor::{Edit, TextEditor, character_count};
mod access;
pub use access::{Accessibility, bounds, node_id};
pub use accesskit;

mod flex;
pub use flex::{Flex, FlexChild, FlexTree, FlexUpdate, LayoutStats, Measured, Placement, split};
