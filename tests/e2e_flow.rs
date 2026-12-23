//! Workspace-level end-to-end integration test covering:
//! a) Temp SQLite (`ws_storage::Storage::open`) + `ws-server` on an ephemeral port
//! b) Auth registration & login over REST (`require_auth = true`)
//! c) Shell CRUD (pointing at `mock_runtime` via `payload = "json"`) -> test/info ->
//!    cmd -> netstat -> file mkdir/write/list/read/delete -> plugin (`diag.echo`) ->
//!    long-running plugin (`diag.sleep`) + task polling -> self-developed template
//!    rendering (`assets/templates/wsnext/java/payload.tpl`) -> audit verification

mod mock_runtime;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use uuid::Uuid;

use ws_core::crypto::SecretBox;
use ws_core::encoding::{b64_decode, b64_encode};
use ws_generator::{render_template, Vars};
use ws_server::{build_router, build_state, ServerConfig};
use ws_storage::Storage;

struct TempDbGuard {
    path: PathBuf,
}

impl TempDbGuard {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("ws-next-e2e-{}.sqlite", Uuid::new_v4()));
        Self { path }
    }
}

impl Drop for TempDbGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let base = self.path.to_string_lossy();
        let _ = fs::remove_file(format!("{base}-wal"));
        let _ = fs::remove_file(format!("{base}-shm"));
    }
}

async fn get_json(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
) -> Result<(u16, Value)> {
    let mut rb = client.get(url);
    if let Some(t) = token {
        rb = rb.bearer_auth(t);
    }
    let resp = rb.send().await?;
    let status = resp.status().as_u16();
    let body = resp.json::<Value>().await.unwrap_or(Value::Null);
    Ok((status, body))
}

async fn post_json(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
    body: Value,
) -> Result<(u16, Value)> {
    let mut rb = client.post(url).json(&body);
    if let Some(t) = token {
        rb = rb.bearer_auth(t);
    }
    let resp = rb.send().await?;
    let status = resp.status().as_u16();
    let body = resp.json::<Value>().await.unwrap_or(Value::Null);
    Ok((status, body))
}

#[tokio::test]
async fn e2e_flow_full_stack() -> Result<()> {
    // -----------------------------------------------------------------------
    // a) Spawn mock runtime + initialize temp SQLite & ws-server on random port
    // -----------------------------------------------------------------------
    let mock = mock_runtime::spawn().await;
    let db = TempDbGuard::new();
    let storage = Storage::open(&db.path).context("open temp sqlite storage")?;
    let vault = SecretBox::from_machine_code("ws-e2e-tests").context("init vault")?;
    let cfg = ServerConfig {
        require_auth: true,
        ..Default::default()
    };
    let state = build_state(storage, vault, &cfg);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let server_addr = listener.local_addr()?;
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, build_router(state)).await;
    });
    let base = format!("http://{server_addr}");
    let client = reqwest::Client::new();

    let (status, health) = get_json(&client, &format!("{base}/api/health"), None).await?;
    assert_eq!(status, 200, "health failed: {health}");
    assert_eq!(health["status"], "ok");

    // -----------------------------------------------------------------------
    // b) Auth: enforce 401 -> register first admin user -> login -> /me
    // -----------------------------------------------------------------------
    let (status, _) = get_json(&client, &format!("{base}/api/shells"), None).await?;
    assert_eq!(status, 401, "expected unauthorized without bearer token");

    let (status, reg) = post_json(
        &client,
        &format!("{base}/api/auth/register"),
        None,
        json!({ "username": "admin", "password": "e2e-password-123" }),
    )
    .await?;
    assert_eq!(status, 200, "register failed: {reg}");
    assert_eq!(reg["username"], "admin");
    assert_eq!(reg["role"], "admin");

    let (status, login) = post_json(
        &client,
        &format!("{base}/api/auth/login"),
        None,
        json!({ "username": "admin", "password": "e2e-password-123" }),
    )
    .await?;
    assert_eq!(status, 200, "login failed: {login}");
    let token = login["token"]
        .as_str()
        .ok_or_else(|| anyhow!("missing token in login response"))?
        .to_string();

    let (status, me) = get_json(&client, &format!("{base}/api/auth/me"), Some(&token)).await?;
    assert_eq!(status, 200, "me failed: {me}");
    assert_eq!(me["username"], "admin");

    // -----------------------------------------------------------------------
    // c) Shell lifecycle -> ops -> files -> plugins -> task polling -> generator -> audit
    // -----------------------------------------------------------------------
    let shell_id = "e2e-shell";
    let (status, created) = post_json(
        &client,
        &format!("{base}/api/shells"),
        Some(&token),
        json!({
            "id": shell_id,
            "url": mock.url(),
            "runtime": "java",
            "payload": "json",
            "cryption": mock_runtime::CRYPTION,
            "auth": {
                "password": mock_runtime::PASSWORD,
                "secret_key": mock_runtime::SECRET_KEY
            },
            "req_left": mock_runtime::REQ_LEFT,
            "req_right": mock_runtime::REQ_RIGHT
        }),
    )
    .await?;
    assert_eq!(status, 201, "create shell failed: {created}");
    assert_eq!(created["id"], shell_id);

    // test & info
    let (status, tested) = post_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/test"),
        Some(&token),
        json!({}),
    )
    .await?;
    assert_eq!(status, 200, "test shell failed: {tested}");
    assert_eq!(tested["connected"], true);
    assert_eq!(tested["info"]["hostname"], "mock-host");

    let (status, info) = get_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/info"),
        Some(&token),
    )
    .await?;
    assert_eq!(status, 200, "shell info failed: {info}");
    assert_eq!(info["info"]["os"], "linux");
    assert_eq!(info["info"]["user"], "www-data");

    // cmd & netstat
    let (status, cmd) = post_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/cmd"),
        Some(&token),
        json!({ "command": "whoami" }),
    )
    .await?;
    assert_eq!(status, 200, "cmd failed: {cmd}");
    assert_eq!(cmd["exit_code"], 0);
    assert_eq!(cmd["stdout"], "ran:whoami");

    let (status, netstat) = get_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/netstat"),
        Some(&token),
    )
    .await?;
    assert_eq!(status, 200, "netstat failed: {netstat}");
    assert!(netstat["text"]
        .as_str()
        .unwrap_or_default()
        .contains("LISTEN 0.0.0.0:80"));

    // file mkdir / write / list / read / delete
    let dir = "/tmp/e2e";
    let file_path = "/tmp/e2e/hello.txt";
    let payload_text = "hello from e2e_flow";

    let (status, mk) = post_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/files/mkdir"),
        Some(&token),
        json!({ "path": dir }),
    )
    .await?;
    assert_eq!(status, 200, "mkdir failed: {mk}");

    let (status, wr) = post_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/files/write"),
        Some(&token),
        json!({
            "path": file_path,
            "data_b64": b64_encode(payload_text.as_bytes()),
        }),
    )
    .await?;
    assert_eq!(status, 200, "file write failed: {wr}");
    assert_eq!(wr["ok"], true);

    let (status, list) = get_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/files?path={dir}"),
        Some(&token),
    )
    .await?;
    assert_eq!(status, 200, "file list failed: {list}");
    let entries = list["entries"]
        .as_array()
        .ok_or_else(|| anyhow!("missing entries array"))?;
    assert!(entries.iter().any(|e| e["path"] == file_path));

    let (status, rd) = get_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/files/read?path={file_path}"),
        Some(&token),
    )
    .await?;
    assert_eq!(status, 200, "file read failed: {rd}");
    assert_eq!(rd["text"], payload_text);

    let (status, del) = post_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/files/delete"),
        Some(&token),
        json!({ "path": file_path }),
    )
    .await?;
    assert_eq!(status, 200, "file delete failed: {del}");
    assert_eq!(del["ok"], true);

    // plugin execution: diag.echo
    let (status, echo) = post_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/plugins/diag.echo/execute"),
        Some(&token),
        json!({ "params": { "message": "hello-e2e" } }),
    )
    .await?;
    assert_eq!(status, 200, "diag.echo failed: {echo}");
    assert_eq!(echo["plugin"], "diag.echo");
    assert_eq!(echo["result"]["echo"]["message"], "hello-e2e");

    // long-running plugin -> task polling
    let (status, sleep) = post_json(
        &client,
        &format!("{base}/api/shells/{shell_id}/plugins/diag.sleep/execute"),
        Some(&token),
        json!({ "params": { "ms": 20 } }),
    )
    .await?;
    assert_eq!(status, 200, "diag.sleep failed: {sleep}");
    let task_id = sleep["result"]["task_id"]
        .as_str()
        .ok_or_else(|| anyhow!("missing task_id"))?
        .to_string();

    let mut final_state = String::new();
    for _ in 0..200 {
        let (st_code, st_body) = get_json(
            &client,
            &format!("{base}/api/tasks/{task_id}"),
            Some(&token),
        )
        .await?;
        assert_eq!(st_code, 200, "task status failed: {st_body}");
        final_state = st_body["state"].as_str().unwrap_or_default().to_string();
        if final_state == "done" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(final_state, "done", "task {task_id} did not finish");

    let (status, page) = get_json(
        &client,
        &format!("{base}/api/tasks/{task_id}/page/0"),
        Some(&token),
    )
    .await?;
    assert_eq!(status, 200, "task page failed: {page}");
    assert!(page["content"]
        .as_str()
        .unwrap_or_default()
        .contains("slept_ms"));

    let (status, tasks) = get_json(&client, &format!("{base}/api/tasks"), Some(&token)).await?;
    assert_eq!(status, 200, "list tasks failed: {tasks}");
    assert_eq!(tasks["tasks"].as_array().map(Vec::len), Some(1));

    // generator: render the self-developed template directly via Vars + via REST API
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .ok_or_else(|| anyhow!("tests/ has no parent directory"))?;
    let template_path = workspace_root.join("assets/templates/wsnext/java/payload.tpl");
    let template_src = fs::read_to_string(&template_path)
        .with_context(|| format!("read template {}", template_path.display()))?;

    let vars = Vars::with_core_keys(mock_runtime::SECRET_KEY, mock_runtime::PASSWORD, "E2E_RK")
        .set("globalCode", "// e2e-global")
        .set("requestChannel", "// e2e-request")
        .set("requestDecryptionChain", "// e2e-decrypt")
        .set("runtimeBootstrap", "// e2e-boot")
        .set("responseEncryptionChain", "// e2e-encrypt")
        .set("responseChannel", "// e2e-response");
    let direct_rendered = render_template(&template_src, &vars);
    assert!(direct_rendered.contains("// e2e-global"));
    assert!(direct_rendered.contains("// e2e-boot"));
    assert!(!direct_rendered.contains("{{"));

    let (status, gen_reg) = post_json(
        &client,
        &format!("{base}/api/generator/register"),
        Some(&token),
        json!({
            "name": "wsnext/java/payload.tpl",
            "data_b64": b64_encode(template_src.as_bytes()),
        }),
    )
    .await?;
    assert_eq!(status, 200, "generator register failed: {gen_reg}");

    let (status, generated) = post_json(
        &client,
        &format!("{base}/api/webshell/generate"),
        Some(&token),
        json!({
            "template": "wsnext/java/payload.tpl",
            "filename": "e2e_server.jsp",
            "processor": "none",
            "vars": {
                "globalCode": "// e2e-global",
                "requestChannel": "// e2e-request",
                "requestDecryptionChain": "// e2e-decrypt",
                "runtimeBootstrap": "// e2e-boot",
                "responseEncryptionChain": "// e2e-encrypt",
                "responseChannel": "// e2e-response"
            }
        }),
    )
    .await?;
    assert_eq!(status, 200, "webshell generate failed: {generated}");
    let out_bytes = b64_decode(
        generated["data_b64"]
            .as_str()
            .ok_or_else(|| anyhow!("missing data_b64"))?,
    )?;
    let out_text = String::from_utf8(out_bytes)?;
    assert_eq!(out_text, direct_rendered);

    // audit verification
    let (status, audit) = get_json(
        &client,
        &format!("{base}/api/audit?limit=100"),
        Some(&token),
    )
    .await?;
    assert_eq!(status, 200, "audit failed: {audit}");
    let actions: HashSet<&str> = audit["entries"]
        .as_array()
        .ok_or_else(|| anyhow!("missing audit entries"))?
        .iter()
        .filter_map(|e| e["action"].as_str())
        .collect();
    for expected in [
        "auth.register",
        "auth.login",
        "shell.create",
        "shell.test",
        "shell.exec",
        "file.mkdir",
        "file.write",
        "file.delete",
        "plugin.invoke",
        "generator.register",
        "generator.generate",
    ] {
        assert!(
            actions.contains(expected),
            "missing audit action '{expected}' in {actions:?}"
        );
    }

    // shutdown ephemeral servers
    server_handle.abort();
    mock.handle.abort();
    Ok(())
}
