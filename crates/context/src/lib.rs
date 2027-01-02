//! What a program's window shows, as text that a person or a model can read.
//!
//! Programs describe their windows to screen readers over AT-SPI. A `Watch`
//! reads one window that way, and again whenever the program reports a change.
//! It only reads. Passwords are never asked for.
mod bus;
mod element;
mod watch;

pub use element::{Element, Kind, Mark, Snapshot, State};
pub use watch::{Seen, Target, Watch};
