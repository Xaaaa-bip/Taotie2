use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::{Result, WsError};

use crate::registry::{schema_object, AccessMode, Plugin, PluginCtx, PluginMeta, PluginOutput};
use crate::task::TaskHandle;

use super::{invoke_module_method, meta, param_object_or_empty, param_str};

pub const JAVA_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "filemanager",
    "database",
    "coderunner",
    "jvm_process",
    "tcp_proxy",
    "memoryspider",
];

// ---------------------------------------------------------------------------
// Java runtime plugins
// ---------------------------------------------------------------------------

pub struct JavaInfoPlugin;

#[async_trait]
impl Plugin for JavaInfoPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "java.info",
            "Java info",
            "java",
            "Fetch basic Java runtime information via the info module",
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

pub struct JavaModulePlugin;

#[async_trait]
impl Plugin for JavaModulePlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "java.module",
            "Java module invoke",
            "java",
            "Invoke a Java runtime module method with JSON arguments",
            AccessMode::Mutating,
            schema_object(
                json!({
                    "module": {
                        "type": "string",
                        "enum": JAVA_MODULES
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
        if !JAVA_MODULES.contains(&module.as_str()) {
            return Err(WsError::Validation(format!(
                "unsupported java module: {module}"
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
