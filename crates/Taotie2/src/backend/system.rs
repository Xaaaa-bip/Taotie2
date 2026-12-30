//! System health, SQLite settings, audit logs, and read-only MCP metadata catalog (no HTTP/WS port).

use std::collections::BTreeMap;

use serde_json::{json, Value};

use ws_plugin::TaskState;

use crate::backend::auth::{require_auth, require_write};
use crate::backend::bridge::BackendCore;
use crate::backend::types::{
    AuditEntry, BackendError, BackendResult, HealthResponse, McpMetadataSnapshot, McpToolInfo,
    SchemaStatus,
};

pub(crate) fn health(core: &BackendCore) -> BackendResult<HealthResponse> {
    let (schema_version, shells_count) = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        let ver = st.schema_version()?;
        let shells = st.list_shells(&core.vault)?.len();
        (ver, shells)
    };
    let running_tasks = core
        .tasks
        .list()
        .into_iter()
        .filter(|t| matches!(t.state, TaskState::Queued | TaskState::Running))
        .count();

    Ok(HealthResponse {
        status: "ok".to_string(),
        version: core.version.to_string(),
        uptime_secs: core.started.elapsed().as_secs(),
        shells_count,
        active_sessions: core.sessions.len(),
        running_tasks,
        active_tunnels: core.tunnels.active_count(),
        schema: SchemaStatus {
            version: schema_version,
            db_path: core.db_path.display().to_string(),
            ready: schema_version >= 1,
        },
    })
}

pub(crate) fn get_setting(core: &BackendCore, key: &str) -> BackendResult<Option<String>> {
    // Allow reading purely visual theme preference before login; all other settings require auth.
    if !key.starts_with("ui.") {
        let _ = require_auth(core)?;
    }
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    Ok(st.get_setting(key)?)
}

pub(crate) fn set_setting(core: &BackendCore, key: &str, value: &str) -> BackendResult<()> {
    let actor = require_write(core)?;
    if key.trim().is_empty() {
        return Err(BackendError::Validation(
            "setting key cannot be empty".into(),
        ));
    }
    {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        st.set_setting(key.trim(), value)?;
    }
    core.audit(
        &actor.username,
        None,
        "setting.set",
        None,
        "ok",
        Some(key.trim()),
    );
    Ok(())
}

pub(crate) fn get_settings_many(
    core: &BackendCore,
    keys: Vec<String>,
) -> BackendResult<BTreeMap<String, String>> {
    let _ = require_auth(core)?;
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    let mut map = BTreeMap::new();
    for k in keys {
        if let Some(v) = st.get_setting(&k)? {
            map.insert(k, v);
        }
    }
    Ok(map)
}

pub(crate) fn list_audit(core: &BackendCore, limit: usize) -> BackendResult<Vec<AuditEntry>> {
    let _ = require_auth(core)?;
    let clamped = limit.clamp(1, 1000);
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    Ok(st.list_audit(clamped)?)
}

pub(crate) fn list_audit_for_shell(
    core: &BackendCore,
    shell_id: &str,
    limit: usize,
) -> BackendResult<Vec<AuditEntry>> {
    let _ = require_auth(core)?;
    let clamped = limit.clamp(1, 1000);
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    let rows = st.list_audit(1000)?;
    Ok(rows
        .into_iter()
        .filter(|e| e.shell_id.as_deref() == Some(shell_id))
        .take(clamped)
        .collect())
}

fn core_mcp_tools() -> Vec<McpToolInfo> {
    let shell_id_schema = json!({
        "type": "object",
        "properties": { "shell_id": { "type": "string" } },
        "required": ["shell_id"]
    });
    let defs: &[(&str, &str, &str, &str, Value)] = &[
        (
            "health",
            "system",
            "read_only",
            "查询服务运行状态、版本与数据库信息",
            json!({ "type": "object", "properties": {}, "required": [] }),
        ),
        (
            "shell.list",
            "shells",
            "read_only",
            "列出已配置的目标配置（敏感字段已脱敏）",
            json!({ "type": "object", "properties": {}, "required": [] }),
        ),
        (
            "shell.get",
            "shells",
            "read_only",
            "获取单个目标的详细配置（敏感字段已脱敏）",
            shell_id_schema.clone(),
        ),
        (
            "shell.test",
            "shells",
            "read_only",
            "测试目标连通性并初始化运行会话",
            shell_id_schema.clone(),
        ),
        (
            "shell.info",
            "shells",
            "read_only",
            "获取目标主机操作系统、用户与架构信息",
            shell_id_schema.clone(),
        ),
        (
            "shell.netstat",
            "shells",
            "read_only",
            "查询目标主机网络连接与监听端口列表",
            shell_id_schema,
        ),
        (
            "shell.cmd",
            "shells",
            "mutating",
            "在目标主机上执行单条系统命令",
            json!({
                "type": "object",
                "properties": { "shell_id": { "type": "string" }, "command": { "type": "string" } },
                "required": ["shell_id", "command"]
            }),
        ),
        (
            "shell.files.list",
            "files",
            "read_only",
            "列出目标主机指定目录下的文件与子目录",
            json!({
                "type": "object",
                "properties": { "shell_id": { "type": "string" }, "path": { "type": "string" } },
                "required": ["shell_id", "path"]
            }),
        ),
        (
            "shell.files.read",
            "files",
            "read_only",
            "读取目标主机文件内容（Base64 编码）",
            json!({
                "type": "object",
                "properties": { "shell_id": { "type": "string" }, "path": { "type": "string" } },
                "required": ["shell_id", "path"]
            }),
        ),
        (
            "shell.files.write",
            "files",
            "mutating",
            "向目标主机指定路径写入文件内容",
            json!({
                "type": "object",
                "properties": { "shell_id": { "type": "string" }, "path": { "type": "string" }, "data_b64": { "type": "string" } },
                "required": ["shell_id", "path", "data_b64"]
            }),
        ),
        (
            "plugin.list",
            "plugins",
            "read_only",
            "列出已注册的内置扩展插件与参数结构",
            json!({ "type": "object", "properties": {}, "required": [] }),
        ),
        (
            "plugin.invoke",
            "plugins",
            "mutating",
            "在指定目标上调用扩展插件",
            json!({
                "type": "object",
                "properties": { "shell_id": { "type": "string" }, "plugin": { "type": "string" }, "params": { "type": "object" } },
                "required": ["shell_id", "plugin"]
            }),
        ),
        (
            "task.list",
            "tasks",
            "read_only",
            "查询后台异步任务列表与进度状态",
            json!({ "type": "object", "properties": {}, "required": [] }),
        ),
        (
            "webshell.generate",
            "generator",
            "read_only",
            "基于模板与处理器生成载荷文件",
            json!({
                "type": "object",
                "properties": { "template": { "type": "string" }, "vars": { "type": "object" }, "processor": { "type": "string" } },
                "required": ["template"]
            }),
        ),
        (
            "c2profile.list",
            "profiles",
            "read_only",
            "列出已保存的流量配置文件名称",
            json!({ "type": "object", "properties": {}, "required": [] }),
        ),
    ];

    defs.iter()
        .map(|(name, cat, mode, desc, schema)| McpToolInfo {
            name: (*name).to_string(),
            source: "core".to_string(),
            category: (*cat).to_string(),
            access_mode: (*mode).to_string(),
            long_running: false,
            description: (*desc).to_string(),
            input_schema: schema.clone(),
        })
        .collect()
}

pub(crate) fn mcp_metadata(core: &BackendCore) -> BackendResult<McpMetadataSnapshot> {
    let _ = require_auth(core)?;
    let read_only = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        st.get_setting("mcp.read_only")?.as_deref() != Some("false")
    };

    let mut tools = core_mcp_tools();
    for plugin in core.plugins.list() {
        let mode = match plugin.access_mode {
            ws_plugin::AccessMode::ReadOnly => "read_only",
            ws_plugin::AccessMode::Mutating => "mutating",
        };
        if plugin.mcp_tools.is_empty() {
            tools.push(McpToolInfo {
                name: format!("plugin.{}", plugin.id),
                source: plugin.id.clone(),
                category: plugin.category.clone(),
                access_mode: mode.to_string(),
                long_running: false,
                description: plugin.description.clone(),
                input_schema: plugin.schema.clone(),
            });
        } else {
            for t in plugin.mcp_tools {
                let tool_name = if t.name == plugin.id {
                    plugin.id.clone()
                } else {
                    format!("{}:{}", plugin.id, t.name)
                };
                tools.push(McpToolInfo {
                    name: tool_name,
                    source: plugin.id.clone(),
                    category: plugin.category.clone(),
                    access_mode: mode.to_string(),
                    long_running: t.long_running,
                    description: t.description,
                    input_schema: plugin.schema.clone(),
                });
            }
        }
    }

    let db_str = core.db_path.display().to_string();
    let info = crate::backend::mcp::runtime_info(core)?;
    let config_example_yaml =
        crate::backend::mcp::yaml_config(&db_str, &info.bind, info.port, &info.token, read_only);
    let config_example_json =
        crate::backend::mcp::client_config_json(&info.bind, info.port, &info.token);
    let stdio_config_json = crate::backend::mcp::stdio_config_json(
        &db_str,
        &info.bind,
        info.port,
        &info.token,
        read_only,
    );
    let cli_command =
        crate::backend::mcp::cli_command(&db_str, &info.bind, info.port, &info.token, read_only);

    Ok(McpMetadataSnapshot {
        read_only,
        protocol_version: "2025-03-26".to_string(),
        desktop_port_disabled_note:
            "桌面端内置 MCP 服务，可在本页直接启动/停止并一键生成客户端配置；也可继续使用 Taotie2 cli mcp 独立运行。"
                .to_string(),
        running: info.running,
        bind_host: info.bind,
        bind_port: info.port,
        token: info.token,
        endpoint_url: info.endpoint_url,
        config_path: info.config_path,
        cli_command,
        config_example_yaml,
        config_example_json,
        stdio_config_json,
        disabled_tools: info.disabled_tools,
        claude_config_path: info.claude_config_path,
        codex_config_path: info.codex_config_path,
        last_error: info.last_error,
        tools,
    })
}
