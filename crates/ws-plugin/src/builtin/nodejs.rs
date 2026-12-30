use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::{Result, WsError};

use crate::registry::{schema_object, AccessMode, Plugin, PluginCtx, PluginMeta, PluginOutput};
use crate::task::TaskHandle;

use super::{invoke_module_method, meta, param_object_or_empty, param_str};

/// Basic modules implemented by the Node.js payload runtime (no post-exploitation).
pub const NODEJS_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "filemanager",
    "fileman",
    "taskmanager",
    "interactive_shell",
    "portscan",
    "database",
    "zip",
];

// ---------------------------------------------------------------------------
// Node.js runtime plugins
// ---------------------------------------------------------------------------

pub struct NodejsInfoPlugin;

#[async_trait]
impl Plugin for NodejsInfoPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "nodejs.info",
            "Node.js info",
            "nodejs",
            "Fetch basic Node.js runtime information via the info module",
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

pub struct NodejsModulePlugin;

#[async_trait]
impl Plugin for NodejsModulePlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "nodejs.module",
            "Node.js module invoke",
            "nodejs",
            "Invoke a Node.js runtime module method with JSON arguments",
            AccessMode::Mutating,
            schema_object(
                json!({
                    "module": { "type": "string", "enum": NODEJS_MODULES },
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
        if !NODEJS_MODULES.contains(&module.as_str()) {
            return Err(WsError::Validation(format!(
                "unsupported nodejs module: {module} (available: {})",
                NODEJS_MODULES.join(", ")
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
