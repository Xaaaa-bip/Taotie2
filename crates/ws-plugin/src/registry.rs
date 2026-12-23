//! Plugin contract: one metadata object drives dynamic UI forms, REST docs and MCP tools.

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use ws_core::{Result, WsError};
use ws_shell::{Operation, OperationResult, ShellSession};

use crate::task::{TaskHandle, TaskManager};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessMode {
    ReadOnly,
    Mutating,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolMeta {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub long_running: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginMeta {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    /// Empty = supported on all payloads.
    pub supported_payloads: Vec<String>,
    pub access_mode: AccessMode,
    /// JSON Schema for the parameters object (drives UI form + MCP inputSchema).
    pub schema: Value,
    pub mcp_tools: Vec<McpToolMeta>,
}

#[derive(Debug, Clone)]
pub enum PluginOutput {
    Json(Value),
    Text { content: String, truncated: bool },
    File { name: String, data: Vec<u8> },
}

impl PluginOutput {
    pub fn to_json(&self) -> Value {
        match self {
            PluginOutput::Json(v) => v.clone(),
            PluginOutput::Text { content, truncated } => serde_json::json!({
                "text": content,
                "truncated": truncated,
            }),
            PluginOutput::File { name, data } => serde_json::json!({
                "file": name,
                "size": data.len(),
                "data_b64": ws_core::encoding::b64_encode(data),
            }),
        }
    }
}

pub struct PluginCtx {
    pub session: Arc<ShellSession>,
    pub shell_id: String,
}

impl PluginCtx {
    pub fn new(session: Arc<ShellSession>) -> Self {
        let shell_id = session.id.clone();
        Self { session, shell_id }
    }

    pub async fn exec(&self, op: Operation) -> Result<OperationResult> {
        self.session.execute(op).await
    }
}

#[async_trait]
pub trait Plugin: Send + Sync {
    fn meta(&self) -> PluginMeta;
    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        task: &TaskHandle,
    ) -> Result<PluginOutput>;
}

#[derive(Default)]
pub struct PluginRegistry {
    plugins: Vec<Arc<dyn Plugin>>,
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registry preloaded with all built-in plugins.
    pub fn with_builtins() -> Self {
        let mut reg = Self::new();
        for p in crate::builtin::builtin_plugins() {
            reg.register(p);
        }
        reg
    }

    pub fn register(&mut self, plugin: Arc<dyn Plugin>) {
        self.plugins.push(plugin);
    }

    pub fn list(&self) -> Vec<PluginMeta> {
        let mut metas: Vec<PluginMeta> = self.plugins.iter().map(|p| p.meta()).collect();
        metas.sort_by(|a, b| a.id.cmp(&b.id));
        metas
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn Plugin>> {
        self.plugins.iter().find(|p| p.meta().id == id).cloned()
    }

    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// Execute a plugin. Long-running plugins (or `params.async = true`) return
    /// `{ "task_id": ... }` immediately; others run synchronously.
    pub async fn invoke(
        &self,
        session: Arc<ShellSession>,
        plugin_id: &str,
        params: Value,
        tasks: &TaskManager,
    ) -> Result<Value> {
        let plugin = self
            .get(plugin_id)
            .ok_or_else(|| WsError::NotFound(format!("plugin not found: {plugin_id}")))?;
        let meta = plugin.meta();
        let ctx = PluginCtx::new(session.clone());
        let wants_async = params
            .get("async")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || meta.mcp_tools.iter().any(|t| t.long_running);
        if wants_async && tokio::runtime::Handle::try_current().is_ok() {
            let sid = session.id.clone();
            let kind = meta.id.clone();
            let task_id = tasks.spawn_with(&kind, Some(sid), move |handle| async move {
                let out = plugin.execute(&ctx, params, &handle).await?;
                Ok(out.to_json())
            });
            return Ok(serde_json::json!({ "task_id": task_id, "status": "queued" }));
        }
        let handle = TaskHandle::detached();
        let out = plugin.execute(&ctx, params, &handle).await?;
        Ok(out.to_json())
    }
}

pub fn schema_object(properties: Value, required: &[&str]) -> Value {
    serde_json::json!({
        "type": "object",
        "properties": properties,
        "required": required,
    })
}
