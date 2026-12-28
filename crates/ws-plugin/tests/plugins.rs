use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::encoding::{b64_decode, b64_encode};
use ws_core::model::ShellProfile;
use ws_core::{Result as WsResult, WsError};
use ws_plugin::{AccessMode, PluginCtx, PluginRegistry, TaskManager, TaskState};
use ws_shell::{
    BasicInfo, FileEntry, Operation, OperationResult, RuntimeDriver, ShellClient, ShellSession,
};
use ws_traffic::{find_codec, TrafficCodec};
use ws_transport::{RawRequest, RawResponse, RequestChannel};

struct NullChannel;

#[async_trait]
impl RequestChannel for NullChannel {
    async fn send(&self, _request: RawRequest) -> WsResult<RawResponse> {
        Ok(RawResponse {
            status: 200,
            headers: vec![],
            body: vec![],
            cookies: vec![],
        })
    }
}

struct FakeDriver;

#[async_trait]
impl RuntimeDriver for FakeDriver {
    async fn execute(&self, _client: &ShellClient, op: Operation) -> WsResult<OperationResult> {
        match op {
            Operation::Test | Operation::Info => Ok(OperationResult::Basic(BasicInfo {
                os: "linux".into(),
                user: "root".into(),
                arch: "x86_64".into(),
                hostname: "fake".into(),
            })),
            Operation::Cmd { command } => Ok(OperationResult::Cmd {
                exit_code: 0,
                stdout: format!("out:{command}"),
            }),
            Operation::Netstat => Ok(OperationResult::Text {
                text: "tcp LISTEN 0.0.0.0:8080".into(),
            }),
            Operation::FileList { path } => Ok(OperationResult::Files(vec![FileEntry {
                name: "a.txt".into(),
                path: format!("{path}/a.txt"),
                is_dir: false,
                size: 5,
                ..Default::default()
            }])),
            Operation::FileRead { path } => Ok(OperationResult::FileData {
                data_b64: b64_encode(format!("data:{path}").as_bytes()),
            }),
            Operation::FileWrite { .. }
            | Operation::FileMkdir { .. }
            | Operation::FileDelete { .. } => Ok(OperationResult::Ok),
            Operation::ModuleInvoke {
                module,
                params_json,
            } => Ok(OperationResult::Json {
                json: format!("{{\"module\":\"{module}\",\"params\":{params_json}}}"),
            }),
        }
    }
}

fn fake_session() -> Arc<ShellSession> {
    let profile = ShellProfile {
        id: "s1".into(),
        url: "http://127.0.0.1:1/none".into(),
        cryption: "xor".into(),
        ..Default::default()
    };
    let codec: Arc<dyn TrafficCodec> = find_codec(&profile.cryption).unwrap();
    Arc::new(ShellSession::new(
        profile,
        codec,
        Arc::new(NullChannel),
        Arc::new(FakeDriver),
    ))
}

#[test]
fn registry_lists_builtin_metas() {
    let reg = PluginRegistry::with_builtins();
    let metas = reg.list();
    assert_eq!(metas.len(), 34);
    assert!(metas
        .iter()
        .any(|m| m.id == "diag.echo" && m.access_mode == AccessMode::ReadOnly));
    let cmd = metas.iter().find(|m| m.id == "sys.cmd").unwrap();
    assert_eq!(cmd.access_mode, AccessMode::Mutating);
    assert_eq!(cmd.schema["required"][0], "command");
    assert!(reg.get("missing").is_none());
    // look up by MCP tool name
    let by_tool: Vec<_> = metas
        .iter()
        .filter(|m| m.mcp_tools.iter().any(|t| t.name == m.id))
        .collect();
    assert_eq!(by_tool.len(), 34);
}

#[test]
fn language_and_network_plugin_metas_and_schemas() {
    let reg = PluginRegistry::with_builtins();
    let metas = reg.list();
    let find = |id: &str| {
        metas
            .iter()
            .find(|m| m.id == id)
            .unwrap_or_else(|| panic!("missing builtin plugin: {id}"))
    };

    let java_info = find("java.info");
    assert_eq!(java_info.category, "java");
    assert_eq!(java_info.access_mode, AccessMode::ReadOnly);
    assert_eq!(java_info.schema["required"], json!([]));

    let java_mod = find("java.module");
    assert_eq!(java_mod.category, "java");
    assert_eq!(java_mod.access_mode, AccessMode::Mutating);
    assert_eq!(java_mod.schema["required"], json!(["module", "method"]));
    assert_eq!(
        java_mod.schema["properties"]["module"]["enum"],
        json!([
            "info",
            "cmdexec",
            "filemanager",
            "fileman",
            "database",
            "coderunner",
            "classloader",
            "jvm_process",
            "tcp_proxy",
            "taskmanager",
            "taskmanager_linux",
            "taskmanager_win_x64",
            "taskmanager_win_x86",
            "process_list",
            "memoryspider",
            "bof",
            "bof_x64",
            "bof_x86",
            "reflective_dll",
            "reflective_dll_x64",
            "reflective_dll_x86",
            "memshell",
            "tokenmanager",
            "screen",
            "portscan",
            "socks5",
            "zip",
            "interactive_shell",
            "avscan",
            "shellcode",
            "shellcode_loader",
            "jna"
        ])
    );
    assert_eq!(java_mod.schema["properties"]["args"]["type"], "object");

    let dotnet_info = find("dotnet.info");
    assert_eq!(dotnet_info.category, "dotnet");
    assert_eq!(dotnet_info.access_mode, AccessMode::ReadOnly);

    let dotnet_mod = find("dotnet.module");
    assert_eq!(dotnet_mod.category, "dotnet");
    assert_eq!(dotnet_mod.access_mode, AccessMode::Mutating);
    assert_eq!(dotnet_mod.schema["required"], json!(["module", "method"]));
    assert_eq!(dotnet_mod.schema["properties"]["module"]["type"], "string");
    assert!(dotnet_mod.schema["properties"]["module"]
        .get("enum")
        .is_none());
    assert_eq!(dotnet_mod.schema["properties"]["args"]["type"], "object");

    let netcore_info = find("netcore.info");
    assert_eq!(netcore_info.category, "netcore");
    assert_eq!(netcore_info.access_mode, AccessMode::ReadOnly);
    assert_eq!(netcore_info.schema["required"], json!([]));

    let netcore_mod = find("netcore.module");
    assert_eq!(netcore_mod.category, "netcore");
    assert_eq!(netcore_mod.access_mode, AccessMode::Mutating);
    assert_eq!(netcore_mod.schema["required"], json!(["module", "method"]));
    assert_eq!(
        netcore_mod.schema["properties"]["module"]["enum"],
        json!([
            "info",
            "cmdexec",
            "fileman",
            "filemanager",
            "taskmanager",
            "interactive_shell",
            "tcp_proxy",
            "socks5",
            "http_proxy",
            "zip",
            "database",
            "portscan",
            "avscan",
            "peexec",
            "memoryspider",
            "bof",
            "reflective_dll",
            "shellcode",
            "tokenmanager",
            "process_inject",
            "sharpweb",
            "mimikatz",
            "policyprobe",
            "presets"
        ])
    );
    assert_eq!(netcore_mod.schema["properties"]["args"]["type"], "object");

    let nodejs_info = find("nodejs.info");
    assert_eq!(nodejs_info.category, "nodejs");
    assert_eq!(nodejs_info.access_mode, AccessMode::ReadOnly);

    let nodejs_mod = find("nodejs.module");
    assert_eq!(nodejs_mod.category, "nodejs");
    assert_eq!(nodejs_mod.access_mode, AccessMode::Mutating);
    assert_eq!(nodejs_mod.schema["required"], json!(["module", "method"]));
    assert_eq!(nodejs_mod.schema["properties"]["module"]["type"], "string");
    assert_eq!(nodejs_mod.schema["properties"]["args"]["type"], "object");

    let port_scan = find("network.port_scan");
    assert_eq!(port_scan.category, "network");
    assert_eq!(port_scan.access_mode, AccessMode::Mutating);
    assert_eq!(port_scan.schema["required"], json!(["host", "ports"]));
    assert_eq!(port_scan.schema["properties"]["timeout_ms"]["default"], 500);

    let tcp_probe = find("network.tcp_probe");
    assert_eq!(tcp_probe.category, "network");
    assert_eq!(tcp_probe.access_mode, AccessMode::ReadOnly);
    assert_eq!(tcp_probe.schema["required"], json!(["host", "port"]));
    assert_eq!(
        tcp_probe.schema["properties"]["timeout_ms"]["default"],
        3000
    );

    let shellcode_load = find("post.shellcode_load");
    assert_eq!(shellcode_load.category, "post_ex");
    assert_eq!(shellcode_load.access_mode, AccessMode::Mutating);
    assert_eq!(shellcode_load.schema["required"], json!([]));
    for key in [
        "shellcode_base64",
        "shellcode_hex",
        "shellcode_file",
        "pe_base64",
        "pe_file",
        "assembly_base64",
        "assembly_file",
        "command_line",
        "is64",
        "bypass_amsi",
        "bypass_etw",
    ] {
        assert!(
            shellcode_load.schema["properties"].get(key).is_some(),
            "post.shellcode_load schema missing {key}"
        );
    }
    assert_eq!(
        shellcode_load.schema["properties"]["mode"]["enum"],
        json!(["local", "spawn", "pid"])
    );
    assert_eq!(
        shellcode_load.schema["properties"]["mode"]["default"],
        "spawn"
    );
    assert_eq!(
        shellcode_load.schema["properties"]["read_wait_ms"]["default"],
        3000
    );
    assert_eq!(
        shellcode_load.schema["properties"]["terminate"]["default"],
        false
    );
}

#[tokio::test]
async fn invoke_shellcode_plugins_maps_defaults_and_aliases() {
    let reg = PluginRegistry::with_builtins();
    let tasks = TaskManager::new(Duration::from_secs(60), 64);
    let session = fake_session();

    // Omitting mode honors schema default "spawn" instead of letting runtime fall back to "local".
    let out = reg
        .invoke(
            session.clone(),
            "post.shellcode_load",
            json!({ "shellcode_base64": "kJA=" }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["module"], "shellcode");
    assert_eq!(out["params"]["method"], "run");
    assert_eq!(
        out["params"]["args"],
        json!({ "shellcodeBase64": "kJA=", "type": "spawn" })
    );

    // Providing pid without explicit mode targets pid injection.
    let out = reg
        .invoke(
            session.clone(),
            "post.shellcode_load",
            json!({ "shellcode_base64": "kJA=", "pid": 4321 }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["params"]["args"]["type"], "pid");
    assert_eq!(out["params"]["args"]["pid"], 4321);

    // Full parameter mapping + execute_file alias compatibility.
    let out = reg
        .invoke(
            session.clone(),
            "post.shellcode_load",
            json!({
                "shellcode_base64": "kJA=",
                "mode": "spawn",
                "execute_file": r"C:\Windows\System32\notepad.exe",
                "read_wait_ms": 1500,
                "terminate": true
            }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(
        out["params"]["args"],
        json!({
            "shellcodeBase64": "kJA=",
            "type": "spawn",
            "excuteFile": r"C:\Windows\System32\notepad.exe",
            "readWaitTime": 1500,
            "terminate": true
        })
    );

    // PE / .NET inputs and conversion options are passed through to the runtime module.
    let out = reg
        .invoke(
            session.clone(),
            "post.shellcode_load",
            json!({
                "pe_base64": "TVqQAA==",
                "mode": "spawn",
                "excute_file": r"C:\Windows\System32\rundll32.exe",
                "read_wait_ms": 2000
            }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["params"]["args"]["peBase64"], "TVqQAA==");
    assert_eq!(out["params"]["args"]["type"], "spawn");

    let out = reg
        .invoke(
            session.clone(),
            "post.shellcode_load",
            json!({
                "assembly_file": r"C:\tmp\a.exe",
                "command_line": "-x 1",
                "bypass_amsi": true,
                "bypass_etw": false,
                "is64": true,
                "mode": "spawn"
            }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["params"]["args"]["assemblyFile"], r"C:\tmp\a.exe");
    assert_eq!(out["params"]["args"]["commandLine"], "-x 1");
    assert_eq!(out["params"]["args"]["bypassAmsi"], true);
    assert_eq!(out["params"]["args"]["bypassEtw"], false);
    assert_eq!(out["params"]["args"]["is64"], true);

    // java.module accepts shellcode and its exposed aliases.
    for module in ["shellcode", "shellcode_loader", "jna"] {
        let out = reg
            .invoke(
                session.clone(),
                "java.module",
                json!({
                    "module": module,
                    "method": "info"
                }),
                &tasks,
            )
            .await
            .unwrap();
        assert_eq!(out["module"], module);
        assert_eq!(out["params"]["method"], "info");
    }
}

#[tokio::test]
async fn invoke_sync_plugins_over_fake_session() {
    let reg = PluginRegistry::with_builtins();
    let tasks = TaskManager::new(Duration::from_secs(60), 64);
    let session = fake_session();

    let out = reg
        .invoke(
            session.clone(),
            "diag.echo",
            json!({"message": "hi"}),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["echo"]["message"], "hi");

    let out = reg
        .invoke(session.clone(), "sys.info", json!({}), &tasks)
        .await
        .unwrap();
    assert_eq!(out["hostname"], "fake");

    let out = reg
        .invoke(session.clone(), "sys.cmd", json!({"command": "id"}), &tasks)
        .await
        .unwrap();
    assert_eq!(out["stdout"], "out:id");

    let out = reg
        .invoke(session.clone(), "net.netstat", json!({}), &tasks)
        .await
        .unwrap();
    assert!(out["netstat"].as_str().unwrap().contains("8080"));

    let out = reg
        .invoke(
            session.clone(),
            "file.list",
            json!({"path": "/tmp"}),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["count"], 1);

    let out = reg
        .invoke(
            session.clone(),
            "file.read",
            json!({"path": "/etc/hosts"}),
            &tasks,
        )
        .await
        .unwrap();
    let data = b64_decode(out["data_b64"].as_str().unwrap()).unwrap();
    assert_eq!(data, b"data:/etc/hosts");

    let out = reg
        .invoke(
            session.clone(),
            "file.write",
            json!({"path": "/tmp/x", "data_b64": b64_encode(b"abc")}),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["ok"], true);

    let out = reg
        .invoke(
            session.clone(),
            "module.invoke",
            json!({"module": "database", "params_json": "{\"sql\":\"select 1\"}"}),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["module"], "database");

    let out = reg
        .invoke(
            session.clone(),
            "util.codec",
            json!({"codec": "xor", "mode": "encode", "key": "k", "data_b64": b64_encode(b"A")}),
            &tasks,
        )
        .await
        .unwrap();
    // Short xor keys are md5-expanded (Godzilla rule) and the XOR schedule starts at key[1].
    let xor_key = ws_traffic::normalize_xor_key(b"k");
    assert_eq!(
        out["out_b64"].as_str().unwrap(),
        b64_encode(&[b'A' ^ xor_key[1]])
    );

    assert!(reg
        .invoke(session.clone(), "nope", json!({}), &tasks)
        .await
        .is_err());
}

#[tokio::test]
async fn long_running_plugin_returns_task_and_pages() {
    let reg = PluginRegistry::with_builtins();
    let tasks = TaskManager::new(Duration::from_secs(60), 64);
    let session = fake_session();

    let out = reg
        .invoke(session.clone(), "diag.sleep", json!({"ms": 30}), &tasks)
        .await
        .unwrap();
    let task_id = out["task_id"].as_str().unwrap().to_string();
    assert_eq!(out["status"], "queued");
    for _ in 0..200 {
        if tasks.status(&task_id).unwrap().state == TaskState::Done {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let st = tasks.status(&task_id).unwrap();
    assert_eq!(st.state, TaskState::Done);
    assert_eq!(st.progress_done, 10);
    let page = tasks.page(&task_id, 0).unwrap();
    assert!(page.content.contains("slept_ms"));
}

#[tokio::test]
async fn ctx_exec_exposes_session_operations() {
    let session = fake_session();
    let ctx = PluginCtx::new(session);
    let res = ctx
        .exec(Operation::Cmd {
            command: "whoami".into(),
        })
        .await
        .unwrap();
    assert_eq!(
        res,
        OperationResult::Cmd {
            exit_code: 0,
            stdout: "out:whoami".into()
        }
    );
}

#[tokio::test]
async fn invoke_language_plugins_over_fake_session() {
    let reg = PluginRegistry::with_builtins();
    let tasks = TaskManager::new(Duration::from_secs(60), 64);
    let session = fake_session();

    for id in ["java.info", "dotnet.info", "netcore.info", "nodejs.info"] {
        let out = reg
            .invoke(session.clone(), id, json!({}), &tasks)
            .await
            .unwrap();
        assert_eq!(out["module"], "info");
        assert_eq!(out["params"]["method"], "basic");
        assert_eq!(out["params"]["args"], json!({}));
    }

    let out = reg
        .invoke(
            session.clone(),
            "java.module",
            json!({
                "module": "jvm_process",
                "method": "list",
                "args": { "verbose": true }
            }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["module"], "jvm_process");
    assert_eq!(out["params"]["method"], "list");
    assert_eq!(out["params"]["args"]["verbose"], true);

    // netcore.module forwards supported modules and rejects unsupported ones.
    let out = reg
        .invoke(
            session.clone(),
            "netcore.module",
            json!({
                "module": "cmdexec",
                "method": "exec",
                "args": { "cmd": "whoami" }
            }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["module"], "cmdexec");
    assert_eq!(out["params"]["method"], "exec");
    assert_eq!(out["params"]["args"]["cmd"], "whoami");
    let bad = reg
        .invoke(
            session.clone(),
            "netcore.module",
            json!({ "module": "screen", "method": "capture" }),
            &tasks,
        )
        .await;
    assert!(
        bad.is_err(),
        "netcore.module must reject unsupported modules"
    );

    let out = reg
        .invoke(
            session.clone(),
            "netcore.module",
            json!({ "module": "policyprobe", "method": "info" }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["module"], "policyprobe");
    assert_eq!(out["params"]["args"], json!({}));

    // Default args = {} when omitted
    let out = reg
        .invoke(
            session.clone(),
            "java.module",
            json!({
                "module": "info",
                "method": "basic"
            }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["module"], "info");
    assert_eq!(out["params"]["args"], json!({}));

    // Unsupported Java module rejected with Validation error
    let err = reg
        .invoke(
            session.clone(),
            "java.module",
            json!({
                "module": "not_a_java_module",
                "method": "run"
            }),
            &tasks,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, WsError::Validation(_)));

    let out = reg
        .invoke(
            session.clone(),
            "dotnet.module",
            json!({
                "module": "custom_clr_mod",
                "method": "exec",
                "args": { "flag": 1 }
            }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["module"], "custom_clr_mod");
    assert_eq!(out["params"]["method"], "exec");
    assert_eq!(out["params"]["args"]["flag"], 1);

    let out = reg
        .invoke(
            session.clone(),
            "nodejs.module",
            json!({
                "module": "vm_eval",
                "method": "run"
            }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["module"], "vm_eval");
    assert_eq!(out["params"]["method"], "run");
    assert_eq!(out["params"]["args"], json!({}));
}

type CallLog = Arc<Mutex<Vec<(String, Value)>>>;

struct MockTcpProxyDriver {
    calls: CallLog,
    delay: Duration,
}

#[async_trait]
impl RuntimeDriver for MockTcpProxyDriver {
    async fn execute(&self, _client: &ShellClient, op: Operation) -> WsResult<OperationResult> {
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        match op {
            Operation::ModuleInvoke {
                module,
                params_json,
            } => {
                let payload: Value = serde_json::from_str(&params_json).unwrap();
                self.calls
                    .lock()
                    .unwrap()
                    .push((module.clone(), payload.clone()));
                assert_eq!(module, "tcp_proxy");
                let method = payload["method"].as_str().unwrap_or("");
                match method {
                    "connect" => {
                        let port = payload["args"]["port"].as_u64().unwrap();
                        match port {
                            80 => Ok(OperationResult::Json {
                                json: json!({ "success": true, "channelId": "ch-80" }).to_string(),
                            }),
                            443 => Ok(OperationResult::Json {
                                json: json!({
                                    "success": false,
                                    "error": {
                                        "code": "ECONNREFUSED",
                                        "message": "connection refused"
                                    }
                                })
                                .to_string(),
                            }),
                            8000 => Err(WsError::Session("connect timeout".into())),
                            8001 => Ok(OperationResult::Json {
                                json: json!({ "channelId": "ch-8001" }).to_string(),
                            }),
                            8002 => Ok(OperationResult::Json {
                                json: json!({ "success": true }).to_string(),
                            }),
                            p => Ok(OperationResult::Json {
                                json: json!({ "success": true, "channelId": format!("ch-{p}") })
                                    .to_string(),
                            }),
                        }
                    }
                    "close" => Ok(OperationResult::Json {
                        json: json!({ "success": true }).to_string(),
                    }),
                    other => Err(WsError::Session(format!("unexpected method: {other}"))),
                }
            }
            other => Err(WsError::Session(format!("unexpected op: {other:?}"))),
        }
    }
}

fn mock_tcp_session(delay: Duration) -> (Arc<ShellSession>, CallLog) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let profile = ShellProfile {
        id: "s-net".into(),
        url: "http://127.0.0.1:1/none".into(),
        cryption: "xor".into(),
        ..Default::default()
    };
    let codec: Arc<dyn TrafficCodec> = find_codec(&profile.cryption).unwrap();
    let session = Arc::new(ShellSession::new(
        profile,
        codec,
        Arc::new(NullChannel),
        Arc::new(MockTcpProxyDriver {
            calls: calls.clone(),
            delay,
        }),
    ));
    (session, calls)
}

#[tokio::test]
async fn invoke_network_tcp_probe_and_port_scan_over_mock_session() {
    let reg = PluginRegistry::with_builtins();
    let tasks = TaskManager::new(Duration::from_secs(60), 4096);
    let (session, calls) = mock_tcp_session(Duration::ZERO);

    // tcp_probe open port -> connect + immediate close
    let out = reg
        .invoke(
            session.clone(),
            "network.tcp_probe",
            json!({ "host": "10.0.0.1", "port": 80 }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["ok"], true);
    assert_eq!(out["channelId"], "ch-80");
    assert!(out.get("error").is_none());
    {
        let log = calls.lock().unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].1["method"], "connect");
        assert_eq!(log[0].1["args"]["host"], "10.0.0.1");
        assert_eq!(log[0].1["args"]["port"], 80);
        assert_eq!(log[0].1["args"]["timeout"], 3000);
        assert_eq!(log[0].1["args"]["tls"], false);
        assert_eq!(log[1].1["method"], "close");
        assert_eq!(log[1].1["args"]["channelId"], "ch-80");
    }

    // tcp_probe closed port -> no close call
    calls.lock().unwrap().clear();
    let out = reg
        .invoke(
            session.clone(),
            "network.tcp_probe",
            json!({ "host": "10.0.0.1", "port": 443, "timeout_ms": 1200 }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["ok"], false);
    assert!(out.get("channelId").is_none());
    assert_eq!(out["error"], "ECONNREFUSED: connection refused");
    {
        let log = calls.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].1["method"], "connect");
        assert_eq!(log[0].1["args"]["timeout"], 1200);
    }

    // port_scan over mixed open/closed/error ports
    calls.lock().unwrap().clear();
    let out = reg
        .invoke(
            session.clone(),
            "network.port_scan",
            json!({ "host": "10.0.0.1", "ports": "80,443,8000-8002" }),
            &tasks,
        )
        .await
        .unwrap();
    assert_eq!(out["host"], "10.0.0.1");
    assert_eq!(out["open"], json!([80, 8001]));
    assert_eq!(out["closed"], json!([443, 8000, 8002]));
    let results = out["results"].as_array().unwrap();
    assert_eq!(results.len(), 5);
    assert_eq!(results[0], json!({ "port": 80, "open": true }));
    assert_eq!(results[1]["port"], 443);
    assert_eq!(results[1]["open"], false);
    assert_eq!(results[1]["error"], "ECONNREFUSED: connection refused");
    assert_eq!(results[2]["port"], 8000);
    assert_eq!(results[2]["open"], false);
    assert!(results[2]["error"]
        .as_str()
        .unwrap()
        .contains("connect timeout"));
    assert_eq!(results[3], json!({ "port": 8001, "open": true }));
    assert_eq!(results[4]["port"], 8002);
    assert_eq!(results[4]["open"], false);
    assert!(results[4]["error"].as_str().unwrap().contains("channelId"));

    // Verify 5 connects + 2 closes (for ch-80 and ch-8001) with default timeout 500
    {
        let log = calls.lock().unwrap();
        let connects: Vec<_> = log
            .iter()
            .filter(|(_, p)| p["method"] == "connect")
            .collect();
        let closes: Vec<_> = log
            .iter()
            .filter(|(_, p)| p["method"] == "close")
            .map(|(_, p)| p["args"]["channelId"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(connects.len(), 5);
        assert!(connects.iter().all(|(_, p)| p["args"]["timeout"] == 500));
        assert!(connects.iter().all(|(_, p)| p["args"]["tls"] == false));
        assert_eq!(closes, vec!["ch-80".to_string(), "ch-8001".to_string()]);
    }

    // Over-limit ports rejected with Validation error
    let err = reg
        .invoke(
            session.clone(),
            "network.port_scan",
            json!({ "host": "10.0.0.1", "ports": "1-201" }),
            &tasks,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, WsError::Validation(_)));
}

#[tokio::test]
async fn network_port_scan_reports_progress_and_supports_cancellation() {
    let reg = PluginRegistry::with_builtins();
    let tasks = TaskManager::new(Duration::from_secs(60), 4096);

    // 1. Progress reporting when executed asynchronously
    let (session, _calls) = mock_tcp_session(Duration::from_millis(2));
    let queued = reg
        .invoke(
            session,
            "network.port_scan",
            json!({ "host": "10.0.0.1", "ports": "80,443,8001", "async": true }),
            &tasks,
        )
        .await
        .unwrap();
    let task_id = queued["task_id"].as_str().unwrap().to_string();
    for _ in 0..200 {
        if tasks.status(&task_id).unwrap().state == TaskState::Done {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let st = tasks.status(&task_id).unwrap();
    assert_eq!(st.state, TaskState::Done);
    assert_eq!(st.progress_done, 3);
    assert_eq!(st.progress_total, Some(3));
    assert_eq!(st.message, "scanning");
    let page = tasks.page(&task_id, 0).unwrap();
    let parsed: Value = serde_json::from_str(&page.content).unwrap();
    assert_eq!(parsed["open"], json!([80, 8001]));
    assert_eq!(parsed["closed"], json!([443]));

    // 2. Cancellation halts scanning before all ports finish
    let (slow_session, slow_calls) = mock_tcp_session(Duration::from_millis(15));
    let queued = reg
        .invoke(
            slow_session,
            "network.port_scan",
            json!({ "host": "10.0.0.1", "ports": "9001-9020", "async": true }),
            &tasks,
        )
        .await
        .unwrap();
    let cancel_id = queued["task_id"].as_str().unwrap().to_string();
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(tasks.cancel(&cancel_id));
    for _ in 0..200 {
        let state = tasks.status(&cancel_id).unwrap().state;
        if matches!(
            state,
            TaskState::Cancelled | TaskState::Done | TaskState::Failed
        ) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let st = tasks.status(&cancel_id).unwrap();
    assert_eq!(st.state, TaskState::Cancelled);
    let connects = slow_calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, p)| p["method"] == "connect")
        .count();
    assert!(
        connects < 20,
        "expected cancellation to stop scan early, got {connects} connects"
    );
}

#[tokio::test]
async fn oa_config_decrypt_walks_remote_fs_and_decrypts_aes() {
    use std::collections::HashMap;

    use ws_core::blockcipher::{aes_cbc_encrypt, aes_ecb_encrypt};

    struct VfsDriver {
        files: HashMap<String, Vec<u8>>,
        dirs: HashMap<String, Vec<FileEntry>>,
    }

    #[async_trait]
    impl RuntimeDriver for VfsDriver {
        async fn execute(&self, _client: &ShellClient, op: Operation) -> WsResult<OperationResult> {
            match op {
                Operation::Info => Ok(OperationResult::Basic(BasicInfo {
                    os: "linux".into(),
                    user: "www".into(),
                    arch: "x86_64".into(),
                    hostname: "xxxoa".into(),
                })),
                Operation::FileList { path } => Ok(OperationResult::Files(
                    self.dirs.get(&path).cloned().unwrap_or_default(),
                )),
                Operation::FileRead { path } => match self.files.get(&path) {
                    Some(bytes) => Ok(OperationResult::FileData {
                        data_b64: b64_encode(bytes),
                    }),
                    None => Err(WsError::NotFound(format!("no such file: {path}"))),
                },
                other => Err(WsError::Validation(format!("unsupported op: {other:?}"))),
            }
        }
    }

    fn entry(name: &str, path: &str, is_dir: bool, size: u64) -> FileEntry {
        FileEntry {
            name: name.into(),
            path: path.into(),
            is_dir,
            size,
            ..Default::default()
        }
    }

    let key = b"0123456789abcdef";
    let iv = b"abcdef0123456789";
    let db_cipher = aes_cbc_encrypt(key, iv, b"S3cret!db#2026").unwrap();
    let db_b64 = b64_encode(&db_cipher);
    let db_ecb_cipher = aes_ecb_encrypt(key, b"TPlusEcbPass-987654").unwrap();
    let db_ecb_hex = hex::encode(&db_ecb_cipher);
    let whole_plain =
        "jdbc.url=jdbc:mysql://10.0.0.9:3306/xxxoa\njdbc.user=root\njdbc.password=WholeFilePass\n";
    let whole_cipher = aes_cbc_encrypt(key, iv, whole_plain.as_bytes()).unwrap();
    let whole_b64 = b64_encode(&whole_cipher);

    let key_file = format!(
        "aes.key = {}\naes.iv = {}\n",
        hex::encode(key),
        hex::encode(iv)
    );
    let db_file = format!(
        "db.url=jdbc:mysql://10.0.0.9:3306/xxxoa?useSSL=false\ndb.password={db_b64}\nencryptedSecret={db_ecb_hex}\n"
    );

    let mut files = HashMap::new();
    let base = "/opt/xxxoa";
    files.insert(
        format!("{base}/WEB-INF/classes/aes.properties"),
        key_file.into_bytes(),
    );
    files.insert(
        format!("{base}/WEB-INF/classes/db.properties"),
        db_file.into_bytes(),
    );
    files.insert(format!("{base}/config/app.conf"), whole_b64.into_bytes());

    let mut dirs = HashMap::new();
    dirs.insert(
        base.into(),
        vec![
            entry("WEB-INF", &format!("{base}/WEB-INF"), true, 0),
            entry("config", &format!("{base}/config"), true, 0),
        ],
    );
    dirs.insert(
        format!("{base}/WEB-INF"),
        vec![entry(
            "classes",
            &format!("{base}/WEB-INF/classes"),
            true,
            0,
        )],
    );
    dirs.insert(
        format!("{base}/WEB-INF/classes"),
        vec![
            entry(
                "aes.properties",
                &format!("{base}/WEB-INF/classes/aes.properties"),
                false,
                50,
            ),
            entry(
                "db.properties",
                &format!("{base}/WEB-INF/classes/db.properties"),
                false,
                120,
            ),
        ],
    );
    dirs.insert(
        format!("{base}/config"),
        vec![entry(
            "app.conf",
            &format!("{base}/config/app.conf"),
            false,
            100,
        )],
    );

    let profile = ShellProfile {
        id: "oa1".into(),
        url: "http://127.0.0.1:1/xxxoa".into(),
        cryption: "xor".into(),
        ..Default::default()
    };
    let codec: Arc<dyn TrafficCodec> = find_codec(&profile.cryption).unwrap();
    let session = Arc::new(ShellSession::new(
        profile,
        codec,
        Arc::new(NullChannel),
        Arc::new(VfsDriver { files, dirs }),
    ));
    let reg = PluginRegistry::with_builtins();
    let tasks = TaskManager::new(Duration::from_secs(60), 4096);

    let out = reg
        .invoke(
            session.clone(),
            "oa.config.decrypt",
            json!({ "dir": base, "depth": 3 }),
            &tasks,
        )
        .await
        .expect("oa.config.decrypt");
    assert_eq!(out["success"], json!(true), "{out}");
    assert_eq!(out["target_os"], json!("unix"));
    let keys = out["keys_found"].as_array().unwrap();
    assert!(keys
        .iter()
        .any(|k| k["encoding"] == "hex" && k["bits"] == 128));
    let values = out["decrypted_values"].as_array().unwrap();
    assert!(
        values
            .iter()
            .any(|v| v["plaintext"] == "S3cret!db#2026" && v["field"] == "db.password"),
        "{values:?}"
    );
    assert!(
        values
            .iter()
            .any(|v| v["plaintext"] == "TPlusEcbPass-987654" && v["field"] == "encryptedSecret"),
        "{values:?}"
    );
    let dec_files = out["decrypted_files"].as_array().unwrap();
    assert!(
        dec_files
            .iter()
            .any(|f| f["file"].as_str().unwrap().ends_with("app.conf")
                && f["plaintext"].as_str().unwrap().contains("WholeFilePass")),
        "{dec_files:?}"
    );
}
