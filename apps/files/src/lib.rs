pub use model::rename;
pub mod model;
pub mod previews;
pub mod reads;
pub mod storage;

/// The inline path owns the same source a background worker would capture.
enum Execution<W> {
    Inline(storage::Source),
    Background(W),
}
