//! Plugin discovery, dynamic execution, and async task manager paging/cancellation.

use serde_json::Value;

use ws_plugin::{AccessMode, PluginMeta, TaskPage, TaskStatus};

use crate::backend::auth::{require_auth, require_write};
use crate::backend::bridge::BackendCore;
use crate::backend::types::{
    BackendError, BackendEvent, BackendResult, ExternalPluginEntry, ExternalPluginsSnapshot,
    ExternalToolEntry, PluginExecuteResponse,
};

pub(crate) fn list_plugins(core: &BackendCore) -> BackendResult<Vec<PluginMeta>> {
    let _ = require_auth(core)?;
    Ok(core.plugins.list())
}

pub(crate) async fn execute_plugin(
    core: &BackendCore,
    shell_id: &str,
    plugin_id: &str,
    params: Value,
) -> BackendResult<PluginExecuteResponse> {
    let meta = core
        .plugins
        .get(plugin_id)
        .ok_or_else(|| BackendError::NotFound(format!("plugin not found: {plugin_id}")))?
        .meta();
    let actor = if meta.access_mode == AccessMode::Mutating {
        require_write(core)?
    } else {
        require_auth(core)?
    };
    let session = core.session(shell_id)?;
    match core
        .plugins
        .invoke(session, plugin_id, params, &core.tasks)
        .await
    {
        Ok(result) => {
            core.audit(
                &actor.username,
                Some(shell_id),
                "plugin.invoke",
                None,
                "ok",
                Some(plugin_id),
            );
            core.emit(BackendEvent::ShellsChanged {
                shell_id: Some(shell_id.to_string()),
                action: format!("plugin:{plugin_id}"),
            });
            if let Some(task_id) = result.get("task_id").and_then(Value::as_str) {
                if let Some(status) = core.tasks.status(task_id) {
                    core.emit(BackendEvent::TaskUpdated(status));
                }
            }
            Ok(PluginExecuteResponse {
                plugin: plugin_id.to_string(),
                result,
            })
        }
        Err(e) => {
            core.audit(
                &actor.username,
                Some(shell_id),
                "plugin.invoke",
                None,
                "error",
                Some(&e.to_string()),
            );
            Err(BackendError::from(e))
        }
    }
}

pub(crate) fn list_tasks(core: &BackendCore) -> BackendResult<Vec<TaskStatus>> {
    let _ = require_auth(core)?;
    Ok(core.tasks.list())
}

pub(crate) fn get_task_status(core: &BackendCore, task_id: &str) -> BackendResult<TaskStatus> {
    let _ = require_auth(core)?;
    core.tasks
        .status(task_id)
        .ok_or_else(|| BackendError::NotFound(format!("task not found: {task_id}")))
}

pub(crate) fn get_task_page(
    core: &BackendCore,
    task_id: &str,
    page: usize,
) -> BackendResult<TaskPage> {
    let _ = require_auth(core)?;
    Ok(core.tasks.page(task_id, page)?)
}

pub(crate) fn cancel_task(core: &BackendCore, task_id: &str) -> BackendResult<()> {
    let actor = require_write(core)?;
    let ok = core.tasks.cancel(task_id);
    core.audit(
        &actor.username,
        None,
        "task.cancel",
        None,
        if ok { "ok" } else { "not_found" },
        Some(task_id),
    );
    if !ok {
        return Err(BackendError::NotFound(format!("task not found: {task_id}")));
    }
    if let Some(status) = core.tasks.status(task_id) {
        core.emit(BackendEvent::TaskUpdated(status));
    }
    Ok(())
}

pub(crate) fn evict_tasks(core: &BackendCore) -> BackendResult<usize> {
    let actor = require_write(core)?;
    let count = core.tasks.evict_expired();
    core.audit(&actor.username, None, "task.evict", None, "ok", None);
    Ok(count)
}

/// Snapshot of the external plugin host: loaded plugins, load errors and contributed tools.
pub(crate) fn external_snapshot(core: &BackendCore) -> BackendResult<ExternalPluginsSnapshot> {
    let _ = require_auth(core)?;
    Ok(build_external_snapshot(core))
}

fn build_external_snapshot(core: &BackendCore) -> ExternalPluginsSnapshot {
    let host = &core.plugin_host;
    let (plugins, _errors) = host.list_plugins();
    let snapshot = host.snapshot();
    let plugins = plugins
        .into_iter()
        .map(|p| ExternalPluginEntry {
            id: p.id,
            name: p.name,
            version: p.version,
            api_version: p.api_version,
            kind: p.kind,
            families: p.families,
            source_dir: p.source_dir,
            enabled: p.enabled,
            status: p.status,
            error: p.error,
            tool_count: p.tool_count,
            generation: p.generation,
        })
        .collect();
    let tools = host
        .all_tools()
        .into_iter()
        .map(|(plugin, t)| ExternalToolEntry {
            id: t.id,
            name: t.name,
            category: t.category,
            description: t.description,
            families: if t.families.is_empty() {
                plugin.families.clone()
            } else {
                t.families.clone()
            },
            access_mode: match t.access_mode {
                AccessMode::ReadOnly => "read_only".to_string(),
                AccessMode::Mutating => "mutating".to_string(),
            },
            schema: t.schema,
            order: t.order,
            plugin_id: plugin.id.clone(),
        })
        .collect();
    ExternalPluginsSnapshot {
        dir: host.dir().display().to_string(),
        generation: snapshot.generation,
        plugins,
        tools,
    }
}

/// Force a rescan of the plugins directory (hot reload).
pub(crate) fn external_reload(core: &BackendCore) -> BackendResult<ExternalPluginsSnapshot> {
    let actor = require_auth(core)?;
    core.plugin_host.refresh();
    core.audit(
        &actor.username,
        None,
        "plugin.external.reload",
        None,
        "ok",
        None,
    );
    Ok(build_external_snapshot(core))
}

/// Enable or disable one external plugin (persisted).
pub(crate) fn external_set_enabled(
    core: &BackendCore,
    plugin_id: &str,
    enabled: bool,
) -> BackendResult<ExternalPluginsSnapshot> {
    let actor = require_write(core)?;
    core.plugin_host
        .set_enabled(plugin_id, enabled)
        .map_err(BackendError::from)?;
    core.audit(
        &actor.username,
        None,
        "plugin.external.toggle",
        None,
        "ok",
        Some(&format!("{plugin_id}={enabled}")),
    );
    Ok(build_external_snapshot(core))
}

/// Invoke an external tool through its plugin backend (sidecar / native).
pub(crate) fn external_invoke(
    core: &BackendCore,
    tool_id: &str,
    args: Value,
    context: Value,
) -> BackendResult<Value> {
    let (_, tool) = core
        .plugin_host
        .find_tool(tool_id)
        .ok_or_else(|| BackendError::NotFound(format!("external tool not found: {tool_id}")))?;
    let actor = if tool.access_mode == AccessMode::Mutating {
        require_write(core)?
    } else {
        require_auth(core)?
    };
    let res = core
        .plugin_host
        .invoke_tool(tool_id, args, context)
        .map_err(BackendError::from);
    core.audit(
        &actor.username,
        None,
        "plugin.external.invoke",
        None,
        if res.is_ok() { "ok" } else { "error" },
        Some(tool_id),
    );
    res
}

/// Open the external plugins directory in the OS file manager.
pub(crate) fn external_open_dir(core: &BackendCore) -> BackendResult<String> {
    let _ = require_auth(core)?;
    let dir = core.plugin_host.dir().to_path_buf();
    std::fs::create_dir_all(&dir).map_err(|e| {
        BackendError::Internal(format!(
            "failed to create plugins dir {}: {e}",
            dir.display()
        ))
    })?;
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&dir)
            .spawn()
            .map_err(|e| BackendError::Internal(format!("failed to open plugins dir: {e}")))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&dir)
            .spawn()
            .map_err(|e| BackendError::Internal(format!("failed to open plugins dir: {e}")))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&dir)
            .spawn()
            .map_err(|e| BackendError::Internal(format!("failed to open plugins dir: {e}")))?;
    }
    Ok(dir.display().to_string())
}
