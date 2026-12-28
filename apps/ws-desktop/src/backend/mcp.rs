//! Embedded MCP server control for the desktop client.
//!
//! The desktop app can start/stop a local `ws-mcp` Streamable HTTP + legacy SSE server
//! from the UI, persist its bind/port/token/read-only settings, and generate a ready-to-use
//! MCP client configuration with one click.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::task::JoinHandle;
use ws_core::crypto::SecretBox;
use ws_mcp::{McpConfig, McpContext};
use ws_server::{build_state, ServerConfig};
use ws_storage::Storage;

use crate::backend::auth::require_write;
use crate::backend::bridge::BackendCore;
use crate::backend::types::{
    BackendError, BackendResult, McpClientConfigResult, McpMetadataSnapshot,
};

pub(crate) const SETTING_ENABLED: &str = "mcp.enabled";
pub(crate) const SETTING_BIND: &str = "mcp.bind";
pub(crate) const SETTING_PORT: &str = "mcp.port";
pub(crate) const SETTING_TOKEN: &str = "mcp.token";
pub(crate) const SETTING_READ_ONLY: &str = "mcp.read_only";
pub(crate) const SETTING_DISABLED_TOOLS: &str = "mcp.disabled_tools";
pub(crate) const DEFAULT_BIND: &str = "127.0.0.1";
pub(crate) const DEFAULT_PORT: u16 = 9123;

pub(crate) struct RunningMcp {
    bind: String,
    port: u16,
    token: String,
    ctx: Arc<McpContext>,
    task: JoinHandle<()>,
}

#[derive(Default)]
pub(crate) struct McpState {
    running: Option<RunningMcp>,
    last_error: Option<String>,
}

pub(crate) struct McpRuntimeInfo {
    pub(crate) running: bool,
    pub(crate) bind: String,
    pub(crate) port: u16,
    pub(crate) token: String,
    pub(crate) endpoint_url: String,
    pub(crate) config_path: String,
    pub(crate) disabled_tools: Vec<String>,
    pub(crate) claude_config_path: String,
    pub(crate) codex_config_path: String,
    pub(crate) last_error: Option<String>,
}

fn lock_state(core: &BackendCore) -> std::sync::MutexGuard<'_, McpState> {
    core.mcp.lock().unwrap_or_else(|e| e.into_inner())
}

fn storage_get(core: &BackendCore, key: &str) -> BackendResult<Option<String>> {
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    Ok(st.get_setting(key)?)
}

fn storage_set_many(core: &BackendCore, pairs: &[(&str, &str)]) -> BackendResult<()> {
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    for (k, v) in pairs {
        st.set_setting(k, v)?;
    }
    Ok(())
}

fn new_token() -> String {
    format!(
        "gm_{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn ensure_token(core: &BackendCore) -> BackendResult<String> {
    if let Some(t) = storage_get(core, SETTING_TOKEN)? {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return Ok(t);
        }
    }
    let token = new_token();
    storage_set_many(core, &[(SETTING_TOKEN, &token)])?;
    Ok(token)
}

pub(crate) fn read_only_setting(core: &BackendCore) -> BackendResult<bool> {
    Ok(storage_get(core, SETTING_READ_ONLY)?.as_deref() != Some("false"))
}

fn saved_bind_port(core: &BackendCore) -> BackendResult<(String, u16)> {
    let bind = storage_get(core, SETTING_BIND)?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_BIND.to_string());
    let port = storage_get(core, SETTING_PORT)?
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(DEFAULT_PORT);
    Ok((bind, port))
}

fn normalize_bind(raw: &str) -> BackendResult<String> {
    let bind = raw.trim();
    if bind.is_empty() {
        return Err(BackendError::Validation("监听地址不能为空".into()));
    }
    if bind.chars().any(char::is_whitespace) {
        return Err(BackendError::Validation("监听地址不能包含空白字符".into()));
    }
    Ok(bind.to_string())
}

fn validate_port(port: u16) -> BackendResult<()> {
    if port == 0 {
        return Err(BackendError::Validation("监听端口需在 1-65535 之间".into()));
    }
    Ok(())
}

fn config_path(core: &BackendCore) -> PathBuf {
    if core.data_dir == Path::new(":memory:") {
        std::env::temp_dir().join("ws-next-mcp-config.json")
    } else {
        core.data_dir.join("mcp-config.json")
    }
}

fn home_dir() -> BackendResult<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| BackendError::Validation("无法确定用户主目录".into()))
}

fn claude_config_path() -> BackendResult<PathBuf> {
    Ok(home_dir()?.join(".claude.json"))
}

fn codex_config_path() -> BackendResult<PathBuf> {
    Ok(home_dir()?.join(".codex").join("config.toml"))
}

pub(crate) fn disabled_tools_setting(core: &BackendCore) -> BackendResult<Vec<String>> {
    let raw = storage_get(core, SETTING_DISABLED_TOOLS)?;
    let mut list: Vec<String> = raw
        .and_then(|s| serde_json::from_str::<Vec<String>>(s.trim()).ok())
        .unwrap_or_default();
    list.retain(|s| !s.trim().is_empty());
    list.sort();
    list.dedup();
    Ok(list)
}

fn save_disabled_tools(core: &BackendCore, list: &[String]) -> BackendResult<()> {
    let json = serde_json::to_string(list).unwrap_or_else(|_| "[]".to_string());
    storage_set_many(core, &[(SETTING_DISABLED_TOOLS, &json)])
}

const CLAUDE_NAME: &str = "genshin-impact";

pub(crate) fn claude_entry_json(url: &str, token: &str) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "type": "http",
        "url": url,
        "headers": {
            "Authorization": format!("Bearer {token}")
        }
    }))
    .unwrap_or_default()
}

pub(crate) fn merge_claude_config_json(
    existing: Option<&str>,
    url: &str,
    token: &str,
) -> BackendResult<String> {
    let mut root: serde_json::Value = match existing {
        Some(text) if !text.trim().is_empty() => serde_json::from_str(text).map_err(|e| {
            BackendError::Validation(format!("~/.claude.json 不是有效 JSON，未修改: {e}"))
        })?,
        _ => serde_json::json!({}),
    };
    let obj = root
        .as_object_mut()
        .ok_or_else(|| BackendError::Validation("~/.claude.json 根节点必须是对象".into()))?;
    let servers = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let map = servers.as_object_mut().ok_or_else(|| {
        BackendError::Validation("~/.claude.json 的 mcpServers 必须是对象".into())
    })?;
    map.insert(
        CLAUDE_NAME.to_string(),
        serde_json::json!({
            "type": "http",
            "url": url,
            "headers": {
                "Authorization": format!("Bearer {token}")
            }
        }),
    );
    let mut text = serde_json::to_string_pretty(&root)
        .map_err(|e| BackendError::Internal(format!("序列化 Claude 配置失败: {e}")))?;
    text.push('\n');
    Ok(text)
}

fn toml_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub(crate) fn codex_entry_toml(url: &str, token: &str) -> String {
    format!(
        "[mcp_servers.{CLAUDE_NAME}]\nurl = \"{}\"\n\n[mcp_servers.{CLAUDE_NAME}.http_headers]\nAuthorization = \"Bearer {}\"\n",
        toml_escape(url),
        toml_escape(token)
    )
}

/// Upsert the `genshin-impact` MCP server tables in a Codex `config.toml` text while
/// preserving unrelated tables and comments verbatim.
pub(crate) fn upsert_codex_config_toml(existing: &str, url: &str, token: &str) -> String {
    let base = format!("mcp_servers.{CLAUDE_NAME}");
    let base_dot = format!("{base}.");
    let mut kept: Vec<String> = Vec::new();
    let mut skipping = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let header = trimmed[1..trimmed.len() - 1].trim();
            skipping = header == base || header.starts_with(&base_dot);
        }
        if !skipping {
            kept.push(line.to_string());
        }
    }
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push('\n');
        out.push('\n');
    }
    out.push_str(&codex_entry_toml(url, token));
    out
}

// Keep alias used in generated docs/tests.
const _: &str = CLAUDE_NAME;

pub(crate) fn runtime_info(core: &BackendCore) -> BackendResult<McpRuntimeInfo> {
    let token = ensure_token(core)?;
    let (running, last_error) = {
        let st = lock_state(core);
        let running = st
            .running
            .as_ref()
            .map(|r| (r.bind.clone(), r.port, r.token.clone()));
        (running, st.last_error.clone())
    };
    let (bind, port, token) = match running {
        Some((bind, port, token)) => (bind, port, token),
        None => {
            let (bind, port) = saved_bind_port(core)?;
            (bind, port, token)
        }
    };
    Ok(McpRuntimeInfo {
        running: lock_state(core).running.is_some(),
        bind: bind.clone(),
        port,
        endpoint_url: format!("http://{bind}:{port}/mcp"),
        token,
        config_path: config_path(core).display().to_string(),
        disabled_tools: disabled_tools_setting(core)?,
        claude_config_path: claude_config_path()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        codex_config_path: codex_config_path()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        last_error,
    })
}

pub(crate) fn client_config_json(bind: &str, port: u16, token: &str) -> String {
    let host = if bind.trim().is_empty() {
        DEFAULT_BIND
    } else {
        bind.trim()
    };
    serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "genshin-impact": {
                "type": "streamable-http",
                "url": format!("http://{host}:{port}/mcp"),
                "headers": {
                    "Authorization": format!("Bearer {token}")
                }
            }
        }
    }))
    .unwrap_or_default()
}

pub(crate) fn stdio_config_json(
    db_path: &str,
    bind: &str,
    port: u16,
    token: &str,
    read_only: bool,
) -> String {
    let host = if bind.trim().is_empty() {
        DEFAULT_BIND
    } else {
        bind.trim()
    };
    let mut args = vec![
        "mcp".to_string(),
        "--db".to_string(),
        db_path.to_string(),
        "--bind".to_string(),
        host.to_string(),
        "--port".to_string(),
        port.to_string(),
        "--token".to_string(),
        token.to_string(),
    ];
    if read_only {
        args.push("--read-only".to_string());
    }
    serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "genshin-impact-stdio": {
                "command": "ws-cli",
                "args": args
            }
        }
    }))
    .unwrap_or_default()
}

pub(crate) fn cli_command(
    db_path: &str,
    bind: &str,
    port: u16,
    token: &str,
    read_only: bool,
) -> String {
    let host = if bind.trim().is_empty() {
        DEFAULT_BIND
    } else {
        bind.trim()
    };
    let ro = if read_only { " --read-only" } else { "" };
    format!("ws-cli mcp --db \"{db_path}\" --bind {host} --port {port} --token \"{token}\"{ro}")
}

pub(crate) fn yaml_config(
    db_path: &str,
    bind: &str,
    port: u16,
    token: &str,
    read_only: bool,
) -> String {
    let host = if bind.trim().is_empty() {
        DEFAULT_BIND
    } else {
        bind.trim()
    };
    format!(
        "storage:\n  db: \"{db_path}\"\nmcp:\n  enabled: true\n  bind: \"{host}\"\n  port: {port}\n  token: \"{token}\"\n  read_only: {read_only}\n  page_size: 12000\n"
    )
}

async fn start_server(
    core: &BackendCore,
    bind: &str,
    port: u16,
    read_only: bool,
    token: &str,
) -> BackendResult<()> {
    let listener = ws_mcp::bind_listener(bind, port)
        .await
        .map_err(|e| BackendError::Network(format!("MCP 服务监听 {bind}:{port} 失败: {e}")))?;
    let storage = if core.db_path == Path::new(":memory:") {
        Storage::open_in_memory()?
    } else {
        Storage::open(&core.db_path)?
    };
    let vault = SecretBox::from_machine_code(&core.machine_code)?;
    let cfg = ServerConfig {
        require_auth: false,
        api_token: None,
        ..Default::default()
    };
    let state = build_state(storage, vault, &cfg);
    let mcp_cfg = McpConfig {
        bind: bind.to_string(),
        port,
        token: Some(token.to_string()),
        read_only,
        ..Default::default()
    };
    let ctx = McpContext::new(state, mcp_cfg);
    ctx.set_external_host(core.plugin_host.clone());
    ctx.set_disabled_tools(disabled_tools_setting(core)?);
    let task_ctx = ctx.clone();
    let task = tokio::spawn(async move {
        if let Err(e) = ws_mcp::serve_on(task_ctx, listener).await {
            eprintln!("embedded MCP server stopped with error: {e}");
        }
    });
    {
        let mut st = lock_state(core);
        st.running = Some(RunningMcp {
            bind: bind.to_string(),
            port,
            token: token.to_string(),
            ctx,
            task,
        });
        st.last_error = None;
    }
    Ok(())
}

async fn stop_running(core: &BackendCore) -> bool {
    let running = {
        let mut st = lock_state(core);
        st.running.take()
    };
    if let Some(running) = running {
        running.task.abort();
        let _ = running.task.await;
        true
    } else {
        false
    }
}

pub(crate) async fn start(
    core: &BackendCore,
    bind: &str,
    port: u16,
    read_only: bool,
) -> BackendResult<()> {
    let actor = require_write(core)?;
    let bind = normalize_bind(bind)?;
    validate_port(port)?;
    let token = ensure_token(core)?;
    stop_running(core).await;
    if let Err(e) = start_server(core, &bind, port, read_only, &token).await {
        if let Ok(mut st) = core.mcp.lock() {
            st.last_error = Some(e.to_string());
        }
        return Err(e);
    }
    let port_s = port.to_string();
    let ro_s = if read_only { "true" } else { "false" };
    storage_set_many(
        core,
        &[
            (SETTING_ENABLED, "true"),
            (SETTING_BIND, &bind),
            (SETTING_PORT, &port_s),
            (SETTING_READ_ONLY, ro_s),
        ],
    )?;
    core.audit(
        &actor.username,
        None,
        "mcp.start",
        None,
        "ok",
        Some(&format!("{bind}:{port}")),
    );
    Ok(())
}

pub(crate) async fn stop(core: &BackendCore) -> BackendResult<()> {
    let actor = require_write(core)?;
    let was_running = stop_running(core).await;
    storage_set_many(core, &[(SETTING_ENABLED, "false")])?;
    core.audit(
        &actor.username,
        None,
        "mcp.stop",
        None,
        if was_running { "ok" } else { "not_running" },
        None,
    );
    Ok(())
}

pub(crate) async fn set_read_only(core: &BackendCore, read_only: bool) -> BackendResult<()> {
    let actor = require_write(core)?;
    let ro_s = if read_only { "true" } else { "false" };
    storage_set_many(core, &[(SETTING_READ_ONLY, ro_s)])?;
    let running = {
        let st = lock_state(core);
        st.running
            .as_ref()
            .map(|r| (r.bind.clone(), r.port, r.token.clone()))
    };
    if let Some((bind, port, token)) = running {
        stop_running(core).await;
        if let Err(e) = start_server(core, &bind, port, read_only, &token).await {
            if let Ok(mut st) = core.mcp.lock() {
                st.last_error = Some(e.to_string());
            }
            return Err(e);
        }
        core.audit(
            &actor.username,
            None,
            "mcp.restart",
            None,
            "ok",
            Some(&format!("{bind}:{port}")),
        );
    } else {
        core.audit(&actor.username, None, "mcp.policy", None, "ok", Some(ro_s));
    }
    Ok(())
}

pub(crate) async fn regenerate_token(core: &BackendCore) -> BackendResult<()> {
    let actor = require_write(core)?;
    let token = new_token();
    storage_set_many(core, &[(SETTING_TOKEN, &token)])?;
    let running = {
        let st = lock_state(core);
        st.running.as_ref().map(|r| (r.bind.clone(), r.port))
    };
    if let Some((bind, port)) = running {
        let read_only = read_only_setting(core)?;
        stop_running(core).await;
        if let Err(e) = start_server(core, &bind, port, read_only, &token).await {
            if let Ok(mut st) = core.mcp.lock() {
                st.last_error = Some(e.to_string());
            }
            return Err(e);
        }
        core.audit(
            &actor.username,
            None,
            "mcp.restart",
            None,
            "ok",
            Some(&format!("{bind}:{port}")),
        );
    } else {
        core.audit(&actor.username, None, "mcp.token", None, "ok", None);
    }
    Ok(())
}

fn prepare_config_params(
    core: &BackendCore,
    bind: &str,
    port: u16,
    read_only: bool,
) -> BackendResult<McpMetadataSnapshot> {
    let bind = normalize_bind(bind)?;
    validate_port(port)?;
    let token = ensure_token(core)?;
    if let Some((rb, rp, rt)) = {
        let st = lock_state(core);
        st.running
            .as_ref()
            .map(|r| (r.bind.clone(), r.port, r.token.clone()))
    } {
        if rb != bind || rp != port || rt != token {
            return Err(BackendError::Validation(
                "MCP 服务运行中：请先停止服务再修改监听地址、端口或令牌".into(),
            ));
        }
    }
    let port_s = port.to_string();
    let ro_s = if read_only { "true" } else { "false" };
    storage_set_many(
        core,
        &[
            (SETTING_BIND, &bind),
            (SETTING_PORT, &port_s),
            (SETTING_READ_ONLY, ro_s),
        ],
    )?;
    crate::backend::system::mcp_metadata(core)
}

pub(crate) fn generate_config(
    core: &BackendCore,
    bind: &str,
    port: u16,
    read_only: bool,
) -> BackendResult<McpMetadataSnapshot> {
    let actor = require_write(core)?;
    let snapshot = prepare_config_params(core, bind, port, read_only)?;
    let path = config_path(core);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    std::fs::write(&path, format!("{}\n", snapshot.config_example_json))
        .map_err(|e| BackendError::Storage(format!("写入 MCP 配置失败 {}: {e}", path.display())))?;
    core.audit(
        &actor.username,
        None,
        "mcp.generate_config",
        None,
        "ok",
        Some(&path.display().to_string()),
    );
    Ok(snapshot)
}

fn write_client_config_file(path: &Path, content: &str) -> BackendResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                BackendError::Storage(format!("创建目录失败 {}: {e}", parent.display()))
            })?;
        }
    }
    std::fs::write(path, content)
        .map_err(|e| BackendError::Storage(format!("写入配置失败 {}: {e}", path.display())))
}

pub(crate) fn generate_claude_config(
    core: &BackendCore,
    bind: &str,
    port: u16,
    read_only: bool,
) -> BackendResult<McpClientConfigResult> {
    let actor = require_write(core)?;
    let snapshot = prepare_config_params(core, bind, port, read_only)?;
    let path = claude_config_path()?;
    let existing = if path.exists() {
        Some(
            std::fs::read_to_string(&path)
                .map_err(|e| BackendError::Storage(format!("读取 {} 失败: {e}", path.display())))?,
        )
    } else {
        None
    };
    let merged =
        merge_claude_config_json(existing.as_deref(), &snapshot.endpoint_url, &snapshot.token)?;
    write_client_config_file(&path, &merged)?;
    core.audit(
        &actor.username,
        None,
        "mcp.generate_client_config",
        None,
        "ok",
        Some(&format!("claude:{}", path.display())),
    );
    Ok(McpClientConfigResult {
        target: "claude".to_string(),
        path: path.display().to_string(),
        content: claude_entry_json(&snapshot.endpoint_url, &snapshot.token),
    })
}

pub(crate) fn generate_codex_config(
    core: &BackendCore,
    bind: &str,
    port: u16,
    read_only: bool,
) -> BackendResult<McpClientConfigResult> {
    let actor = require_write(core)?;
    let snapshot = prepare_config_params(core, bind, port, read_only)?;
    let path = codex_config_path()?;
    let existing = if path.exists() {
        std::fs::read_to_string(&path)
            .map_err(|e| BackendError::Storage(format!("读取 {} 失败: {e}", path.display())))?
    } else {
        String::new()
    };
    let merged = upsert_codex_config_toml(&existing, &snapshot.endpoint_url, &snapshot.token);
    write_client_config_file(&path, &merged)?;
    core.audit(
        &actor.username,
        None,
        "mcp.generate_client_config",
        None,
        "ok",
        Some(&format!("codex:{}", path.display())),
    );
    Ok(McpClientConfigResult {
        target: "codex".to_string(),
        path: path.display().to_string(),
        content: codex_entry_toml(&snapshot.endpoint_url, &snapshot.token),
    })
}

pub(crate) fn set_tool_enabled(core: &BackendCore, tool: &str, enabled: bool) -> BackendResult<()> {
    let actor = require_write(core)?;
    let tool = tool.trim();
    if tool.is_empty() {
        return Err(BackendError::Validation("工具名称不能为空".into()));
    }
    let mut list = disabled_tools_setting(core)?;
    if enabled {
        list.retain(|t| t != tool);
    } else if !list.iter().any(|t| t == tool) {
        list.push(tool.to_string());
    }
    list.sort();
    list.dedup();
    save_disabled_tools(core, &list)?;
    if let Some(ctx) = {
        let st = lock_state(core);
        st.running.as_ref().map(|r| r.ctx.clone())
    } {
        ctx.set_disabled_tools(list.iter().cloned());
    }
    core.audit(
        &actor.username,
        None,
        "mcp.tool_policy",
        None,
        "ok",
        Some(&format!("{tool}={enabled}")),
    );
    Ok(())
}

pub(crate) async fn auto_start(core: &BackendCore) {
    let enabled = match storage_get(core, SETTING_ENABLED) {
        Ok(v) => v.as_deref() == Some("true"),
        Err(_) => false,
    };
    if !enabled {
        return;
    }
    let (bind, port) = match saved_bind_port(core) {
        Ok(v) => v,
        Err(_) => (DEFAULT_BIND.to_string(), DEFAULT_PORT),
    };
    let read_only = read_only_setting(core).unwrap_or(true);
    let token = match ensure_token(core) {
        Ok(t) => t,
        Err(e) => {
            lock_state(core).last_error = Some(e.to_string());
            return;
        }
    };
    if let Err(e) = start_server(core, &bind, port, read_only, &token).await {
        lock_state(core).last_error = Some(e.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_merge_preserves_other_servers_and_updates_entry() {
        let existing =
            r#"{"mcpServers":{"other":{"type":"http","url":"http://example/mcp"}},"theme":"dark"}"#;
        let out = merge_claude_config_json(Some(existing), "http://127.0.0.1:9123/mcp", "tok-1")
            .expect("merge");
        let v: serde_json::Value = serde_json::from_str(&out).expect("valid json");
        assert_eq!(v["theme"], "dark");
        assert_eq!(v["mcpServers"]["other"]["url"], "http://example/mcp");
        let entry = &v["mcpServers"]["genshin-impact"];
        assert_eq!(entry["type"], "http");
        assert_eq!(entry["url"], "http://127.0.0.1:9123/mcp");
        assert_eq!(entry["headers"]["Authorization"], "Bearer tok-1");

        // Running again with a new token replaces the entry in place.
        let out2 = merge_claude_config_json(Some(&out), "http://127.0.0.1:9555/mcp", "tok-2")
            .expect("merge2");
        let v2: serde_json::Value = serde_json::from_str(&out2).expect("valid json");
        assert_eq!(
            v2["mcpServers"]["genshin-impact"]["headers"]["Authorization"],
            "Bearer tok-2"
        );
        assert_eq!(v2["mcpServers"]["other"]["url"], "http://example/mcp");

        assert!(merge_claude_config_json(Some("{bad json"), "http://x/mcp", "t").is_err());
    }

    #[test]
    fn codex_upsert_preserves_unrelated_tables_and_replaces_existing() {
        let existing = "[mcp_servers.gsl5]\nurl = \"http://old/mcp\"\n\n[mcp_servers.genshin-impact]\nurl = \"http://stale/mcp\"\n\n[mcp_servers.genshin-impact.http_headers]\nAuthorization = \"Bearer old\"\n\n[ui]\ntheme = \"dark\"\n";
        let out = upsert_codex_config_toml(existing, "http://127.0.0.1:9123/mcp", "tok-new");
        assert!(out.contains("[mcp_servers.gsl5]"));
        assert!(out.contains("http://old/mcp"));
        assert!(out.contains("[ui]"));
        assert!(out.contains("theme = \"dark\""));
        assert!(out.contains("url = \"http://127.0.0.1:9123/mcp\""));
        assert!(out.contains("Authorization = \"Bearer tok-new\""));
        assert!(!out.contains("stale/mcp"));
        assert!(!out.contains("Bearer old"));
        assert_eq!(out.matches("[mcp_servers.genshin-impact]").count(), 1);

        let empty = upsert_codex_config_toml("", "http://127.0.0.1:9123/mcp", "tok");
        assert!(empty.starts_with("[mcp_servers.genshin-impact]\n"));
        assert!(empty.contains("Authorization = \"Bearer tok\""));
    }
}
