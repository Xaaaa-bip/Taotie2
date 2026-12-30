//! In-process pure Rust backend service layer for the Taotie2 desktop client.

pub mod auth;
pub mod bridge;
pub mod files;
pub mod generator;
pub mod mcp;
pub mod ops;
pub mod plugins;
pub mod profiles;
pub mod shells;
pub mod system;
pub mod tunnels;
pub mod types;

#[cfg(test)]
mod tests;

pub use bridge::{default_data_dir, BackendHandle, PendingResult};
pub use types::*;
