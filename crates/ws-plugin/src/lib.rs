//! ws-plugin: self-describing plugin contract, async task manager with output paging,
//! and built-in plugins.

pub mod builtin;
pub mod external;
pub mod registry;
pub mod task;

pub use external::{
    default_plugins_dir, ExternalTool, HostShellExecutor, HostSnapshot, LoadedPlugin, PluginHost,
    PluginInfo, PluginLoadError, WsHostApi, PLUGIN_API_VERSION,
};
pub use registry::{
    schema_object, AccessMode, McpToolMeta, Plugin, PluginCtx, PluginMeta, PluginOutput,
    PluginRegistry,
};
pub use task::{TaskHandle, TaskManager, TaskPage, TaskState, TaskStatus};
