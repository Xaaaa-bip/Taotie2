use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

use ws_core::encoding::b64_encode;
use ws_server::{build_router, build_state, AppState, ServerConfig};
use ws_storage::Storage;

#[derive(Default)]
struct MockShellState {
    next_id: usize,
    calls: Vec<(String, Value)>,
    pending_polls: VecDeque<Value>,
    legacy_cmds: Vec<String>,
    return_busy_next: bool,
}

async fn spawn_mock_interactive_shell_server() -> (String, Arc<Mutex<MockShellState>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(MockShellState::default()));
    let state_ret = state.clone();

    tokio::spawn(async move {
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

                let codec = ws_traffic::find_codec("xor").unwrap();
                let ctx = ws_traffic::CodecContext::new(b"0123456789abcdef".to_vec(), "bindpass");
                let plain = codec.decode(&ctx, body).expect("decode request");
                let op: ws_shell::Operation =
                    serde_json::from_slice(&plain).expect("parse operation");

                let result = match op {
                    ws_shell::Operation::Cmd { command } => {
                        state.lock().await.legacy_cmds.push(command.clone());
                        ws_shell::OperationResult::Cmd {
                            exit_code: 0,
                            stdout: format!("legacy:{command}\n"),
                        }
                    }
                    ws_shell::Operation::ModuleInvoke {
                        module,
                        params_json,
                    } => {
                        assert_eq!(module, "interactive_shell");
                        let req: Value = serde_json::from_str(&params_json).unwrap();
                        let method = req["method"].as_str().unwrap().to_string();
                        let args = req["args"].clone();
                        let mut st = state.lock().await;
                        st.calls.push((method.clone(), args.clone()));
                        let resp_json = match method.as_str() {
                            "start" => {
                                st.next_id += 1;
                                let sid = format!("isess-{}", st.next_id);
                                json!({
                                    "success": true,
                                    "sessionId": sid,
                                    "cwd": args["workdir"].as_str().unwrap_or("/tmp"),
                                    "prompt": "$ ",
                                    "outputBase64": b64_encode(b"welcome\n"),
                                    "running": false
                                })
                            }
                            "submitLine" => {
                                if st.return_busy_next {
                                    st.return_busy_next = false;
                                    json!({
                                        "success": false,
                                        "busy": true,
                                        "message": "command still running"
                                    })
                                } else {
                                    let line = args["line"].as_str().unwrap_or("");
                                    st.pending_polls.push_back(json!({
                                        "success": true,
                                        "cursor": 10,
                                        "outputBase64": b64_encode(format!("out:{line}\n").as_bytes()),
                                        "running": false,
                                        "exitCode": 0,
                                        "prompt": "$ "
                                    }));
                                    json!({
                                        "success": true,
                                        "running": true,
                                        "cursor": 10
                                    })
                                }
                            }
                            "poll" => st.pending_polls.pop_front().unwrap_or_else(|| {
                                let cursor = args["cursor"].as_i64().unwrap_or(0);
                                json!({
                                    "success": true,
                                    "cursor": cursor,
                                    "outputBase64": "",
                                    "running": false,
                                    "exitCode": 0,
                                    "prompt": "$ "
                                })
                            }),
                            "interrupt" | "stop" | "killSession" => {
                                json!({ "success": true })
                            }
                            other => panic!("unexpected interactive_shell method: {other}"),
                        };
                        ws_shell::OperationResult::Json {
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

    (format!("http://{addr}/endpoint"), state_ret)
}

fn make_state() -> Arc<AppState> {
    let storage = Storage::open_in_memory().unwrap();
    let vault = ws_core::crypto::SecretBox::from_machine_code("terminal-test").unwrap();
    let cfg = ServerConfig {
        require_auth: false,
        ..Default::default()
    };
    build_state(storage, vault, &cfg)
}

fn make_mock_shell_session(id: &str, url: &str) -> Arc<ws_shell::ShellSession> {
    let profile = ws_core::model::ShellProfile {
        id: id.to_string(),
        url: url.to_string(),
        cryption: "xor".to_string(),
        auth: ws_core::model::ShellAuth {
            password: "bindpass".into(),
            secret_key: "0123456789abcdef".into(),
            runtime_key: String::new(),
        },
        timeouts: ws_core::model::Timeouts {
            connect_ms: 3000,
            read_ms: 3000,
        },
        ..Default::default()
    };
    let codec = ws_traffic::find_codec(&profile.cryption).unwrap();
    let channel = Arc::new(
        ws_transport::PlainHttpChannel::new(ws_transport::HttpClientConfig::from_profile(&profile))
            .unwrap(),
    );
    Arc::new(ws_shell::ShellSession::new(
        profile,
        codec,
        channel,
        Arc::new(ws_shell::JsonDriver),
    ))
}

async fn start_server(state: Arc<AppState>) -> SocketAddr {
    let app = build_router(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

/// Minimal RFC 6455 loopback client for integration testing `/ws/terminal/{id}`
/// without pulling additional crates into `ws-server/Cargo.toml`.
struct TestWsClient {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl TestWsClient {
    async fn connect(addr: SocketAddr, path: &str) -> Self {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();

        let mut buf = Vec::new();
        let mut tmp = [0u8; 1024];
        let header_end = loop {
            let n = stream.read(&mut tmp).await.unwrap();
            assert!(n > 0, "EOF during WebSocket handshake");
            buf.extend_from_slice(&tmp[..n]);
            if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break p + 4;
            }
        };
        let head = String::from_utf8_lossy(&buf[..header_end]);
        assert!(
            head.starts_with("HTTP/1.1 101 "),
            "expected 101 Switching Protocols, got: {head}"
        );
        buf.drain(..header_end);
        Self { stream, buf }
    }

    async fn send_text(&mut self, text: &str) {
        let payload = text.as_bytes();
        let mask = [0x11u8, 0x22, 0x33, 0x44];
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(0x81); // FIN + text frame
        if payload.len() <= 125 {
            frame.push(0x80 | payload.len() as u8);
        } else if payload.len() <= u16::MAX as usize {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        for (i, b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i % 4]);
        }
        self.stream.write_all(&frame).await.unwrap();
        self.stream.flush().await.unwrap();
    }

    async fn ensure_bytes(&mut self, count: usize) {
        let mut tmp = [0u8; 4096];
        while self.buf.len() < count {
            let n = tokio::time::timeout(Duration::from_secs(5), self.stream.read(&mut tmp))
                .await
                .expect("timed out waiting for WS bytes")
                .expect("WS read error");
            assert!(n > 0, "unexpected WS EOF");
            self.buf.extend_from_slice(&tmp[..n]);
        }
    }

    async fn recv_text(&mut self) -> String {
        loop {
            self.ensure_bytes(2).await;
            let b0 = self.buf[0];
            let b1 = self.buf[1];
            let opcode = b0 & 0x0f;
            let masked = (b1 & 0x80) != 0;
            let mut offset = 2usize;
            let len = match b1 & 0x7f {
                126 => {
                    self.ensure_bytes(offset + 2).await;
                    let n = u16::from_be_bytes([self.buf[offset], self.buf[offset + 1]]) as usize;
                    offset += 2;
                    n
                }
                127 => {
                    self.ensure_bytes(offset + 8).await;
                    let arr: [u8; 8] = self.buf[offset..offset + 8].try_into().unwrap();
                    offset += 8;
                    u64::from_be_bytes(arr) as usize
                }
                n => n as usize,
            };
            let mask_key = if masked {
                self.ensure_bytes(offset + 4).await;
                let k = [
                    self.buf[offset],
                    self.buf[offset + 1],
                    self.buf[offset + 2],
                    self.buf[offset + 3],
                ];
                offset += 4;
                Some(k)
            } else {
                None
            };
            self.ensure_bytes(offset + len).await;
            let mut payload = self.buf[offset..offset + len].to_vec();
            self.buf.drain(..offset + len);
            if let Some(k) = mask_key {
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= k[i % 4];
                }
            }
            match opcode {
                1 => return String::from_utf8(payload).unwrap(),
                8 => panic!("unexpected WebSocket close frame"),
                _ => continue,
            }
        }
    }

    async fn recv_json(&mut self) -> Value {
        let text = self.recv_text().await;
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("invalid JSON frame '{text}': {e}"))
    }
}

#[tokio::test]
async fn ws_terminal_structured_lifecycle_and_busy_handling() {
    let (mock_url, mock_state) = spawn_mock_interactive_shell_server().await;
    let state = make_state();
    state
        .sessions
        .insert(make_mock_shell_session("shell-term", &mock_url));
    let addr = start_server(state).await;

    let mut ws = TestWsClient::connect(addr, "/ws/terminal/shell-term").await;

    ws.send_text(
        &json!({
            "type": "start",
            "program": "/bin/sh",
            "workdir": "/var/tmp",
            "cols": 100,
            "rows": 30
        })
        .to_string(),
    )
    .await;
    let started = ws.recv_json().await;
    assert_eq!(
        started,
        json!({
            "type": "started",
            "sessionId": "isess-1",
            "cwd": "/var/tmp",
            "prompt": "$ ",
            "output": "welcome\n"
        })
    );

    ws.send_text(&json!({ "type": "resize", "cols": 120, "rows": 40 }).to_string())
        .await;
    assert_eq!(
        ws.recv_json().await,
        json!({ "type": "resized", "cols": 120, "rows": 40 })
    );

    ws.send_text(&json!({ "type": "stdin", "data": "echo hi" }).to_string())
        .await;
    let stdout = ws.recv_json().await;
    assert_eq!(
        stdout,
        json!({
            "type": "stdout",
            "data": "out:echo hi\n",
            "cursor": 10,
            "running": false,
            "exit_code": 0,
            "prompt": "$ "
        })
    );
    let exit = ws.recv_json().await;
    assert_eq!(
        exit,
        json!({
            "type": "exit",
            "exit_code": 0,
            "prompt": "$ "
        })
    );

    // Busy submitLine must be ignored without emitting an error frame.
    mock_state.lock().await.return_busy_next = true;
    ws.send_text(&json!({ "type": "stdin", "data": "second" }).to_string())
        .await;
    ws.send_text(&json!({ "type": "interrupt" }).to_string())
        .await;
    ws.send_text(&json!({ "type": "close" }).to_string()).await;
    assert_eq!(ws.recv_json().await, json!({ "type": "closed" }));

    let st = mock_state.lock().await;
    assert!(st
        .calls
        .iter()
        .any(|(m, a)| { m == "start" && a["program"] == "/bin/sh" && a["workdir"] == "/var/tmp" }));
    assert!(st
        .calls
        .iter()
        .any(|(m, a)| m == "submitLine" && a["sessionId"] == "isess-1" && a["line"] == "echo hi"));
    assert!(st
        .calls
        .iter()
        .any(|(m, a)| m == "interrupt" && a["sessionId"] == "isess-1"));
    assert!(st
        .calls
        .iter()
        .any(|(m, a)| m == "stop" && a["sessionId"] == "isess-1"));
    // Idle polls after exit must not cause errors or extra submits.
    assert!(st.legacy_cmds.is_empty());
}

#[tokio::test]
async fn ws_terminal_autostarts_on_stdin_and_stops_on_disconnect() {
    let (mock_url, mock_state) = spawn_mock_interactive_shell_server().await;
    let state = make_state();
    state
        .sessions
        .insert(make_mock_shell_session("shell-auto", &mock_url));
    let addr = start_server(state).await;

    let mut ws = TestWsClient::connect(addr, "/ws/terminal/shell-auto").await;
    ws.send_text(&json!({ "type": "stdin", "data": "pwd" }).to_string())
        .await;

    let started = ws.recv_json().await;
    assert_eq!(started["type"], "started");
    assert_eq!(started["sessionId"], "isess-1");

    let stdout = ws.recv_json().await;
    assert_eq!(stdout["type"], "stdout");
    assert_eq!(stdout["data"], "out:pwd\n");

    let exit = ws.recv_json().await;
    assert_eq!(exit["type"], "exit");
    assert_eq!(exit["exit_code"], 0);

    drop(ws);

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if mock_state
                .lock()
                .await
                .calls
                .iter()
                .any(|(m, a)| m == "stop" && a["sessionId"] == "isess-1")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("timed out waiting for interactive_shell stop on disconnect");
}

#[tokio::test]
async fn ws_terminal_preserves_legacy_plain_text_protocol() {
    let (mock_url, mock_state) = spawn_mock_interactive_shell_server().await;
    let state = make_state();
    state
        .sessions
        .insert(make_mock_shell_session("shell-legacy", &mock_url));
    let addr = start_server(state).await;

    let mut ws = TestWsClient::connect(addr, "/ws/terminal/shell-legacy").await;
    ws.send_text("whoami").await;

    let reply = ws.recv_json().await;
    assert_eq!(
        reply,
        json!({
            "ok": true,
            "exit_code": 0,
            "stdout": "legacy:whoami\n"
        })
    );

    let st = mock_state.lock().await;
    assert_eq!(st.legacy_cmds, vec!["whoami".to_string()]);
    assert!(st.calls.is_empty());
}
