//! FIS desktop components shared by native Folio clients.
mod schema;
pub use schema::*;
pub mod agent;
pub mod chrome;
mod launch;
pub use launch::{Launch, Preset};
mod widgets;
pub use widgets::{Fields, MAX_LIST_ROWS, Panel, Type};
mod forms;
pub use forms::{Answer, FormState, Invocation, Target, Values};
mod input;
pub use input::{HitMap, InputScope, Route};
