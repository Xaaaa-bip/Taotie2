//! In-process tunnel runtime (`socks5`, `local_forward`, `remote_forward`) over `ShellSession` (`tcp_proxy`) or direct TCP.

use std::collections::VecDeque;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use async_trait::async_trait;
use dashmap::DashMap;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Mutex as AsyncMutex};
use tokio::task::JoinHandle;

use ws_core::encoding::{b64_decode, b64_encode};
use ws_shell::{Operation, OperationResult, ShellSession};

use crate::backend::auth::{require_auth, require_write};
use crate::backend::bridge::{now_ms, BackendCore};
use crate::backend::types::{
    BackendError, BackendEvent, BackendResult, CreateTunnelInput, TunnelLogEntry, TunnelRecord,
};

const MAX_TUNNEL_LOGS: usize = 500;
const TCP_PROXY_MODULE: &str = "tcp_proxy";
const CONNECT_TIMEOUT_MS: u64 = 10_000;
const RECV_TIMEOUT_MS: u64 = 200;
const MAX_CHUNK_BYTES: usize = 64 * 1024;
const DUPLEX_BYTES: usize = 64 * 1024;
const WRITE_POLL_WAIT: Duration = Duration::from_millis(5);
const MAX_WRITE_BURST: usize = 4;

// ---------------------------------------------------------------------------
// Stream & connector abstractions
// ---------------------------------------------------------------------------

pub trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + ?Sized> AsyncStream for T {}

type TunnelStream = Box<dyn AsyncStream>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum TargetAddr {
    Ipv4(Ipv4Addr, u16),
    Ipv6(Ipv6Addr, u16),
    Domain(String, u16),
}

impl TargetAddr {
    fn from_host_port(host: &str, port: u16) -> BackendResult<Self> {
        let h = host.trim().trim_start_matches('[').trim_end_matches(']');
        if h.is_empty() {
            return Err(BackendError::Validation(
                "target host cannot be empty".into(),
            ));
        }
        if port == 0 {
            return Err(BackendError::Validation("target port must be > 0".into()));
        }
        if let Ok(ip) = h.parse::<IpAddr>() {
            return Ok(match ip {
                IpAddr::V4(v4) => Self::Ipv4(v4, port),
                IpAddr::V6(v6) => Self::Ipv6(v6, port),
            });
        }
        if h.len() > 255 {
            return Err(BackendError::Validation(
                "target domain exceeds 255 bytes".into(),
            ));
        }
        Ok(Self::Domain(h.to_string(), port))
    }

    fn host(&self) -> String {
        match self {
            Self::Ipv4(ip, _) => ip.to_string(),
            Self::Ipv6(ip, _) => ip.to_string(),
            Self::Domain(h, _) => h.clone(),
        }
    }

    fn port(&self) -> u16 {
        match self {
            Self::Ipv4(_, p) | Self::Ipv6(_, p) | Self::Domain(_, p) => *p,
        }
    }
}

impl fmt::Display for TargetAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ipv4(ip, p) => write!(f, "{ip}:{p}"),
            Self::Ipv6(ip, p) => write!(f, "[{ip}]:{p}"),
            Self::Domain(h, p) => write!(f, "{h}:{p}"),
        }
    }
}

#[async_trait]
trait TunnelConnector: Send + Sync {
    async fn connect(&self) -> BackendResult<TunnelStream>;
    async fn connect_target(&self, target: &TargetAddr) -> BackendResult<TunnelStream> {
        let _ = target;
        self.connect().await
    }
}

struct DirectTcpConnector {
    fixed_target: Option<TargetAddr>,
}

impl DirectTcpConnector {
    async fn dial(target: &TargetAddr) -> BackendResult<TunnelStream> {
        let stream = match target {
            TargetAddr::Ipv4(ip, p) => TcpStream::connect(SocketAddr::from((*ip, *p))).await,
            TargetAddr::Ipv6(ip, p) => TcpStream::connect(SocketAddr::from((*ip, *p))).await,
            TargetAddr::Domain(h, p) => TcpStream::connect((h.as_str(), *p)).await,
        }
        .map_err(|e| BackendError::Network(format!("tcp connect {target} failed: {e}")))?;
        let _ = stream.set_nodelay(true);
        Ok(Box::new(stream))
    }
}

#[async_trait]
impl TunnelConnector for DirectTcpConnector {
    async fn connect(&self) -> BackendResult<TunnelStream> {
        let target = self
            .fixed_target
            .as_ref()
            .ok_or_else(|| BackendError::Validation("forward tunnel requires target".into()))?;
        Self::dial(target).await
    }

    async fn connect_target(&self, target: &TargetAddr) -> BackendResult<TunnelStream> {
        match &self.fixed_target {
            Some(fixed) => Self::dial(fixed).await,
            None => Self::dial(target).await,
        }
    }
}

// ---------------------------------------------------------------------------
// ShellSession `tcp_proxy` connector
// ---------------------------------------------------------------------------

async fn invoke_tcp_proxy(
    session: &ShellSession,
    exec_lock: &AsyncMutex<()>,
    method: &str,
    args: Value,
) -> BackendResult<Value> {
    let params_json = json!({ "method": method, "args": args }).to_string();
    let op = Operation::ModuleInvoke {
        module: TCP_PROXY_MODULE.to_string(),
        params_json,
    };
    let _guard = exec_lock.lock().await;
    let res = session.execute(op).await?;
    let raw = match res {
        OperationResult::Json { json } => json,
        other => {
            return Err(BackendError::Network(format!(
                "unexpected tcp_proxy.{method} result: {other:?}"
            )))
        }
    };
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| BackendError::Network(format!("invalid tcp_proxy.{method} JSON: {e}")))?;
    if val.get("success").and_then(Value::as_bool) != Some(true) {
        let err_msg = val
            .get("error")
            .and_then(|e| {
                e.get("message")
                    .and_then(Value::as_str)
                    .or_else(|| e.as_str())
            })
            .unwrap_or("tcp_proxy failure");
        return Err(BackendError::Network(format!(
            "tcp_proxy.{method} failed: {err_msg}"
        )));
    }
    Ok(val)
}

async fn close_channel_once(
    session: &ShellSession,
    exec_lock: &AsyncMutex<()>,
    channel_id: &str,
    closed: &AtomicBool,
) {
    if closed.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = invoke_tcp_proxy(
        session,
        exec_lock,
        "close",
        json!({ "channelId": channel_id }),
    )
    .await;
}

struct SessionTunnelStream {
    inner: DuplexStream,
    session: Arc<ShellSession>,
    exec_lock: Arc<AsyncMutex<()>>,
    channel_id: String,
    closed: Arc<AtomicBool>,
    cancel_tx: watch::Sender<bool>,
}

impl AsyncRead for SessionTunnelStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for SessionTunnelStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl Drop for SessionTunnelStream {
    fn drop(&mut self) {
        let _ = self.cancel_tx.send(true);
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let session = self.session.clone();
            let lock = self.exec_lock.clone();
            let cid = self.channel_id.clone();
            let closed = self.closed.clone();
            handle.spawn(async move {
                close_channel_once(&session, &lock, &cid, &closed).await;
            });
        }
    }
}

struct SessionTunnelConnector {
    session: Arc<ShellSession>,
    fixed_target: Option<TargetAddr>,
    exec_lock: Arc<AsyncMutex<()>>,
}

impl SessionTunnelConnector {
    async fn open(&self, target: &TargetAddr) -> BackendResult<TunnelStream> {
        let val = invoke_tcp_proxy(
            &self.session,
            &self.exec_lock,
            "connect",
            json!({
                "host": target.host(),
                "port": target.port(),
                "tls": false,
                "timeout": CONNECT_TIMEOUT_MS,
            }),
        )
        .await?;
        let channel_id = val
            .get("channelId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| BackendError::Network("tcp_proxy.connect missing channelId".into()))?
            .to_string();

        let (client_io, mut bridge_io) = tokio::io::duplex(DUPLEX_BYTES);
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let closed = Arc::new(AtomicBool::new(false));

        let pump_session = self.session.clone();
        let pump_lock = self.exec_lock.clone();
        let pump_cid = channel_id.clone();
        let pump_closed = closed.clone();

        tokio::spawn(async move {
            let mut tx_buf = vec![0u8; MAX_CHUNK_BYTES];
            let mut write_burst = 0usize;
            loop {
                if *cancel_rx.borrow() {
                    break;
                }
                tokio::select! {
                    biased;
                    _ = cancel_rx.changed() => break,
                    res = tokio::time::timeout(WRITE_POLL_WAIT, bridge_io.read(&mut tx_buf)) => {
                        match res {
                            Ok(Ok(0)) | Ok(Err(_)) => break,
                            Ok(Ok(n)) => {
                                let mut offset = 0usize;
                                let mut failed = false;
                                while offset < n {
                                    let slice = &tx_buf[offset..n];
                                    match invoke_tcp_proxy(
                                        &pump_session,
                                        &pump_lock,
                                        "send",
                                        json!({
                                            "channelId": pump_cid,
                                            "data": b64_encode(slice),
                                        }),
                                    ).await {
                                        Ok(v) => {
                                            let sent = v.get("bytesSent").and_then(Value::as_u64).unwrap_or(0) as usize;
                                            if sent == 0 {
                                                failed = true;
                                                break;
                                            }
                                            offset = offset.saturating_add(sent).min(n);
                                        }
                                        Err(_) => {
                                            failed = true;
                                            break;
                                        }
                                    }
                                }
                                if failed {
                                    break;
                                }
                                if n == tx_buf.len() && write_burst < MAX_WRITE_BURST {
                                    write_burst += 1;
                                    continue;
                                }
                                write_burst = 0;
                            }
                            Err(_) => {
                                write_burst = 0;
                            }
                        }
                    }
                }
                if *cancel_rx.borrow() {
                    break;
                }
                let val = match invoke_tcp_proxy(
                    &pump_session,
                    &pump_lock,
                    "recv",
                    json!({
                        "channelId": pump_cid,
                        "timeout": RECV_TIMEOUT_MS,
                        "maxBytes": MAX_CHUNK_BYTES,
                    }),
                )
                .await
                {
                    Ok(v) => v,
                    Err(_) => break,
                };
                let data_b64 = val.get("data").and_then(Value::as_str).unwrap_or("");
                if !data_b64.is_empty() {
                    if let Ok(bytes) = b64_decode(data_b64) {
                        if !bytes.is_empty()
                            && tokio::select! {
                                biased;
                                _ = cancel_rx.changed() => true,
                                r = async {
                                    bridge_io.write_all(&bytes).await?;
                                    bridge_io.flush().await
                                } => r.is_err(),
                            }
                        {
                            break;
                        }
                    }
                }
                if val.get("eof").and_then(Value::as_bool) == Some(true) {
                    break;
                }
            }
            let _ = bridge_io.shutdown().await;
            close_channel_once(&pump_session, &pump_lock, &pump_cid, &pump_closed).await;
        });

        Ok(Box::new(SessionTunnelStream {
            inner: client_io,
            session: self.session.clone(),
            exec_lock: self.exec_lock.clone(),
            channel_id,
            closed,
            cancel_tx,
        }))
    }
}

#[async_trait]
impl TunnelConnector for SessionTunnelConnector {
    async fn connect(&self) -> BackendResult<TunnelStream> {
        let target = self
            .fixed_target
            .as_ref()
            .ok_or_else(|| BackendError::Validation("forward tunnel requires target".into()))?;
        self.open(target).await
    }

    async fn connect_target(&self, target: &TargetAddr) -> BackendResult<TunnelStream> {
        match &self.fixed_target {
            Some(fixed) => self.open(fixed).await,
            None => self.open(target).await,
        }
    }
}

// ---------------------------------------------------------------------------
// Counting & bidirectional relay
// ---------------------------------------------------------------------------

#[derive(Default)]
struct TunnelStats {
    rx_bytes: Arc<AtomicU64>,
    tx_bytes: Arc<AtomicU64>,
    active_connections: AtomicU64,
    total_connections: AtomicU64,
}

struct ActiveConnGuard<'a> {
    stats: &'a TunnelStats,
}

impl<'a> ActiveConnGuard<'a> {
    fn new(stats: &'a TunnelStats) -> Self {
        stats.active_connections.fetch_add(1, Ordering::Relaxed);
        stats.total_connections.fetch_add(1, Ordering::Relaxed);
        Self { stats }
    }
}

impl Drop for ActiveConnGuard<'_> {
    fn drop(&mut self) {
        self.stats
            .active_connections
            .fetch_sub(1, Ordering::Relaxed);
    }
}

struct CountingStream<T> {
    inner: T,
    rx: Arc<AtomicU64>,
    tx: Arc<AtomicU64>,
}

impl<T: AsyncRead + Unpin> AsyncRead for CountingStream<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let poll = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &poll {
            let read = buf.filled().len().saturating_sub(before);
            if read > 0 {
                self.rx.fetch_add(read as u64, Ordering::Relaxed);
            }
        }
        poll
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for CountingStream<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let poll = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &poll {
            if *n > 0 {
                self.tx.fetch_add(*n as u64, Ordering::Relaxed);
            }
        }
        poll
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

async fn wait_shutdown(shutdown: &mut watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|&s| s).await;
}

async fn relay_bidirectional<S>(
    mut client: S,
    upstream: TunnelStream,
    stats: Arc<TunnelStats>,
    mut shutdown: watch::Receiver<bool>,
) where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let _guard = ActiveConnGuard::new(&stats);
    let mut counted = CountingStream {
        inner: upstream,
        rx: stats.rx_bytes.clone(),
        tx: stats.tx_bytes.clone(),
    };
    tokio::select! {
        _ = wait_shutdown(&mut shutdown) => {
            let _ = client.shutdown().await;
            let _ = counted.shutdown().await;
        }
        _ = tokio::io::copy_bidirectional(&mut client, &mut counted) => {}
    }
}

// ---------------------------------------------------------------------------
// SOCKS5 (RFC 1928 + RFC 1929) & Local Port Forward listeners
// ---------------------------------------------------------------------------

async fn socks5_write_reply<W: AsyncWrite + Unpin>(
    writer: &mut W,
    rep: u8,
    bind_addr: SocketAddr,
) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(22);
    buf.push(0x05);
    buf.push(rep);
    buf.push(0x00);
    match bind_addr {
        SocketAddr::V4(v4) => {
            buf.push(0x01);
            buf.extend_from_slice(&v4.ip().octets());
            buf.extend_from_slice(&v4.port().to_be_bytes());
        }
        SocketAddr::V6(v6) => {
            buf.push(0x04);
            buf.extend_from_slice(&v6.ip().octets());
            buf.extend_from_slice(&v6.port().to_be_bytes());
        }
    }
    writer.write_all(&buf).await?;
    writer.flush().await
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

async fn handle_socks5_client(
    mut stream: TcpStream,
    bind_addr: SocketAddr,
    auth: Option<(String, String)>,
    connector: Arc<dyn TunnelConnector>,
    stats: Arc<TunnelStats>,
    shutdown: watch::Receiver<bool>,
) -> BackendResult<()> {
    let mut greeting = [0u8; 2];
    stream
        .read_exact(&mut greeting)
        .await
        .map_err(|e| BackendError::Network(e.to_string()))?;
    if greeting[0] != 0x05 {
        return Err(BackendError::Network("unsupported SOCKS version".into()));
    }
    let mut methods = vec![0u8; greeting[1] as usize];
    if !methods.is_empty() {
        stream
            .read_exact(&mut methods)
            .await
            .map_err(|e| BackendError::Network(e.to_string()))?;
    }

    match auth {
        Some((exp_user, exp_pass)) => {
            if !methods.contains(&0x02) {
                let _ = stream.write_all(&[0x05, 0xFF]).await;
                return Err(BackendError::Unauthorized(
                    "SOCKS5 client missing user/pass auth".into(),
                ));
            }
            stream
                .write_all(&[0x05, 0x02])
                .await
                .map_err(|e| BackendError::Network(e.to_string()))?;
            let mut hdr = [0u8; 2];
            stream
                .read_exact(&mut hdr)
                .await
                .map_err(|e| BackendError::Network(e.to_string()))?;
            let mut uname = vec![0u8; hdr[1] as usize];
            if !uname.is_empty() {
                stream
                    .read_exact(&mut uname)
                    .await
                    .map_err(|e| BackendError::Network(e.to_string()))?;
            }
            let plen = stream
                .read_u8()
                .await
                .map_err(|e| BackendError::Network(e.to_string()))? as usize;
            let mut passwd = vec![0u8; plen];
            if !passwd.is_empty() {
                stream
                    .read_exact(&mut passwd)
                    .await
                    .map_err(|e| BackendError::Network(e.to_string()))?;
            }
            if hdr[0] != 0x01
                || !ct_eq(&uname, exp_user.as_bytes())
                || !ct_eq(&passwd, exp_pass.as_bytes())
            {
                let _ = stream.write_all(&[0x01, 0x01]).await;
                return Err(BackendError::Unauthorized("SOCKS5 auth failed".into()));
            }
            stream
                .write_all(&[0x01, 0x00])
                .await
                .map_err(|e| BackendError::Network(e.to_string()))?;
        }
        None => {
            if !methods.contains(&0x00) {
                let _ = stream.write_all(&[0x05, 0xFF]).await;
                return Err(BackendError::Network(
                    "SOCKS5 client missing no-auth method".into(),
                ));
            }
            stream
                .write_all(&[0x05, 0x00])
                .await
                .map_err(|e| BackendError::Network(e.to_string()))?;
        }
    }

    let mut req = [0u8; 4];
    stream
        .read_exact(&mut req)
        .await
        .map_err(|e| BackendError::Network(e.to_string()))?;
    if req[0] != 0x05 || req[1] != 0x01 {
        let _ = socks5_write_reply(&mut stream, 0x07, SocketAddr::from(([0, 0, 0, 0], 0))).await;
        return Err(BackendError::Network("unsupported SOCKS5 command".into()));
    }
    let target = match req[3] {
        0x01 => {
            let mut raw = [0u8; 6];
            stream
                .read_exact(&mut raw)
                .await
                .map_err(|e| BackendError::Network(e.to_string()))?;
            TargetAddr::Ipv4(
                Ipv4Addr::new(raw[0], raw[1], raw[2], raw[3]),
                u16::from_be_bytes([raw[4], raw[5]]),
            )
        }
        0x03 => {
            let len = stream
                .read_u8()
                .await
                .map_err(|e| BackendError::Network(e.to_string()))? as usize;
            let mut dom = vec![0u8; len];
            stream
                .read_exact(&mut dom)
                .await
                .map_err(|e| BackendError::Network(e.to_string()))?;
            let mut pb = [0u8; 2];
            stream
                .read_exact(&mut pb)
                .await
                .map_err(|e| BackendError::Network(e.to_string()))?;
            let host = String::from_utf8(dom)
                .map_err(|_| BackendError::Network("invalid SOCKS5 domain".into()))?;
            TargetAddr::Domain(host, u16::from_be_bytes(pb))
        }
        0x04 => {
            let mut raw = [0u8; 18];
            stream
                .read_exact(&mut raw)
                .await
                .map_err(|e| BackendError::Network(e.to_string()))?;
            let mut ip6 = [0u8; 16];
            ip6.copy_from_slice(&raw[..16]);
            TargetAddr::Ipv6(Ipv6Addr::from(ip6), u16::from_be_bytes([raw[16], raw[17]]))
        }
        _ => {
            let _ =
                socks5_write_reply(&mut stream, 0x08, SocketAddr::from(([0, 0, 0, 0], 0))).await;
            return Err(BackendError::Network("unsupported SOCKS5 ATYP".into()));
        }
    };

    let upstream = match connector.connect_target(&target).await {
        Ok(u) => u,
        Err(e) => {
            let _ =
                socks5_write_reply(&mut stream, 0x05, SocketAddr::from(([0, 0, 0, 0], 0))).await;
            return Err(e);
        }
    };
    socks5_write_reply(&mut stream, 0x00, bind_addr)
        .await
        .map_err(|e| BackendError::Network(e.to_string()))?;
    relay_bidirectional(stream, upstream, stats, shutdown).await;
    Ok(())
}

// ---------------------------------------------------------------------------
// Managed tunnel entries & TunnelManager
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct TunnelConfig {
    id: String,
    shell_id: String,
    kind: String,
    listen_host: String,
    listen_port: u16,
    target_host: String,
    target_port: u16,
    username: Option<String>,
    password: Option<String>,
    remark: String,
}

struct TunnelEntry {
    cfg: Mutex<TunnelConfig>,
    created_at_ms: u64,
    status: Mutex<(String, Option<String>)>,
    stats: Arc<TunnelStats>,
    shutdown_tx: Mutex<Option<watch::Sender<bool>>>,
    task: AsyncMutex<Option<JoinHandle<()>>>,
}

impl TunnelEntry {
    fn snapshot(&self) -> TunnelRecord {
        let cfg = self.cfg.lock().map(|g| g.clone()).unwrap_or(TunnelConfig {
            id: String::new(),
            shell_id: String::new(),
            kind: String::new(),
            listen_host: String::new(),
            listen_port: 0,
            target_host: String::new(),
            target_port: 0,
            username: None,
            password: None,
            remark: String::new(),
        });
        let (status, last_error) = self
            .status
            .lock()
            .map(|g| g.clone())
            .unwrap_or(("error".to_string(), Some("lock poisoned".to_string())));
        TunnelRecord {
            id: cfg.id,
            shell_id: cfg.shell_id,
            kind: cfg.kind,
            listen_host: cfg.listen_host,
            listen_port: cfg.listen_port,
            target_host: cfg.target_host,
            target_port: cfg.target_port,
            status,
            created_at_ms: self.created_at_ms,
            bytes_tx: self.stats.tx_bytes.load(Ordering::Relaxed),
            bytes_rx: self.stats.rx_bytes.load(Ordering::Relaxed),
            active_connections: self.stats.active_connections.load(Ordering::Relaxed),
            total_connections: self.stats.total_connections.load(Ordering::Relaxed),
            remark: cfg.remark,
            last_error,
        }
    }
}

pub(crate) struct TunnelManager {
    entries: DashMap<String, Arc<TunnelEntry>>,
    logs: Mutex<VecDeque<TunnelLogEntry>>,
}

impl Drop for TunnelManager {
    fn drop(&mut self) {
        for entry in self.entries.iter() {
            if let Ok(mut tx_opt) = entry.value().shutdown_tx.lock() {
                if let Some(tx) = tx_opt.take() {
                    let _ = tx.send(true);
                }
            }
        }
    }
}

impl TunnelManager {
    pub(crate) fn new() -> Self {
        Self {
            entries: DashMap::new(),
            logs: Mutex::new(VecDeque::new()),
        }
    }

    pub(crate) fn active_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.value().snapshot().status == "active")
            .count()
    }

    fn push_log(
        &self,
        core: &BackendCore,
        tunnel_id: &str,
        level: &str,
        message: impl Into<String>,
    ) {
        let entry = TunnelLogEntry {
            ts_ms: now_ms(),
            tunnel_id: tunnel_id.to_string(),
            level: level.to_string(),
            message: message.into(),
        };
        if let Ok(mut q) = self.logs.lock() {
            if q.len() >= MAX_TUNNEL_LOGS {
                q.pop_front();
            }
            q.push_back(entry.clone());
        }
        core.emit(BackendEvent::TunnelLog(entry));
    }
}

fn normalize_tunnel_kind(raw: &str) -> BackendResult<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "socks5" => Ok("socks5"),
        "forward" | "port_forward" | "local_forward" => Ok("local_forward"),
        "remote_forward" => Ok("remote_forward"),
        other => Err(BackendError::Validation(format!(
            "unsupported tunnel kind '{other}' (expected socks5, local_forward, or remote_forward)"
        ))),
    }
}

fn build_connector(
    core: &BackendCore,
    shell_id: &str,
    fixed_target: Option<TargetAddr>,
) -> BackendResult<Arc<dyn TunnelConnector>> {
    if shell_id.trim().is_empty() {
        Ok(Arc::new(DirectTcpConnector { fixed_target }))
    } else {
        let session = core.session(shell_id.trim())?;
        Ok(Arc::new(SessionTunnelConnector {
            session,
            fixed_target,
            exec_lock: Arc::new(AsyncMutex::new(())),
        }))
    }
}

async fn start_entry_listener(
    core: &Arc<BackendCore>,
    entry: &Arc<TunnelEntry>,
) -> BackendResult<()> {
    let cfg = entry
        .cfg
        .lock()
        .map_err(|_| BackendError::Internal("tunnel config lock poisoned".into()))?
        .clone();

    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    if cfg.kind == "remote_forward" {
        if cfg.shell_id.trim().is_empty() {
            return Err(BackendError::Validation(
                "remote_forward requires a target shell_id".into(),
            ));
        }
        let session = core.session(&cfg.shell_id)?;
        let exec_lock = Arc::new(AsyncMutex::new(()));
        // Attempt remote tcp_proxy.listen; returns descriptive error if target runtime lacks remote listen.
        let listen_res = invoke_tcp_proxy(
            &session,
            &exec_lock,
            "listen",
            json!({
                "host": cfg.listen_host,
                "port": cfg.listen_port,
                "targetHost": cfg.target_host,
                "targetPort": cfg.target_port,
            }),
        )
        .await;
        match listen_res {
            Ok(val) => {
                let listener_id = val
                    .get("listenerId")
                    .and_then(Value::as_str)
                    .unwrap_or(&cfg.id)
                    .to_string();
                let target_addr = TargetAddr::from_host_port(&cfg.target_host, cfg.target_port)?;
                let stats = entry.stats.clone();
                let e_clone = entry.clone();
                let core_c = core.clone();
                let tid = cfg.id.clone();
                let mut sd_wait = shutdown_rx.clone();
                let task = tokio::spawn(async move {
                    loop {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                        tokio::select! {
                            _ = wait_shutdown(&mut sd_wait) => break,
                            res = invoke_tcp_proxy(
                                &session,
                                &exec_lock,
                                "accept",
                                json!({ "listenerId": listener_id, "timeout": 500 }),
                            ) => {
                                match res {
                                    Ok(v) => {
                                        if let Some(cid) = v.get("channelId").and_then(Value::as_str) {
                                            let s_c = session.clone();
                                            let l_c = exec_lock.clone();
                                            let t_c = target_addr.clone();
                                            let st_c = stats.clone();
                                            let sd_c = shutdown_rx.clone();
                                            let cid_s = cid.to_string();
                                            tokio::spawn(async move {
                                                if let Ok(local_stream) = DirectTcpConnector::dial(&t_c).await {
                                                    let (client_io, mut bridge_io) = tokio::io::duplex(DUPLEX_BYTES);
                                                    let closed = Arc::new(AtomicBool::new(false));
                                                    let (c_tx, mut c_rx) = watch::channel(false);
                                                    let ps = s_c.clone();
                                                    let pl = l_c.clone();
                                                    let pcid = cid_s.clone();
                                                    let pclosed = closed.clone();
                                                    tokio::spawn(async move {
                                                        let mut buf = vec![0u8; MAX_CHUNK_BYTES];
                                                        loop {
                                                            if *c_rx.borrow() { break; }
                                                            tokio::select! {
                                                                _ = c_rx.changed() => break,
                                                                r = tokio::time::timeout(WRITE_POLL_WAIT, bridge_io.read(&mut buf)) => {
                                                                    if let Ok(Ok(0)) | Ok(Err(_)) = r { break; }
                                                                    if let Ok(Ok(n)) = r {
                                                                        if invoke_tcp_proxy(&ps, &pl, "send", json!({"channelId": pcid, "data": b64_encode(&buf[..n])})).await.is_err() {
                                                                            break;
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                            if let Ok(rv) = invoke_tcp_proxy(&ps, &pl, "recv", json!({"channelId": pcid, "timeout": RECV_TIMEOUT_MS, "maxBytes": MAX_CHUNK_BYTES})).await {
                                                                if let Some(d) = rv.get("data").and_then(Value::as_str) {
                                                                    if let Ok(b) = b64_decode(d) {
                                                                        if !b.is_empty() && bridge_io.write_all(&b).await.is_err() { break; }
                                                                    }
                                                                }
                                                                if rv.get("eof").and_then(Value::as_bool) == Some(true) { break; }
                                                            } else {
                                                                break;
                                                            }
                                                        }
                                                        close_channel_once(&ps, &pl, &pcid, &pclosed).await;
                                                    });
                                                    let remote_stream = Box::new(SessionTunnelStream {
                                                        inner: client_io,
                                                        session: s_c,
                                                        exec_lock: l_c,
                                                        channel_id: cid_s,
                                                        closed,
                                                        cancel_tx: c_tx,
                                                    });
                                                    relay_bidirectional(local_stream, remote_stream, st_c, sd_c).await;
                                                }
                                            });
                                        }
                                    }
                                    Err(e) => {
                                        core_c.tunnels.push_log(&core_c, &tid, "error", e.to_string());
                                        if let Ok(mut st) = e_clone.status.lock() {
                                            *st = ("error".to_string(), Some(e.to_string()));
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    let _ = invoke_tcp_proxy(
                        &session,
                        &exec_lock,
                        "closeListener",
                        json!({ "listenerId": listener_id }),
                    )
                    .await;
                });
                if let Ok(mut guard) = entry.shutdown_tx.lock() {
                    *guard = Some(shutdown_tx);
                }
                *entry.task.lock().await = Some(task);
                if let Ok(mut st) = entry.status.lock() {
                    *st = ("active".to_string(), None);
                }
                return Ok(());
            }
            Err(e) => {
                if let Ok(mut st) = entry.status.lock() {
                    *st = ("error".to_string(), Some(e.to_string()));
                }
                return Err(e);
            }
        }
    }

    let fixed_target = if cfg.kind == "local_forward"
        || (!cfg.target_host.trim().is_empty() && cfg.target_port > 0)
    {
        Some(TargetAddr::from_host_port(
            &cfg.target_host,
            cfg.target_port,
        )?)
    } else {
        None
    };

    let connector = build_connector(core, &cfg.shell_id, fixed_target)?;
    let listen_addr = format!("{}:{}", cfg.listen_host.trim(), cfg.listen_port);
    let listener = TcpListener::bind(&listen_addr)
        .await
        .map_err(|e| BackendError::Network(format!("failed to bind {listen_addr}: {e}")))?;
    let bound = listener
        .local_addr()
        .map_err(|e| BackendError::Network(e.to_string()))?;
    if let Ok(mut g) = entry.cfg.lock() {
        g.listen_port = bound.port();
    }

    let auth = match (cfg.username, cfg.password) {
        (Some(u), Some(p)) if !u.is_empty() && !p.is_empty() => Some((u, p)),
        _ => None,
    };

    let stats = entry.stats.clone();
    let e_clone = entry.clone();
    let core_c = core.clone();
    let tid = cfg.id.clone();
    let kind = cfg.kind.clone();
    let task = tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                _ = shutdown_rx.wait_for(|&s| s) => break,
                res = listener.accept() => res,
            };
            match accepted {
                Ok((stream, _peer)) => {
                    let _ = stream.set_nodelay(true);
                    let conn = connector.clone();
                    let st = stats.clone();
                    let sd = shutdown_rx.clone();
                    let auth_c = auth.clone();
                    let kind_c = kind.clone();
                    let tid_c = tid.clone();
                    let core_cc = core_c.clone();
                    tokio::spawn(async move {
                        if kind_c == "socks5" {
                            if let Err(e) =
                                handle_socks5_client(stream, bound, auth_c, conn, st, sd).await
                            {
                                core_cc
                                    .tunnels
                                    .push_log(&core_cc, &tid_c, "warn", e.to_string());
                            }
                        } else {
                            match conn.connect().await {
                                Ok(up) => relay_bidirectional(stream, up, st, sd).await,
                                Err(e) => {
                                    core_cc.tunnels.push_log(
                                        &core_cc,
                                        &tid_c,
                                        "warn",
                                        e.to_string(),
                                    );
                                }
                            }
                        }
                    });
                }
                Err(e) => {
                    core_c
                        .tunnels
                        .push_log(&core_c, &tid, "error", format!("accept error: {e}"));
                    if let Ok(mut st) = e_clone.status.lock() {
                        *st = ("error".to_string(), Some(e.to_string()));
                    }
                    break;
                }
            }
        }
    });

    if let Ok(mut tx_opt) = entry.shutdown_tx.lock() {
        *tx_opt = Some(shutdown_tx);
    }
    *entry.task.lock().await = Some(task);
    if let Ok(mut st) = entry.status.lock() {
        *st = ("active".to_string(), None);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Public command handlers
// ---------------------------------------------------------------------------

pub(crate) fn list_tunnels(
    core: &BackendCore,
    shell_id: Option<&str>,
) -> BackendResult<Vec<TunnelRecord>> {
    let _ = require_auth(core)?;
    let mut items: Vec<TunnelRecord> = core
        .tunnels
        .entries
        .iter()
        .map(|e| e.value().snapshot())
        .filter(
            |t| match shell_id.map(str::trim).filter(|s| !s.is_empty()) {
                Some(sid) => t.shell_id == sid,
                None => true,
            },
        )
        .collect();
    items.sort_by_key(|a| std::cmp::Reverse(a.created_at_ms));
    Ok(items)
}

pub(crate) async fn create_tunnel(
    core: &Arc<BackendCore>,
    req: CreateTunnelInput,
) -> BackendResult<TunnelRecord> {
    let actor = require_write(core)?;
    let kind = normalize_tunnel_kind(&req.kind)?.to_string();
    let listen_host = if req.listen_host.trim().is_empty() {
        "127.0.0.1".to_string()
    } else {
        req.listen_host.trim().to_string()
    };
    let shell_id = req.shell_id.unwrap_or_default().trim().to_string();
    let id = uuid::Uuid::new_v4().to_string();

    let entry = Arc::new(TunnelEntry {
        cfg: Mutex::new(TunnelConfig {
            id: id.clone(),
            shell_id: shell_id.clone(),
            kind: kind.clone(),
            listen_host,
            listen_port: req.listen_port,
            target_host: req.target_host.trim().to_string(),
            target_port: req.target_port,
            username: req.username,
            password: req.password,
            remark: req.remark,
        }),
        created_at_ms: now_ms(),
        status: Mutex::new(("stopped".to_string(), None)),
        stats: Arc::new(TunnelStats::default()),
        shutdown_tx: Mutex::new(None),
        task: AsyncMutex::new(None),
    });

    start_entry_listener(core, &entry).await?;
    core.tunnels.entries.insert(id.clone(), entry.clone());
    let rec = entry.snapshot();
    core.tunnels.push_log(
        core,
        &id,
        "info",
        format!(
            "started {} tunnel {}:{} -> {}:{}",
            rec.kind, rec.listen_host, rec.listen_port, rec.target_host, rec.target_port
        ),
    );
    core.audit(
        &actor.username,
        (!shell_id.is_empty()).then_some(shell_id.as_str()),
        "tunnel.create",
        None,
        "ok",
        Some(&id),
    );
    core.emit(BackendEvent::TunnelChanged(rec.clone()));
    Ok(rec)
}

pub(crate) async fn start_tunnel(
    core: &Arc<BackendCore>,
    tunnel_id: &str,
) -> BackendResult<TunnelRecord> {
    let actor = require_write(core)?;
    let entry = core
        .tunnels
        .entries
        .get(tunnel_id)
        .map(|e| e.value().clone())
        .ok_or_else(|| BackendError::NotFound(format!("tunnel not found: {tunnel_id}")))?;
    if entry.snapshot().status == "active" {
        return Ok(entry.snapshot());
    }
    start_entry_listener(core, &entry).await?;
    let rec = entry.snapshot();
    core.tunnels
        .push_log(core, tunnel_id, "info", "tunnel restarted");
    core.audit(
        &actor.username,
        (!rec.shell_id.is_empty()).then_some(rec.shell_id.as_str()),
        "tunnel.start",
        None,
        "ok",
        Some(tunnel_id),
    );
    core.emit(BackendEvent::TunnelChanged(rec.clone()));
    Ok(rec)
}

async fn stop_entry(entry: &Arc<TunnelEntry>) {
    if let Ok(mut tx_opt) = entry.shutdown_tx.lock() {
        if let Some(tx) = tx_opt.take() {
            let _ = tx.send(true);
        }
    }
    if let Some(handle) = entry.task.lock().await.take() {
        let _ = handle.await;
    }
    if let Ok(mut st) = entry.status.lock() {
        *st = ("stopped".to_string(), None);
    }
}

pub(crate) async fn stop_tunnel(
    core: &BackendCore,
    tunnel_id: &str,
) -> BackendResult<TunnelRecord> {
    let actor = require_write(core)?;
    let entry = core
        .tunnels
        .entries
        .get(tunnel_id)
        .map(|e| e.value().clone())
        .ok_or_else(|| BackendError::NotFound(format!("tunnel not found: {tunnel_id}")))?;
    stop_entry(&entry).await;
    let rec = entry.snapshot();
    core.tunnels
        .push_log(core, tunnel_id, "info", "tunnel stopped");
    core.audit(
        &actor.username,
        (!rec.shell_id.is_empty()).then_some(rec.shell_id.as_str()),
        "tunnel.stop",
        None,
        "ok",
        Some(tunnel_id),
    );
    core.emit(BackendEvent::TunnelChanged(rec.clone()));
    Ok(rec)
}

pub(crate) async fn delete_tunnel(core: &BackendCore, tunnel_id: &str) -> BackendResult<()> {
    let actor = require_write(core)?;
    let (_, entry) = core
        .tunnels
        .entries
        .remove(tunnel_id)
        .ok_or_else(|| BackendError::NotFound(format!("tunnel not found: {tunnel_id}")))?;
    stop_entry(&entry).await;
    let rec = entry.snapshot();
    core.tunnels
        .push_log(core, tunnel_id, "info", "tunnel deleted");
    core.audit(
        &actor.username,
        (!rec.shell_id.is_empty()).then_some(rec.shell_id.as_str()),
        "tunnel.delete",
        None,
        "ok",
        Some(tunnel_id),
    );
    Ok(())
}

pub(crate) fn list_tunnel_logs(
    core: &BackendCore,
    tunnel_id: Option<&str>,
) -> BackendResult<Vec<TunnelLogEntry>> {
    let _ = require_auth(core)?;
    let q = core
        .tunnels
        .logs
        .lock()
        .map_err(|_| BackendError::Internal("tunnel log lock poisoned".into()))?;
    let mut items: Vec<TunnelLogEntry> = q
        .iter()
        .filter(
            |e| match tunnel_id.map(str::trim).filter(|s| !s.is_empty()) {
                Some(tid) => e.tunnel_id == tid,
                None => true,
            },
        )
        .cloned()
        .collect();
    items.sort_by_key(|a| std::cmp::Reverse(a.ts_ms));
    Ok(items)
}
