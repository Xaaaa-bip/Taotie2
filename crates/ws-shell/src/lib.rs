//! ws-shell: shell client, stateful session pool, and session factory.
//!
//! Runtime driver abstractions, neutral operations, and concrete drivers now live in
//! `ws-runtime` and are re-exported here for backwards compatibility.

pub mod client;
pub mod factory;
pub mod ops;
pub mod session;

/// Compatibility re-export of `ws_runtime::{JsonDriver, RuntimeDriver}`.
pub mod driver {
    pub use ws_runtime::{JsonDriver, RuntimeDriver};
}

pub use ws_runtime::operation;
pub use ws_runtime::wsnp as wsdriver;

pub use client::ShellClient;
pub use factory::{build_session, driver_for_runtime};
pub use session::{SessionManager, ShellSession};
pub use ws_runtime::{
    driver_for_profile, runtime_module, runtime_module_names, BasicInfo, DriverKind,
    DriverRegistry, FileEntry, JsonDriver, Operation, OperationResult, RuntimeDriver,
    RuntimeModule, WsDriver, RUNTIME_CLASSES,
};
