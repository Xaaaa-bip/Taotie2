//! ws-runtime: runtime driver abstraction, neutral operations, driver registry,
//! and protocol-specific runtime drivers (`wsnp`, `json_driver`).

pub mod dbshell;
pub mod dotnet;
pub mod json_driver;
pub mod node;
pub mod operation;
#[cfg(target_pointer_width = "64")]
pub mod oracle_dbshell;
pub mod registry;
pub mod traits;
pub mod wsnp;

pub use dbshell::{is_sqlserver_database_url, SqlServerDbChannel};
pub use dotnet::{DotnetFlavor, DotnetWsDriver};
pub use json_driver::JsonDriver;
pub use node::NodeJsDriver;
pub use operation::{BasicInfo, FileEntry, Operation, OperationResult};
#[cfg(target_pointer_width = "64")]
pub use oracle_dbshell::OracleDbChannel;
pub use registry::{
    driver_for_profile, driver_for_runtime, driver_names, select_driver_kind, DriverKind,
    DriverRegistry,
};
pub use traits::{RuntimeDriver, ShellClient};
pub use wsnp::{runtime_module, runtime_module_names, RuntimeModule, WsDriver, RUNTIME_CLASSES};
