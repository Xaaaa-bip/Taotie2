//! MCP tool catalogue: core shell/file/task/generator tools + plugin tools.

use serde_json::{json, Value};

use ws_core::encoding::{b64_decode, b64_encode};
use ws_plugin::AccessMode;
use ws_server::state::public_profile;
use ws_server::ApiError;
use ws_shell::{Operation, OperationResult};

use crate::McpContext;

fn schema(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

fn arg_str(args: &Value, key: &str) -> Result<String, ApiError> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| ApiError::bad_request(format!("missing string argument: {key}")))
}

fn arg_usize(args: &Value, key: &str, default: usize) -> usize {
    args.get(key)
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(default)
}

fn ensure_writable(ctx: &McpContext) -> Result<(), ApiError> {
    if ctx.config.read_only {
        Err(ApiError::forbidden("server is in read-only mode"))
    } else {
        Ok(())
    }
}

/// Core tool definitions: (name, description, inputSchema, mutating).
pub fn core_tools() -> Vec<(String, String, Value, bool)> {
    let shell_id = json!({ "shell_id": { "type": "string" } });
    vec![
        (
            "health".into(),
            "Server health and uptime".into(),
            schema(json!({}), &[]),
            false,
        ),
        (
            "shell.list".into(),
            "List configured shells (secrets masked)".into(),
            schema(json!({}), &[]),
            false,
        ),
        (
            "shell.get".into(),
            "Get one shell profile (secrets masked)".into(),
            schema(shell_id.clone(), &["shell_id"]),
            false,
        ),
        (
            "shell.test".into(),
            "Test connectivity and initialize a shell session".into(),
            schema(shell_id.clone(), &["shell_id"]),
            false,
        ),
        (
            "shell.info".into(),
            "Fetch basic target environment info".into(),
            schema(shell_id.clone(), &["shell_id"]),
            false,
        ),
        (
            "shell.cmd".into(),
            "Execute a command on the target".into(),
            schema(
                json!({"shell_id":{"type":"string"},"command":{"type":"string"}}),
                &["shell_id", "command"],
            ),
            true,
        ),
        (
            "shell.netstat".into(),
            "List target network connections".into(),
            schema(shell_id.clone(), &["shell_id"]),
            false,
        ),
        (
            "shell.files.list".into(),
            "List remote directory".into(),
            schema(
                json!({"shell_id":{"type":"string"},"path":{"type":"string"}}),
                &["shell_id", "path"],
            ),
            false,
        ),
        (
            "shell.files.read".into(),
            "Read a remote file (base64)".into(),
            schema(
                json!({"shell_id":{"type":"string"},"path":{"type":"string"}}),
                &["shell_id", "path"],
            ),
            false,
        ),
        (
            "shell.files.write".into(),
            "Write a remote file (base64)".into(),
            schema(
                json!({"shell_id":{"type":"string"},"path":{"type":"string"},"data_b64":{"type":"string"}}),
                &["shell_id", "path", "data_b64"],
            ),
            true,
        ),
        (
            "shell.files.mkdir".into(),
            "Create a remote directory".into(),
            schema(
                json!({"shell_id":{"type":"string"},"path":{"type":"string"}}),
                &["shell_id", "path"],
            ),
            true,
        ),
        (
            "shell.files.delete".into(),
            "Delete a remote file".into(),
            schema(
                json!({"shell_id":{"type":"string"},"path":{"type":"string"}}),
                &["shell_id", "path"],
            ),
            true,
        ),
        (
            "plugin.list".into(),
            "List registered plugins".into(),
            schema(json!({}), &[]),
            false,
        ),
        (
            "plugin.invoke".into(),
            "Invoke a plugin by id".into(),
            schema(
                json!({"shell_id":{"type":"string"},"plugin":{"type":"string"},"params":{"type":"object"}}),
                &["shell_id", "plugin"],
            ),
            true,
        ),
        (
            "task.list".into(),
            "List async tasks".into(),
            schema(json!({}), &[]),
            false,
        ),
        (
            "task.status".into(),
            "Get async task status".into(),
            schema(json!({"task_id":{"type":"string"}}), &["task_id"]),
            false,
        ),
        (
            "task.page".into(),
            "Fetch one page of async task output".into(),
            schema(
                json!({"task_id":{"type":"string"},"page":{"type":"integer"}}),
                &["task_id"],
            ),
            false,
        ),
        (
            "task.cancel".into(),
            "Cancel an async task".into(),
            schema(json!({"task_id":{"type":"string"}}), &["task_id"]),
            true,
        ),
        (
            "webshell.generate".into(),
            "Render a template and optionally run a processor".into(),
            schema(
                json!({"template":{"type":"string"},"vars":{"type":"object"},"replacements":{"type":"array"},"filename":{"type":"string"},"processor":{"type":"string"}}),
                &["template"],
            ),
            false,
        ),
        (
            "c2profile.list".into(),
            "List stored C2 profiles".into(),
            schema(json!({}), &[]),
            false,
        ),
        (
            "c2profile.get".into(),
            "Get one C2 profile body".into(),
            schema(json!({"name":{"type":"string"}}), &["name"]),
            false,
        ),
        (
            "settings.get".into(),
            "Get a stored setting".into(),
            schema(json!({"key":{"type":"string"}}), &["key"]),
            false,
        ),
        (
            "audit.list".into(),
            "List recent audit entries".into(),
            schema(json!({"limit":{"type":"integer"}}), &[]),
            false,
        ),
    ]
}

/// Full tool list (core + plugin tools), MCP `tools/list` format.
pub fn list_tools(ctx: &McpContext) -> Vec<Value> {
    let mut out = Vec::new();
    for (name, desc, input_schema, mutating) in core_tools() {
        if !ctx.is_tool_enabled(&name) {
            continue;
        }
        out.push(json!({
            "name": name,
            "description": desc,
            "inputSchema": input_schema,
            "annotations": {
                "readOnlyHint": !mutating,
                "destructiveHint": mutating,
            }
        }));
    }
    for meta in ctx.state.plugins.list() {
        let mutating = meta.access_mode == AccessMode::Mutating;
        for tool in &meta.mcp_tools {
            // Expose plugin tools under the plugin id (mcp_tools[0]); extra tools use "<id>:<tool>".
            let name = if tool.name == meta.id {
                meta.id.clone()
            } else {
                format!("{}:{}", meta.id, tool.name)
            };
            if !ctx.is_tool_enabled(&name) {
                continue;
            }
            let mut input_schema = meta.schema.clone();
            if let Some(obj) = input_schema.as_object_mut() {
                if let Some(props) = obj.get_mut("properties").and_then(|p| p.as_object_mut()) {
                    props.insert("shell_id".into(), json!({ "type": "string" }));
                }
                if let Some(req) = obj.get_mut("required").and_then(|r| r.as_array_mut()) {
                    req.insert(0, json!("shell_id"));
                }
            }
            out.push(json!({
                "name": name,
                "description": format!("[{}] {}", meta.name, meta.description),
                "inputSchema": input_schema,
                "annotations": {
                    "readOnlyHint": !mutating,
                    "destructiveHint": mutating || tool.long_running,
                    "longRunning": tool.long_running,
                }
            }));
        }
    }
    // External plugins (hot-reloaded sidecar/native tools) are exposed as `ext.<id>`.
    if let Some(host) = ctx.external_host() {
        for (plugin, tool) in host.all_tools() {
            let name = format!("ext.{}", tool.id);
            if !ctx.is_tool_enabled(&name) {
                continue;
            }
            let mut input_schema = tool.schema.clone();
            if let Some(obj) = input_schema.as_object_mut() {
                obj.entry("type").or_insert_with(|| json!("object"));
                let props = obj.entry("properties").or_insert_with(|| json!({}));
                if let Some(props) = props.as_object_mut() {
                    props.insert(
                        "context".into(),
                        json!({"type": "object", "description": "optional plugin context"}),
                    );
                    props.insert(
                        "shell_id".into(),
                        json!({"type": "string", "description": "optional target shell id (added to context)"}),
                    );
                }
            }
            let desc = if tool.description.trim().is_empty() {
                format!("[{}] external plugin tool {}", plugin.name, tool.id)
            } else {
                format!("[{}] {}", plugin.name, tool.description)
            };
            out.push(json!({
                "name": name,
                "description": desc,
                "inputSchema": input_schema,
                "annotations": {
                    "readOnlyHint": tool.access_mode != AccessMode::Mutating,
                    "destructiveHint": tool.access_mode == AccessMode::Mutating,
                }
            }));
        }
    }
    out
}

/// Execute a tool by name with JSON arguments, returning a JSON result value.
pub async fn call_tool(ctx: &McpContext, name: &str, args: Value) -> Result<Value, ApiError> {
    if !ctx.is_tool_enabled(name) {
        return Err(ApiError::forbidden(format!("tool disabled: {name}")));
    }
    // Plugin tools (exact plugin id match or "<id>:<tool>").
    let plugin_lookup = if ctx.state.plugins.get(name).is_some() {
        Some(name.to_string())
    } else if let Some((id, _tool)) = name.split_once(':') {
        if ctx.state.plugins.get(id).is_some() {
            Some(id.to_string())
        } else {
            None
        }
    } else {
        None
    };
    if let Some(plugin_id) = plugin_lookup {
        let meta = ctx
            .state
            .plugins
            .get(&plugin_id)
            .ok_or_else(|| ApiError::not_found(format!("plugin not found: {plugin_id}")))?
            .meta();
        if meta.access_mode == AccessMode::Mutating {
            ensure_writable(ctx)?;
        }
        let shell_id = arg_str(&args, "shell_id")?;
        let session = ctx.state.session(&shell_id)?;
        let mut params = args.clone();
        if let Some(obj) = params.as_object_mut() {
            obj.remove("shell_id");
        }
        return ctx
            .state
            .plugins
            .invoke(session, &plugin_id, params, &ctx.state.tasks)
            .await
            .map_err(ApiError::from);
    }

    // External plugin tools (`ext.<tool-id>`), resolved against the live host snapshot.
    if let Some(tool_id) = name.strip_prefix("ext.") {
        let host = ctx.external_host().ok_or_else(|| {
            ApiError::not_found(format!("external plugin host not available for {name}"))
        })?;
        let (_, tool) = host
            .find_tool(tool_id)
            .ok_or_else(|| ApiError::not_found(format!("external tool not found: {tool_id}")))?;
        if tool.access_mode == AccessMode::Mutating {
            ensure_writable(ctx)?;
        }
        let mut params = args.clone();
        let mut context = json!({ "source": "mcp" });
        if let Some(obj) = params.as_object_mut() {
            if let Some(c) = obj.remove("context") {
                if c.is_object() {
                    context = c;
                }
            }
            if let Some(sid) = obj
                .remove("shell_id")
                .and_then(|v| v.as_str().map(str::to_string))
            {
                context["shell_id"] = json!(sid);
            }
        }
        let res = host
            .invoke_tool(tool_id, params, context)
            .map_err(|e| ApiError::internal(format!("external tool {tool_id} failed: {e}")))?;
        ctx.state.audit(
            "mcp",
            None,
            "plugin.external.invoke",
            None,
            "ok",
            Some(tool_id),
        );
        return Ok(res);
    }

    match name {
        "health" => Ok(json!({
            "status": "ok",
            "version": ctx.state.version,
            "uptime_secs": ctx.state.uptime_secs(),
        })),
        "shell.list" => {
            let shells = {
                let st = ctx
                    .state
                    .storage
                    .lock()
                    .map_err(|_| ApiError::internal("storage lock poisoned"))?;
                st.list_shells(&ctx.state.vault)?
            };
            let list: Vec<Value> = shells.iter().map(public_profile).collect();
            Ok(json!({ "count": list.len(), "shells": list }))
        }
        "shell.get" => {
            let id = arg_str(&args, "shell_id")?;
            let p = ctx.state.get_profile(&id)?;
            Ok(public_profile(&p))
        }
        "shell.test" => {
            let id = arg_str(&args, "shell_id")?;
            let session = ctx.state.session(&id)?;
            let info = session.ensure().await?;
            Ok(json!({ "shell_id": id, "connected": true, "info": info }))
        }
        "shell.info" => {
            let id = arg_str(&args, "shell_id")?;
            let session = ctx.state.session(&id)?;
            let info = session.ensure().await?;
            Ok(json!({ "shell_id": id, "info": info }))
        }
        "shell.cmd" => {
            ensure_writable(ctx)?;
            let id = arg_str(&args, "shell_id")?;
            let command = arg_str(&args, "command")?;
            let session = ctx.state.session(&id)?;
            match session.execute(Operation::Cmd { command }).await? {
                OperationResult::Cmd { exit_code, stdout } => {
                    ctx.state
                        .audit("mcp", Some(&id), "shell.exec", None, "ok", None);
                    Ok(json!({ "exit_code": exit_code, "stdout": stdout }))
                }
                other => Ok(json!({ "result": format!("{other:?}") })),
            }
        }
        "shell.netstat" => {
            let id = arg_str(&args, "shell_id")?;
            let session = ctx.state.session(&id)?;
            match session.execute(Operation::Netstat).await? {
                OperationResult::Text { text } => Ok(json!({ "text": text })),
                other => Ok(json!({ "text": format!("{other:?}") })),
            }
        }
        "shell.files.list" => {
            let id = arg_str(&args, "shell_id")?;
            let path = arg_str(&args, "path")?;
            let session = ctx.state.session(&id)?;
            match session.execute(Operation::FileList { path }).await? {
                OperationResult::Files(entries) => Ok(json!({ "entries": entries })),
                other => Ok(json!({ "entries": [], "raw": format!("{other:?}") })),
            }
        }
        "shell.files.read" => {
            let id = arg_str(&args, "shell_id")?;
            let path = arg_str(&args, "path")?;
            let session = ctx.state.session(&id)?;
            match session.execute(Operation::FileRead { path }).await? {
                OperationResult::FileData { data_b64 } => {
                    let bytes = b64_decode(&data_b64).unwrap_or_default();
                    let text = String::from_utf8(bytes.clone()).ok();
                    Ok(json!({ "data_b64": data_b64, "size": bytes.len(), "text": text }))
                }
                other => Ok(json!({ "raw": format!("{other:?}") })),
            }
        }
        "shell.files.write" => {
            ensure_writable(ctx)?;
            let id = arg_str(&args, "shell_id")?;
            let path = arg_str(&args, "path")?;
            let data_b64 = arg_str(&args, "data_b64")?;
            let bytes = b64_decode(&data_b64)?;
            let session = ctx.state.session(&id)?;
            session
                .execute(Operation::FileWrite {
                    path: path.clone(),
                    data_b64,
                })
                .await?;
            ctx.state
                .audit("mcp", Some(&id), "file.write", None, "ok", Some(&path));
            Ok(json!({ "ok": true, "size": bytes.len() }))
        }
        "shell.files.mkdir" => {
            ensure_writable(ctx)?;
            let id = arg_str(&args, "shell_id")?;
            let path = arg_str(&args, "path")?;
            let session = ctx.state.session(&id)?;
            session.execute(Operation::FileMkdir { path }).await?;
            Ok(json!({ "ok": true }))
        }
        "shell.files.delete" => {
            ensure_writable(ctx)?;
            let id = arg_str(&args, "shell_id")?;
            let path = arg_str(&args, "path")?;
            let session = ctx.state.session(&id)?;
            session.execute(Operation::FileDelete { path }).await?;
            Ok(json!({ "ok": true }))
        }
        "plugin.list" => Ok(json!({ "plugins": ctx.state.plugins.list() })),
        "plugin.invoke" => {
            let id = arg_str(&args, "shell_id")?;
            let plugin = arg_str(&args, "plugin")?;
            let meta = ctx
                .state
                .plugins
                .get(&plugin)
                .ok_or_else(|| ApiError::not_found(format!("plugin not found: {plugin}")))?
                .meta();
            if meta.access_mode == AccessMode::Mutating {
                ensure_writable(ctx)?;
            }
            let session = ctx.state.session(&id)?;
            let params = args.get("params").cloned().unwrap_or(json!({}));
            ctx.state
                .plugins
                .invoke(session, &plugin, params, &ctx.state.tasks)
                .await
                .map_err(ApiError::from)
        }
        "task.list" => Ok(json!({ "tasks": ctx.state.tasks.list() })),
        "task.status" => {
            let task_id = arg_str(&args, "task_id")?;
            ctx.state
                .tasks
                .status(&task_id)
                .map(|s| json!(s))
                .ok_or_else(|| ApiError::not_found(format!("task not found: {task_id}")))
        }
        "task.page" => {
            let task_id = arg_str(&args, "task_id")?;
            let page = arg_usize(&args, "page", 0);
            let p = ctx.state.tasks.page(&task_id, page)?;
            Ok(json!(p))
        }
        "task.cancel" => {
            ensure_writable(ctx)?;
            let task_id = arg_str(&args, "task_id")?;
            if ctx.state.tasks.cancel(&task_id) {
                Ok(json!({ "ok": true }))
            } else {
                Err(ApiError::not_found(format!("task not found: {task_id}")))
            }
        }
        "webshell.generate" => {
            let template = arg_str(&args, "template")?;
            let processor = args
                .get("processor")
                .and_then(|v| v.as_str())
                .unwrap_or("none")
                .to_string();
            let filename = args
                .get("filename")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let g = ctx
                .state
                .generator
                .lock()
                .map_err(|_| ApiError::internal("generator lock poisoned"))?;
            let out = if let Some(vars_obj) = args.get("vars").and_then(|v| v.as_object()) {
                let mut vars = ws_generator::Vars::new();
                for (k, v) in vars_obj {
                    vars.insert(k.clone(), v.as_str().unwrap_or("").to_string());
                }
                let rendered = g.render_text_template(&template, &vars)?;
                let name = filename.unwrap_or_else(|| {
                    template
                        .rsplit('/')
                        .next()
                        .unwrap_or("output.bin")
                        .to_string()
                });
                let ext = name.rsplit('.').next().unwrap_or("").to_string();
                let mut bytes = rendered.into_bytes();
                if let Some(p) = ws_generator::find_processor(&processor, &ext) {
                    bytes = p.process(&bytes, &ext)?;
                }
                ws_generator::GenerateOutput {
                    bytes,
                    filename: name,
                    warnings: Vec::new(),
                    info: Vec::new(),
                }
            } else {
                let mut replacements = Vec::new();
                if let Some(arr) = args.get("replacements").and_then(|v| v.as_array()) {
                    for pair in arr {
                        if let Some(p) = pair.as_array() {
                            if p.len() == 2 {
                                replacements.push((
                                    p[0].as_str().unwrap_or("").to_string(),
                                    p[1].as_str().unwrap_or("").to_string(),
                                ));
                            }
                        }
                    }
                }
                let req = ws_generator::GenerateRequest {
                    template,
                    replacements,
                    filename,
                };
                g.generate_with_processor(&req, &processor)?
            };
            Ok(json!({
                "filename": out.filename,
                "size": out.bytes.len(),
                "warnings": out.warnings,
                "data_b64": b64_encode(&out.bytes),
            }))
        }
        "c2profile.list" => {
            let names = {
                let st = ctx
                    .state
                    .storage
                    .lock()
                    .map_err(|_| ApiError::internal("storage lock poisoned"))?;
                st.list_c2_profiles()?
            };
            Ok(json!({ "profiles": names }))
        }
        "c2profile.get" => {
            let name = arg_str(&args, "name")?;
            let body = {
                let st = ctx
                    .state
                    .storage
                    .lock()
                    .map_err(|_| ApiError::internal("storage lock poisoned"))?;
                st.get_c2_profile(&name)?
            }
            .ok_or_else(|| ApiError::not_found(format!("c2 profile not found: {name}")))?;
            Ok(json!({ "name": name, "body": body }))
        }
        "settings.get" => {
            let key = arg_str(&args, "key")?;
            let value = {
                let st = ctx
                    .state
                    .storage
                    .lock()
                    .map_err(|_| ApiError::internal("storage lock poisoned"))?;
                st.get_setting(&key)?
            };
            Ok(json!({ "key": key, "value": value }))
        }
        "audit.list" => {
            let limit = arg_usize(&args, "limit", 50).clamp(1, 1000);
            let rows = {
                let st = ctx
                    .state
                    .storage
                    .lock()
                    .map_err(|_| ApiError::internal("storage lock poisoned"))?;
                st.list_audit(limit)?
            };
            Ok(json!({ "entries": rows }))
        }
        other => Err(ApiError::not_found(format!("unknown tool: {other}"))),
    }
}
