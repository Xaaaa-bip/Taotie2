//! Comprehensive unit tests for the in-process desktop backend.
//!
//! All tests use in-memory SQLite or unique temporary directories under `std::env::temp_dir()`
//! and NEVER touch the user's real `%APPDATA%\ws-next\data.db`.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use base64::Engine as _;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::backend::auth::{pbkdf2_hmac_sha256, verify_password};
use crate::backend::files::{normalize_remote_path, parse_zip_central_directory};
use crate::backend::ops::decode_b64_text;
use crate::backend::types::*;
use crate::backend::BackendHandle;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("ws-desktop-{prefix}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn login_admin(handle: &BackendHandle) {
    let resp = handle
        .login("admin", "admin123")
        .wait_blocking()
        .expect("default admin login must succeed");
    assert_eq!(resp.username, "admin");
    assert_eq!(resp.role, "admin");
}

fn sample_profile(id: &str, url: &str) -> ShellProfile {
    ShellProfile {
        id: id.to_string(),
        url: url.to_string(),
        runtime: RuntimeKind::Java,
        server_mode: ServerMode::Mini,
        payload: "json".to_string(),
        cryption: "xor".to_string(),
        encoding: TextEncoding::Utf8,
        auth: ShellAuth {
            password: "pass".to_string(),
            secret_key: "secret-1234".to_string(),
            runtime_key: "rt-key".to_string(),
        },
        headers: vec![("X-Custom".to_string(), "1".to_string())],
        req_left: String::new(),
        req_right: String::new(),
        c2_profile: String::new(),
        proxy: ProxyConfig {
            kind: "off".to_string(),
            host: String::new(),
            port: 0,
            username: String::new(),
            password: "proxy-secret".to_string(),
        },
        timeouts: Timeouts::default(),
        chunk: ChunkConfig {
            upload_bytes: 4,
            download_bytes: 4,
        },
        err_retry_num: 0,
        remark: "mock-shell".to_string(),
        note: "initial note".to_string(),
        env: BTreeMap::new(),
        extras: Value::Null,
    }
}

struct LoopbackServer {
    addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    written_files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn start_loopback_http_server() -> LoopbackServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(false).ok();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = stop.clone();
    let files: Arc<Mutex<BTreeMap<String, Vec<u8>>>> = Arc::new(Mutex::new(BTreeMap::new()));
    let files_c = files.clone();
    let terminal_out: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(b"Welcome\n".to_vec()));
    let term_c = terminal_out.clone();
    let term_delayed_polls: Arc<Mutex<u8>> = Arc::new(Mutex::new(0));
    let term_delayed_c = term_delayed_polls.clone();

    let join = thread::spawn(move || {
        let codec = ws_traffic::find_codec("xor").unwrap();
        let ctx = ws_traffic::CodecContext::new(b"secret-1234".to_vec(), "pass".to_string());

        while !stop_c.load(Ordering::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            if stop_c.load(Ordering::Relaxed) {
                break;
            }
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut header_end = None;
            let mut content_len = 0usize;

            while let Ok(n) = stream.read(&mut tmp) {
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if header_end.is_none() {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        let hdr_str = String::from_utf8_lossy(&buf[..pos]);
                        for line in hdr_str.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("content-length") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                }
                if let Some(he) = header_end {
                    if buf.len() >= he + content_len {
                        break;
                    }
                }
            }

            let Some(he) = header_end else {
                continue;
            };
            let hdr_str = String::from_utf8_lossy(&buf[..he]);
            let first_line = hdr_str.lines().next().unwrap_or("");
            let mut parts = first_line.split_whitespace();
            let method = parts.next().unwrap_or("GET");
            let path = parts.next().unwrap_or("/");
            let body = &buf[he..(he + content_len).min(buf.len())];

            if path == "/repeater-echo" {
                let payload = json!({
                    "method": method,
                    "path": path,
                    "body": String::from_utf8_lossy(body),
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nX-Echo: yes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = stream.write_all(resp.as_bytes());
                continue;
            }

            if path == "/shell" {
                let decoded = codec.decode(&ctx, body).unwrap_or_default();
                let op: Operation =
                    ws_protocol::json_wire::decode_request(&decoded).expect("valid operation");
                let res = match op {
                    Operation::Test | Operation::Info => OperationResult::Basic(BasicInfo {
                        os: "Linux 6.1".to_string(),
                        user: "tomcat".to_string(),
                        arch: "amd64".to_string(),
                        hostname: "mock-host".to_string(),
                    }),
                    Operation::Cmd { command } => OperationResult::Cmd {
                        exit_code: 0,
                        stdout: format!("ran:{command}"),
                    },
                    Operation::Netstat => OperationResult::Text {
                        text: "tcp 0.0.0.0:8080 LISTEN".to_string(),
                    },
                    Operation::FileList { path: p } => OperationResult::Files(vec![FileEntry {
                        name: "demo.txt".to_string(),
                        path: format!("{}/demo.txt", p.trim_end_matches('/')),
                        is_dir: false,
                        size: 5,
                        ..Default::default()
                    }]),
                    Operation::FileWrite { path: p, data_b64 } => {
                        let bytes = ws_core::encoding::b64_decode(&data_b64).unwrap_or_default();
                        files_c.lock().unwrap().insert(p, bytes);
                        OperationResult::Ok
                    }
                    Operation::FileRead { path: p } => {
                        let bytes = files_c
                            .lock()
                            .unwrap()
                            .get(&p)
                            .cloned()
                            .unwrap_or_else(|| b"hello".to_vec());
                        OperationResult::FileData {
                            data_b64: ws_core::encoding::b64_encode(&bytes),
                        }
                    }
                    Operation::FileMkdir { .. } | Operation::FileDelete { .. } => {
                        OperationResult::Ok
                    }
                    Operation::ModuleInvoke {
                        module,
                        params_json,
                    } => {
                        let pv: Value = serde_json::from_str(&params_json).unwrap_or(json!({}));
                        if module == "filemanager"
                            && pv.get("method").and_then(Value::as_str) == Some("write")
                        {
                            let args = pv.get("args").cloned().unwrap_or(json!({}));
                            let p = args
                                .get("path")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let d = args.get("data").and_then(Value::as_str).unwrap_or("");
                            let append =
                                args.get("append").and_then(Value::as_bool).unwrap_or(false);
                            let bytes = ws_core::encoding::b64_decode(d).unwrap_or_default();
                            let mut map = files_c.lock().unwrap();
                            if append {
                                map.entry(p).or_default().extend_from_slice(&bytes);
                            } else {
                                map.insert(p, bytes);
                            }
                            OperationResult::Json {
                                json: json!({"success": true}).to_string(),
                            }
                        } else if module == "interactive_shell" {
                            let m = pv.get("method").and_then(Value::as_str).unwrap_or("");
                            let args = pv.get("args").cloned().unwrap_or(json!({}));
                            match m {
                                "start" => OperationResult::Json {
                                    json: json!({
                                        "success": true,
                                        "sessionId": "rs-1",
                                        "cwd": "/app",
                                        "prompt": "tomcat@mock:/app$ ",
                                        "outputBase64": ws_core::encoding::b64_encode(b"Welcome\n"),
                                        "cursor": 8,
                                        "running": false,
                                    })
                                    .to_string(),
                                },
                                "submitLine" => {
                                    let line =
                                        args.get("line").and_then(Value::as_str).unwrap_or("");
                                    if line == "delayed-gbk" {
                                        *term_delayed_c.lock().unwrap() = 1;
                                        term_c.lock().unwrap().clear();
                                        OperationResult::Json {
                                            json: json!({"success": true, "running": true})
                                                .to_string(),
                                        }
                                    } else {
                                        let out = format!("out:{line}\n");
                                        *term_c.lock().unwrap() = out.into_bytes();
                                        OperationResult::Json {
                                            json: json!({"success": true, "running": false})
                                                .to_string(),
                                        }
                                    }
                                }
                                "poll" => {
                                    let mut delayed = term_delayed_c.lock().unwrap();
                                    if *delayed == 1 {
                                        *delayed = 0;
                                        *term_c.lock().unwrap() = b"ok:\xd6\xd0\xce\xc4".to_vec();
                                        OperationResult::Json {
                                            json: json!({
                                                "success": true,
                                                "cursor": 8,
                                                "outputBase64": "",
                                                "running": true,
                                                "prompt": "D:\\cc\\tomcat>",
                                            })
                                            .to_string(),
                                        }
                                    } else {
                                        drop(delayed);
                                        let out = std::mem::take(&mut *term_c.lock().unwrap());
                                        let cursor = 8 + out.len() as i64;
                                        OperationResult::Json {
                                            json: json!({
                                                "success": true,
                                                "cursor": cursor,
                                                "outputBase64": ws_core::encoding::b64_encode(&out),
                                                "running": false,
                                                "exitCode": 0,
                                                "prompt": "tomcat@mock:/app$ ",
                                            })
                                            .to_string(),
                                        }
                                    }
                                }
                                "interrupt" | "stop" => OperationResult::Json {
                                    json: json!({"success": true}).to_string(),
                                },
                                _ => OperationResult::Json {
                                    json: json!({"success": false, "message": "unknown method"})
                                        .to_string(),
                                },
                            }
                        } else {
                            OperationResult::Json {
                                json: json!({"module": module, "echo": pv}).to_string(),
                            }
                        }
                    }
                };
                let resp_plain = ws_protocol::json_wire::encode_response(&res).unwrap();
                let resp_enc = codec.encode(&ctx, &resp_plain).unwrap();
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp_enc.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&resp_enc);
            }
        }
    });

    LoopbackServer {
        addr,
        stop,
        join: Some(join),
        written_files: files,
    }
}

#[test]
fn auth_default_desktop_ready_and_web_users_rbac() {
    let handle = BackendHandle::new_in_memory().unwrap();

    // Desktop mode boots directly into authenticated local admin state (no login gate).
    let status = handle.auth_status().wait_blocking().unwrap();
    assert!(status.authenticated);
    assert!(!status.require_auth);
    assert_eq!(status.username, "local");
    assert_eq!(status.role, "admin");
    assert!(status.has_users);
    assert!(handle.list_shells().wait_blocking().is_ok());
    assert!(handle.get_setting("ui.theme").wait_blocking().is_ok());
    assert!(handle.list_audit(10).wait_blocking().is_ok());

    // Bad credentials fail even when local desktop session is active.
    assert!(matches!(
        handle.login("admin", "wrong").wait_blocking(),
        Err(BackendError::Unauthorized(_))
    ));

    // Explicit login against web_users succeeds and emits AuthChanged.
    login_admin(&handle);
    let events = handle.poll_events();
    assert!(events
        .iter()
        .any(|e| matches!(e, BackendEvent::AuthChanged(st) if st.authenticated)));

    // Register viewer & operator.
    let viewer = handle
        .register_user("viewer1", "pass123", "viewer")
        .wait_blocking()
        .unwrap();
    assert_eq!(viewer.role, "viewer");
    let users = handle.list_users().wait_blocking().unwrap();
    assert_eq!(users.len(), 2);

    // Viewer cannot mutate.
    handle.login("viewer1", "pass123").wait_blocking().unwrap();
    assert!(matches!(
        handle
            .save_shell(sample_profile("s1", "http://127.0.0.1:8080/x"))
            .wait_blocking(),
        Err(BackendError::Forbidden(_))
    ));
    assert!(matches!(
        handle.set_setting("k", "v").wait_blocking(),
        Err(BackendError::Forbidden(_))
    ));
    assert!(matches!(
        handle.list_users().wait_blocking(),
        Err(BackendError::Forbidden(_))
    ));

    // Password change requires valid old_password.
    assert!(matches!(
        handle
            .change_password("viewer1", "newpass1", Some("wrong".into()))
            .wait_blocking(),
        Err(BackendError::Unauthorized(_))
    ));
    handle
        .change_password("viewer1", "newpass1", Some("pass123".into()))
        .wait_blocking()
        .unwrap();
    handle.logout().wait_blocking().unwrap();
    assert!(matches!(
        handle.login("viewer1", "pass123").wait_blocking(),
        Err(BackendError::Unauthorized(_))
    ));
    handle.login("viewer1", "newpass1").wait_blocking().unwrap();

    // Admin disables viewer1.
    login_admin(&handle);
    let disabled = handle
        .set_user_enabled("viewer1", "viewer", false)
        .wait_blocking()
        .unwrap();
    assert!(!disabled.enabled);
    assert!(matches!(
        handle.login("viewer1", "newpass1").wait_blocking(),
        Err(BackendError::Unauthorized(_))
    ));

    // Logout restores auth wall.
    handle.logout().wait_blocking().unwrap();
    assert!(matches!(
        handle.list_shells().wait_blocking(),
        Err(BackendError::Unauthorized(_))
    ));
}

#[test]
fn auth_pbkdf2_hash_format_compatible() {
    let salt = b"pbkdf2-test-salt";
    let dk = pbkdf2_hmac_sha256(b"admin123", salt, 1000, 32);
    let b64 = base64::engine::general_purpose::STANDARD;
    let encoded = format!("pbkdf2$1000${}${}", b64.encode(salt), b64.encode(&dk));
    assert!(verify_password("admin123", &encoded));
    assert!(!verify_password("wrong", &encoded));
}

#[test]
fn storage_temp_dir_shell_crud_and_secret_preservation() {
    let dir = TempDirGuard::new("storage");
    {
        let handle = BackendHandle::new_with_dir(dir.path().to_path_buf()).unwrap();
        login_admin(&handle);

        let mut p = sample_profile("", "http://127.0.0.1:18080/wsnext");
        let saved = handle.save_shell(p.clone()).wait_blocking().unwrap();
        assert!(!saved.id.is_empty());
        assert!(saved.auth.has_password);
        assert!(saved.auth.has_secret_key);
        assert!(saved.auth.has_runtime_key);
        assert!(saved.proxy.has_credentials);

        // Edit dialog loads the full profile with real secrets.
        let mut edit = handle
            .get_shell_full(saved.id.clone())
            .wait_blocking()
            .unwrap();
        assert_eq!(edit.auth.password, p.auth.password);
        assert_eq!(edit.auth.secret_key, p.auth.secret_key);
        edit.remark = "updated-remark".to_string();
        let updated = handle.save_shell(edit).wait_blocking().unwrap();
        assert_eq!(updated.remark, "updated-remark");
        assert!(updated.auth.has_password);
        assert!(updated.auth.has_secret_key);

        // Clearing a secret in the edit form is honored (no silent keep-existing merge).
        let mut cleared = handle
            .get_shell_full(updated.id.clone())
            .wait_blocking()
            .unwrap();
        cleared.auth.password.clear();
        let cleared_saved = handle.save_shell(cleared).wait_blocking().unwrap();
        assert!(!cleared_saved.auth.has_password);
        assert!(cleared_saved.auth.has_secret_key);
        // Restore password so later assertions cover both secrets.
        let mut restored = handle
            .get_shell_full(cleared_saved.id.clone())
            .wait_blocking()
            .unwrap();
        restored.auth.password = "p@ss".to_string();
        let restored_saved = handle.save_shell(restored).wait_blocking().unwrap();
        assert!(restored_saved.auth.has_password);

        // Notes roundtrip.
        handle
            .save_note(&updated.id, "updated note")
            .wait_blocking()
            .unwrap();
        assert_eq!(
            handle.get_note(&updated.id).wait_blocking().unwrap(),
            "updated note"
        );

        // Invalid URL fails validation.
        p.id = "bad".into();
        p.url = "ftp://invalid".into();
        assert!(matches!(
            handle.save_shell(p).wait_blocking(),
            Err(BackendError::Validation(_))
        ));
    }

    // Reopen persisted database: desktop mode starts authenticated without login,
    // and data + secrets survive.
    let handle2 = BackendHandle::new_with_dir(dir.path().to_path_buf()).unwrap();
    let shells = handle2.list_shells().wait_blocking().unwrap();
    assert_eq!(shells.len(), 1);
    assert_eq!(shells[0].remark, "updated-remark");
    assert!(shells[0].auth.has_secret_key);

    handle2.delete_shell(&shells[0].id).wait_blocking().unwrap();
    assert!(matches!(
        handle2.get_shell(&shells[0].id).wait_blocking(),
        Err(BackendError::NotFound(_))
    ));
}

#[test]
fn loopback_http_mock_shell_ops_files_terminal_and_repeater() {
    let server = start_loopback_http_server();
    let dir = TempDirGuard::new("loopback");
    let handle = BackendHandle::new_with_dir(dir.path().to_path_buf()).unwrap();
    login_admin(&handle);

    let shell_url = format!("http://{}/shell", server.addr);

    // Testing a draft ShellProfile probes the target without persisting anything to SQLite.
    let preview_res = handle
        .test_shell_profile(sample_profile("", &shell_url))
        .wait_blocking()
        .unwrap();
    assert!(preview_res.connected);
    assert_eq!(preview_res.info.hostname, "mock-host");
    assert!(handle.list_shells().wait_blocking().unwrap().is_empty());

    let saved = handle
        .save_shell(sample_profile("mock-1", &shell_url))
        .wait_blocking()
        .unwrap();

    // Test / Info / Cmd / Netstat / ModuleInvoke
    let test_res = handle.test_shell(&saved.id).wait_blocking().unwrap();
    assert!(test_res.connected);
    assert_eq!(test_res.info.hostname, "mock-host");

    let info = handle.shell_info(&saved.id).wait_blocking().unwrap();
    assert_eq!(info.user, "tomcat");

    let cmd = handle
        .exec_cmd(&saved.id, "whoami")
        .wait_blocking()
        .unwrap();
    assert_eq!(cmd.exit_code, 0);
    assert_eq!(cmd.stdout, "ran:whoami");

    let netstat = handle.shell_netstat(&saved.id).wait_blocking().unwrap();
    assert!(netstat.contains("8080"));

    let mod_res = handle
        .invoke_module(&saved.id, "custom_mod", json!({"a": 1}))
        .wait_blocking()
        .unwrap();
    assert_eq!(mod_res["module"], "custom_mod");

    // Files list / write / read / multi-chunk upload / download to disk / mkdir / delete
    let entries = handle
        .list_files(&saved.id, "/tmp")
        .wait_blocking()
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "demo.txt");

    let wrote = handle
        .write_file(&saved.id, "/tmp/single.txt", b"hello".to_vec())
        .wait_blocking()
        .unwrap();
    assert_eq!(wrote, 5);

    let upload_rec = handle
        .upload_file(UploadInput {
            shell_id: saved.id.clone(),
            remote_path: "/tmp/chunked.bin".to_string(),
            local_path: None,
            data: Some(b"0123456789".to_vec()),
            local_name: Some("chunked.bin".to_string()),
        })
        .wait_blocking()
        .unwrap();
    assert_eq!(upload_rec.status, "done");
    assert_eq!(upload_rec.bytes_done, 10);
    assert_eq!(
        server.written_files.lock().unwrap().get("/tmp/chunked.bin"),
        Some(&b"0123456789".to_vec())
    );

    let dl_path = dir.path().join("downloaded.bin");
    let dl = handle
        .download_file(&saved.id, "/tmp/chunked.bin", Some(dl_path.clone()))
        .wait_blocking()
        .unwrap();
    assert_eq!(dl.size, 10);
    assert_eq!(std::fs::read(&dl_path).unwrap(), b"0123456789");
    assert!(!handle.list_transfers().wait_blocking().unwrap().is_empty());

    handle
        .mkdir(&saved.id, "/tmp/newdir")
        .wait_blocking()
        .unwrap();
    handle
        .delete_file(&saved.id, "/tmp/single.txt")
        .wait_blocking()
        .unwrap();
    assert!(matches!(
        handle
            .zip_compress(&saved.id, "", "/tmp/a.zip", 6)
            .wait_blocking(),
        Err(BackendError::Validation(_))
    ));
    assert!(matches!(
        handle
            .zip_extract(&saved.id, "/tmp/a.zip", "   ")
            .wait_blocking(),
        Err(BackendError::Validation(_))
    ));

    // Interactive terminal lifecycle
    let term = handle
        .terminal_create(&saved.id, None, None, 100, 30)
        .wait_blocking()
        .unwrap();
    assert_eq!(term.cwd, "/app");
    assert_eq!(term.initial_output, "Welcome\n");

    let poll1 = handle
        .terminal_input(&term.terminal_id, "id")
        .wait_blocking()
        .unwrap();
    assert_eq!(poll1.output, "out:id\n");

    handle
        .terminal_resize(&term.terminal_id, 120, 40)
        .wait_blocking()
        .unwrap();
    handle
        .terminal_interrupt(&term.terminal_id)
        .wait_blocking()
        .unwrap();
    let hist = handle
        .terminal_history(&term.terminal_id)
        .wait_blocking()
        .unwrap();
    assert_eq!(hist, vec!["id".to_string()]);
    assert_eq!(
        handle
            .terminal_list(Some(saved.id.clone()))
            .wait_blocking()
            .unwrap()
            .len(),
        1
    );
    handle
        .terminal_close(&term.terminal_id)
        .wait_blocking()
        .unwrap();
    assert!(handle
        .terminal_list(Some(saved.id.clone()))
        .wait_blocking()
        .unwrap()
        .is_empty());

    // HTTP Repeater + History
    let rep_resp = handle
        .repeater_send(RepeaterRequest {
            shell_id: Some(saved.id.clone()),
            method: "POST".to_string(),
            url: format!("http://{}/repeater-echo", server.addr),
            headers: vec![("X-Test".to_string(), "abc".to_string())],
            body: "{\"ping\":1}".to_string(),
            follow_redirects: true,
            use_shell_proxy: false,
            timeout_ms: 5000,
        })
        .wait_blocking()
        .unwrap();
    assert_eq!(rep_resp.status, 201);
    assert!(rep_resp.is_json);
    assert!(rep_resp.body_text.contains("POST"));

    let rep_hist = handle
        .repeater_history(Some(saved.id.clone()))
        .wait_blocking()
        .unwrap();
    assert_eq!(rep_hist.len(), 1);
    handle
        .repeater_clear_history(Some(saved.id.clone()))
        .wait_blocking()
        .unwrap();
    assert!(handle
        .repeater_history(Some(saved.id.clone()))
        .wait_blocking()
        .unwrap()
        .is_empty());

    // Close session
    assert!(handle.close_shell(&saved.id).wait_blocking().unwrap());
}

#[test]
fn zip_central_directory_parser_reads_real_zip() {
    // Build a valid 1-file uncompressed PKZIP archive in memory.
    let name = b"hello.txt";
    let content = b"world";
    let mut zip = Vec::new();
    // Local file header (30 + name.len())
    zip.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
    zip.extend_from_slice(&20u16.to_le_bytes()); // version needed
    zip.extend_from_slice(&0u16.to_le_bytes()); // flags
    zip.extend_from_slice(&0u16.to_le_bytes()); // store
    zip.extend_from_slice(&0u16.to_le_bytes()); // time
    zip.extend_from_slice(&0u16.to_le_bytes()); // date
    zip.extend_from_slice(&0u32.to_le_bytes()); // crc
    zip.extend_from_slice(&(content.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(content.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes()); // extra len
    zip.extend_from_slice(name);
    zip.extend_from_slice(content);

    let cd_offset = zip.len() as u32;
    // Central directory header
    zip.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u32.to_le_bytes());
    zip.extend_from_slice(&(content.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(content.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u32.to_le_bytes());
    zip.extend_from_slice(&0u32.to_le_bytes());
    zip.extend_from_slice(name);
    let cd_size = (zip.len() as u32) - cd_offset;

    // EOCD
    zip.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&1u16.to_le_bytes());
    zip.extend_from_slice(&1u16.to_le_bytes());
    zip.extend_from_slice(&cd_size.to_le_bytes());
    zip.extend_from_slice(&cd_offset.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());

    let entries = parse_zip_central_directory(&zip).expect("valid zip");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["name"], "hello.txt");
    assert_eq!(entries[0]["size"], 5);
}

#[test]
fn plugins_and_async_tasks_lifecycle() {
    let handle = BackendHandle::new_in_memory().unwrap();
    login_admin(&handle);

    let saved = handle
        .save_shell(sample_profile("p-shell", "http://127.0.0.1:1/x"))
        .wait_blocking()
        .unwrap();

    let plugins = handle.list_plugins().wait_blocking().unwrap();
    assert!(plugins.iter().any(|p| p.id == "diag.echo"));
    assert!(plugins.iter().any(|p| p.id == "diag.sleep"));

    let echo = handle
        .execute_plugin(&saved.id, "diag.echo", json!({ "message": "hello" }))
        .wait_blocking()
        .unwrap();
    assert_eq!(echo.result["echo"]["message"], "hello");

    let slept = handle
        .execute_plugin(&saved.id, "diag.sleep", json!({ "ms": 20 }))
        .wait_blocking()
        .unwrap();
    let tid = slept.result["task_id"]
        .as_str()
        .expect("long-running diag.sleep returns task_id")
        .to_string();

    let mut status = handle.get_task_status(&tid).wait_blocking().unwrap();
    for _ in 0..50 {
        if status.state == TaskState::Done {
            break;
        }
        thread::sleep(Duration::from_millis(20));
        status = handle.get_task_status(&tid).wait_blocking().unwrap();
    }
    assert_eq!(status.state, TaskState::Done);
    let page = handle.get_task_page(&tid, 0).wait_blocking().unwrap();
    assert!(page.content.contains("slept_ms"));

    let tasks = handle.list_tasks().wait_blocking().unwrap();
    assert!(tasks.iter().any(|t| t.id == tid));

    // Also verify task cancellation on a longer sleep task.
    let long = handle
        .execute_plugin(&saved.id, "diag.sleep", json!({ "ms": 400 }))
        .wait_blocking()
        .unwrap();
    let long_id = long.result["task_id"].as_str().unwrap().to_string();
    handle.cancel_task(&long_id).wait_blocking().unwrap();
    let mut cancelled = handle.get_task_status(&long_id).wait_blocking().unwrap();
    for _ in 0..50 {
        if cancelled.state == TaskState::Cancelled {
            break;
        }
        thread::sleep(Duration::from_millis(20));
        cancelled = handle.get_task_status(&long_id).wait_blocking().unwrap();
    }
    assert_eq!(cancelled.state, TaskState::Cancelled);

    let _ = handle.evict_tasks().wait_blocking().unwrap();
}

#[test]
fn generator_catalog_compose_and_save() {
    let dir = TempDirGuard::new("gen");
    let handle = BackendHandle::new_in_memory().unwrap();
    login_admin(&handle);

    let cat = handle.generator_catalog().wait_blocking().unwrap();
    assert!(cat.templates.iter().any(|t| t == "wsnext/java/payload.tpl"));
    assert!(cat
        .templates
        .iter()
        .any(|t| t == "wsnext/java/memshell/payload.tpl"));
    assert!(cat
        .templates
        .iter()
        .any(|t| t == "wsnext/net_core/payload.tpl"));
    assert!(!cat.templates.iter().any(|t| t.starts_with("java/")));
    assert!(!cat.templates.iter().any(|t| t.starts_with("nodejs/")));
    assert!(!cat
        .templates
        .iter()
        .any(|t| t.starts_with("net_framework/") || t.starts_with("net_core/")));
    assert!(cat.codecs.iter().any(|c| c == "xor"));
    assert!(cat.codecs.iter().any(|c| c == "json"));
    assert!(!cat.codecs.iter().any(|c| c.starts_with("xor_png")));
    assert!(cat.java_loader_codecs.is_empty());
    assert!(cat.processors.iter().any(|p| p == "jsp_escapes"));
    assert!(cat.c2_profiles.iter().any(|p| p == "default_json"));
    assert!(cat
        .nodejs_c2_profiles
        .iter()
        .any(|p| p == "default_json"));
    assert!(cat
        .nodejs_c2_profiles
        .iter()
        .any(|p| p == "biz_oa_attachment_upload"));
    assert!(cat
        .nodejs_c2_profiles
        .iter()
        .any(|p| p == "biz_login_aes_hex"));
    for bad in [
        "pdfstream_stego",
        "pngidat_stego",
        "gifdata_stego",
        "biz_report_pdf",
        "biz_media_gif",
        "biz_soap_order_xml",
    ] {
        assert!(
            !cat.nodejs_c2_profiles.iter().any(|p| p == bad),
            "Node.js profile list must hide {bad}"
        );
    }
    let mut node_vars = BTreeMap::new();
    node_vars.insert("key".to_string(), "test-key".to_string());
    node_vars.insert("pass".to_string(), "test-pass".to_string());
    let err = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/nodejs/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: Some("biz_soap_order_xml".to_string()),
            obfuscate: false,
            csharp_obfuscate: None,
            processor: None,
            filename: Some("server.js".to_string()),
            vars: node_vars,
            replacements: Vec::new(),
        })
        .wait_blocking()
        .expect_err("Node.js + xml profile must be rejected");
    let msg = err.to_string();
    assert!(msg.contains("does not support chain step") && msg.contains("xml"), "{msg}");

    // Built-in stego samples must look like business traffic: no password bind-key leak,
    // and real response Content-Types for PDF/PNG/GIF.
    for (name, chain, ctype, needle) in [
        (
            "pdfstream_stego",
            "aes128->hex",
            "application/pdf",
            "reportId",
        ),
        ("pngidat_stego", "xor->base64", "image/png", "imageData"),
        (
            "gifdata_stego",
            "xor->hex",
            "image/gif",
            "application/octet-stream",
        ),
    ] {
        let doc = cat_doc(&handle, name);
        assert!(doc.contains(ctype), "{name}: missing {ctype}");
        assert!(doc.contains("dotnet"), "{name}: missing dotnet support");
        let mut v = BTreeMap::new();
        v.insert("key".to_string(), "test-key".to_string());
        v.insert("pass".to_string(), "pass123456".to_string());
        let out = handle
            .generate_payload(GeneratePayloadRequest {
                template: "wsnext/java/payload.tpl".to_string(),
                codec: Some("xor".to_string()),
                c2_profile: Some(name.to_string()),
                obfuscate: false,
                csharp_obfuscate: None,
                processor: None,
                filename: Some("stego.jsp".to_string()),
                vars: v,
                replacements: Vec::new(),
            })
            .wait_blocking()
            .unwrap();
        let preview = out.preview.clone().unwrap_or_default();
        assert!(
            !preview.contains("pass123456"),
            "{name}: password leaked into JSP request"
        );
        assert!(
            !preview.to_ascii_lowercase().contains("wsnext"),
            "{name}: wsnext signature in JSP"
        );
        assert!(
            preview.contains(&format!("setContentType(\"{ctype}\")")),
            "{name}: JSP missing setContentType({ctype})"
        );
        assert!(
            preview.contains(needle) || preview.contains("byte[]"),
            "{name}: missing request envelope"
        );
        let _ = chain;
    }

    let mut vars = BTreeMap::new();
    vars.insert("key".to_string(), "test-key".to_string());
    vars.insert("pass".to_string(), "test-pass".to_string());
    vars.insert("runtimeKey".to_string(), "rt".to_string());

    let generated = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/java/payload.tpl".to_string(),
            codec: Some("json".to_string()),
            c2_profile: None,
            obfuscate: false,
            csharp_obfuscate: None,
            processor: None,
            filename: Some("custom.jsp".to_string()),
            vars: vars.clone(),
            replacements: Vec::new(),
        })
        .wait_blocking()
        .unwrap();
    assert_eq!(generated.filename, "custom.jsp");
    assert!(generated.size > 0);
    // Short xor keys are md5-expanded (Godzilla rule) before being embedded in the JSP.
    let derived_key = String::from_utf8(ws_traffic::normalize_xor_key(b"test-key")).unwrap();
    let key_literal = format!("utf8(\"{derived_key}\")");
    assert!(generated.preview.as_deref().is_some_and(|p| {
        !p.contains("{{pass}}")
            && p.contains("xor(byte[] data)")
            && p.contains("gzipDecode")
            && p.contains("jsonDecode")
            && p.contains("extends ClassLoader")
            && !p.contains("class WsRuntime")
            && !p.contains("H4sIAAAAAAAA")
            && !p.contains("base64Decode(\"")
            && p.contains(&key_literal)
    }));

    let profiled = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/java/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: Some("default_json".to_string()),
            obfuscate: false,
            csharp_obfuscate: None,
            processor: None,
            filename: Some("profiled.jsp".to_string()),
            vars,
            replacements: Vec::new(),
        })
        .wait_blocking()
        .unwrap();
    assert_eq!(profiled.filename, "profiled.jsp");
    assert!(profiled.preview.as_deref().is_some_and(|p| {
        p.contains("requestData = jsonDecode(requestData);")
            && p.contains("responseData = xor(responseData);")
            && !p.contains("H4sIAAAAAAAA")
    }));

    // C# payload template routes to the C# generator and respects container extensions.
    let mut cs_vars = BTreeMap::new();
    cs_vars.insert("key".to_string(), "test-key".to_string());
    cs_vars.insert("pass".to_string(), "test-pass".to_string());
    for (ext, header) in [
        ("aspx", "<%@ Page Language=\"C#\" %>"),
        ("ashx", "<%@ WebHandler Language=\"C#\""),
        ("asmx", "<%@ WebService Language=\"C#\""),
        ("soap", "<%@ WebService Language=\"C#\""),
    ] {
        let cs = handle
            .generate_payload(GeneratePayloadRequest {
                template: "wsnext/csharp/payload.tpl".to_string(),
                codec: Some("xor".to_string()),
                c2_profile: None,
                obfuscate: false,
                csharp_obfuscate: None,
                processor: None,
                filename: Some(format!("csharp.{ext}")),
                vars: cs_vars.clone(),
                replacements: Vec::new(),
            })
            .wait_blocking()
            .unwrap();
        assert_eq!(cs.filename, format!("csharp.{ext}"));
        let preview = cs.preview.clone().unwrap_or_default();
        assert!(preview.contains(header), "{ext}: missing container header");
        assert!(
            !preview.contains("<%@ Import Namespace"),
            "{ext}: ASPX import directives should be removed"
        );
        assert!(
            preview.contains("System.Reflection.Assembly.Load"),
            "{ext}: types should be fully qualified"
        );
        assert!(
            !preview.to_ascii_lowercase().contains("wsnext"),
            "{ext}: wsnext signature leaked"
        );
    }
    let cs_obf = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/csharp/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: None,
            obfuscate: true,
            csharp_obfuscate: Some(CSharpObfuscateOptions::default()),
            processor: None,
            filename: Some("csharp_obf.aspx".to_string()),
            vars: cs_vars.clone(),
            replacements: Vec::new(),
        })
        .wait_blocking()
        .unwrap();
    let obf_preview = cs_obf.preview.clone().unwrap_or_default();
    assert!(
        obf_preview
            .contains("System.Text.Encoding.UTF8.GetString(System.Convert.FromBase64String(\""),
        "C# string obfuscation missing runtime decode"
    );
    assert!(
        obf_preview.contains(".Replace(\""),
        "C# string replace missing"
    );
    assert!(
        obf_preview.matches("\\u00").count() > 20,
        "C# identifier obfuscation missing unicode escapes"
    );
    assert!(
        !obf_preview.contains("test-pass"),
        "C# obfuscated payload leaked password"
    );
    assert!(
        !obf_preview.to_ascii_lowercase().contains("wsnext"),
        "C# obfuscated payload leaked wsnext"
    );

    let wrong_ext = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/csharp/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: None,
            obfuscate: false,
            csharp_obfuscate: None,
            processor: None,
            filename: Some("csharp.jsp".to_string()),
            vars: cs_vars.clone(),
            replacements: Vec::new(),
        })
        .wait_blocking();
    assert!(wrong_ext.is_err(), "C# template must reject .jsp output");

    // Java memshell template routes to the profile-bound memshell generator.
    let mut ms_vars = BTreeMap::new();
    ms_vars.insert("key".to_string(), "test-key".to_string());
    ms_vars.insert("pass".to_string(), "test-pass".to_string());
    ms_vars.insert("memshell_container".to_string(), "tomcat".to_string());
    ms_vars.insert("memshell_component".to_string(), "filter".to_string());
    ms_vars.insert(
        "memshell_url_pattern".to_string(),
        "/api/ms-test".to_string(),
    );
    ms_vars.insert("memshell_output_format".to_string(), "class".to_string());
    let ms = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/java/memshell/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: Some("default_json".to_string()),
            obfuscate: false,
            csharp_obfuscate: None,
            processor: None,
            filename: Some("tomcat_filter.class".to_string()),
            vars: ms_vars.clone(),
            replacements: Vec::new(),
        })
        .wait_blocking()
        .unwrap();
    assert_eq!(ms.filename, "tomcat_filter.class");
    assert!(ms.data.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]));
    assert!(ms.preview.is_none());
    let ms_text = String::from_utf8_lossy(&ms.data);
    assert!(ms_text.contains("/api/ms-test"));
    assert!(!ms_text.to_ascii_lowercase().contains("glutton"));
    let info_val = |label: &str| {
        ms.generation_info
            .iter()
            .find(|e| e.label == label)
            .map(|e| e.value.as_str())
            .unwrap_or_else(|| panic!("missing memshell generation info: {label}"))
    };
    assert_eq!(info_val("中间件"), "Tomcat");
    assert_eq!(info_val("组件类型"), "Filter");
    assert_eq!(info_val("请求路径"), "/api/ms-test");
    assert!(!info_val("组件名称").is_empty());
    assert!(!info_val("触发请求头").is_empty());
    assert_eq!(info_val("输出格式"), "Class (.class)");
    assert!(info_val("Runtime Key").starts_with("wx_"));
    assert_eq!(info_val("流量配置"), "default_json");
    assert_eq!(info_val("输出文件"), "tomcat_filter.class");

    ms_vars.insert("memshell_output_format".to_string(), "base64".to_string());
    let ms_b64 = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/java/memshell/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: Some("default_json".to_string()),
            obfuscate: false,
            csharp_obfuscate: None,
            processor: None,
            filename: Some("tomcat_filter.txt".to_string()),
            vars: ms_vars.clone(),
            replacements: Vec::new(),
        })
        .wait_blocking()
        .unwrap();
    let ms_b64_text = ms_b64.preview.clone().unwrap_or_default();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(ms_b64_text.trim())
        .unwrap();
    assert!(decoded.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]));

    let ms_no_profile = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/java/memshell/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: None,
            obfuscate: false,
            csharp_obfuscate: None,
            processor: None,
            filename: Some("tomcat_filter.class".to_string()),
            vars: ms_vars,
            replacements: Vec::new(),
        })
        .wait_blocking();
    assert!(
        ms_no_profile.is_err(),
        "memshell generation requires a C2 profile"
    );

    // .NET Core (.cshtml) template routes to the ASP.NET Core generator.
    let nc = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/net_core/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: Some("default_json".to_string()),
            obfuscate: false,
            csharp_obfuscate: None,
            processor: None,
            filename: Some("netcore.cshtml".to_string()),
            vars: cs_vars.clone(),
            replacements: Vec::new(),
        })
        .wait_blocking()
        .unwrap();
    assert_eq!(nc.filename, "netcore.cshtml");
    let nc_text = nc.preview.clone().unwrap_or_default();
    assert!(nc_text.starts_with(
        "@page
@attribute [Microsoft.AspNetCore.Mvc.IgnoreAntiforgeryToken]"
    ));
    assert!(nc_text.contains("System.Runtime.Loader.AssemblyLoadContext.Default.LoadFromStream"));
    assert!(nc_text.contains("Response.Body.WriteAsync("));
    assert!(
        !nc_text.to_ascii_lowercase().contains("wsnext"),
        ".NET Core payload leaked wsnext"
    );
    let nc_obf = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/net_core/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: Some("default_json".to_string()),
            obfuscate: true,
            csharp_obfuscate: Some(CSharpObfuscateOptions::default()),
            processor: None,
            filename: Some("netcore_obf.cshtml".to_string()),
            vars: cs_vars.clone(),
            replacements: Vec::new(),
        })
        .wait_blocking()
        .unwrap();
    let nc_obf_text = nc_obf.preview.clone().unwrap_or_default();
    assert!(nc_obf_text
        .contains("System.Text.Encoding.UTF8.GetString(System.Convert.FromBase64String(\""));
    assert!(!nc_obf_text.to_ascii_lowercase().contains("wsnext"));
    let nc_wrong_ext = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/net_core/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: Some("default_json".to_string()),
            obfuscate: false,
            csharp_obfuscate: None,
            processor: None,
            filename: Some("netcore.aspx".to_string()),
            vars: cs_vars.clone(),
            replacements: Vec::new(),
        })
        .wait_blocking();
    assert!(
        nc_wrong_ext.is_err(),
        ".NET Core template must reject .aspx output"
    );
    let cs_wrong_ext = handle
        .generate_payload(GeneratePayloadRequest {
            template: "wsnext/csharp/payload.tpl".to_string(),
            codec: Some("xor".to_string()),
            c2_profile: Some("default_json".to_string()),
            obfuscate: false,
            csharp_obfuscate: None,
            processor: None,
            filename: Some("netcore.cshtml".to_string()),
            vars: cs_vars.clone(),
            replacements: Vec::new(),
        })
        .wait_blocking();
    assert!(
        cs_wrong_ext.is_err(),
        "C# template must reject .cshtml output"
    );

    let reg = handle
        .register_template("custom/hello.txt", b"hi {{name}}".to_vec())
        .wait_blocking()
        .unwrap();
    assert_eq!(reg.name, "custom/hello.txt");

    let out_file = dir.path().join("custom.jsp");
    let written = handle
        .save_generated_file(out_file.clone(), generated.data.clone())
        .wait_blocking()
        .unwrap();
    assert_eq!(written, generated.size);
    assert_eq!(std::fs::read(&out_file).unwrap(), generated.data);
}

#[test]
fn c2_profile_yaml_validate_save_list_delete() {
    let handle = BackendHandle::new_in_memory().unwrap();
    login_admin(&handle);

    let samples = handle.sample_c2_profiles();
    assert!(!samples.is_empty());
    // Built-in profiles are usable directly (e.g. target form dropdown) without saving.
    let available = handle.list_available_c2_profiles().wait_blocking().unwrap();
    assert!(available.contains(&samples[0].name));
    assert!(!handle
        .list_c2_profiles()
        .wait_blocking()
        .unwrap()
        .contains(&samples[0].name));
    let summary = handle
        .validate_c2_profile(&samples[0].name, &samples[0].body)
        .wait_blocking()
        .unwrap();
    assert!(summary.valid);
    assert!(summary.request_chain.contains("Xor"));
    assert!(summary.response_chain.contains("Json"));
    assert!(summary.support_payloads.contains(&"java".to_string()));

    let bad = handle
        .validate_c2_profile("bad", "request: [not valid yaml")
        .wait_blocking()
        .unwrap();
    assert!(!bad.valid);
    assert!(bad.error.is_some());
    assert!(handle
        .save_c2_profile("bad", "request: [not valid yaml")
        .wait_blocking()
        .is_err());

    let saved = handle
        .save_c2_profile("prof1", &samples[0].body)
        .wait_blocking()
        .unwrap();
    assert!(saved.valid);
    assert!(handle
        .list_c2_profiles()
        .wait_blocking()
        .unwrap()
        .contains(&"prof1".to_string()));
    assert_eq!(
        handle.get_c2_profile("prof1").wait_blocking().unwrap().body,
        samples[0].body
    );
    assert!(handle.delete_c2_profile("prof1").wait_blocking().unwrap());
}

#[test]
fn tunnels_local_forward_and_socks5_loopback() {
    // Run a tiny tokio TCP echo server on an ephemeral loopback port.
    let echo_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (echo_port, stop_tx) = echo_rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    res = listener.accept() => {
                        if let Ok((mut s, _)) = res {
                            tokio::spawn(async move {
                                let mut buf = [0u8; 256];
                                while let Ok(n) = s.read(&mut buf).await {
                                    if n == 0 { break; }
                                    if s.write_all(&buf[..n]).await.is_err() { break; }
                                }
                            });
                        }
                    }
                }
            }
        });
        (port, tx)
    });

    let _echo_thread = thread::spawn(move || {
        echo_rt.block_on(async {
            let _ = tokio::time::sleep(Duration::from_secs(10)).await;
        });
    });

    let handle = BackendHandle::new_in_memory().unwrap();
    login_admin(&handle);

    // 1. Direct local_forward tunnel
    let fwd = handle
        .create_tunnel(CreateTunnelInput {
            shell_id: None,
            kind: "local_forward".to_string(),
            listen_host: "127.0.0.1".to_string(),
            listen_port: 0,
            target_host: "127.0.0.1".to_string(),
            target_port: echo_port,
            username: None,
            password: None,
            remark: "fwd-test".to_string(),
        })
        .wait_blocking()
        .unwrap();
    assert_eq!(fwd.status, "active");
    assert!(fwd.listen_port > 0);

    {
        let mut client =
            std::net::TcpStream::connect(format!("127.0.0.1:{}", fwd.listen_port)).unwrap();
        client.write_all(b"ping").unwrap();
        let mut out = [0u8; 4];
        client.read_exact(&mut out).unwrap();
        assert_eq!(&out, b"ping");
    }

    let list = handle.list_tunnels(None).wait_blocking().unwrap();
    assert!(list[0].total_connections >= 1);
    assert!(list[0].bytes_tx >= 4 && list[0].bytes_rx >= 4);

    let stopped = handle.stop_tunnel(&fwd.id).wait_blocking().unwrap();
    assert_eq!(stopped.status, "stopped");
    let restarted = handle.start_tunnel(&fwd.id).wait_blocking().unwrap();
    assert_eq!(restarted.status, "active");
    handle.delete_tunnel(&fwd.id).wait_blocking().unwrap();

    // 2. Direct SOCKS5 tunnel with RFC 1929 auth
    let socks = handle
        .create_tunnel(CreateTunnelInput {
            shell_id: None,
            kind: "socks5".to_string(),
            listen_host: "127.0.0.1".to_string(),
            listen_port: 0,
            target_host: String::new(),
            target_port: 0,
            username: Some("u1".to_string()),
            password: Some("p1".to_string()),
            remark: "socks-test".to_string(),
        })
        .wait_blocking()
        .unwrap();

    let client_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    client_rt.block_on(async {
        let mut s = tokio::net::TcpStream::connect(format!("127.0.0.1:{}", socks.listen_port))
            .await
            .unwrap();
        // Greeting: VER=5, NMETHODS=1, METHOD=2 (user/pass)
        s.write_all(&[0x05, 0x01, 0x02]).await.unwrap();
        let mut rep = [0u8; 2];
        s.read_exact(&mut rep).await.unwrap();
        assert_eq!(rep, [0x05, 0x02]);

        // Auth: VER=1, u1 / p1
        s.write_all(&[0x01, 2, b'u', b'1', 2, b'p', b'1'])
            .await
            .unwrap();
        s.read_exact(&mut rep).await.unwrap();
        assert_eq!(rep, [0x01, 0x00]);

        // CONNECT 127.0.0.1:echo_port
        let mut req = vec![0x05, 0x01, 0x00, 0x01, 127, 0, 0, 1];
        req.extend_from_slice(&echo_port.to_be_bytes());
        s.write_all(&req).await.unwrap();
        let mut conn_rep = [0u8; 10];
        s.read_exact(&mut conn_rep).await.unwrap();
        assert_eq!(conn_rep[1], 0x00);

        s.write_all(b"socks-ok").await.unwrap();
        let mut out = [0u8; 8];
        s.read_exact(&mut out).await.unwrap();
        assert_eq!(&out, b"socks-ok");
    });

    let logs = handle
        .list_tunnel_logs(Some(socks.id.clone()))
        .wait_blocking()
        .unwrap();
    assert!(!logs.is_empty());
    handle.delete_tunnel(&socks.id).wait_blocking().unwrap();
    let _ = stop_tx.send(());
}

#[test]
fn system_health_audit_settings_and_mcp_metadata() {
    let handle = BackendHandle::new_in_memory().unwrap();
    login_admin(&handle);

    let health = handle.health().wait_blocking().unwrap();
    assert_eq!(health.status, "ok");
    assert!(health.schema.ready);

    handle
        .set_setting("ui.theme", "light")
        .wait_blocking()
        .unwrap();
    handle
        .set_setting("mcp.read_only", "false")
        .wait_blocking()
        .unwrap();
    let many = handle
        .get_settings_many(vec!["ui.theme".into(), "mcp.read_only".into()])
        .wait_blocking()
        .unwrap();
    assert_eq!(many.get("ui.theme").map(String::as_str), Some("light"));

    let mcp = handle.mcp_metadata().wait_blocking().unwrap();
    assert!(!mcp.read_only);
    assert!(mcp.tools.iter().any(|t| t.name == "shell.cmd"));
    assert!(mcp.tools.iter().any(|t| t.name == "diag.echo"));
    assert!(mcp.desktop_port_disabled_note.contains("内置 MCP 服务"));

    let audit = handle.list_audit(20).wait_blocking().unwrap();
    assert!(!audit.is_empty());
}

#[test]
fn mcp_embedded_start_stop_and_generate_config() {
    use std::io::{Read, Write};

    let dir = TempDirGuard::new("mcp-embed");
    let handle = BackendHandle::new_with_dir(dir.path().to_path_buf()).unwrap();
    login_admin(&handle);

    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let started = handle
        .mcp_start("127.0.0.1", port, false)
        .wait_blocking()
        .unwrap();
    assert!(started.running);
    assert_eq!(started.bind_host, "127.0.0.1");
    assert_eq!(started.bind_port, port);
    assert_eq!(started.endpoint_url, format!("http://127.0.0.1:{port}/mcp"));
    assert!(started.token.starts_with("gm_"));
    assert!(started.last_error.is_none());

    let generated = handle
        .mcp_generate_config("127.0.0.1", port, false)
        .wait_blocking()
        .unwrap();
    assert!(generated.config_path.ends_with("mcp-config.json"));
    let saved_json = std::fs::read_to_string(&generated.config_path).unwrap();
    assert!(saved_json.contains(&generated.token));
    assert!(saved_json.contains(&format!("http://127.0.0.1:{port}/mcp")));
    assert!(saved_json.contains("Bearer "));

    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#;
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        generated.token,
        body.len(),
        body
    );
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(req.as_bytes()).unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert!(resp.contains("200 OK"), "response: {resp}");
    assert!(resp.contains("serverInfo"), "response: {resp}");

    // Missing bearer token is rejected.
    let bad = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(bad.as_bytes()).unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert!(resp.contains("401"), "response: {resp}");

    // Disabling a tool removes it from the live MCP tools/list immediately.
    let toggled = handle
        .mcp_set_tool_enabled("shell.cmd", false)
        .wait_blocking()
        .unwrap();
    assert!(toggled.disabled_tools.iter().any(|t| t == "shell.cmd"));
    let list_body = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
    let list_req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        generated.token,
        list_body.len(),
        list_body
    );
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(list_req.as_bytes()).unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert!(resp.contains("200 OK"), "response: {resp}");
    assert!(resp.contains("\"health\""), "response: {resp}");
    assert!(!resp.contains("\"shell.cmd\""), "response: {resp}");
    let reenabled = handle
        .mcp_set_tool_enabled("shell.cmd", true)
        .wait_blocking()
        .unwrap();
    assert!(!reenabled.disabled_tools.iter().any(|t| t == "shell.cmd"));

    // Changing bind/port while running is refused; policy/token changes restart cleanly.
    let refused = handle
        .mcp_generate_config("127.0.0.1", port.wrapping_add(1).max(1), false)
        .wait_blocking();
    assert!(refused.is_err());
    let policy = handle.mcp_set_read_only(true).wait_blocking().unwrap();
    assert!(policy.running && policy.read_only);
    let regenerated = handle.mcp_regenerate_token().wait_blocking().unwrap();
    assert!(regenerated.running);
    assert_ne!(regenerated.token, started.token);

    let stopped = handle.mcp_stop().wait_blocking().unwrap();
    assert!(!stopped.running);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn preexisting_data_db_compatibility_preserves_users_and_shells() {
    let dir = TempDirGuard::new("compat-db");
    let db_path = dir.path().join("data.db");

    // Pre-seed a DB using ws_storage + machine SecretBox + custom pbkdf2 admin password,
    // mimicking an existing %APPDATA%\ws-next\data.db.
    {
        let st = ws_storage::Storage::open(&db_path).unwrap();
        let salt = b"compat-salt";
        let dk = pbkdf2_hmac_sha256(b"custom-pass", salt, 1000, 32);
        let b64 = base64::engine::general_purpose::STANDARD;
        let hash = format!("pbkdf2$1000${}${}", b64.encode(salt), b64.encode(&dk));
        st.upsert_web_user("admin", &hash, "admin", true).unwrap();

        let mc = ws_core::crypto::collect_machine_code()
            .unwrap_or_else(|| "ws-next-desktop".to_string());
        let vault = ws_core::crypto::SecretBox::from_machine_code(&mc).unwrap();
        let mut p = sample_profile("tomcat-local", "http://127.0.0.1:8080/wsnext_test.jsp");
        p.payload = "wsnext".to_string();
        p.auth.password = "wsnext-bind-key!".to_string();
        p.auth.secret_key = "689d8c242be5f6f0".to_string();
        st.save_shell(&p, &vault).unwrap();
    }

    let handle = BackendHandle::new_with_dir(dir.path().to_path_buf()).unwrap();
    let status = handle.auth_status().wait_blocking().unwrap();
    assert!(status.authenticated);
    assert!(!status.require_auth);

    // Existing shells decrypt immediately without login gate.
    let shells = handle.list_shells().wait_blocking().unwrap();
    assert_eq!(shells.len(), 1);
    assert_eq!(shells[0].id, "tomcat-local");
    assert_eq!(shells[0].payload, "wsnext");
    assert!(shells[0].auth.has_password);
    assert!(shells[0].auth.has_secret_key);

    // Default admin123 must NOT overwrite the existing admin password in web_users.
    assert!(matches!(
        handle.login("admin", "admin123").wait_blocking(),
        Err(BackendError::Unauthorized(_))
    ));
    handle
        .login("admin", "custom-pass")
        .wait_blocking()
        .expect("existing pbkdf2 admin password must work");
}

#[test]
fn windows_remote_path_normalization_handles_bare_drives_and_slashes() {
    assert_eq!(normalize_remote_path("C:"), "C:\\");
    assert_eq!(normalize_remote_path(" d: "), "d:\\");
    assert_eq!(
        normalize_remote_path("C:/Windows/System32"),
        "C:\\Windows\\System32"
    );
    assert_eq!(normalize_remote_path("C:\\Windows"), "C:\\Windows");
    assert_eq!(normalize_remote_path("/tmp/demo.txt"), "/tmp/demo.txt");
}

#[test]
fn ops_gbk_text_decoding() {
    // "中文" in GBK (CP936)
    let gbk_b64 = ws_core::encoding::b64_encode(&[0xd6, 0xd0, 0xce, 0xc4]);
    assert_eq!(
        decode_b64_text(&gbk_b64, TextEncoding::Auto).unwrap(),
        "中文"
    );
    assert_eq!(
        decode_b64_text(&gbk_b64, TextEncoding::Gbk).unwrap(),
        "中文"
    );
}

#[test]
fn interactive_shell_delayed_poll_and_gbk_output() {
    let server = start_loopback_http_server();
    let handle = BackendHandle::new_in_memory().unwrap();
    let mut profile = sample_profile("win-gbk", &format!("http://{}/shell", server.addr));
    profile.encoding = TextEncoding::Auto;
    handle.save_shell(profile).wait_blocking().unwrap();

    let term = handle
        .terminal_create("win-gbk", None, None, 80, 24)
        .wait_blocking()
        .unwrap();
    let poll = handle
        .terminal_input(&term.terminal_id, "delayed-gbk")
        .wait_blocking()
        .unwrap();
    assert_eq!(poll.output, "ok:中文");
    assert!(!poll.running);
    assert_eq!(poll.exit_code, Some(0));
}

fn cat_doc(handle: &BackendHandle, name: &str) -> String {
    handle
        .sample_c2_profiles()
        .into_iter()
        .find(|p| p.name == name)
        .map(|p| p.body)
        .unwrap_or_else(|| panic!("sample profile missing: {name}"))
}

#[test]
fn shell_share_link_roundtrip_is_compact() {
    let dir = TempDirGuard::new("share");
    let handle = BackendHandle::new_with_dir(dir.path().to_path_buf()).unwrap();
    login_admin(&handle);

    let saved = handle
        .save_shell(ShellProfile {
            url: "http://10.0.0.8:8080/api/".into(),
            runtime: RuntimeKind::Java,
            c2_profile: "default_json".into(),
            remark: "shared-target".into(),
            auth: ShellAuth {
                password: "share-pass".into(),
                secret_key: "share-key-012345".into(),
                runtime_key: String::new(),
            },
            headers: vec![("X-Test".into(), "abc".into())],
            ..Default::default()
        })
        .wait_blocking()
        .unwrap();

    let link = handle
        .share_shell_link(saved.id.clone())
        .wait_blocking()
        .unwrap();
    assert!(link.starts_with("wsnext://shell/"), "{link}");
    assert!(
        link.len() < 300,
        "share link too long: {} ({link})",
        link.len()
    );

    let dir2 = TempDirGuard::new("share-import");
    let handle2 = BackendHandle::new_with_dir(dir2.path().to_path_buf()).unwrap();
    login_admin(&handle2);
    let imported = handle2
        .import_shell_link(link.clone())
        .wait_blocking()
        .unwrap();
    assert_eq!(imported.url, "http://10.0.0.8:8080/api/");
    assert_eq!(imported.runtime, RuntimeKind::Java);
    assert_eq!(imported.c2_profile, "default_json");
    assert_eq!(imported.remark, "shared-target");
    assert_eq!(imported.auth.password, "share-pass");
    assert_eq!(imported.auth.secret_key, "share-key-012345");

    // Pasting surrounding text still finds the link.
    let imported_again = handle2
        .import_shell_link(format!("请导入这个目标: {link} 谢谢"))
        .wait_blocking()
        .unwrap();
    assert_eq!(imported_again.auth.password, "share-pass");

    // Missing custom profile on the receiver gives a clear validation error.
    let custom = handle
        .save_shell(ShellProfile {
            url: "http://10.0.0.9:8080/api/".into(),
            runtime: RuntimeKind::Java,
            c2_profile: "share_missing_profile".into(),
            ..Default::default()
        })
        .wait_blocking()
        .unwrap();
    let link_custom = handle
        .share_shell_link(custom.id.clone())
        .wait_blocking()
        .unwrap();
    let err = handle2
        .import_shell_link(link_custom)
        .wait_blocking()
        .unwrap_err();
    assert!(err.to_string().contains("share_missing_profile"), "{err}");

    // Invalid links are rejected with validation errors.
    assert!(matches!(
        handle2
            .import_shell_link("http://example.com".to_string())
            .wait_blocking(),
        Err(BackendError::Validation(_))
    ));
    assert!(matches!(
        handle2
            .import_shell_link("wsnext://shell/not-base64!!".to_string())
            .wait_blocking(),
        Err(BackendError::Validation(_))
    ));
}
