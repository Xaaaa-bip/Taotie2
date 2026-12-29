//! Node.js runtime driver: WSNP v1 JSON protocol against a generated `.js` payload.
//!
//! Node.js payloads are self-contained CommonJS modules (no embedded class bootstrap
//! frame), implementing only the basic management modules:
//! `info / cmdexec / filemanager / taskmanager / interactive_shell / portscan / database / zip`.

use std::collections::HashSet;
use std::io::Write as _;
use std::sync::Mutex;

use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{json, Value};

use ws_core::encoding::b64_decode;
use ws_core::{Result, WsError};

use crate::operation::{BasicInfo, FileEntry, Operation, OperationResult};
use crate::traits::{RuntimeDriver, ShellClient};
use crate::wsnp::{canonical_module_name, normalize_module_args, normalize_module_call};

const NODEJS_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "fileman",
    "taskmanager",
    "interactive_shell",
    "portscan",
    "database",
    "zip",
];

/// Module sources embedded in the driver binary and sent to the payload on first use.
const NODEJS_MODULE_SOURCES: &[(&str, &str)] = &[
    (
        "info",
        include_str!("../../../assets/runtime/nodejs/modules/info.js"),
    ),
    (
        "cmdexec",
        include_str!("../../../assets/runtime/nodejs/modules/cmdexec.js"),
    ),
    (
        "fileman",
        include_str!("../../../assets/runtime/nodejs/modules/fileman.js"),
    ),
    (
        "taskmanager",
        include_str!("../../../assets/runtime/nodejs/modules/taskmanager.js"),
    ),
    (
        "interactive_shell",
        include_str!("../../../assets/runtime/nodejs/modules/interactive_shell.js"),
    ),
    (
        "portscan",
        include_str!("../../../assets/runtime/nodejs/modules/portscan.js"),
    ),
    (
        "database",
        include_str!("../../../assets/runtime/nodejs/modules/database.js"),
    ),
    (
        "zip",
        include_str!("../../../assets/runtime/nodejs/modules/zip.js"),
    ),
];

fn module_source(name: &str) -> Option<&'static str> {
    NODEJS_MODULE_SOURCES
        .iter()
        .find(|(module, _)| *module == name)
        .map(|(_, src)| *src)
}

fn encode_module_source(src: &str) -> Result<String> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(src.as_bytes())?;
    Ok(hex::encode(gz.finish()?))
}

#[derive(Default)]
pub struct NodeJsDriver {
    loaded: Mutex<HashSet<String>>,
}

impl NodeJsDriver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Supported module names (canonical), for error messages and UI checks.
    pub fn supports_module(module: &str) -> bool {
        let name = canonical_module_name(module);
        NODEJS_MODULES.contains(&name)
    }

    pub fn loaded_modules(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .loaded
            .lock()
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    fn is_loaded(&self, module: &str) -> bool {
        self.loaded
            .lock()
            .map(|set| set.contains(module))
            .unwrap_or(false)
    }

    fn mark_loaded(&self, module: &str, loaded: bool) {
        if let Ok(mut set) = self.loaded.lock() {
            if loaded {
                set.insert(module.to_string());
            } else {
                set.remove(module);
            }
        }
    }

    async fn send_json_raw(
        &self,
        client: &ShellClient,
        req: &Value,
        allow_retry: bool,
    ) -> Result<Value> {
        let payload = serde_json::to_vec(req)?;
        let send = |data: Vec<u8>, retry: bool| async move {
            if retry {
                client.roundtrip(&data).await
            } else {
                client.roundtrip_once(&data).await
            }
        };
        let mut response = send(payload.clone(), allow_retry).await?;
        if response.is_empty() && allow_retry {
            response = send(payload, false).await?;
        }
        if response.is_empty() {
            return Err(WsError::Session(
                "empty nodejs runtime response (payload not reachable or profile mismatch)"
                    .to_string(),
            ));
        }
        serde_json::from_slice(&response)
            .map_err(|e| WsError::Session(format!("invalid nodejs runtime response: {e}")))
    }

    async fn send_json(
        &self,
        client: &ShellClient,
        req: &Value,
        allow_retry: bool,
    ) -> Result<Value> {
        let parsed = self.send_json_raw(client, req, allow_retry).await?;
        if is_ok(&parsed) {
            Ok(parsed)
        } else {
            Err(resp_error(&parsed))
        }
    }

    async fn ping(&self, client: &ShellClient) -> Result<Value> {
        let resp = self
            .send_json(client, &json!({"v":1,"id":"ping","op":"ping"}), true)
            .await?;
        Ok(resp.get("data").cloned().unwrap_or(Value::Null))
    }

    async fn call(
        &self,
        client: &ShellClient,
        id: &str,
        module: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        let original_module = module.trim();
        let canonical = canonical_module_name(original_module);
        if !NODEJS_MODULES.contains(&canonical) {
            return Err(WsError::NotFound(format!(
                "nodejs runtime does not implement module: {canonical} (available: {})",
                NODEJS_MODULES.join(", ")
            )));
        }
        let (module, method) = normalize_module_call(original_module, method);
        let args = normalize_module_args(module, args);
        let allow_retry = !(module == "cmdexec" && method.eq_ignore_ascii_case("exec"));
        for attempt in 0..2 {
            let include_data = attempt == 1 || !self.is_loaded(module);
            let mut req = json!({
                "v": 1,
                "id": id,
                "op": "call",
                "module": module,
                "method": method,
                "args": args,
            });
            if include_data {
                let src = module_source(module).ok_or_else(|| {
                    WsError::NotFound(format!("nodejs module source missing: {module}"))
                })?;
                req["data"] = Value::String(encode_module_source(src)?);
            }
            let resp = self.send_json_raw(client, &req, allow_retry).await?;
            if is_ok(&resp) {
                self.mark_loaded(module, true);
                return Ok(resp.get("data").cloned().unwrap_or(Value::Null));
            }
            let code = resp.get("code").and_then(Value::as_str).unwrap_or("");
            if code == "MODULE_NOT_FOUND" && !include_data {
                // Target Node process restarted or lost its module cache: resend source.
                self.mark_loaded(module, false);
                continue;
            }
            return Err(resp_error(&resp));
        }
        Err(WsError::Session(format!(
            "nodejs runtime module load failed: {module}"
        )))
    }
}

#[async_trait::async_trait]
impl RuntimeDriver for NodeJsDriver {
    async fn execute(&self, client: &ShellClient, op: Operation) -> Result<OperationResult> {
        match op {
            Operation::Test | Operation::Info => {
                let data = self.ping(client).await?;
                Ok(OperationResult::Basic(basics_from_ping(&data)))
            }
            Operation::Cmd { command } => {
                let data = self
                    .call(client, "cmd", "cmdexec", "exec", json!({ "cmd": command }))
                    .await?;
                let exit_code = data.get("exitCode").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let stdout = decode_cmd_output(client, &data);
                Ok(OperationResult::Cmd { exit_code, stdout })
            }
            Operation::Netstat => {
                let data = self
                    .call(
                        client,
                        "netstat",
                        "cmdexec",
                        "exec",
                        json!({ "cmd": "netstat -an" }),
                    )
                    .await?;
                Ok(OperationResult::Text {
                    text: decode_cmd_output(client, &data),
                })
            }
            Operation::FileList { path } => {
                let data = self
                    .call(client, "fl", "fileman", "list", json!({ "path": path }))
                    .await?;
                let mut entries = Vec::new();
                if let Some(arr) = data.get("entries").and_then(|v| v.as_array()) {
                    for e in arr {
                        let modified_at =
                            e.get("modifiedAt").and_then(|v| v.as_i64()).or_else(|| {
                                e.get("modifiedAt")
                                    .and_then(|v| v.as_str())
                                    .and_then(|s| s.parse::<i64>().ok())
                            });
                        let modified = e
                            .get("lastModified")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .or_else(|| {
                                e.get("modified")
                                    .and_then(|v| v.as_str())
                                    .filter(|s| !s.trim().is_empty())
                            })
                            .map(str::to_string);
                        let permission = e
                            .get("permission")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_string);
                        entries.push(FileEntry {
                            name: e
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            path: e
                                .get("path")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            is_dir: e
                                .get("dir")
                                .or_else(|| e.get("isDir"))
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                            size: e.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                            modified_at,
                            modified,
                            permission,
                        });
                    }
                }
                Ok(OperationResult::Files(entries))
            }
            Operation::FileRead { path } => {
                let data = self
                    .call(client, "fr", "fileman", "read", json!({ "path": path }))
                    .await?;
                let data_b64 = data
                    .get("data_b64")
                    .or_else(|| data.get("data"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                Ok(OperationResult::FileData { data_b64 })
            }
            Operation::FileWrite { path, data_b64 } => {
                let _ = b64_decode(&data_b64)?;
                self.call(
                    client,
                    "fw",
                    "fileman",
                    "write",
                    json!({ "path": path, "data_b64": data_b64 }),
                )
                .await?;
                Ok(OperationResult::Ok)
            }
            Operation::FileMkdir { path } => {
                self.call(client, "fm", "fileman", "mkdir", json!({ "path": path }))
                    .await?;
                Ok(OperationResult::Ok)
            }
            Operation::FileDelete { path } => {
                self.call(client, "fd", "fileman", "delete", json!({ "path": path }))
                    .await?;
                Ok(OperationResult::Ok)
            }
            Operation::ModuleInvoke {
                module,
                params_json,
            } => {
                let value: Value = if params_json.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str(&params_json).map_err(|e| {
                        WsError::Validation(format!("invalid module params_json: {e}"))
                    })?
                };
                let (method, args) = if let Some(obj) = value.as_object() {
                    let method = obj
                        .get("method")
                        .and_then(|v| v.as_str())
                        .unwrap_or("handle")
                        .to_string();
                    let args = obj.get("args").cloned().unwrap_or_else(|| {
                        let mut rest = obj.clone();
                        rest.remove("method");
                        Value::Object(rest)
                    });
                    (method, args)
                } else {
                    ("handle".to_string(), Value::Null)
                };
                let data = self.call(client, "mi", &module, &method, args).await?;
                Ok(OperationResult::Json {
                    json: data.to_string(),
                })
            }
        }
    }
}

fn is_ok(resp: &Value) -> bool {
    resp.get("ok").and_then(|v| v.as_bool()) == Some(true)
}

fn resp_error(resp: &Value) -> WsError {
    let code = resp
        .get("code")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN");
    let err = resp.get("err").and_then(|v| v.as_str()).unwrap_or("");
    WsError::Session(format!("nodejs runtime error {code}: {err}"))
}

fn decode_cmd_output(client: &ShellClient, data: &Value) -> String {
    for key in ["outputBase64", "outputBytes"] {
        if let Some(b64) = data
            .get(key)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            if let Ok(bytes) = b64_decode(b64) {
                let encoding =
                    if matches!(client.profile.encoding, ws_core::model::TextEncoding::Utf8)
                        && std::str::from_utf8(&bytes).is_err()
                    {
                        ws_core::model::TextEncoding::Auto
                    } else {
                        client.profile.encoding
                    };
                return ws_core::encoding::decode_text(&bytes, encoding);
            }
        }
    }
    data.get("stdout")
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default()
}

fn basics_from_ping(data: &Value) -> BasicInfo {
    BasicInfo {
        os: data
            .get("os")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        user: data
            .get("user")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        arch: data
            .get("arch")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        hostname: data
            .get("hostname")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_supported_module_has_embedded_source() {
        for name in NODEJS_MODULES {
            let src = module_source(name).unwrap_or_else(|| panic!("missing source for {name}"));
            assert!(src.starts_with("(function (ctx) {"), "{name}");
            assert!(!src.to_ascii_lowercase().contains("wsnext"), "{name}");
        }
    }
}
