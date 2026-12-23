//! Loopback integration tests: a local mock runtime speaking the generic JSON protocol
//! over the `xor` codec, exercised through `PlainHttpChannel` + `ShellSession`/`SessionManager`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

use ws_core::encoding::{b64_decode, b64_encode};
use ws_core::model::{ShellAuth, ShellProfile};
use ws_core::WsError;
use ws_shell::ops::{file_ops, shell_ops, tunnel_ops};
use ws_shell::{
    BasicInfo, FileEntry, JsonDriver, Operation, OperationResult, SessionManager, ShellSession,
};
use ws_traffic::{find_codec, CodecContext};
use ws_transport::{HttpClientConfig, PlainHttpChannel};

const REQ_LEFT: &str = "p=";
const REQ_RIGHT: &str = "&q=1";

#[derive(Default)]
struct MockState {
    files: HashMap<String, Vec<u8>>,
}

async fn spawn_mock_server() -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(MockState::default()));
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let state = state.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let header_end = loop {
                    let n = match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break p + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&buf[..header_end]).into_owned();
                let content_length = headers
                    .lines()
                    .find_map(|l| {
                        let lower = l.to_ascii_lowercase();
                        lower
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                while buf.len() < header_end + content_length {
                    let n = match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&tmp[..n]);
                }
                let body = &buf[header_end..buf.len().min(header_end + content_length)];

                let codec = find_codec("xor").unwrap();
                let ctx = CodecContext::new(b"0123456789abcdef".to_vec(), "bindpass");
                // Strip req_left / req_right just like a generated runtime template would.
                let stripped = body
                    .strip_prefix(REQ_LEFT.as_bytes())
                    .and_then(|b| b.strip_suffix(REQ_RIGHT.as_bytes()))
                    .unwrap_or(body);
                let plain = codec.decode(&ctx, stripped).expect("decode request");
                let op: Operation = serde_json::from_slice(&plain).expect("parse operation");

                let result = match op {
                    Operation::Test | Operation::Info => OperationResult::Basic(BasicInfo {
                        os: "linux".into(),
                        user: "www-data".into(),
                        arch: "x86_64".into(),
                        hostname: "mock-host".into(),
                    }),
                    Operation::Cmd { command } => OperationResult::Cmd {
                        exit_code: 0,
                        stdout: format!("ran:{command}"),
                    },
                    Operation::FileWrite { path, data_b64 } => {
                        let data = b64_decode(&data_b64).expect("b64");
                        state.lock().await.files.insert(path, data);
                        OperationResult::Ok
                    }
                    Operation::FileRead { path } => {
                        let data = state
                            .lock()
                            .await
                            .files
                            .get(&path)
                            .cloned()
                            .unwrap_or_default();
                        OperationResult::FileData {
                            data_b64: b64_encode(&data),
                        }
                    }
                    Operation::FileList { path } => {
                        let files = state.lock().await;
                        let entries = files
                            .files
                            .iter()
                            .filter(|(p, _)| p.starts_with(&path))
                            .map(|(p, d)| FileEntry {
                                name: p.rsplit('/').next().unwrap_or(p).to_string(),
                                path: p.clone(),
                                is_dir: false,
                                size: d.len() as u64,
                                ..Default::default()
                            })
                            .collect::<Vec<_>>();
                        OperationResult::Files(entries)
                    }
                    Operation::FileDelete { path } => {
                        state.lock().await.files.remove(&path);
                        OperationResult::Ok
                    }
                    Operation::FileMkdir { path: _ } => OperationResult::Ok,
                    Operation::Netstat => OperationResult::Text {
                        text: "LISTEN 0.0.0.0:80".into(),
                    },
                    Operation::ModuleInvoke {
                        module,
                        params_json,
                    } => OperationResult::Json {
                        json: format!("{{\"module\":\"{module}\",\"params\":{params_json}}}"),
                    },
                };

                let plain_resp = serde_json::to_vec(&result).unwrap();
                let encoded = codec.encode(&ctx, &plain_resp).unwrap();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    encoded.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&encoded).await;
                let _ = sock.flush().await;
            });
        }
    });
    (format!("http://{addr}/endpoint"), handle)
}

fn make_profile(id: &str, url: &str) -> ShellProfile {
    ShellProfile {
        id: id.to_string(),
        url: url.to_string(),
        cryption: "xor".to_string(),
        auth: ShellAuth {
            password: "bindpass".into(),
            secret_key: "0123456789abcdef".into(),
            runtime_key: String::new(),
        },
        req_left: REQ_LEFT.to_string(),
        req_right: REQ_RIGHT.to_string(),
        timeouts: ws_core::model::Timeouts {
            connect_ms: 3000,
            read_ms: 3000,
        },
        ..Default::default()
    }
}

fn make_session(profile: ShellProfile) -> ShellSession {
    let codec = find_codec(&profile.cryption).unwrap();
    let channel =
        Arc::new(PlainHttpChannel::new(HttpClientConfig::from_profile(&profile)).unwrap());
    ShellSession::new(profile, codec, channel, Arc::new(JsonDriver))
}

#[tokio::test]
async fn session_roundtrip_through_xor_channel() {
    let (url, _server) = spawn_mock_server().await;
    let session = make_session(make_profile("s1", &url));

    let info = session.ensure().await.unwrap();
    assert_eq!(info.hostname, "mock-host");
    assert_eq!(info.os, "linux");
    assert!(session.is_initialized());

    assert_eq!(session.cmd("whoami").await.unwrap(), "ran:whoami");

    let payload = b"hello file".to_vec();
    let r = session
        .execute(Operation::FileWrite {
            path: "/tmp/a.txt".into(),
            data_b64: b64_encode(&payload),
        })
        .await
        .unwrap();
    assert_eq!(r, OperationResult::Ok);

    match session
        .execute(Operation::FileRead {
            path: "/tmp/a.txt".into(),
        })
        .await
        .unwrap()
    {
        OperationResult::FileData { data_b64 } => {
            assert_eq!(b64_decode(&data_b64).unwrap(), payload)
        }
        other => panic!("unexpected: {other:?}"),
    }

    match session
        .execute(Operation::FileList {
            path: "/tmp/".into(),
        })
        .await
        .unwrap()
    {
        OperationResult::Files(entries) => {
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].name, "a.txt");
            assert_eq!(entries[0].size, 10);
        }
        other => panic!("unexpected: {other:?}"),
    }

    session
        .execute(Operation::FileDelete {
            path: "/tmp/a.txt".into(),
        })
        .await
        .unwrap();
    match session
        .execute(Operation::FileRead {
            path: "/tmp/a.txt".into(),
        })
        .await
        .unwrap()
    {
        OperationResult::FileData { data_b64 } => {
            assert!(b64_decode(&data_b64).unwrap().is_empty())
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[tokio::test]
async fn session_manager_pool_and_eviction() {
    let (url, _server) = spawn_mock_server().await;
    let mgr = SessionManager::new(Duration::from_millis(80));
    let session = Arc::new(make_session(make_profile("s1", &url)));
    mgr.insert(session);
    assert_eq!(mgr.len(), 1);

    let info = mgr.ensure("s1").await.unwrap();
    assert_eq!(info.user, "www-data");
    // Missing session id -> NotFound
    assert!(mgr.ensure("nope").await.is_err());

    tokio::time::sleep(Duration::from_millis(120)).await;
    let evicted = mgr.evict_idle();
    assert_eq!(evicted, vec!["s1".to_string()]);
    assert!(mgr.is_empty());
    assert!(mgr.ensure("s1").await.is_err());

    // Fresh session, long ttl -> not evicted
    let mgr2 = SessionManager::new(Duration::from_secs(60));
    mgr2.insert(Arc::new(make_session(make_profile("s2", &url))));
    assert!(mgr2.evict_idle().is_empty());
    assert_eq!(mgr2.len(), 1);
    assert!(mgr2.remove("s2"));
    assert!(mgr2.is_empty());
}

#[tokio::test]
async fn shell_ops_end_to_end() {
    let (url, _server) = spawn_mock_server().await;
    let session = make_session(make_profile("ops-shell", &url));

    let test_res = shell_ops::test(&session).await.unwrap();
    assert_eq!(
        test_res,
        OperationResult::Basic(BasicInfo {
            os: "linux".into(),
            user: "www-data".into(),
            arch: "x86_64".into(),
            hostname: "mock-host".into(),
        })
    );

    let info = shell_ops::info(&session).await.unwrap();
    assert_eq!(info.hostname, "mock-host");
    assert_eq!(info.user, "www-data");
    assert_eq!(info.arch, "x86_64");

    assert!(!session.is_initialized());
    let ensured = shell_ops::ensure_info(&session).await.unwrap();
    assert_eq!(ensured, info);
    assert!(session.is_initialized());

    let cmd_res = shell_ops::cmd(&session, "id").await.unwrap();
    assert_eq!(
        cmd_res,
        OperationResult::Cmd {
            exit_code: 0,
            stdout: "ran:id".into(),
        }
    );
    assert_eq!(
        shell_ops::cmd_stdout(&session, "uname -a").await.unwrap(),
        "ran:uname -a"
    );

    let netstat = shell_ops::netstat(&session).await.unwrap();
    assert_eq!(netstat, "LISTEN 0.0.0.0:80");

    let mod_res = shell_ops::invoke_module(&session, "probe", r#"{"k":1}"#)
        .await
        .unwrap();
    assert_eq!(
        mod_res,
        OperationResult::Json {
            json: r#"{"module":"probe","params":{"k":1}}"#.into(),
        }
    );
}

#[tokio::test]
async fn file_ops_end_to_end_and_chunked_transfer() {
    let (url, _server) = spawn_mock_server().await;
    let session = make_session(make_profile("ops-file", &url));

    file_ops::mkdir(&session, "/ops").await.unwrap();

    let text_b64 = b64_encode(b"hello ops file");
    file_ops::write_file_b64(&session, "/ops/hello.txt", &text_b64)
        .await
        .unwrap();

    let got_b64 = file_ops::read_file_b64(&session, "/ops/hello.txt")
        .await
        .unwrap();
    assert_eq!(b64_decode(&got_b64).unwrap(), b"hello ops file");
    assert_eq!(
        file_ops::read_file_bytes(&session, "/ops/hello.txt")
            .await
            .unwrap(),
        b"hello ops file"
    );

    let entries = file_ops::list_dir(&session, "/ops/").await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "hello.txt");
    assert_eq!(entries[0].path, "/ops/hello.txt");
    assert_eq!(entries[0].size, 14);
    assert!(!entries[0].is_dir);

    // Multi-chunk binary payload with non-3-byte-aligned chunk size (37) to exercise
    // base64 padding boundaries across chunk split/reassembly and remote write/read.
    let binary_payload: Vec<u8> = (0u8..250u8).collect();
    let binary_b64 = b64_encode(&binary_payload);

    let chunks = file_ops::split_b64_chunks(&binary_b64, 37).unwrap();
    assert_eq!(chunks.len(), 7);
    let rejoined_b64 = file_ops::join_b64_chunks(&chunks).unwrap();
    assert_eq!(b64_decode(&rejoined_b64).unwrap(), binary_payload);

    let written = file_ops::upload_file_chunked(&session, "/ops/chunked.bin", &binary_b64, 37)
        .await
        .unwrap();
    assert_eq!(written, binary_payload.len());

    let remote_b64 = file_ops::read_file_b64(&session, "/ops/chunked.bin")
        .await
        .unwrap();
    assert_eq!(b64_decode(&remote_b64).unwrap(), binary_payload);

    let dl_chunks = file_ops::download_file_chunks(&session, "/ops/chunked.bin", 50)
        .await
        .unwrap();
    assert_eq!(dl_chunks.len(), 5);
    let dl_b64 = file_ops::download_file_chunked(&session, "/ops/chunked.bin", 50)
        .await
        .unwrap();
    assert_eq!(b64_decode(&dl_b64).unwrap(), binary_payload);

    // Empty file roundtrip
    assert_eq!(
        file_ops::upload_file_chunked(&session, "/ops/empty.bin", "", 16)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        file_ops::download_file_chunked(&session, "/ops/empty.bin", 16)
            .await
            .unwrap(),
        ""
    );

    // Validation & encoding error checks
    assert!(matches!(
        file_ops::upload_file_chunked(&session, "/ops/bad.bin", &binary_b64, 0).await,
        Err(WsError::Validation(_))
    ));
    assert!(matches!(
        file_ops::download_file_chunked(&session, "/ops/chunked.bin", 0).await,
        Err(WsError::Validation(_))
    ));
    assert!(matches!(
        file_ops::upload_file_chunked(&session, "/ops/bad.bin", "!!!not-base64!!!", 16).await,
        Err(WsError::Encoding(_))
    ));

    file_ops::delete_file(&session, "/ops/hello.txt")
        .await
        .unwrap();
    assert!(file_ops::read_file_bytes(&session, "/ops/hello.txt")
        .await
        .unwrap()
        .is_empty());
}

#[derive(Default)]
struct MockTcpProxyState {
    next_id: u64,
    buffers: HashMap<String, Vec<u8>>,
    connects: Vec<(String, String, String, u16)>,
    closed: Vec<(String, String)>,
}

async fn spawn_mock_tcp_proxy_server() -> (
    String,
    Arc<Mutex<MockTcpProxyState>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(MockTcpProxyState::default()));
    let state_for_task = state.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let state = state_for_task.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let header_end = loop {
                    let n = match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break p + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&buf[..header_end]).into_owned();
                let content_length = headers
                    .lines()
                    .find_map(|l| {
                        let lower = l.to_ascii_lowercase();
                        lower
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                while buf.len() < header_end + content_length {
                    let n = match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&tmp[..n]);
                }
                let body = &buf[header_end..buf.len().min(header_end + content_length)];

                let codec = find_codec("xor").unwrap();
                let ctx = CodecContext::new(b"0123456789abcdef".to_vec(), "bindpass");
                let stripped = body
                    .strip_prefix(REQ_LEFT.as_bytes())
                    .and_then(|b| b.strip_suffix(REQ_RIGHT.as_bytes()))
                    .unwrap_or(body);
                let plain = codec.decode(&ctx, stripped).expect("decode request");
                let op: Operation = serde_json::from_slice(&plain).expect("parse operation");

                let result = match op {
                    Operation::ModuleInvoke {
                        module,
                        params_json,
                    } => {
                        let req: serde_json::Value = serde_json::from_str(&params_json).unwrap();
                        let method = req["method"].as_str().unwrap();
                        let args = &req["args"];
                        let resp_json = match method {
                            "connect" => {
                                let host = args["host"].as_str().unwrap().to_string();
                                let port = args["port"].as_u64().unwrap() as u16;
                                assert_eq!(args["tls"].as_bool(), Some(false));
                                assert_eq!(args["timeout"].as_u64(), Some(10_000));
                                if port == 1 {
                                    serde_json::json!({
                                        "success": false,
                                        "error": { "code": "ECONNREFUSED", "message": "connection refused" }
                                    })
                                } else {
                                    let mut st = state.lock().await;
                                    st.next_id += 1;
                                    let ch = format!("ch-{}", st.next_id);
                                    st.connects.push((module, ch.clone(), host, port));
                                    st.buffers.insert(ch.clone(), Vec::new());
                                    serde_json::json!({ "success": true, "channelId": ch })
                                }
                            }
                            "send" => {
                                let ch = args["channelId"].as_str().unwrap();
                                let data = b64_decode(args["data"].as_str().unwrap()).unwrap();
                                let len = data.len();
                                let mut st = state.lock().await;
                                if let Some(b) = st.buffers.get_mut(ch) {
                                    b.extend_from_slice(&data);
                                    serde_json::json!({ "success": true, "bytesSent": len })
                                } else {
                                    serde_json::json!({
                                        "success": false,
                                        "error": { "code": "NOT_FOUND", "message": "unknown channel" }
                                    })
                                }
                            }
                            "recv" => {
                                let ch = args["channelId"].as_str().unwrap();
                                assert_eq!(args["timeout"].as_u64(), Some(5_000));
                                let max_bytes = args["maxBytes"].as_u64().unwrap() as usize;
                                let mut st = state.lock().await;
                                if let Some(b) = st.buffers.get_mut(ch) {
                                    let take = b.len().min(max_bytes);
                                    let chunk: Vec<u8> = b.drain(..take).collect();
                                    serde_json::json!({
                                        "success": true,
                                        "data": b64_encode(&chunk),
                                        "bytesRead": chunk.len(),
                                        "eof": false
                                    })
                                } else {
                                    serde_json::json!({
                                        "success": true,
                                        "data": "",
                                        "bytesRead": 0,
                                        "eof": true
                                    })
                                }
                            }
                            "close" => {
                                let ch = args["channelId"].as_str().unwrap().to_string();
                                let mut st = state.lock().await;
                                st.buffers.remove(&ch);
                                st.closed.push((module, ch));
                                serde_json::json!({ "success": true })
                            }
                            other => serde_json::json!({
                                "success": false,
                                "error": { "code": "BAD_METHOD", "message": other }
                            }),
                        };
                        OperationResult::Json {
                            json: resp_json.to_string(),
                        }
                    }
                    other => panic!("unexpected op: {other:?}"),
                };

                let plain_resp = serde_json::to_vec(&result).unwrap();
                let encoded = codec.encode(&ctx, &plain_resp).unwrap();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    encoded.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&encoded).await;
                let _ = sock.flush().await;
            });
        }
    });
    (format!("http://{addr}/endpoint"), state, handle)
}

#[tokio::test]
async fn tunnel_ops_tcp_proxy_roundtrip_and_errors() {
    let (url, state, _server) = spawn_mock_tcp_proxy_server().await;
    let session = make_session(make_profile("ops-tunnel", &url));

    let default_cfg = tunnel_ops::TunnelConfig::new("127.0.0.1", 8080);
    assert_eq!(default_cfg.module_name, "tcp_proxy");

    // TunnelHandle with overridden module name dispatches all lifecycle calls to that module
    // and replaces initial tunnel_id with the channelId returned by connect.
    let custom_cfg = default_cfg.clone().with_module("custom_proxy");
    let mut handle = tunnel_ops::TunnelHandle::new(&session, "placeholder-id", custom_cfg.clone());
    assert_eq!(handle.tunnel_id(), "placeholder-id");
    assert_eq!(handle.config(), &custom_cfg);
    assert_eq!(handle.state(), tunnel_ops::TunnelState::Idle);
    assert_eq!(handle.session().id, "ops-tunnel");

    handle.open().await.unwrap();
    assert_eq!(handle.tunnel_id(), "ch-1");
    assert_eq!(handle.state(), tunnel_ops::TunnelState::Open);

    assert_eq!(handle.send(b"hello world").await.unwrap(), 11);
    assert_eq!(handle.recv(5).await.unwrap(), b"hello");
    assert_eq!(handle.recv(64).await.unwrap(), b" world");
    assert!(handle.recv(64).await.unwrap().is_empty());

    handle.close().await.unwrap();
    assert_eq!(handle.state(), tunnel_ops::TunnelState::Closed);

    // Recv after close gets eof:true with empty data -> Ok(vec![]).
    assert!(handle.recv(64).await.unwrap().is_empty());
    // Send after close surfaces remote error code and message.
    assert!(matches!(
        handle.send(b"after-close").await,
        Err(WsError::Session(msg)) if msg.contains("NOT_FOUND") && msg.contains("unknown channel")
    ));

    // Free functions default to "tcp_proxy".
    let ch2 = tunnel_ops::open_tunnel(&session, &default_cfg)
        .await
        .unwrap();
    assert_eq!(ch2, "ch-2");
    assert_eq!(
        tunnel_ops::send_bytes(&session, &ch2, b"ping")
            .await
            .unwrap(),
        4
    );
    assert_eq!(
        tunnel_ops::recv_bytes(&session, &ch2, 32).await.unwrap(),
        b"ping"
    );
    tunnel_ops::close_tunnel(&session, &ch2).await.unwrap();

    // Failed connect leaves handle Idle with original tunnel_id.
    let bad_cfg = tunnel_ops::TunnelConfig::new("127.0.0.1", 1);
    let mut bad_handle = tunnel_ops::TunnelHandle::new(&session, "init-id", bad_cfg);
    assert!(matches!(
        bad_handle.open().await,
        Err(WsError::Session(msg)) if msg.contains("ECONNREFUSED") && msg.contains("connection refused")
    ));
    assert_eq!(bad_handle.state(), tunnel_ops::TunnelState::Idle);
    assert_eq!(bad_handle.tunnel_id(), "init-id");

    let st = state.lock().await;
    assert_eq!(
        st.connects,
        vec![
            (
                "custom_proxy".into(),
                "ch-1".into(),
                "127.0.0.1".into(),
                8080
            ),
            ("tcp_proxy".into(), "ch-2".into(), "127.0.0.1".into(), 8080),
        ]
    );
    assert_eq!(
        st.closed,
        vec![
            ("custom_proxy".into(), "ch-1".into()),
            ("tcp_proxy".into(), "ch-2".into()),
        ]
    );
}
