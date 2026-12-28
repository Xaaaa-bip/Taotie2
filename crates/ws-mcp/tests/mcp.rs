use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::encoding::b64_encode;
use ws_core::model::ShellProfile;
use ws_core::Result as WsResult;
use ws_mcp::{build_router, McpConfig, McpContext};
use ws_server::{build_state, AppState, ServerConfig};
use ws_shell::{
    BasicInfo, FileEntry, Operation, OperationResult, RuntimeDriver, ShellClient, ShellSession,
};
use ws_storage::Storage;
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
                hostname: "mcp-fake".into(),
            })),
            Operation::Cmd { command } => Ok(OperationResult::Cmd {
                exit_code: 0,
                stdout: format!("ran:{command}"),
            }),
            Operation::Netstat => Ok(OperationResult::Text {
                text: "LISTEN 0.0.0.0:443".into(),
            }),
            Operation::FileList { path } => Ok(OperationResult::Files(vec![FileEntry {
                name: "a".into(),
                path: format!("{path}/a"),
                is_dir: false,
                size: 1,
                ..Default::default()
            }])),
            Operation::FileRead { path } => Ok(OperationResult::FileData {
                data_b64: b64_encode(format!("read:{path}").as_bytes()),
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

fn fake_session(id: &str) -> Arc<ShellSession> {
    let profile = ShellProfile {
        id: id.into(),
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

fn make_state() -> Arc<AppState> {
    let storage = Storage::open_in_memory().unwrap();
    let vault = ws_core::crypto::SecretBox::from_machine_code("mcp-test").unwrap();
    let state = build_state(storage, vault, &ServerConfig::default());
    state.generator.lock().unwrap().register_template(
        "server.jsp",
        b"<% String k = \"{{runtimekey}}\"; %>".to_vec(),
    );
    state.sessions.insert(fake_session("s1"));
    state
}

async fn start_mcp(state: Arc<AppState>, cfg: McpConfig) -> String {
    let ctx = McpContext::new(state, cfg);
    let app = build_router(ctx);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}")
}

async fn rpc(
    client: &reqwest::Client,
    base: &str,
    token: Option<&str>,
    body: Value,
) -> (u16, Value) {
    let mut rb = client.post(format!("{base}/mcp")).json(&body);
    if let Some(t) = token {
        rb = rb.bearer_auth(t);
    }
    let resp = rb.send().await.unwrap();
    let status = resp.status().as_u16();
    let v = resp.json::<Value>().await.unwrap_or(Value::Null);
    (status, v)
}

fn parse_envelope(resp: &Value) -> Value {
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap()
}

fn b64_decode_str(s: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(s).unwrap()
}

#[tokio::test]
async fn mcp_auth_initialize_and_tools_list() {
    let state = make_state();
    let base = start_mcp(
        state,
        McpConfig {
            token: Some("mcp-secret".into()),
            ..Default::default()
        },
    )
    .await;
    let client = reqwest::Client::new();

    // no token -> 401
    let (status, _) = rpc(
        &client,
        &base,
        None,
        json!({"jsonrpc":"2.0","id":1,"method":"ping"}),
    )
    .await;
    assert_eq!(status, 401);
    // wrong token -> 401
    let (status, _) = rpc(
        &client,
        &base,
        Some("wrong"),
        json!({"jsonrpc":"2.0","id":1,"method":"ping"}),
    )
    .await;
    assert_eq!(status, 401);

    let (status, body) = rpc(
        &client,
        &base,
        Some("mcp-secret"),
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["result"]["serverInfo"]["name"], "ws-next");
    assert_eq!(body["result"]["protocolVersion"], "2025-03-26");

    // notification -> 202, no body
    let resp = client
        .post(format!("{base}/mcp"))
        .bearer_auth("mcp-secret")
        .json(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 202);

    let (status, body) = rpc(
        &client,
        &base,
        Some("mcp-secret"),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    assert_eq!(status, 200);
    let tools = body["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for expected in [
        "shell.cmd",
        "shell.files.write",
        "plugin.invoke",
        "webshell.generate",
        "task.status",
        "diag.echo",
        "sys.cmd",
        "sys.info",
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }
    let cmd = tools.iter().find(|t| t["name"] == "shell.cmd").unwrap();
    assert_eq!(cmd["annotations"]["readOnlyHint"], false);
    assert_eq!(
        cmd["inputSchema"]["required"],
        json!(["shell_id", "command"])
    );

    // unknown method -> -32601
    let (_, body) = rpc(
        &client,
        &base,
        Some("mcp-secret"),
        json!({"jsonrpc":"2.0","id":3,"method":"nope"}),
    )
    .await;
    assert_eq!(body["error"]["code"], -32601);

    // health endpoint is open
    let resp = client.get(format!("{base}/health")).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let health: Value = resp.json().await.unwrap();
    assert_eq!(health["status"], "ok");
}

#[tokio::test]
async fn mcp_tools_call_core_plugin_tasks_and_generate() {
    let state = make_state();
    let base = start_mcp(state, McpConfig::default()).await;
    let client = reqwest::Client::new();

    // core tool: shell.cmd
    let (_, body) = rpc(
        &client,
        &base,
        None,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"shell.cmd","arguments":{"shell_id":"s1","command":"whoami"}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], false);
    let env = parse_envelope(&body);
    assert_eq!(env["untrusted"], true);
    assert_eq!(env["tool"], "shell.cmd");
    assert_eq!(env["result"]["stdout"], "ran:whoami");

    // plugin tool directly: sys.info
    let (_, body) = rpc(
        &client,
        &base,
        None,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sys.info","arguments":{"shell_id":"s1"}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], false);
    let env = parse_envelope(&body);
    assert_eq!(env["result"]["hostname"], "mcp-fake");

    // plugin.invoke
    let (_, body) = rpc(
        &client,
        &base,
        None,
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"plugin.invoke","arguments":{"shell_id":"s1","plugin":"sys.cmd","params":{"command":"id"}}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], false);
    assert_eq!(parse_envelope(&body)["result"]["stdout"], "ran:id");

    // long running plugin -> task
    let (_, body) = rpc(
        &client,
        &base,
        None,
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"diag.sleep","arguments":{"shell_id":"s1","ms":20}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], false);
    let task_id = parse_envelope(&body)["result"]["task_id"]
        .as_str()
        .unwrap()
        .to_string();
    for _ in 0..200 {
        let (_, body) = rpc(
            &client,
            &base,
            None,
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"task.status","arguments":{"task_id": task_id}}}),
        )
        .await;
        if parse_envelope(&body)["result"]["state"] == "done" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let (_, body) = rpc(
        &client,
        &base,
        None,
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"task.status","arguments":{"task_id": task_id}}}),
    )
    .await;
    assert_eq!(parse_envelope(&body)["result"]["state"], "done");

    let (_, body) = rpc(
        &client,
        &base,
        None,
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"task.page","arguments":{"task_id": task_id, "page": 0}}}),
    )
    .await;
    assert!(parse_envelope(&body)["result"]["content"]
        .as_str()
        .unwrap()
        .contains("slept_ms"));

    // webshell.generate
    let (_, body) = rpc(
        &client,
        &base,
        None,
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"webshell.generate","arguments":{"template":"server.jsp","filename":"x.jsp","processor":"jsp_escapes","vars":{"runtimekey":"MCPK"}}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], false);
    let env = parse_envelope(&body);
    let out =
        String::from_utf8(b64_decode_str(env["result"]["data_b64"].as_str().unwrap())).unwrap();
    assert!(out.starts_with("<jsp:root"));

    // unknown tool -> isError
    let (_, body) = rpc(
        &client,
        &base,
        None,
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"no.such.tool","arguments":{}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], true);
}

#[tokio::test]
async fn mcp_read_only_blocks_mutating_tools() {
    let state = make_state();
    let base = start_mcp(
        state,
        McpConfig {
            read_only: true,
            token: Some("t".into()),
            ..Default::default()
        },
    )
    .await;
    let client = reqwest::Client::new();

    // read-only plugin allowed
    let (_, body) = rpc(
        &client,
        &base,
        Some("t"),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"diag.echo","arguments":{"shell_id":"s1","message":"x"}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], false);

    // mutating plugin blocked
    let (_, body) = rpc(
        &client,
        &base,
        Some("t"),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sys.cmd","arguments":{"shell_id":"s1","command":"id"}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], true);
    assert!(parse_envelope(&body)["error"]
        .as_str()
        .unwrap()
        .contains("read-only"));

    // mutating core tool blocked
    let (_, body) = rpc(
        &client,
        &base,
        Some("t"),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"shell.files.write","arguments":{"shell_id":"s1","path":"/x","data_b64":"QQ=="}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], true);

    // read-only core tool allowed
    let (_, body) = rpc(
        &client,
        &base,
        Some("t"),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"shell.info","arguments":{"shell_id":"s1"}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], false);
}

#[tokio::test]
async fn mcp_allowed_hosts_and_origins() {
    let state = make_state();
    let base = start_mcp(
        state,
        McpConfig {
            allowed_hosts: vec!["only.example".into()],
            allowed_origins: vec!["https://ui.example".into()],
            token: Some("t".into()),
            ..Default::default()
        },
    )
    .await;
    let client = reqwest::Client::new();

    // default Host (127.0.0.1) is rejected
    let (status, _) = rpc(
        &client,
        &base,
        Some("t"),
        json!({"jsonrpc":"2.0","id":1,"method":"ping"}),
    )
    .await;
    assert_eq!(status, 403);

    // allowed Host, no Origin -> ok
    let resp = client
        .post(format!("{base}/mcp"))
        .header("host", "only.example")
        .bearer_auth("t")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);

    // allowed Host + disallowed Origin -> 403
    let resp = client
        .post(format!("{base}/mcp"))
        .header("host", "only.example")
        .header("origin", "https://evil.example")
        .bearer_auth("t")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 403);

    // allowed Host + allowed Origin -> 200
    let resp = client
        .post(format!("{base}/mcp"))
        .header("host", "only.example")
        .header("origin", "https://ui.example")
        .bearer_auth("t")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
}

#[tokio::test]
async fn mcp_legacy_sse_flow() {
    let state = make_state();
    let base = start_mcp(
        state,
        McpConfig {
            token: Some("sse-token".into()),
            ..Default::default()
        },
    )
    .await;
    let client = reqwest::Client::new();

    let mut resp = client
        .get(format!("{base}/sse"))
        .bearer_auth("sse-token")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    assert!(resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .contains("text/event-stream"));

    // First event: endpoint with sessionId
    let chunk = resp.chunk().await.unwrap().unwrap();
    let text = String::from_utf8_lossy(&chunk).into_owned();
    assert!(text.contains("event: endpoint"), "chunk: {text}");
    let sid = text.split("sessionId=").nth(1).unwrap().trim().to_string();
    assert!(!sid.is_empty());

    // POST message -> response arrives on SSE stream
    let r = client
        .post(format!("{base}/message?sessionId={sid}"))
        .bearer_auth("sse-token")
        .json(&json!({"jsonrpc":"2.0","id":42,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 200);

    let mut collected = String::new();
    for _ in 0..10 {
        let chunk = resp.chunk().await.unwrap();
        match chunk {
            Some(c) => {
                collected.push_str(&String::from_utf8_lossy(&c));
                if collected.contains("\"id\":42") {
                    break;
                }
            }
            None => break,
        }
    }
    assert!(collected.contains("\"id\":42"), "collected: {collected}");
    assert!(collected.contains("\"result\""), "collected: {collected}");

    // unknown session -> 404
    let r = client
        .post(format!("{base}/message?sessionId=missing"))
        .bearer_auth("sse-token")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 404);
}

#[tokio::test]
async fn mcp_disabled_tools_are_hidden_and_rejected() {
    let state = make_state();
    let ctx = McpContext::new(
        state,
        McpConfig {
            token: Some("t".into()),
            ..Default::default()
        },
    );
    ctx.set_disabled_tools(vec!["shell.cmd".to_string()]);
    let app = build_router(ctx);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let (status, body) = rpc(
        &client,
        &base,
        Some("t"),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let names: Vec<&str> = body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"health"));
    assert!(!names.contains(&"shell.cmd"));

    let (_, body) = rpc(
        &client,
        &base,
        Some("t"),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"shell.cmd","arguments":{"shell_id":"s1","command":"id"}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], true, "{body}");
    let env = parse_envelope(&body);
    assert!(env["error"].as_str().unwrap_or("").contains("disabled"));
}

fn find_test_sidecar() -> Option<std::path::PathBuf> {
    let name = if cfg!(windows) {
        "ws-sidecar-echo.exe"
    } else {
        "ws-sidecar-echo"
    };
    let exe = std::env::current_exe().ok()?;
    for anc in exe.ancestors() {
        let cand = anc.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

#[tokio::test]
async fn external_plugins_expose_ext_tools_over_mcp() {
    use ws_plugin::PluginHost;

    let Some(sidecar) = find_test_sidecar() else {
        eprintln!("ws-sidecar-echo binary not built; skipping external plugin MCP test");
        return;
    };
    let root = std::env::temp_dir().join(format!(
        "ws-mcp-ext-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let plugins_dir = root.join("plugins");
    let pdir = plugins_dir.join("echo");
    std::fs::create_dir_all(&pdir).unwrap();
    let manifest = format!(
        "id = \"echo.plugin\"\nname = \"Echo Plugin\"\napi_version = 1\nfamilies = [\"java\", \"net_core\"]\n\n[entry]\nkind = \"sidecar\"\ncommand = ['{}']\n\n[[tools]]\nid = \"echo.echo\"\nname = \"Echo\"\ndescription = \"Echo args\"\naccess = \"read_only\"\nschema = {{ type = \"object\", properties = {{ text = {{ type = \"string\" }} }} }}\n",
        sidecar.display()
    );
    std::fs::write(pdir.join("plugin.toml"), manifest).unwrap();

    let host = PluginHost::new(&plugins_dir);
    assert_eq!(
        host.snapshot().plugins.len(),
        1,
        "errors: {:?}",
        host.snapshot().errors
    );
    let ctx = McpContext::new(
        make_state(),
        McpConfig {
            token: Some("t".into()),
            ..Default::default()
        },
    );
    ctx.set_external_host(host);
    let app = build_router(ctx);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    let (status, body) = rpc(
        &client,
        &base,
        Some("t"),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let tool = body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ext.echo.echo")
        .unwrap_or_else(|| panic!("ext tool missing: {body}"));
    assert_eq!(tool["annotations"]["readOnlyHint"], json!(true));
    assert_eq!(
        tool["inputSchema"]["properties"]["text"]["type"],
        json!("string")
    );

    let (_, body) = rpc(
        &client,
        &base,
        Some("t"),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"ext.echo.echo","arguments":{"text":"hi-from-mcp","shell_id":"s1"}}}),
    )
    .await;
    assert_eq!(body["result"]["isError"], false, "{body}");
    let env = parse_envelope(&body);
    assert_eq!(env["result"]["echo"]["text"], json!("hi-from-mcp"), "{env}");
    assert_eq!(env["result"]["context"]["source"], json!("mcp"), "{env}");
    assert_eq!(env["result"]["context"]["shell_id"], json!("s1"), "{env}");

    // Disabling via MCP tool filter hides and rejects the external tool.
    let _ = std::fs::remove_dir_all(&root);
}
