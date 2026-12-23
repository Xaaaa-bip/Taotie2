use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::Result;
use ws_shell::{Operation, OperationResult};

use crate::registry::{schema_object, AccessMode, Plugin, PluginCtx, PluginMeta, PluginOutput};
use crate::task::TaskHandle;

use super::{meta, param_str};

pub struct DbQueryPlugin;

#[async_trait]
impl Plugin for DbQueryPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "db.query",
            "Database query",
            "database",
            "Run a database query via the runtime database module",
            AccessMode::ReadOnly,
            schema_object(
                json!({
                    "connection": { "type": "object" },
                    "sql": { "type": "string" }
                }),
                &["sql"],
            ),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let sql = param_str(&params, "sql")?;
        let connection = params.get("connection").cloned().unwrap_or(Value::Null);
        let inner = json!({ "action": "query", "sql": sql, "connection": connection });
        match ctx
            .exec(Operation::ModuleInvoke {
                module: "database".into(),
                params_json: inner.to_string(),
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
