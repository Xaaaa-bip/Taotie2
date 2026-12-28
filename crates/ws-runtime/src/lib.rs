//! ws-runtime: runtime driver abstraction, neutral operations, driver registry,
//! and protocol-specific runtime drivers (`wsnp`, `json_driver`).

pub mod dotnet;
pub mod json_driver;
pub mod operation;
pub mod registry;
pub mod traits;
pub mod wsnp;

pub use dotnet::{DotnetFlavor, DotnetWsDriver};
pub use json_driver::JsonDriver;
pub use operation::{BasicInfo, FileEntry, Operation, OperationResult};
pub use registry::{
    driver_for_profile, driver_for_runtime, driver_names, select_driver_kind, DriverKind,
    DriverRegistry,
};
pub use traits::{RuntimeDriver, ShellClient};
pub use wsnp::{runtime_module, runtime_module_names, RuntimeModule, WsDriver, RUNTIME_CLASSES};
