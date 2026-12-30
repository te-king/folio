//! FIS desktop components shared by native Folio clients.
mod interface;
use folio_runtime::widgets;
pub use folio_runtime::{
    Answer, Fields, Invocation, Layout, MAX_LIST_ROWS, Panel, Schema, SchemaError, Type, Values,
};
pub use interface::Interface;
pub mod agent;
pub mod chrome;
mod client;
mod launch;
pub use client::{AppId, Client, draw_window};
pub mod preview;
pub use launch::{Launch, Preset, parse_size};
mod forms;
pub use forms::{FormState, Target};
mod input;
pub use input::{HitMap, InputScope, ItemId, Route};
