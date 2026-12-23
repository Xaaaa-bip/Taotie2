use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use ws_core::Result as WsResult;
use ws_server::tunnels::socks5::{
    client_connect, Socks5Credentials, AUTH_NONE, REP_ADDRESS_TYPE_NOT_SUPPORTED,
    REP_COMMAND_NOT_SUPPORTED, SOCKS_VERSION,
};
use ws_server::tunnels::{
    DirectTcpConnector, TargetAddr, TunnelConnector, TunnelKind, TunnelStatus, TunnelStream,
};
use ws_server::{build_router, build_state, AppState, ServerConfig, TunnelManager};
use ws_storage::Storage;

/// Minimal custom connector implementing only `TunnelConnector::connect` to verify
/// the exact trait contract works for both port forwarding and fixed-upstream SOCKS5.
struct LoopbackDirectConnector {
    target: SocketAddr,
}

#[async_trait]
impl TunnelConnector for LoopbackDirectConnector {
    async fn connect(&self) -> WsResult<TunnelStream> {
        let stream = TcpStream::connect(self.target).await?;
        let _ = stream.set_nodelay(true);
        Ok(Box::new(stream))
    }
}

/// Start a loopback TCP echo server and return its bound socket address.
async fn spawn_echo_server(bind: &str) -> std::io::Result<SocketAddr> {
    let listener = TcpListener::bind(bind).await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                loop {
                    match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if stream.write_all(&buf[..n]).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        }
    });
    Ok(addr)
}

async fn assert_echo(stream: &mut TcpStream, payload: &[u8]) {
    stream.write_all(payload).await.unwrap();
    stream.flush().await.unwrap();
    let mut echoed = vec![0u8; payload.len()];
    tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut echoed))
        .await
        .expect("timed out waiting for echo")
        .expect("failed to read echoed bytes");
    assert_eq!(echoed, payload);
}

async fn assert_port_closed(addr: SocketAddr) {
    let res = tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(addr)).await;
    if let Ok(Ok(_)) = res {
        panic!("expected listener port {addr} to be closed after stop");
    }
}

fn make_state(require_auth: bool) -> Arc<AppState> {
    let storage = Storage::open_in_memory().unwrap();
    let vault = ws_core::crypto::SecretBox::from_machine_code("tunnels-test").unwrap();
    let cfg = ServerConfig {
        require_auth,
        ..Default::default()
    };
    build_state(storage, vault, &cfg)
}

async fn start_server(state: Arc<AppState>) -> String {
    let app = build_router(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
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

#[test]
fn target_addr_parse_covers_ipv4_domain_ipv6() {
    assert_eq!(
        TargetAddr::parse("127.0.0.1:8080").unwrap(),
        TargetAddr::Ipv4(Ipv4Addr::LOCALHOST, 8080)
    );
    assert_eq!(
        TargetAddr::parse("[::1]:9090").unwrap(),
        TargetAddr::Ipv6(Ipv6Addr::LOCALHOST, 9090)
    );
    assert_eq!(
        TargetAddr::parse("example.internal:443").unwrap(),
        TargetAddr::Domain("example.internal".into(), 443)
    );
    assert!(TargetAddr::parse("127.0.0.1:0").is_err());
    assert!(TargetAddr::parse("no-port").is_err());
    assert!(TargetAddr::parse("").is_err());
}

#[tokio::test]
async fn socks5_no_auth_echo_ipv4_domain_and_stop() {
    let echo_addr = spawn_echo_server("127.0.0.1:0").await.unwrap();
    let mgr = TunnelManager::new();

    // Dynamic direct TCP connector resolves IPv4 and domain targets requested by SOCKS5 clients.
    let info = mgr
        .start_socks5(
            Some("socks-dynamic".into()),
            "127.0.0.1:0",
            None,
            Arc::new(DirectTcpConnector::dynamic()),
        )
        .await
        .unwrap();
    assert_eq!(info.id, "socks-dynamic");
    assert_eq!(info.kind, TunnelKind::Socks5);
    assert_eq!(info.status, TunnelStatus::Running);

    let proxy_addr: SocketAddr = info.listen.parse().unwrap();

    // 1. IPv4 target CONNECT
    let msg1 = b"hello-socks5-ipv4-echo";
    let mut s1 = client_connect(
        proxy_addr,
        &TargetAddr::Ipv4(Ipv4Addr::LOCALHOST, echo_addr.port()),
        None,
    )
    .await
    .unwrap();
    assert_echo(&mut s1, msg1).await;
    drop(s1);

    // 2. Domain target CONNECT (ATYP = 0x03)
    let msg2 = b"hello-socks5-domain-echo-123456";
    let mut s2 = client_connect(
        proxy_addr,
        &TargetAddr::Domain("127.0.0.1".into(), echo_addr.port()),
        None,
    )
    .await
    .unwrap();
    assert_echo(&mut s2, msg2).await;
    drop(s2);

    // 3. Verify live/final rx/tx byte counters
    let expected_bytes = (msg1.len() + msg2.len()) as u64;
    let snap = mgr.get("socks-dynamic").unwrap();
    assert_eq!(snap.tx_bytes, expected_bytes);
    assert_eq!(snap.rx_bytes, expected_bytes);
    assert!(snap.total_connections >= 2);

    // 4. Stop and verify listening port is closed
    let stopped = mgr.stop("socks-dynamic").await.unwrap();
    assert_eq!(stopped.status, TunnelStatus::Stopped);
    assert_port_closed(proxy_addr).await;
}

#[tokio::test]
async fn socks5_injected_fixed_connector_and_ipv6_atyp() {
    let echo_addr = spawn_echo_server("127.0.0.1:0").await.unwrap();
    let mgr = TunnelManager::new();

    // Inject a custom TunnelConnector implementing ONLY `connect(&self)`.
    let connector = Arc::new(LoopbackDirectConnector { target: echo_addr });
    let info = mgr
        .start_socks5(
            Some("socks-injected".into()),
            "127.0.0.1:0",
            None,
            connector,
        )
        .await
        .unwrap();
    let proxy_addr: SocketAddr = info.listen.parse().unwrap();

    // Client sends an IPv6 CONNECT request (ATYP = 0x04); server parses IPv6 header cleanly
    // and relays through the injected connector.
    let mut s = client_connect(
        proxy_addr,
        &TargetAddr::Ipv6(Ipv6Addr::LOCALHOST, echo_addr.port()),
        None,
    )
    .await
    .unwrap();
    assert_echo(&mut s, b"ipv6-atyp-through-injected-connector").await;
    drop(s);

    mgr.stop("socks-injected").await.unwrap();
    assert_port_closed(proxy_addr).await;

    // Also test real IPv6 loopback echo if the host enables ::1.
    if let Ok(echo_v6) = spawn_echo_server("[::1]:0").await {
        let info_v6 = mgr
            .start_socks5(
                Some("socks-v6-direct".into()),
                "127.0.0.1:0",
                None,
                Arc::new(DirectTcpConnector::dynamic()),
            )
            .await
            .unwrap();
        let proxy_v6: SocketAddr = info_v6.listen.parse().unwrap();
        let mut s_v6 = client_connect(
            proxy_v6,
            &TargetAddr::Ipv6(Ipv6Addr::LOCALHOST, echo_v6.port()),
            None,
        )
        .await
        .unwrap();
        assert_echo(&mut s_v6, b"real-ipv6-loopback-echo").await;
        drop(s_v6);
        mgr.stop("socks-v6-direct").await.unwrap();
        assert_port_closed(proxy_v6).await;
    }
}

#[tokio::test]
async fn socks5_username_password_auth_and_protocol_errors() {
    let echo_addr = spawn_echo_server("127.0.0.1:0").await.unwrap();
    let mgr = TunnelManager::new();
    let creds = Socks5Credentials {
        username: "operator".into(),
        password: "s3cr3t-password".into(),
    };

    let info = mgr
        .start_socks5(
            Some("socks-auth".into()),
            "127.0.0.1:0",
            Some(creds.clone()),
            Arc::new(DirectTcpConnector::dynamic()),
        )
        .await
        .unwrap();
    let proxy_addr: SocketAddr = info.listen.parse().unwrap();
    let target = TargetAddr::Ipv4(Ipv4Addr::LOCALHOST, echo_addr.port());

    // No-auth client must be rejected.
    assert!(client_connect(proxy_addr, &target, None).await.is_err());

    // Wrong password must be rejected.
    let wrong = Socks5Credentials {
        username: "operator".into(),
        password: "wrong".into(),
    };
    assert!(client_connect(proxy_addr, &target, Some(&wrong))
        .await
        .is_err());

    // Correct credentials succeed and echo cleanly.
    let mut s = client_connect(proxy_addr, &target, Some(&creds))
        .await
        .unwrap();
    assert_echo(&mut s, b"authenticated-socks5-echo").await;
    drop(s);

    mgr.stop("socks-auth").await.unwrap();
    assert_port_closed(proxy_addr).await;

    // Protocol error replies (unsupported CMD & unsupported ATYP) on a no-auth listener.
    let err_info = mgr
        .start_socks5(
            Some("socks-proto-err".into()),
            "127.0.0.1:0",
            None,
            Arc::new(DirectTcpConnector::dynamic()),
        )
        .await
        .unwrap();
    let err_proxy: SocketAddr = err_info.listen.parse().unwrap();

    // Unsupported CMD (0x02 = BIND)
    let mut raw = TcpStream::connect(err_proxy).await.unwrap();
    raw.write_all(&[SOCKS_VERSION, 0x01, AUTH_NONE])
        .await
        .unwrap();
    let mut method_resp = [0u8; 2];
    raw.read_exact(&mut method_resp).await.unwrap();
    assert_eq!(method_resp, [SOCKS_VERSION, AUTH_NONE]);
    raw.write_all(&[SOCKS_VERSION, 0x02, 0x00, 0x01, 127, 0, 0, 1, 0, 80])
        .await
        .unwrap();
    let mut rep = [0u8; 10];
    raw.read_exact(&mut rep).await.unwrap();
    assert_eq!(rep[0], SOCKS_VERSION);
    assert_eq!(rep[1], REP_COMMAND_NOT_SUPPORTED);

    // Unsupported ATYP (0x09)
    let mut raw2 = TcpStream::connect(err_proxy).await.unwrap();
    raw2.write_all(&[SOCKS_VERSION, 0x01, AUTH_NONE])
        .await
        .unwrap();
    raw2.read_exact(&mut method_resp).await.unwrap();
    raw2.write_all(&[SOCKS_VERSION, 0x01, 0x00, 0x09])
        .await
        .unwrap();
    raw2.read_exact(&mut rep).await.unwrap();
    assert_eq!(rep[0], SOCKS_VERSION);
    assert_eq!(rep[1], REP_ADDRESS_TYPE_NOT_SUPPORTED);

    mgr.stop("socks-proto-err").await.unwrap();
    assert_port_closed(err_proxy).await;
}

#[tokio::test]
async fn forward_tunnel_echo_stats_and_stop() {
    let echo_addr = spawn_echo_server("127.0.0.1:0").await.unwrap();
    let mgr = TunnelManager::new();

    let connector = Arc::new(LoopbackDirectConnector { target: echo_addr });
    let info = mgr
        .start_forward(
            Some("fwd-1".into()),
            "127.0.0.1:0",
            Some(echo_addr.to_string()),
            connector,
        )
        .await
        .unwrap();
    assert_eq!(info.id, "fwd-1");
    assert_eq!(info.kind, TunnelKind::Forward);
    assert_eq!(info.status, TunnelStatus::Running);
    assert_eq!(info.target.as_deref(), Some(echo_addr.to_string().as_str()));

    let listen_addr: SocketAddr = info.listen.parse().unwrap();

    let mut conn = TcpStream::connect(listen_addr).await.unwrap();
    let chunk_a = b"port-forward-chunk-one-";
    let chunk_b = b"and-chunk-two-0123456789";
    assert_echo(&mut conn, chunk_a).await;
    assert_echo(&mut conn, chunk_b).await;
    drop(conn);

    let total = (chunk_a.len() + chunk_b.len()) as u64;
    let snap = mgr.get("fwd-1").unwrap();
    assert_eq!(snap.tx_bytes, total);
    assert_eq!(snap.rx_bytes, total);
    assert_eq!(snap.total_connections, 1);

    let stopped = mgr.stop("fwd-1").await.unwrap();
    assert_eq!(stopped.status, TunnelStatus::Stopped);
    assert_port_closed(listen_addr).await;

    // list() retains stopped entry with final stats.
    let list = mgr.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "fwd-1");
    assert_eq!(list[0].status, TunnelStatus::Stopped);
    assert_eq!(list[0].tx_bytes, total);
    assert_eq!(list[0].rx_bytes, total);
}

#[tokio::test]
async fn rest_tunnels_list_start_stop_with_auth_and_traffic() {
    let echo_addr = spawn_echo_server("127.0.0.1:0").await.unwrap();
    let state = make_state(true);
    let base = start_server(state.clone()).await;
    let client = reqwest::Client::new();

    // Unauthenticated list -> 401
    let (status, _) = get_json(&client, &format!("{base}/api/tunnels/list"), None).await;
    assert_eq!(status, 401);

    // Register & login admin
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/auth/register"),
        None,
        json!({"username": "admin", "password": "admin123"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/auth/login"),
        None,
        json!({"username": "admin", "password": "admin123"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let admin_token = body["token"].as_str().unwrap().to_string();

    // Register & login viewer
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/auth/register"),
        Some(&admin_token),
        json!({"username": "viewer1", "password": "view123", "role": "viewer"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/auth/login"),
        None,
        json!({"username": "viewer1", "password": "view123"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let viewer_token = body["token"].as_str().unwrap().to_string();

    // Viewer can list (initially empty), cannot start or stop (403)
    let (status, body) = get_json(
        &client,
        &format!("{base}/api/tunnels/list"),
        Some(&viewer_token),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["count"], 0);
    assert_eq!(body["tunnels"].as_array().unwrap().len(), 0);

    let (status, _) = post_json(
        &client,
        &format!("{base}/api/tunnels/start"),
        Some(&viewer_token),
        json!({"kind": "socks5", "listen": "127.0.0.1:0"}),
    )
    .await;
    assert_eq!(status, 403);

    let (status, _) = post_json(
        &client,
        &format!("{base}/api/tunnels/stop"),
        Some(&viewer_token),
        json!({"id": "any"}),
    )
    .await;
    assert_eq!(status, 403);

    // Validation errors -> 400
    let (status, _) = post_json(
        &client,
        &format!("{base}/api/tunnels/start"),
        Some(&admin_token),
        json!({"kind": "forward", "listen": "127.0.0.1:0"}),
    )
    .await;
    assert_eq!(status, 400);

    let (status, _) = post_json(
        &client,
        &format!("{base}/api/tunnels/start"),
        Some(&admin_token),
        json!({"kind": "unknown", "listen": "127.0.0.1:0"}),
    )
    .await;
    assert_eq!(status, 400);

    // Admin starts a forward tunnel via REST
    let (status, fwd_body) = post_json(
        &client,
        &format!("{base}/api/tunnels/start"),
        Some(&admin_token),
        json!({
            "id": "rest-fwd",
            "kind": "forward",
            "listen": "127.0.0.1:0",
            "target": echo_addr.to_string(),
        }),
    )
    .await;
    assert_eq!(status, 200, "{fwd_body}");
    assert_eq!(fwd_body["id"], "rest-fwd");
    assert_eq!(fwd_body["kind"], "forward");
    assert_eq!(fwd_body["status"], "running");
    let fwd_listen: SocketAddr = fwd_body["listen"].as_str().unwrap().parse().unwrap();

    // Admin starts a SOCKS5 tunnel via REST
    let (status, socks_body) = post_json(
        &client,
        &format!("{base}/api/tunnels/start"),
        Some(&admin_token),
        json!({
            "id": "rest-socks",
            "kind": "socks5",
            "listen": "127.0.0.1:0",
        }),
    )
    .await;
    assert_eq!(status, 200, "{socks_body}");
    assert_eq!(socks_body["id"], "rest-socks");
    assert_eq!(socks_body["kind"], "socks5");
    assert_eq!(socks_body["status"], "running");
    let socks_listen: SocketAddr = socks_body["listen"].as_str().unwrap().parse().unwrap();

    // Send real traffic through both tunnels started via REST
    let fwd_msg = b"rest-forward-payload";
    let mut fwd_stream = TcpStream::connect(fwd_listen).await.unwrap();
    assert_echo(&mut fwd_stream, fwd_msg).await;
    drop(fwd_stream);

    let socks_msg = b"rest-socks5-payload-xyz";
    let mut socks_stream = client_connect(
        socks_listen,
        &TargetAddr::Ipv4(Ipv4Addr::LOCALHOST, echo_addr.port()),
        None,
    )
    .await
    .unwrap();
    assert_echo(&mut socks_stream, socks_msg).await;
    drop(socks_stream);

    // List tunnels and verify both appear with byte counts
    let (status, list_body) = get_json(
        &client,
        &format!("{base}/api/tunnels/list"),
        Some(&admin_token),
    )
    .await;
    assert_eq!(status, 200, "{list_body}");
    assert_eq!(list_body["count"], 2);
    let tunnels = list_body["tunnels"].as_array().unwrap();
    let fwd_entry = tunnels.iter().find(|t| t["id"] == "rest-fwd").unwrap();
    assert_eq!(fwd_entry["tx_bytes"], fwd_msg.len() as u64);
    assert_eq!(fwd_entry["rx_bytes"], fwd_msg.len() as u64);
    let socks_entry = tunnels.iter().find(|t| t["id"] == "rest-socks").unwrap();
    assert_eq!(socks_entry["tx_bytes"], socks_msg.len() as u64);
    assert_eq!(socks_entry["rx_bytes"], socks_msg.len() as u64);

    // Stop both tunnels via REST
    let (status, stop_fwd) = post_json(
        &client,
        &format!("{base}/api/tunnels/stop"),
        Some(&admin_token),
        json!({"id": "rest-fwd"}),
    )
    .await;
    assert_eq!(status, 200, "{stop_fwd}");
    assert_eq!(stop_fwd["ok"], true);
    assert_eq!(stop_fwd["tunnel"]["status"], "stopped");
    assert_port_closed(fwd_listen).await;

    let (status, stop_socks) = post_json(
        &client,
        &format!("{base}/api/tunnels/stop"),
        Some(&admin_token),
        json!({"id": "rest-socks"}),
    )
    .await;
    assert_eq!(status, 200, "{stop_socks}");
    assert_eq!(stop_socks["ok"], true);
    assert_eq!(stop_socks["tunnel"]["status"], "stopped");
    assert_port_closed(socks_listen).await;

    // Stopping unknown tunnel -> 404
    let (status, _) = post_json(
        &client,
        &format!("{base}/api/tunnels/stop"),
        Some(&admin_token),
        json!({"id": "nonexistent"}),
    )
    .await;
    assert_eq!(status, 404);
}

#[derive(Default)]
struct MockProxyState {
    next_id: u64,
    buffers: std::collections::HashMap<String, Vec<u8>>,
    connects: Vec<(String, String, u16, bool)>,
    closed: Vec<String>,
}

async fn spawn_mock_tcp_proxy_server() -> (String, Arc<tokio::sync::Mutex<MockProxyState>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(tokio::sync::Mutex::new(MockProxyState::default()));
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
                    ws_shell::Operation::ModuleInvoke {
                        module,
                        params_json,
                    } => {
                        assert_eq!(module, "tcp_proxy");
                        let req: Value = serde_json::from_str(&params_json).unwrap();
                        let method = req["method"].as_str().unwrap();
                        let args = &req["args"];
                        let resp_json = match method {
                            "connect" => {
                                let host = args["host"].as_str().unwrap().to_string();
                                let port = args["port"].as_u64().unwrap() as u16;
                                let tls = args["tls"].as_bool().unwrap();
                                let mut st = state.lock().await;
                                st.next_id += 1;
                                let ch = format!("ch-{}", st.next_id);
                                st.connects.push((ch.clone(), host, port, tls));
                                st.buffers.insert(ch.clone(), Vec::new());
                                json!({ "success": true, "channelId": ch })
                            }
                            "send" => {
                                let ch = args["channelId"].as_str().unwrap();
                                let data =
                                    ws_core::encoding::b64_decode(args["data"].as_str().unwrap())
                                        .unwrap();
                                let len = data.len();
                                let mut st = state.lock().await;
                                if let Some(b) = st.buffers.get_mut(ch) {
                                    b.extend_from_slice(&data);
                                    json!({ "success": true, "bytesSent": len })
                                } else {
                                    json!({
                                        "success": false,
                                        "error": { "code": "NOT_FOUND", "message": "unknown channel" }
                                    })
                                }
                            }
                            "recv" => {
                                let ch = args["channelId"].as_str().unwrap();
                                let max_bytes = args["maxBytes"].as_u64().unwrap_or(65536) as usize;
                                let mut st = state.lock().await;
                                if let Some(b) = st.buffers.get_mut(ch) {
                                    let take = b.len().min(max_bytes);
                                    let chunk: Vec<u8> = b.drain(..take).collect();
                                    json!({
                                        "success": true,
                                        "data": ws_core::encoding::b64_encode(&chunk),
                                        "bytesRead": chunk.len(),
                                        "eof": false
                                    })
                                } else {
                                    json!({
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
                                st.closed.push(ch);
                                json!({ "success": true })
                            }
                            other => json!({
                                "success": false,
                                "error": { "code": "BAD_METHOD", "message": other }
                            }),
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

#[tokio::test]
async fn rest_start_with_missing_or_invalid_shell_id_does_not_start_listener() {
    let state = make_state(false);
    let base = start_server(state).await;
    let client = reqwest::Client::new();

    // Forward with missing shell_id -> 404
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/tunnels/start"),
        None,
        json!({
            "id": "bad-fwd",
            "kind": "forward",
            "listen": "127.0.0.1:0",
            "target": "127.0.0.1:8080",
            "shell_id": "missing-shell"
        }),
    )
    .await;
    assert_eq!(status, 404, "{body}");

    // Dynamic SOCKS5 with missing shell_id -> 404
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/tunnels/start"),
        None,
        json!({
            "id": "bad-socks",
            "kind": "socks5",
            "listen": "127.0.0.1:0",
            "shell_id": "missing-shell"
        }),
    )
    .await;
    assert_eq!(status, 404, "{body}");

    // Non-string shell_id -> 400
    let (status, body) = post_json(
        &client,
        &format!("{base}/api/tunnels/start"),
        None,
        json!({
            "id": "bad-type",
            "kind": "socks5",
            "listen": "127.0.0.1:0",
            "shell_id": 123
        }),
    )
    .await;
    assert_eq!(status, 400, "{body}");

    let (status, list_body) = get_json(&client, &format!("{base}/api/tunnels/list"), None).await;
    assert_eq!(status, 200, "{list_body}");
    assert_eq!(list_body["count"], 0);
}

#[tokio::test]
async fn session_tunnel_rest_forward_and_socks5_echo_via_mock_tcp_proxy() {
    let (mock_url, proxy_state) = spawn_mock_tcp_proxy_server().await;
    let state = make_state(false);
    state
        .sessions
        .insert(make_mock_shell_session("shell-1", &mock_url));
    let base = start_server(state).await;
    let client = reqwest::Client::new();

    // Forward tunnel backed by shell-1
    let (status, fwd_body) = post_json(
        &client,
        &format!("{base}/api/tunnels/start"),
        None,
        json!({
            "id": "sess-fwd",
            "kind": "forward",
            "listen": "127.0.0.1:0",
            "target": "10.0.0.9:8080",
            "shell_id": "shell-1"
        }),
    )
    .await;
    assert_eq!(status, 200, "{fwd_body}");
    let fwd_listen: SocketAddr = fwd_body["listen"].as_str().unwrap().parse().unwrap();

    let mut fwd_stream = TcpStream::connect(fwd_listen).await.unwrap();
    assert_echo(&mut fwd_stream, b"session-forward-echo").await;
    drop(fwd_stream);

    // Dynamic SOCKS5 tunnel backed by shell-1
    let (status, socks_body) = post_json(
        &client,
        &format!("{base}/api/tunnels/start"),
        None,
        json!({
            "id": "sess-socks",
            "kind": "socks5",
            "listen": "127.0.0.1:0",
            "shell_id": "shell-1"
        }),
    )
    .await;
    assert_eq!(status, 200, "{socks_body}");
    let socks_listen: SocketAddr = socks_body["listen"].as_str().unwrap().parse().unwrap();

    let mut socks_stream = client_connect(
        socks_listen,
        &TargetAddr::Domain("db.internal".into(), 5432),
        None,
    )
    .await
    .unwrap();
    assert_echo(&mut socks_stream, b"session-socks5-echo").await;
    drop(socks_stream);

    // Allow background pumps to observe EOF and send close
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if proxy_state.lock().await.closed.len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("timed out waiting for tcp_proxy.close on both channels");

    let recorded = proxy_state.lock().await;
    assert_eq!(
        recorded.connects,
        vec![
            ("ch-1".into(), "10.0.0.9".into(), 8080, false),
            ("ch-2".into(), "db.internal".into(), 5432, false),
        ]
    );
    assert!(recorded.closed.contains(&"ch-1".to_string()));
    assert!(recorded.closed.contains(&"ch-2".to_string()));
    drop(recorded);

    for id in ["sess-fwd", "sess-socks"] {
        let (status, body) = post_json(
            &client,
            &format!("{base}/api/tunnels/stop"),
            None,
            json!({"id": id}),
        )
        .await;
        assert_eq!(status, 200, "{body}");
    }
}
