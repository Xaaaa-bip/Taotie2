use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::Result;
use ws_shell::{Operation, OperationResult};

use crate::registry::{schema_object, AccessMode, Plugin, PluginCtx, PluginMeta, PluginOutput};
use crate::task::TaskHandle;

use super::{meta, param_str};

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

pub struct DiagEchoPlugin;

#[async_trait]
impl Plugin for DiagEchoPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "diag.echo",
            "Echo",
            "diagnostics",
            "Echo the parameters back (no shell interaction)",
            AccessMode::ReadOnly,
            schema_object(json!({ "message": { "type": "string" } }), &[]),
        )
    }

    async fn execute(
        &self,
        _ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        Ok(PluginOutput::Json(json!({ "echo": params })))
    }
}

pub struct DiagSleepPlugin;

#[async_trait]
impl Plugin for DiagSleepPlugin {
    fn meta(&self) -> PluginMeta {
        let mut m = meta(
            "diag.sleep",
            "Sleep (long task demo)",
            "diagnostics",
            "Sleep for N milliseconds, reporting progress; cancellable",
            AccessMode::ReadOnly,
            schema_object(
                json!({ "ms": { "type": "integer", "minimum": 0 } }),
                &["ms"],
            ),
        );
        m.mcp_tools[0].long_running = true;
        m
    }

    async fn execute(
        &self,
        _ctx: &PluginCtx,
        params: Value,
        task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let ms = params.get("ms").and_then(|v| v.as_u64()).unwrap_or(0);
        let steps = 10u64;
        for i in 1..=steps {
            if task.cancelled() {
                return Ok(PluginOutput::Json(json!({ "cancelled": true })));
            }
            tokio::time::sleep(std::time::Duration::from_millis((ms / steps).max(1))).await;
            task.progress(i, Some(steps), "sleeping");
        }
        Ok(PluginOutput::Json(json!({ "slept_ms": ms })))
    }
}

// ---------------------------------------------------------------------------
// Shell operations
// ---------------------------------------------------------------------------

pub struct ShellInfoPlugin;

#[async_trait]
impl Plugin for ShellInfoPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "sys.info",
            "System info",
            "system",
            "Fetch basic target environment information",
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
        match ctx.exec(Operation::Info).await? {
            OperationResult::Basic(b) => Ok(PluginOutput::Json(json!({
                "os": b.os, "user": b.user, "arch": b.arch, "hostname": b.hostname
            }))),
            other => Ok(PluginOutput::Json(
                json!({ "result": format!("{other:?}") }),
            )),
        }
    }
}

pub struct CmdExecPlugin;

#[async_trait]
impl Plugin for CmdExecPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "sys.cmd",
            "Command execution",
            "system",
            "Execute a command on the target",
            AccessMode::Mutating,
            schema_object(json!({ "command": { "type": "string" } }), &["command"]),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let command = param_str(&params, "command")?;
        match ctx.exec(Operation::Cmd { command }).await? {
            OperationResult::Cmd { exit_code, stdout } => Ok(PluginOutput::Json(
                json!({ "exit_code": exit_code, "stdout": stdout }),
            )),
            other => Ok(PluginOutput::Json(
                json!({ "result": format!("{other:?}") }),
            )),
        }
    }
}

pub struct NetstatPlugin;

#[async_trait]
impl Plugin for NetstatPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "net.netstat",
            "Netstat",
            "network",
            "List target network connections",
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
        match ctx.exec(Operation::Netstat).await? {
            OperationResult::Text { text } => Ok(PluginOutput::Json(json!({ "netstat": text }))),
            other => Ok(PluginOutput::Json(
                json!({ "result": format!("{other:?}") }),
            )),
        }
    }
}
