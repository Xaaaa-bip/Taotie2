//! Plugin discovery, dynamic execution, and async task manager paging/cancellation.

use serde_json::Value;

use ws_plugin::{AccessMode, PluginMeta, TaskPage, TaskStatus};

use crate::backend::auth::{require_auth, require_write};
use crate::backend::bridge::BackendCore;
use crate::backend::types::{BackendError, BackendEvent, BackendResult, PluginExecuteResponse};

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
