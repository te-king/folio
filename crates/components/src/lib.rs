//! FIS desktop components shared by native Folio clients.
mod schema;
pub use schema::*;
pub mod agent;
pub mod chrome;
mod launch;
pub use launch::Launch;
