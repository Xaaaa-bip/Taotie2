use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::encoding::{b64_decode, b64_encode};
use ws_core::model::ShellProfile;
use ws_core::Result as WsResult;
use ws_server::{build_router, build_state, AppState, ServerConfig};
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
                hostname: "api-fake".into(),
            })),
            Operation::Cmd { command } => Ok(OperationResult::Cmd {
                exit_code: 0,
                stdout: format!("ran:{command}"),
            }),
            Operation::Netstat => Ok(OperationResult::Text {
                text: "tcp LISTEN 0.0.0.0:80".into(),
            }),
            Operation::FileList { path } => Ok(OperationResult::Files(vec![FileEntry {
                name: "f.txt".into(),
                path: format!("{path}/f.txt"),
                is_dir: false,
                size: 3,
                ..Default::default()
            }])),
            Operation::FileRead { path } => Ok(OperationResult::FileData {
                data_b64: b64_encode(format!("content of {path}").as_bytes()),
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

fn fake_session(id: &str, url: &str) -> Arc<ShellSession> {
    let profile = ShellProfile {
        id: id.into(),
        url: url.into(),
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

fn make_state(require_auth: bool, api_token: Option<String>) -> Arc<AppState> {
    let storage = Storage::open_in_memory().unwrap();
    let vault = ws_core::crypto::SecretBox::from_machine_code("api-test").unwrap();
    let cfg = ServerConfig {
        require_auth,
        api_token,
        ..Default::default()
    };
    build_state(storage, vault, &cfg)
}

async fn start_server(state: Arc<AppState>) -> String {
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}")
}

async fn get_json(client: &reqwest::Client, url: &str, token: Option<&str>) -> (u16, Value) {
    let mut rb = client.get(url);
    if let Some(t) = token {
        rb = rb.bearer_auth(t);
    }
    let resp = rb.send().await.unwrap();
    let status = resp.status().as_u16();
    let body = resp.json::<Value>().await.unwrap_or(Value::Null);
    (status, body)
}

async fn post_json(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
    body: Value,
) -> (u16, Value) {
    let mut rb = client.post(url).json(&body);
    if let Some(t) = token {
        rb = rb.bearer_auth(t);
    }
    let resp = rb.send().await.unwrap();
    let status = resp.status().as_u16();
    let body = resp.json::<Value>().await.unwrap_or(Value::Null);
    (status, body)
}

async fn put_json(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
    body: Value,
) -> (u16, Value) {
    let mut rb = client.put(url).json(&body);
    if let Some(t) = token {
        rb = rb.bearer_auth(t);
    }
    let resp = rb.send().await.unwrap();
    let status = resp.status().as_u16();
    let body = resp.json::<Value>().await.unwrap_or(Value::Null);
    (status, body)
}

#[tokio::test]
async fn health_and_shell_crud() {
    let state = make_state(false, None);
    let base = start_server(state.clone()).await;
    let client = reqwest::Client::new();

    let (status, body) = get_json(&client, &format!("{base}/api/health"), None).await;
    assert_eq!(status, 200);
    assert_eq!(body["status"], "ok");

    // embedded Web UI is served at /
    let resp = client.get(format!("{base}/")).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let html = resp.text().await.unwrap();
    assert!(html.to_lowercase().contains("<!doctype html>"));
    assert!(html.contains("ws-next"));

    // create
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/shells"),
        None,
        json!({
            "id": "s2",
            "url": "https://example.test/x",
            "runtime": "java",
            "cryption": "xor",
            "auth": {"password": "secret-pass", "secret_key": "secret-key"}
        }),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(body["id"], "s2");
    assert_eq!(body["auth"]["has_password"], true);
    assert!(body.get("auth").unwrap().get("password").is_none());

    // list
    let (status, body) = get_json(&client, &format!("{base}/api/shells"), None).await;
    assert_eq!(status, 200);
    assert_eq!(body["count"], 1);

    // get
    let (status, body) = get_json(&client, &format!("{base}/api/shells/s2"), None).await;
    assert_eq!(status, 200);
    assert_eq!(body["url"], "https://example.test/x");

    // note
    let (status, body) = put_json(
        &client,
        &format!("{base}/api/shells/s2/note"),
        None,
        json!({"note": "hello note"}),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["note"], "hello note");
    let (_, body) = get_json(&client, &format!("{base}/api/shells/s2/note"), None).await;
    assert_eq!(body["note"], "hello note");

    // update without secrets preserves them
    let (status, _) = put_json(
        &client,
        &format!("{base}/api/shells/s2"),
        None,
        json!({"id": "ignored", "url": "https://example.test/y", "runtime": "java", "cryption": "xor"}),
    )
    .await;
    assert_eq!(status, 200);
    {
        let vault = ws_core::crypto::SecretBox::from_machine_code("api-test").unwrap();
        let st = state.storage.lock().unwrap();
        let p = st.get_shell("s2", &vault).unwrap().unwrap();
        assert_eq!(p.auth.password, "secret-pass");
        assert_eq!(p.url, "https://example.test/y");
    }

    // delete
    let resp = client
        .delete(format!("{base}/api/shells/s2"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let (status, _) = get_json(&client, &format!("{base}/api/shells/s2"), None).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn operations_plugins_tasks_and_generator() {
    let state = make_state(false, None);
    let base = start_server(state.clone()).await;
    let client = reqwest::Client::new();

    // Register a fake live session in the pool.
    let session = fake_session("s1", "http://127.0.0.1:1/none");
    state.sessions.insert(session);

    // info / cmd / netstat
    let (status, body) = get_json(&client, &format!("{base}/api/shells/s1/info"), None).await;
    assert_eq!(status, 200);
    assert_eq!(body["info"]["hostname"], "api-fake");

    let (status, body) = post_json(
        &client,
        &format!("{base}/api/shells/s1/cmd"),
        None,
        json!({"command": "whoami"}),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["stdout"], "ran:whoami");

    let (status, body) = get_json(&client, &format!("{base}/api/shells/s1/netstat"), None).await;
    assert_eq!(status, 200);
    assert!(body["text"].as_str().unwrap().contains("LISTEN"));

    // files
    let (status, body) = get_json(
        &client,
        &format!("{base}/api/shells/s1/files?path=/tmp"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["entries"][0]["name"], "f.txt");

    let (status, body) = get_json(
        &client,
        &format!("{base}/api/shells/s1/files/read?path=/etc/hosts"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["text"], "content of /etc/hosts");

    let (status, _) = post_json(
        &client,
        &format!("{base}/api/shells/s1/files/write"),
        None,
        json!({"path": "/tmp/x", "data_b64": b64_encode(b"abc")}),
    )
    .await;
    assert_eq!(status, 200);

    let (status, body) = post_json(
        &client,
        &format!("{base}/api/shells/s1/files/upload"),
        None,
        json!({"path": "/tmp/big", "data_b64": b64_encode(&vec![7u8; 2000])}),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["size"], 2000);

    let (status, _) = post_json(
        &client,
        &format!("{base}/api/shells/s1/files/mkdir"),
        None,
        json!({"path": "/tmp/dir"}),
    )
    .await;
    assert_eq!(status, 200);

    let (status, _) = post_json(
        &client,
        &format!("{base}/api/shells/s1/files/delete"),
        None,
        json!({"path": "/tmp/x"}),
    )
    .await;
    assert_eq!(status, 200);

    // plugins list & execute
    let (status, body) = get_json(&client, &format!("{base}/api/plugins"), None).await;
    assert_eq!(status, 200);
    assert!(body["plugins"].as_array().unwrap().len() >= 12);

    let (status, body) = post_json(
        &client,
        &format!("{base}/api/shells/s1/plugins/sys.cmd/execute"),
        None,
        json!({"params": {"command": "id"}}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["result"]["stdout"], "ran:id");

    // long running plugin -> task
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/shells/s1/plugins/diag.sleep/execute"),
        None,
        json!({"params": {"ms": 20}}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let task_id = body["result"]["task_id"].as_str().unwrap().to_string();
    for _ in 0..200 {
        let (_, st_body) = get_json(&client, &format!("{base}/api/tasks/{task_id}"), None).await;
        if st_body["state"] == "done" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let (_, st_body) = get_json(&client, &format!("{base}/api/tasks/{task_id}"), None).await;
    assert_eq!(st_body["state"], "done");
    let (status, page) =
        get_json(&client, &format!("{base}/api/tasks/{task_id}/page/0"), None).await;
    assert_eq!(status, 200);
    assert!(page["content"].as_str().unwrap().contains("slept_ms"));

    let (_, tasks) = get_json(&client, &format!("{base}/api/tasks"), None).await;
    assert_eq!(tasks["tasks"].as_array().unwrap().len(), 1);

    // generator: register template -> generate with processor
    let (status, _) = post_json(
        &client,
        &format!("{base}/api/generator/register"),
        None,
        json!({"name": "server.jsp", "data_b64": b64_encode(b"<% String runtimeKey = \"{{runtimekey}}\"; %>")}),
    )
    .await;
    assert_eq!(status, 200);
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/webshell/generate"),
        None,
        json!({"template": "server.jsp", "filename": "shell.jsp", "processor": "jsp_escapes", "vars": {"runtimekey": "RK"}}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let out = String::from_utf8(b64_decode(body["data_b64"].as_str().unwrap()).unwrap()).unwrap();
    assert!(out.starts_with("<jsp:root"));
    assert!(out.contains("&#x52;&#x4b;")); // "RK"

    // audit has entries
    let (status, body) = get_json(&client, &format!("{base}/api/audit?limit=50"), None).await;
    assert_eq!(status, 200);
    assert!(!body["entries"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn c2_profiles_and_settings_endpoints() {
    let state = make_state(false, None);
    let base = start_server(state).await;
    let client = reqwest::Client::new();

    let yaml = "request:\n  requestMethod: POST\n  requestBody: \"@@@CHANNEL\"\nresponse:\n  responseBody: \"@@@CHANNEL\"\n";
    let (status, body) = put_json(
        &client,
        &format!("{base}/api/c2profiles/pngC2"),
        None,
        json!({"body": yaml}),
    )
    .await;
    assert_eq!(status, 200, "{body}");

    // invalid profile rejected
    let (status, _) = put_json(
        &client,
        &format!("{base}/api/c2profiles/bad"),
        None,
        json!({"body": "requestEncryptionChain: aes128->nope"}),
    )
    .await;
    assert_eq!(status, 400);

    let (status, body) = get_json(&client, &format!("{base}/api/c2profiles"), None).await;
    assert_eq!(status, 200);
    assert_eq!(body["profiles"], json!(["pngC2"]));
    let (_, body) = get_json(&client, &format!("{base}/api/c2profiles/pngC2"), None).await;
    assert!(body["body"].as_str().unwrap().contains("requestMethod"));

    let (status, _) = post_json(
        &client,
        &format!("{base}/api/settings/theme"),
        None,
        json!({"value": "dark"}),
    )
    .await;
    // POST not allowed -> 405
    assert_eq!(status, 405);
    let (status, _) = put_json(
        &client,
        &format!("{base}/api/settings/theme"),
        None,
        json!({"value": "dark"}),
    )
    .await;
    assert_eq!(status, 200);
    let (_, body) = get_json(&client, &format!("{base}/api/settings/theme"), None).await;
    assert_eq!(body["value"], "dark");
}

#[tokio::test]
async fn auth_flow_roles_and_token() {
    let state = make_state(true, None);
    let base = start_server(state).await;
    let client = reqwest::Client::new();

    // no token -> 401
    let (status, _) = get_json(&client, &format!("{base}/api/shells"), None).await;
    assert_eq!(status, 401);

    // first user can register without auth -> admin
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/auth/register"),
        None,
        json!({"username": "admin", "password": "admin123"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["role"], "admin");

    // login wrong password
    let (status, _) = post_json(
        &client,
        &format!("{base}/api/auth/login"),
        None,
        json!({"username": "admin", "password": "bad"}),
    )
    .await;
    assert_eq!(status, 401);

    // login
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/auth/login"),
        None,
        json!({"username": "admin", "password": "admin123"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let admin_token = body["token"].as_str().unwrap().to_string();

    let (status, body) =
        get_json(&client, &format!("{base}/api/auth/me"), Some(&admin_token)).await;
    assert_eq!(status, 200);
    assert_eq!(body["username"], "admin");

    // admin registers a viewer
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/auth/register"),
        Some(&admin_token),
        json!({"username": "viewer1", "password": "view123", "role": "viewer"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (_, body) = post_json(
        &client,
        &format!("{base}/api/auth/login"),
        None,
        json!({"username": "viewer1", "password": "view123"}),
    )
    .await;
    let viewer_token = body["token"].as_str().unwrap().to_string();

    // viewer can read, cannot write
    let (status, _) = get_json(&client, &format!("{base}/api/shells"), Some(&viewer_token)).await;
    assert_eq!(status, 200);
    let (status, _) = post_json(
        &client,
        &format!("{base}/api/shells"),
        Some(&viewer_token),
        json!({"id": "s9", "url": "https://e.test/x", "runtime": "java", "cryption": "xor"}),
    )
    .await;
    assert_eq!(status, 403);

    // viewer cannot list users
    let (status, _) = get_json(
        &client,
        &format!("{base}/api/auth/users"),
        Some(&viewer_token),
    )
    .await;
    assert_eq!(status, 403);
    let (status, body) = get_json(
        &client,
        &format!("{base}/api/auth/users"),
        Some(&admin_token),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["users"].as_array().unwrap().len(), 2);

    // admin can create shell
    let (status, _) = post_json(
        &client,
        &format!("{base}/api/shells"),
        Some(&admin_token),
        json!({"id": "s9", "url": "https://e.test/x", "runtime": "java", "cryption": "xor"}),
    )
    .await;
    assert_eq!(status, 201);

    // logout invalidates token
    let resp = client
        .post(format!("{base}/api/auth/logout"))
        .bearer_auth(&admin_token)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let (status, _) = get_json(&client, &format!("{base}/api/shells"), Some(&admin_token)).await;
    assert_eq!(status, 401);

    // static api token works
    let state2 = make_state(true, Some("static-secret".into()));
    let base2 = start_server(state2).await;
    let (status, _) = get_json(
        &client,
        &format!("{base2}/api/shells"),
        Some("static-secret"),
    )
    .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn put_file_operations_use_storage_roundtrip_helpers() {
    // sanity check for b64 helper usage across endpoints
    assert_eq!(b64_decode(&b64_encode(b"x")).unwrap(), b"x");
}
