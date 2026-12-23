use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::Result;
use ws_shell::{Operation, OperationResult};

use crate::registry::{schema_object, AccessMode, Plugin, PluginCtx, PluginMeta, PluginOutput};
use crate::task::TaskHandle;

use super::{meta, param_str};

// ---------------------------------------------------------------------------
// Generic module invoke / database
// ---------------------------------------------------------------------------

pub struct ModuleInvokePlugin;

#[async_trait]
impl Plugin for ModuleInvokePlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "module.invoke",
            "Invoke runtime module",
            "module",
            "Invoke a runtime module with a JSON payload",
            AccessMode::Mutating,
            schema_object(
                json!({
                    "module": { "type": "string" },
                    "params_json": { "type": "string", "default": "{}" }
                }),
                &["module"],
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
        let params_json = params
            .get("params_json")
            .and_then(|v| v.as_str())
            .unwrap_or("{}")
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
}
