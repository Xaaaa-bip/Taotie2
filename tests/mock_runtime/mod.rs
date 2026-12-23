//! Local mock runtime HTTP server speaking the generic `JsonDriver` protocol
//! (`Operation` <-> `OperationResult`) over the `xor` traffic codec.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::Arc;

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use ws_core::encoding::{b64_decode, b64_encode};
use ws_shell::{BasicInfo, FileEntry, Operation, OperationResult};
use ws_traffic::{find_codec, CodecContext};

pub const CRYPTION: &str = "xor";
pub const PASSWORD: &str = "bindpass";
pub const SECRET_KEY: &str = "0123456789abcdef";
pub const REQ_LEFT: &str = "p=";
pub const REQ_RIGHT: &str = "&q=1";

/// Handle to a running mock runtime server.
pub struct MockRuntime {
    pub addr: SocketAddr,
    pub handle: JoinHandle<()>,
}

impl MockRuntime {
    pub fn url(&self) -> String {
        format!("http://{}/endpoint", self.addr)
    }
}

#[derive(Default)]
struct MockState {
    files: BTreeMap<String, Vec<u8>>,
    dirs: BTreeSet<String>,
}

/// Spawn a mock runtime server bound to an ephemeral loopback port.
pub async fn spawn() -> MockRuntime {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock runtime");
    let addr = listener.local_addr().expect("mock runtime local_addr");
    let state = Arc::new(Mutex::new(MockState::default()));

    let handle = tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                break;
            };
            let state = state.clone();
            tokio::spawn(async move {
                handle_connection(sock, state).await;
            });
        }
    });

    MockRuntime { addr, handle }
}

async fn handle_connection(mut sock: TcpStream, state: Arc<Mutex<MockState>>) {
    let Some(body) = read_http_body(&mut sock).await else {
        return;
    };

    let Some(codec) = find_codec(CRYPTION) else {
        write_http_response(&mut sock, "500 Internal Server Error", b"missing codec").await;
        return;
    };
    let ctx = CodecContext::new(SECRET_KEY.as_bytes().to_vec(), PASSWORD);
    let stripped = body
        .strip_prefix(REQ_LEFT.as_bytes())
        .and_then(|b| b.strip_suffix(REQ_RIGHT.as_bytes()))
        .unwrap_or(&body);

    let Ok(plain) = codec.decode(&ctx, stripped) else {
        write_http_response(&mut sock, "400 Bad Request", b"decode error").await;
        return;
    };
    let Ok(op) = serde_json::from_slice::<Operation>(&plain) else {
        write_http_response(&mut sock, "400 Bad Request", b"invalid operation").await;
        return;
    };

    let result = dispatch_op(&state, op).await;
    let Ok(plain_resp) = serde_json::to_vec(&result) else {
        write_http_response(&mut sock, "500 Internal Server Error", b"serialize error").await;
        return;
    };
    let Ok(encoded) = codec.encode(&ctx, &plain_resp) else {
        write_http_response(&mut sock, "500 Internal Server Error", b"encode error").await;
        return;
    };
    write_http_response(&mut sock, "200 OK", &encoded).await;
}

async fn read_http_body(sock: &mut TcpStream) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let headers = String::from_utf8_lossy(&buf[..header_end]);
    let content_length = headers
        .lines()
        .find_map(|line| {
            let lower = line.to_ascii_lowercase();
            lower
                .strip_prefix("content-length:")
                .and_then(|v| v.trim().parse::<usize>().ok())
        })
        .unwrap_or(0);
    while buf.len() < header_end + content_length {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let end = buf.len().min(header_end + content_length);
    Some(buf[header_end..end].to_vec())
}

async fn dispatch_op(state: &Arc<Mutex<MockState>>, op: Operation) -> OperationResult {
    match op {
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
        Operation::Netstat => OperationResult::Text {
            text: "tcp LISTEN 0.0.0.0:80".into(),
        },
        Operation::FileList { path } => {
            let prefix = normalize_prefix(&path);
            let st = state.lock().await;
            let mut entries = Vec::new();
            for dir in &st.dirs {
                if dir != &path && dir.starts_with(&prefix) {
                    entries.push(FileEntry {
                        name: base_name(dir),
                        path: dir.clone(),
                        is_dir: true,
                        size: 0,
                        ..Default::default()
                    });
                }
            }
            for (file_path, data) in &st.files {
                if file_path.starts_with(&prefix) {
                    entries.push(FileEntry {
                        name: base_name(file_path),
                        path: file_path.clone(),
                        is_dir: false,
                        size: data.len() as u64,
                        ..Default::default()
                    });
                }
            }
            OperationResult::Files(entries)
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
        Operation::FileWrite { path, data_b64 } => {
            let data = b64_decode(&data_b64).unwrap_or_default();
            state.lock().await.files.insert(path, data);
            OperationResult::Ok
        }
        Operation::FileMkdir { path } => {
            state.lock().await.dirs.insert(path);
            OperationResult::Ok
        }
        Operation::FileDelete { path } => {
            let mut st = state.lock().await;
            st.files.remove(&path);
            st.dirs.remove(&path);
            OperationResult::Ok
        }
        Operation::ModuleInvoke {
            module,
            params_json,
        } => {
            let params: serde_json::Value = serde_json::from_str(&params_json)
                .unwrap_or(serde_json::Value::String(params_json));
            OperationResult::Json {
                json: json!({ "module": module, "params": params }).to_string(),
            }
        }
    }
}

fn normalize_prefix(path: &str) -> String {
    if path.is_empty() || path == "/" {
        "/".to_string()
    } else if path.ends_with('/') {
        path.to_string()
    } else {
        format!("{path}/")
    }
}

fn base_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .to_string()
}

async fn write_http_response(sock: &mut TcpStream, status: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = sock.write_all(head.as_bytes()).await;
    let _ = sock.write_all(body).await;
    let _ = sock.flush().await;
}
