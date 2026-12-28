//! Integration tests for the external plugin host: sidecar invocation, hot reload and
//! enable/disable persistence.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::json;
use ws_plugin::{PluginHost, PLUGIN_API_VERSION};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ws-plugin-ext-it-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn manifest(extra_tool: bool) -> String {
    let echo = env!("CARGO_BIN_EXE_ws-sidecar-echo");
    format!(
        r#"id = "echo.plugin"
name = "Echo Plugin"
version = "0.1.0"
api_version = {PLUGIN_API_VERSION}
families = ["java", "csharp", "net_core"]

[entry]
kind = "sidecar"
command = ['{echo}']

[[tools]]
id = "echo.echo"
name = "Echo"
category = "demo"
description = "Echo back arguments"
access = "read_only"
schema = {{ type = "object", properties = {{ text = {{ type = "string" }} }} }}

[[tools]]
id = "echo.fail"
name = "Fail"
access = "mutating"
{}
"#,
        if extra_tool {
            "[[tools]]\nid = \"echo.extra\"\nname = \"Extra\"\n"
        } else {
            ""
        }
    )
}

#[test]
fn sidecar_plugin_loads_invokes_and_hot_reloads() {
    let root = temp_dir("sidecar");
    let plugins = root.join("plugins");
    let pdir = plugins.join("echo-plugin");
    fs::create_dir_all(&pdir).unwrap();
    fs::write(pdir.join("plugin.toml"), manifest(false)).unwrap();

    let host = PluginHost::new(&plugins);
    let snap = host.snapshot();
    assert_eq!(snap.plugins.len(), 1, "errors: {:?}", snap.errors);
    assert_eq!(snap.plugins[0].id, "echo.plugin");
    assert_eq!(snap.plugins[0].kind, "sidecar");

    // Tool listing is family-scoped.
    assert_eq!(host.tools_for_family("java").len(), 2);
    assert_eq!(host.tools_for_family("net_core").len(), 2);

    // Invoke through the sidecar process.
    let out = host
        .invoke_tool(
            "echo.echo",
            json!({ "text": "hello" }),
            json!({ "shell": "s1", "family": "java" }),
        )
        .expect("invoke echo.echo");
    assert_eq!(out["success"], json!(true));
    assert_eq!(out["echo"]["text"], json!("hello"));
    assert_eq!(out["context"]["family"], json!("java"));

    // Errors from the sidecar surface as call failures, and the process stays usable.
    let err = host
        .invoke_tool("echo.fail", json!({}), json!({}))
        .unwrap_err();
    assert!(err.to_string().contains("requested failure"));
    let again = host
        .invoke_tool("echo.echo", json!({ "n": 2 }), json!({}))
        .unwrap();
    assert_eq!(again["echo"]["n"], json!(2));

    // Unknown tool is NotFound.
    assert!(host.invoke_tool("nope", json!({}), json!({})).is_err());

    // Background watcher picks up a manifest change (new tool) without manual refresh.
    let before = host.snapshot().generation;
    host.start_watcher(Duration::from_millis(50));
    fs::write(pdir.join("plugin.toml"), manifest(true)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while host.snapshot().generation == before && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(
        host.snapshot().generation > before,
        "watcher did not reload"
    );
    assert!(host.find_tool("echo.extra").is_some());
    assert_eq!(host.tools_for_family("csharp").len(), 3);
    host.stop_watcher();

    // Disable hides tools and persists.
    host.set_enabled("echo.plugin", false).unwrap();
    assert!(host.find_tool("echo.echo").is_none());
    assert!(host.invoke_tool("echo.echo", json!({}), json!({})).is_err());
    let host2 = PluginHost::new(&plugins);
    assert!(host2.find_tool("echo.echo").is_none());
    host2.set_enabled("echo.plugin", true).unwrap();
    assert!(host2.find_tool("echo.echo").is_some());

    // Removing the plugin directory removes it from the snapshot on poll.
    fs::remove_dir_all(&pdir).unwrap();
    assert!(host2.poll_if_changed());
    assert!(host2.snapshot().plugins.is_empty());

    let _ = fs::remove_dir_all(&root);
}

struct MockShellExec {
    calls: std::sync::Mutex<Vec<(String, String)>>,
}

impl ws_plugin::HostShellExecutor for MockShellExec {
    fn execute(
        &self,
        shell_id: &str,
        op: ws_shell::Operation,
    ) -> ws_core::Result<ws_shell::OperationResult> {
        let desc = serde_json::to_string(&op).unwrap();
        self.calls
            .lock()
            .unwrap()
            .push((shell_id.to_string(), desc));
        match op {
            ws_shell::Operation::FileList { path } => Ok(ws_shell::OperationResult::Files(vec![
                ws_shell::FileEntry {
                    name: "conf.json".into(),
                    path: format!("{path}/conf.json"),
                    is_dir: false,
                    size: 10,
                    ..Default::default()
                },
            ])),
            ws_shell::Operation::FileRead { path } => Ok(ws_shell::OperationResult::FileData {
                data_b64: ws_core::encoding::b64_encode(format!("content:{path}").as_bytes()),
            }),
            other => Ok(ws_shell::OperationResult::Text {
                text: format!("ok:{other:?}"),
            }),
        }
    }
}

#[test]
fn sidecar_plugin_can_run_host_shell_operations_on_target() {
    let root = temp_dir("hostcall");
    let plugins = root.join("plugins");
    let pdir = plugins.join("hostcall");
    fs::create_dir_all(&pdir).unwrap();
    let echo = env!("CARGO_BIN_EXE_ws-sidecar-echo");
    let manifest = format!(
        r#"id = "hostcall.plugin"
name = "Host Call Plugin"
api_version = {PLUGIN_API_VERSION}
families = ["java", "csharp", "net_core"]

[entry]
kind = "sidecar"
command = ['{echo}']

[[tools]]
id = "echo.host_shell"
name = "Host Shell"
access = "read_only"

[[tools]]
id = "echo.echo"
name = "Echo"
access = "read_only"
"#
    );
    fs::write(pdir.join("plugin.toml"), manifest).unwrap();

    let host = PluginHost::new(&plugins);
    let mock = std::sync::Arc::new(MockShellExec {
        calls: std::sync::Mutex::new(Vec::new()),
    });
    host.set_shell_executor(mock.clone());

    // 1) Explicit shell_id + Operation JSON on the target session.
    let out = host
        .invoke_tool(
            "echo.host_shell",
            json!({
                "shell_id": "s1",
                "op": { "file_list": { "path": "/opt/oa" } }
            }),
            json!({ "source": "test" }),
        )
        .expect("host shell via sidecar");
    assert_eq!(out["success"], json!(true), "{out}");
    assert_eq!(
        out["host"]["result"]["files"][0]["name"],
        json!("conf.json")
    );
    let calls = mock.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "s1");
    assert!(calls[0].1.contains("file_list"), "{}", calls[0].1);

    // 2) shell_id falls back to the tool context.
    let out = host
        .invoke_tool(
            "echo.host_shell",
            json!({ "op": { "file_read": { "path": "/opt/oa/conf.json" } } }),
            json!({ "shell_id": "ctx-shell" }),
        )
        .expect("host shell with context shell_id");
    assert_eq!(out["success"], json!(true), "{out}");
    let b64 = out["host"]["result"]["file_data"]["data_b64"]
        .as_str()
        .unwrap();
    let decoded = String::from_utf8(ws_core::encoding::b64_decode(b64).unwrap()).unwrap();
    assert_eq!(decoded, "content:/opt/oa/conf.json");
    let calls = mock.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].0, "ctx-shell");

    // 3) Without a host executor the plugin gets a structured error (and stays alive).
    let host_no_exec = PluginHost::new(&plugins);
    let out = host_no_exec
        .invoke_tool(
            "echo.host_shell",
            json!({ "shell_id": "s1", "op": { "file_list": { "path": "/opt/oa" } } }),
            json!({}),
        )
        .expect("sidecar returns error payload");
    assert_eq!(out["success"], json!(false), "{out}");
    assert!(out["host"]["error"]
        .as_str()
        .unwrap()
        .contains("not available"));
    let again = host_no_exec
        .invoke_tool("echo.echo", json!({ "n": 3 }), json!({}))
        .unwrap();
    assert_eq!(again["echo"]["n"], json!(3));

    let _ = fs::remove_dir_all(&root);
}

struct VfsExec {
    dirs: std::collections::HashMap<String, Vec<ws_shell::FileEntry>>,
    files: std::collections::HashMap<String, Vec<u8>>,
    calls: std::sync::Mutex<Vec<(String, String)>>,
}

impl ws_plugin::HostShellExecutor for VfsExec {
    fn execute(
        &self,
        shell_id: &str,
        op: ws_shell::Operation,
    ) -> ws_core::Result<ws_shell::OperationResult> {
        let desc = serde_json::to_string(&op).unwrap();
        self.calls
            .lock()
            .unwrap()
            .push((shell_id.to_string(), desc));
        match op {
            ws_shell::Operation::Info => {
                Ok(ws_shell::OperationResult::Basic(ws_shell::BasicInfo {
                    os: "linux".into(),
                    user: "www".into(),
                    arch: "x86_64".into(),
                    hostname: "oa".into(),
                }))
            }
            ws_shell::Operation::FileList { path } => Ok(ws_shell::OperationResult::Files(
                self.dirs.get(&path).cloned().unwrap_or_default(),
            )),
            ws_shell::Operation::FileRead { path } => match self.files.get(&path) {
                Some(bytes) => Ok(ws_shell::OperationResult::FileData {
                    data_b64: ws_core::encoding::b64_encode(bytes),
                }),
                None => Err(ws_core::WsError::NotFound(format!("no file: {path}"))),
            },
            other => Ok(ws_shell::OperationResult::Text {
                text: format!("unsupported:{other:?}"),
            }),
        }
    }
}

#[test]
fn native_hot_plugin_runs_host_shell_and_decrypts_config() {
    let Some(dll) = option_env!("WSNET_NATIVE_EXAMPLE_DLL")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/plugins/oa-config-decrypt/target/release/oa_config_hot.dll");
            p.is_file().then_some(p)
        })
    else {
        eprintln!("native example dll not built; skipping");
        return;
    };

    let root = temp_dir("native-hot");
    let plugins = root.join("plugins");
    let pdir = plugins.join("oa-config-decrypt");
    fs::create_dir_all(&pdir).unwrap();
    fs::copy(&dll, pdir.join("oa_config_hot.dll")).unwrap();
    fs::write(
        pdir.join("plugin.toml"),
        format!(
            r#"id = "oa.config.hot"
name = "OA Config Decrypt (hot)"
version = "0.1.0"
api_version = {PLUGIN_API_VERSION}
families = ["java", "csharp", "net_core"]

[entry]
kind = "native"
path = "oa_config_hot.dll"

[[tools]]
id = "oa.config.hot.decrypt"
name = "OA config decrypt"
access = "read_only"
"#
        ),
    )
    .unwrap();

    // Virtual target filesystem: key/iv file + AES-CBC encrypted DB password.
    let key = b"0123456789abcdef";
    let iv = b"abcdef0123456789";
    let cipher = ws_core::blockcipher::aes_cbc_encrypt(key, iv, b"HotPluginPass!42").unwrap();
    let db_b64 = ws_core::encoding::b64_encode(&cipher);
    let mut files = std::collections::HashMap::new();
    files.insert(
        "/opt/oa/WEB-INF/aes.properties".to_string(),
        format!("aes.key={}\naes.iv={}\n", hex::encode(key), hex::encode(iv)).into_bytes(),
    );
    files.insert(
        "/opt/oa/WEB-INF/db.properties".to_string(),
        format!("db.password={db_b64}\n").into_bytes(),
    );
    let entry = |name: &str, path: &str, is_dir: bool, size: u64| ws_shell::FileEntry {
        name: name.into(),
        path: path.into(),
        is_dir,
        size,
        ..Default::default()
    };
    let mut dirs = std::collections::HashMap::new();
    dirs.insert(
        "/opt/oa".to_string(),
        vec![entry("WEB-INF", "/opt/oa/WEB-INF", true, 0)],
    );
    dirs.insert(
        "/opt/oa/WEB-INF".to_string(),
        vec![
            entry(
                "aes.properties",
                "/opt/oa/WEB-INF/aes.properties",
                false,
                80,
            ),
            entry("db.properties", "/opt/oa/WEB-INF/db.properties", false, 80),
        ],
    );

    let host = PluginHost::new(&plugins);
    let snap = host.snapshot();
    assert_eq!(snap.plugins.len(), 1, "errors: {:?}", snap.errors);
    assert_eq!(snap.plugins[0].kind, "native");
    let exec = std::sync::Arc::new(VfsExec {
        dirs,
        files,
        calls: std::sync::Mutex::new(Vec::new()),
    });
    host.set_shell_executor(exec.clone());

    let out = host
        .invoke_tool(
            "oa.config.hot.decrypt",
            json!({ "dir": "/opt/oa", "depth": 2 }),
            json!({ "shell_id": "s9", "source": "test" }),
        )
        .expect("native hot plugin invoke");
    assert_eq!(out["success"], json!(true), "{out}");
    assert_eq!(out["shell_id"], json!("s9"));
    let values = out["decrypted_values"].as_array().unwrap();
    assert!(
        values
            .iter()
            .any(|v| v["plaintext"] == "HotPluginPass!42" && v["field"] == "db.password"),
        "{out}"
    );
    let calls = exec.calls.lock().unwrap().clone();
    assert!(
        calls.iter().any(|(sid, op)| sid == "s9"
            && op.contains("file_read")
            && op.contains("db.properties")),
        "{calls:?}"
    );

    let _ = fs::remove_dir_all(&root);
}
