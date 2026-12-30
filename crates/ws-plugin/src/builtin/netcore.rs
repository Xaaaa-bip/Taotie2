use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::{Result, WsError};

use crate::registry::{schema_object, AccessMode, Plugin, PluginCtx, PluginMeta, PluginOutput};
use crate::task::TaskHandle;

use super::{invoke_module_method, meta, param_object_or_empty, param_str};

/// Runtime modules compiled for the .NET Core (.NET 6+) payload runtime.
pub const NETCORE_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "fileman",
    "filemanager",
    "taskmanager",
    "interactive_shell",
    "tcp_proxy",
    "socks5",
    "http_proxy",
    "zip",
    "database",
    "portscan",
    "avscan",
    "peexec",
    "memoryspider",
    "bof",
    "reflective_dll",
    "shellcode",
    "tokenmanager",
    "process_inject",
    "sharpweb",
    "mimikatz",
    "policyprobe",
    "presets",
];

// ---------------------------------------------------------------------------
// .NET Core runtime plugins
// ---------------------------------------------------------------------------

pub struct NetcoreInfoPlugin;

#[async_trait]
impl Plugin for NetcoreInfoPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "netcore.info",
            ".NET Core info",
            "netcore",
            "Fetch basic .NET Core runtime information via the info module",
            AccessMode::ReadOnly,
            schema_object(json!({}), &[]),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        _params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        invoke_module_method(ctx, "info".into(), "basic".into(), json!({})).await
    }
}

pub struct NetcoreModulePlugin;

#[async_trait]
impl Plugin for NetcoreModulePlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "netcore.module",
            ".NET Core module invoke",
            "netcore",
            "Invoke a .NET Core runtime module method with JSON arguments",
            AccessMode::Mutating,
            schema_object(
                json!({
                    "module": {
                        "type": "string",
                        "enum": NETCORE_MODULES
                    },
                    "method": { "type": "string" },
                    "args": { "type": "object", "default": {} }
                }),
                &["module", "method"],
            ),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let module = param_str(&params, "module")?;
        if !NETCORE_MODULES.contains(&module.as_str()) {
            return Err(WsError::Validation(format!(
                "unsupported net_core module: {module}"
            )));
        }
        let method = param_str(&params, "method")?;
        if method.trim().is_empty() {
            return Err(WsError::Validation(
                "parameter 'method' cannot be empty".into(),
            ));
        }
        let args = param_object_or_empty(&params, "args")?;
        invoke_module_method(ctx, module, method, args).await
    }
}
