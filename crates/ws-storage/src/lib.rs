//! ws-storage: SQLite persistence (rusqlite) for shells, settings, profiles and audit log.

pub mod store;

pub use store::{Storage, WebUserRecord};
