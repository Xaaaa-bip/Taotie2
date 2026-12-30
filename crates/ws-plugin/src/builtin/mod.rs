//! Built-in plugins wrapping neutral `ShellSession` operations and utility tools.

pub mod database;
pub mod dotnet;
pub mod file;
pub mod java;
pub mod module;
pub mod netcore;
pub mod network;
pub mod nodejs;
pub mod oa_config;
pub mod post;
pub mod system;
pub mod utility;

pub use database::DbQueryPlugin;
pub use dotnet::{DotnetInfoPlugin, DotnetModulePlugin};
pub use file::{
    FileDeletePlugin, FileListPlugin, FileMkdirPlugin, FileReadPlugin, FileUploadPlugin,
    FileWritePlugin,
};
pub use java::{JavaInfoPlugin, JavaModulePlugin};
pub use module::ModuleInvokePlugin;
pub use netcore::{NetcoreInfoPlugin, NetcoreModulePlugin, NETCORE_MODULES};
pub use network::{NetworkPortScanPlugin, NetworkTcpProbePlugin};
pub use nodejs::{NodejsInfoPlugin, NodejsModulePlugin};
pub use oa_config::OaConfigDecryptPlugin;
pub use post::{
    AvScanPlugin, BofRunPlugin, PostPortScanPlugin, PostPresetPlugin, ProcessInjectPlugin,
    ReflectiveDllPlugin, ScreenCapturePlugin, ShellcodeLoadPlugin, Socks5ProxyPlugin,
};
pub use system::{CmdExecPlugin, DiagEchoPlugin, DiagSleepPlugin, NetstatPlugin, ShellInfoPlugin};
pub use utility::CodecToolPlugin;

use std::sync::Arc;

use serde_json::{json, Value};

use ws_core::{Result, WsError};
use ws_shell::{Operation, OperationResult};

use crate::registry::{AccessMode, McpToolMeta, Plugin, PluginCtx, PluginMeta, PluginOutput};

pub(super) fn param_str(params: &Value, key: &str) -> Result<String> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| WsError::Validation(format!("missing string parameter: {key}")))
}

pub(super) fn param_object_or_empty(params: &Value, key: &str) -> Result<Value> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(json!({})),
        Some(v) if v.is_object() => Ok(v.clone()),
        Some(_) => Err(WsError::Validation(format!(
            "parameter '{key}' must be a JSON object"
        ))),
    }
}

pub(super) async fn invoke_module_method(
    ctx: &PluginCtx,
    module: String,
    method: String,
    args: Value,
) -> Result<PluginOutput> {
    let params_json = json!({
        "method": method,
        "args": args,
    })
    .to_string();
    match ctx
        .exec(Operation::ModuleInvoke {
            module,
            params_json,
        })
        .await?
    {
        OperationResult::Json { json } => Ok(PluginOutput::Json(
            serde_json::from_str(&json).unwrap_or_else(|_| json!({ "raw": json })),
        )),
        other => Ok(PluginOutput::Json(
            json!({ "result": format!("{other:?}") }),
        )),
    }
}

pub(super) fn meta(
    id: &str,
    name: &str,
    category: &str,
    description: &str,
    access: AccessMode,
    schema: Value,
) -> PluginMeta {
    PluginMeta {
        id: id.to_string(),
        name: name.to_string(),
        category: category.to_string(),
        description: description.to_string(),
        supported_payloads: Vec::new(),
        access_mode: access,
        schema,
        mcp_tools: vec![McpToolMeta {
            name: id.to_string(),
            description: description.to_string(),
            long_running: false,
        }],
    }
}

/// All built-in plugins.
pub fn builtin_plugins() -> Vec<Arc<dyn Plugin>> {
    vec![
        Arc::new(DiagEchoPlugin),
        Arc::new(DiagSleepPlugin),
        Arc::new(ShellInfoPlugin),
        Arc::new(CmdExecPlugin),
        Arc::new(NetstatPlugin),
        Arc::new(FileListPlugin),
        Arc::new(FileReadPlugin),
        Arc::new(FileWritePlugin),
        Arc::new(FileMkdirPlugin),
        Arc::new(FileDeletePlugin),
        Arc::new(FileUploadPlugin),
        Arc::new(ModuleInvokePlugin),
        Arc::new(DbQueryPlugin),
        Arc::new(CodecToolPlugin),
        Arc::new(JavaInfoPlugin),
        Arc::new(JavaModulePlugin),
        Arc::new(DotnetInfoPlugin),
        Arc::new(DotnetModulePlugin),
        Arc::new(NetcoreInfoPlugin),
        Arc::new(NetcoreModulePlugin),
        Arc::new(NodejsInfoPlugin),
        Arc::new(NodejsModulePlugin),
        Arc::new(NetworkPortScanPlugin),
        Arc::new(NetworkTcpProbePlugin),
        Arc::new(ScreenCapturePlugin),
        Arc::new(PostPortScanPlugin),
        Arc::new(Socks5ProxyPlugin),
        Arc::new(BofRunPlugin),
        Arc::new(ReflectiveDllPlugin),
        Arc::new(ShellcodeLoadPlugin),
        Arc::new(ProcessInjectPlugin),
        Arc::new(PostPresetPlugin),
        Arc::new(AvScanPlugin),
        Arc::new(OaConfigDecryptPlugin),
    ]
}
