//! Generic local TCP tunnel runtime (SOCKS5 proxy and TCP port forwarding).
//!
//! Upstream stream establishment is abstracted behind [`TunnelConnector`], so this
//! module stays decoupled from any concrete transport or session implementation.

pub mod forward;
pub mod socks5;

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use async_trait::async_trait;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Mutex as AsyncMutex};
use tokio::task::JoinHandle;
use ws_core::encoding::{b64_decode, b64_encode};
use ws_core::{Result, WsError};
use ws_shell::{Operation, OperationResult, ShellSession};

use crate::state::now_ms;

use self::forward::run_forward_listener;
use self::socks5::{run_socks5_listener, Socks5Config, Socks5Credentials};

/// Object-safe combined async read/write stream trait with blanket impl for all
/// `AsyncRead + AsyncWrite + Unpin + Send` types.
pub trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + ?Sized> AsyncStream for T {}

/// Boxed bidirectional async byte stream returned by [`TunnelConnector`].
pub type TunnelStream = Box<dyn AsyncStream>;

/// Target endpoint parsed from a SOCKS5 request or tunnel configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetAddr {
    Ipv4(Ipv4Addr, u16),
    Ipv6(Ipv6Addr, u16),
    Domain(String, u16),
}

impl TargetAddr {
    /// Parse `"host:port"`, `"1.2.3.4:80"`, or `"[::1]:8080"` into a [`TargetAddr`].
    pub fn parse(input: &str) -> Result<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(WsError::Validation("empty target address".into()));
        }

        if let Ok(sock) = trimmed.parse::<SocketAddr>() {
            if sock.port() == 0 {
                return Err(WsError::Validation("target port must be non-zero".into()));
            }
            return Ok(match sock {
                SocketAddr::V4(v4) => Self::Ipv4(*v4.ip(), v4.port()),
                SocketAddr::V6(v6) => Self::Ipv6(*v6.ip(), v6.port()),
            });
        }

        let (host_part, port_part) = if let Some(rest) = trimmed.strip_prefix('[') {
            let (host, tail) = rest
                .split_once("]:")
                .ok_or_else(|| WsError::Validation(format!("invalid IPv6 target: {trimmed}")))?;
            (host, tail)
        } else {
            trimmed
                .rsplit_once(':')
                .ok_or_else(|| WsError::Validation(format!("missing port in target: {trimmed}")))?
        };

        let port: u16 = port_part
            .parse()
            .map_err(|_| WsError::Validation(format!("invalid port in target: {trimmed}")))?;
        if port == 0 {
            return Err(WsError::Validation("target port must be non-zero".into()));
        }
        if host_part.is_empty() {
            return Err(WsError::Validation(format!(
                "missing host in target: {trimmed}"
            )));
        }

        if let Ok(ip) = host_part.parse::<IpAddr>() {
            return Ok(match ip {
                IpAddr::V4(v4) => Self::Ipv4(v4, port),
                IpAddr::V6(v6) => Self::Ipv6(v6, port),
            });
        }

        if host_part.len() > 255 {
            return Err(WsError::Validation(format!(
                "target domain exceeds 255 bytes: {host_part}"
            )));
        }

        Ok(Self::Domain(host_part.to_string(), port))
    }

    pub fn host(&self) -> String {
        match self {
            Self::Ipv4(ip, _) => ip.to_string(),
            Self::Ipv6(ip, _) => ip.to_string(),
            Self::Domain(host, _) => host.clone(),
        }
    }

    pub fn port(&self) -> u16 {
        match self {
            Self::Ipv4(_, port) | Self::Ipv6(_, port) | Self::Domain(_, port) => *port,
        }
    }
}

impl From<SocketAddr> for TargetAddr {
    fn from(addr: SocketAddr) -> Self {
        match addr {
            SocketAddr::V4(v4) => Self::Ipv4(*v4.ip(), v4.port()),
            SocketAddr::V6(v6) => Self::Ipv6(*v6.ip(), v6.port()),
        }
    }
}

impl fmt::Display for TargetAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ipv4(ip, port) => write!(f, "{ip}:{port}"),
            Self::Ipv6(ip, port) => write!(f, "[{ip}]:{port}"),
            Self::Domain(host, port) => write!(f, "{host}:{port}"),
        }
    }
}

/// Abstract upstream connector injected by callers into [`TunnelManager`].
#[async_trait]
pub trait TunnelConnector: Send + Sync {
    /// Establish an upstream bidirectional stream.
    async fn connect(&self) -> Result<TunnelStream>;

    /// Establish an upstream bidirectional stream to a dynamic target requested by a
    /// SOCKS5 client. Defaults to [`Self::connect`] for connectors bound to a fixed upstream.
    async fn connect_target(&self, _target: &TargetAddr) -> Result<TunnelStream> {
        self.connect().await
    }
}

/// Standard direct TCP [`TunnelConnector`] implementation.
///
/// - [`Self::fixed`] dials the configured `host:port` for both `connect` and `connect_target`.
/// - [`Self::dynamic`] dials the client-requested [`TargetAddr`] in `connect_target`.
#[derive(Debug, Clone)]
pub struct DirectTcpConnector {
    fixed_target: Option<TargetAddr>,
}

impl DirectTcpConnector {
    /// Dial a fixed target address on every connection.
    pub fn fixed(target: TargetAddr) -> Self {
        Self {
            fixed_target: Some(target),
        }
    }

    /// Dial the dynamic target requested by SOCKS5 clients.
    pub fn dynamic() -> Self {
        Self { fixed_target: None }
    }

    async fn dial(target: &TargetAddr) -> Result<TunnelStream> {
        let stream = match target {
            TargetAddr::Ipv4(ip, port) => {
                TcpStream::connect(SocketAddr::from((*ip, *port))).await?
            }
            TargetAddr::Ipv6(ip, port) => {
                TcpStream::connect(SocketAddr::from((*ip, *port))).await?
            }
            TargetAddr::Domain(host, port) => TcpStream::connect((host.as_str(), *port)).await?,
        };
        let _ = stream.set_nodelay(true);
        Ok(Box::new(stream))
    }
}

#[async_trait]
impl TunnelConnector for DirectTcpConnector {
    async fn connect(&self) -> Result<TunnelStream> {
        let target = self.fixed_target.as_ref().ok_or_else(|| {
            WsError::Validation("dynamic connector requires a target address".into())
        })?;
        Self::dial(target).await
    }

    async fn connect_target(&self, target: &TargetAddr) -> Result<TunnelStream> {
        match &self.fixed_target {
            Some(fixed) => Self::dial(fixed).await,
            None => Self::dial(target).await,
        }
    }
}

const DEFAULT_TCP_PROXY_MODULE: &str = "tcp_proxy";
const TCP_PROXY_CONNECT_TIMEOUT_MS: u64 = 10_000;
const TCP_PROXY_RECV_TIMEOUT_MS: u64 = 200;
const TCP_PROXY_MAX_CHUNK_BYTES: usize = 64 * 1024;
const TCP_PROXY_DUPLEX_BYTES: usize = 64 * 1024;
const TCP_PROXY_WRITE_POLL_WAIT: Duration = Duration::from_millis(5);
const TCP_PROXY_MAX_WRITE_BURST: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
struct TcpProxyRecv {
    data: Vec<u8>,
    bytes_read: usize,
    eof: bool,
}

fn build_module_params(method: &str, args: serde_json::Value) -> String {
    serde_json::json!({ "method": method, "args": args }).to_string()
}

fn format_tcp_proxy_error(action: &str, value: &serde_json::Value) -> String {
    match value.get("error") {
        Some(serde_json::Value::Object(err)) => {
            let code = err.get("code").and_then(|v| match v {
                serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            });
            let message = err
                .get("message")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty());
            match (code, message) {
                (Some(c), Some(m)) => format!("tcp_proxy.{action} failed ({c}): {m}"),
                (Some(c), None) => format!("tcp_proxy.{action} failed ({c})"),
                (None, Some(m)) => format!("tcp_proxy.{action} failed: {m}"),
                (None, None) => format!(
                    "tcp_proxy.{action} failed: {}",
                    serde_json::Value::Object(err.clone())
                ),
            }
        }
        Some(serde_json::Value::String(s)) if !s.is_empty() => {
            format!("tcp_proxy.{action} failed: {s}")
        }
        _ => format!("tcp_proxy.{action} failed"),
    }
}

fn parse_tcp_proxy_value(action: &str, raw_json: &str) -> Result<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_str(raw_json)
        .map_err(|e| WsError::Session(format!("invalid tcp_proxy.{action} JSON response: {e}")))?;
    if !value.is_object() {
        return Err(WsError::Session(format!(
            "tcp_proxy.{action} response must be a JSON object"
        )));
    }
    let success = value
        .get("success")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| {
            WsError::Session(format!(
                "tcp_proxy.{action} response missing boolean 'success' field"
            ))
        })?;
    if !success {
        return Err(WsError::Session(format_tcp_proxy_error(action, &value)));
    }
    Ok(value)
}

fn parse_connect_response(raw_json: &str) -> Result<String> {
    let value = parse_tcp_proxy_value("connect", raw_json)?;
    value
        .get("channelId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| WsError::Session("tcp_proxy.connect response missing channelId".into()))
}

fn parse_send_response(raw_json: &str) -> Result<usize> {
    let value = parse_tcp_proxy_value("send", raw_json)?;
    value
        .get("bytesSent")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .ok_or_else(|| WsError::Session("tcp_proxy.send response missing bytesSent".into()))
}

fn parse_recv_response(raw_json: &str) -> Result<TcpProxyRecv> {
    let value = parse_tcp_proxy_value("recv", raw_json)?;
    let data_b64 = match value.get("data") {
        None | Some(serde_json::Value::Null) => "",
        Some(serde_json::Value::String(s)) => s.as_str(),
        Some(_) => {
            return Err(WsError::Session(
                "tcp_proxy.recv response field 'data' must be a string".into(),
            ));
        }
    };
    let data = if data_b64.is_empty() {
        Vec::new()
    } else {
        b64_decode(data_b64)?
    };
    let eof = match value.get("eof") {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Bool(b)) => *b,
        Some(_) => {
            return Err(WsError::Session(
                "tcp_proxy.recv response field 'eof' must be a boolean".into(),
            ));
        }
    };
    let bytes_read = match value.get("bytesRead") {
        None | Some(serde_json::Value::Null) => data.len(),
        Some(v) => v.as_u64().ok_or_else(|| {
            WsError::Session("tcp_proxy.recv response field 'bytesRead' must be an integer".into())
        })? as usize,
    };
    Ok(TcpProxyRecv {
        data,
        bytes_read,
        eof,
    })
}

fn parse_close_response(raw_json: &str) -> Result<()> {
    parse_tcp_proxy_value("close", raw_json)?;
    Ok(())
}

async fn invoke_tcp_proxy(
    session: &ShellSession,
    module: &str,
    exec_lock: &AsyncMutex<()>,
    method: &str,
    args: serde_json::Value,
) -> Result<String> {
    let params_json = build_module_params(method, args);
    let op = Operation::ModuleInvoke {
        module: module.to_string(),
        params_json,
    };
    let _guard = exec_lock.lock().await;
    match session.execute(op).await? {
        OperationResult::Json { json } => Ok(json),
        other => Err(WsError::Session(format!(
            "unexpected {module}.{method} result: {other:?}"
        ))),
    }
}

async fn send_tcp_proxy_chunk(
    session: &ShellSession,
    module: &str,
    exec_lock: &AsyncMutex<()>,
    channel_id: &str,
    chunk: &[u8],
) -> Result<()> {
    let mut offset = 0;
    while offset < chunk.len() {
        let slice = &chunk[offset..];
        let raw = invoke_tcp_proxy(
            session,
            module,
            exec_lock,
            "send",
            serde_json::json!({
                "channelId": channel_id,
                "data": b64_encode(slice),
            }),
        )
        .await?;
        let sent = parse_send_response(&raw)?;
        if sent == 0 {
            return Err(WsError::Session(format!(
                "tcp_proxy.send reported 0 bytes sent for {} byte chunk",
                slice.len()
            )));
        }
        offset = offset.saturating_add(sent).min(chunk.len());
    }
    Ok(())
}

async fn close_tcp_proxy_once(
    session: &ShellSession,
    module: &str,
    exec_lock: &AsyncMutex<()>,
    channel_id: &str,
    closed: &AtomicBool,
) {
    if closed.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Ok(raw) = invoke_tcp_proxy(
        session,
        module,
        exec_lock,
        "close",
        serde_json::json!({ "channelId": channel_id }),
    )
    .await
    {
        let _ = parse_close_response(&raw);
    }
}

struct SessionTunnelStream {
    inner: DuplexStream,
    session: Arc<ShellSession>,
    module: String,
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
            let module = self.module.clone();
            let exec_lock = self.exec_lock.clone();
            let channel_id = self.channel_id.clone();
            let closed = self.closed.clone();
            handle.spawn(async move {
                close_tcp_proxy_once(&session, &module, &exec_lock, &channel_id, &closed).await;
            });
        }
    }
}

/// Upstream [`TunnelConnector`] backed by a [`ws_shell::ShellSession`] invoking the
/// remote `tcp_proxy` module via [`Operation::ModuleInvoke`].
///
/// Each channel uses a single background pump task over a 64 KiB `tokio::io::duplex`
/// bridge so in-flight `recv`/`send` RPCs are never cancelled mid-flight, and all
/// `session.execute` calls made through a connector are serialized by `exec_lock` to
/// avoid concurrent RPC collisions on the session transport.
#[derive(Clone)]
pub struct SessionTunnelConnector {
    session: Arc<ShellSession>,
    fixed_target: Option<TargetAddr>,
    module: String,
    exec_lock: Arc<AsyncMutex<()>>,
}

impl fmt::Debug for SessionTunnelConnector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionTunnelConnector")
            .field("session_id", &self.session.id)
            .field("fixed_target", &self.fixed_target)
            .field("module", &self.module)
            .finish()
    }
}

impl SessionTunnelConnector {
    /// Connect to a fixed target address through `session` on every connection.
    pub fn fixed(session: Arc<ShellSession>, target: TargetAddr) -> Self {
        Self {
            session,
            fixed_target: Some(target),
            module: DEFAULT_TCP_PROXY_MODULE.to_string(),
            exec_lock: Arc::new(AsyncMutex::new(())),
        }
    }

    /// Connect to the dynamic target requested by SOCKS5 clients through `session`.
    pub fn dynamic(session: Arc<ShellSession>) -> Self {
        Self {
            session,
            fixed_target: None,
            module: DEFAULT_TCP_PROXY_MODULE.to_string(),
            exec_lock: Arc::new(AsyncMutex::new(())),
        }
    }

    /// Override the invoked remote module name (defaults to `"tcp_proxy"`).
    pub fn with_module(mut self, module: impl Into<String>) -> Self {
        self.module = module.into();
        self
    }

    /// Name of the remote module invoked by this connector.
    pub fn module(&self) -> &str {
        &self.module
    }

    /// Configured fixed target, if any.
    pub fn fixed_target(&self) -> Option<&TargetAddr> {
        self.fixed_target.as_ref()
    }

    async fn open(&self, target: &TargetAddr) -> Result<TunnelStream> {
        let raw = invoke_tcp_proxy(
            &self.session,
            &self.module,
            &self.exec_lock,
            "connect",
            serde_json::json!({
                "host": target.host(),
                "port": target.port(),
                "tls": false,
                "timeout": TCP_PROXY_CONNECT_TIMEOUT_MS,
            }),
        )
        .await?;
        let channel_id = parse_connect_response(&raw)?;

        let (client_io, mut bridge_io) = tokio::io::duplex(TCP_PROXY_DUPLEX_BYTES);
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let closed = Arc::new(AtomicBool::new(false));

        let pump_session = self.session.clone();
        let pump_module = self.module.clone();
        let pump_lock = self.exec_lock.clone();
        let pump_channel_id = channel_id.clone();
        let pump_closed = closed.clone();

        tokio::spawn(async move {
            let mut tx_buf = vec![0u8; TCP_PROXY_MAX_CHUNK_BYTES];
            let mut write_burst = 0usize;
            loop {
                if *cancel_rx.borrow() {
                    break;
                }

                tokio::select! {
                    biased;
                    _ = cancel_rx.changed() => break,
                    res = tokio::time::timeout(TCP_PROXY_WRITE_POLL_WAIT, bridge_io.read(&mut tx_buf)) => {
                        match res {
                            // tcp_proxy has no half-close action; write EOF/error closes the channel
                            // so copy_bidirectional terminates cleanly without leaking poll tasks.
                            Ok(Ok(0)) | Ok(Err(_)) => break,
                            Ok(Ok(n)) => {
                                if send_tcp_proxy_chunk(
                                    &pump_session,
                                    &pump_module,
                                    &pump_lock,
                                    &pump_channel_id,
                                    &tx_buf[..n],
                                )
                                .await
                                .is_err()
                                {
                                    break;
                                }
                                if n == tx_buf.len() && write_burst < TCP_PROXY_MAX_WRITE_BURST {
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

                let raw = match invoke_tcp_proxy(
                    &pump_session,
                    &pump_module,
                    &pump_lock,
                    "recv",
                    serde_json::json!({
                        "channelId": pump_channel_id,
                        "timeout": TCP_PROXY_RECV_TIMEOUT_MS,
                        "maxBytes": TCP_PROXY_MAX_CHUNK_BYTES,
                    }),
                )
                .await
                {
                    Ok(raw) => raw,
                    Err(_) => break,
                };
                let recv = match parse_recv_response(&raw) {
                    Ok(r) => r,
                    Err(_) => break,
                };

                if !recv.data.is_empty() {
                    let write_res = tokio::select! {
                        biased;
                        _ = cancel_rx.changed() => break,
                        r = async {
                            bridge_io.write_all(&recv.data).await?;
                            bridge_io.flush().await
                        } => r,
                    };
                    if write_res.is_err() {
                        break;
                    }
                }

                if recv.eof {
                    break;
                }
            }

            let _ = bridge_io.shutdown().await;
            close_tcp_proxy_once(
                &pump_session,
                &pump_module,
                &pump_lock,
                &pump_channel_id,
                &pump_closed,
            )
            .await;
        });

        Ok(Box::new(SessionTunnelStream {
            inner: client_io,
            session: self.session.clone(),
            module: self.module.clone(),
            exec_lock: self.exec_lock.clone(),
            channel_id,
            closed,
            cancel_tx,
        }))
    }
}

#[async_trait]
impl TunnelConnector for SessionTunnelConnector {
    async fn connect(&self) -> Result<TunnelStream> {
        let target = self.fixed_target.as_ref().ok_or_else(|| {
            WsError::Validation("dynamic session connector requires a target address".into())
        })?;
        self.open(target).await
    }

    async fn connect_target(&self, target: &TargetAddr) -> Result<TunnelStream> {
        match &self.fixed_target {
            Some(fixed) => self.open(fixed).await,
            None => self.open(target).await,
        }
    }
}

/// Kind of local tunnel listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelKind {
    Socks5,
    Forward,
}

/// Lifecycle state of a managed tunnel listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelStatus {
    Running,
    Stopped,
    Error,
}

/// Specification passed to [`TunnelManager::start`].
#[derive(Debug, Clone)]
pub struct TunnelSpec {
    pub id: Option<String>,
    pub kind: TunnelKind,
    pub listen: String,
    pub target: Option<String>,
    pub socks5_auth: Option<Socks5Credentials>,
}

/// Public snapshot of a managed tunnel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelInfo {
    pub id: String,
    pub kind: TunnelKind,
    pub listen: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub status: TunnelStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub active_connections: u64,
    pub total_connections: u64,
    pub created_at_ms: u64,
}

#[derive(Debug, Default)]
pub struct TunnelStats {
    pub(crate) rx_bytes: Arc<AtomicU64>,
    pub(crate) tx_bytes: Arc<AtomicU64>,
    pub(crate) active_connections: AtomicU64,
    pub(crate) total_connections: AtomicU64,
}

impl TunnelStats {
    pub fn rx_bytes(&self) -> u64 {
        self.rx_bytes.load(Ordering::Relaxed)
    }

    pub fn tx_bytes(&self) -> u64 {
        self.tx_bytes.load(Ordering::Relaxed)
    }

    pub fn active_connections(&self) -> u64 {
        self.active_connections.load(Ordering::Relaxed)
    }

    pub fn total_connections(&self) -> u64 {
        self.total_connections.load(Ordering::Relaxed)
    }
}

#[derive(Debug)]
pub(crate) struct TunnelRunState {
    pub(crate) status: TunnelStatus,
    pub(crate) error: Option<String>,
}

struct TunnelEntry {
    id: String,
    kind: TunnelKind,
    listen: String,
    target: Option<String>,
    created_at_ms: u64,
    stats: Arc<TunnelStats>,
    run_state: Arc<Mutex<TunnelRunState>>,
    shutdown_tx: watch::Sender<bool>,
    task: AsyncMutex<Option<JoinHandle<()>>>,
}

impl TunnelEntry {
    fn snapshot(&self) -> TunnelInfo {
        let (status, error) = self
            .run_state
            .lock()
            .map(|s| (s.status, s.error.clone()))
            .unwrap_or((
                TunnelStatus::Error,
                Some("tunnel state lock poisoned".into()),
            ));
        TunnelInfo {
            id: self.id.clone(),
            kind: self.kind,
            listen: self.listen.clone(),
            target: self.target.clone(),
            status,
            error,
            rx_bytes: self.stats.rx_bytes.load(Ordering::Relaxed),
            tx_bytes: self.stats.tx_bytes.load(Ordering::Relaxed),
            active_connections: self.stats.active_connections.load(Ordering::Relaxed),
            total_connections: self.stats.total_connections.load(Ordering::Relaxed),
            created_at_ms: self.created_at_ms,
        }
    }

    fn is_running(&self) -> bool {
        self.run_state
            .lock()
            .map(|s| s.status == TunnelStatus::Running)
            .unwrap_or(false)
    }
}

struct TunnelManagerInner {
    entries: DashMap<String, Arc<TunnelEntry>>,
}

impl Drop for TunnelManagerInner {
    fn drop(&mut self) {
        for entry in self.entries.iter() {
            let _ = entry.value().shutdown_tx.send(true);
        }
    }
}

/// Manages local SOCKS5 and TCP port-forward listener tasks.
#[derive(Clone)]
pub struct TunnelManager {
    inner: Arc<TunnelManagerInner>,
}

impl Default for TunnelManager {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for TunnelManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TunnelManager")
            .field("count", &self.inner.entries.len())
            .finish()
    }
}

impl TunnelManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(TunnelManagerInner {
                entries: DashMap::new(),
            }),
        }
    }

    /// Start a local tunnel listener according to `spec` using the injected `connector`.
    pub async fn start(
        &self,
        spec: TunnelSpec,
        connector: Arc<dyn TunnelConnector>,
    ) -> Result<TunnelInfo> {
        let listen_req = spec.listen.trim();
        if listen_req.is_empty() {
            return Err(WsError::Validation(
                "listen address must not be empty".into(),
            ));
        }

        let id = spec
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

        if let Some(existing) = self.inner.entries.get(&id) {
            if existing.is_running() {
                return Err(WsError::Validation(format!("tunnel already running: {id}")));
            }
        }

        let listener = TcpListener::bind(listen_req).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::InvalidInput {
                WsError::Validation(format!("invalid listen address {listen_req}: {e}"))
            } else {
                WsError::Io(e)
            }
        })?;
        let bound_addr = listener.local_addr()?;

        let stats = Arc::new(TunnelStats::default());
        let run_state = Arc::new(Mutex::new(TunnelRunState {
            status: TunnelStatus::Running,
            error: None,
        }));
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let task = match spec.kind {
            TunnelKind::Socks5 => {
                let cfg = Socks5Config {
                    auth: spec.socks5_auth,
                };
                tokio::spawn(run_socks5_listener(
                    listener,
                    bound_addr,
                    cfg,
                    connector,
                    stats.clone(),
                    shutdown_rx,
                    run_state.clone(),
                ))
            }
            TunnelKind::Forward => tokio::spawn(run_forward_listener(
                listener,
                connector,
                stats.clone(),
                shutdown_rx,
                run_state.clone(),
            )),
        };

        let entry = Arc::new(TunnelEntry {
            id: id.clone(),
            kind: spec.kind,
            listen: bound_addr.to_string(),
            target: spec.target,
            created_at_ms: now_ms(),
            stats,
            run_state,
            shutdown_tx,
            task: AsyncMutex::new(Some(task)),
        });

        let info = entry.snapshot();
        self.inner.entries.insert(id, entry);
        Ok(info)
    }

    /// Convenience helper to start a SOCKS5 listener.
    pub async fn start_socks5(
        &self,
        id: Option<String>,
        listen: impl Into<String>,
        auth: Option<Socks5Credentials>,
        connector: Arc<dyn TunnelConnector>,
    ) -> Result<TunnelInfo> {
        self.start(
            TunnelSpec {
                id,
                kind: TunnelKind::Socks5,
                listen: listen.into(),
                target: None,
                socks5_auth: auth,
            },
            connector,
        )
        .await
    }

    /// Convenience helper to start a TCP port-forward listener.
    pub async fn start_forward(
        &self,
        id: Option<String>,
        listen: impl Into<String>,
        target: Option<String>,
        connector: Arc<dyn TunnelConnector>,
    ) -> Result<TunnelInfo> {
        self.start(
            TunnelSpec {
                id,
                kind: TunnelKind::Forward,
                listen: listen.into(),
                target,
                socks5_auth: None,
            },
            connector,
        )
        .await
    }

    /// Stop a tunnel listener and wait for the listening socket to close.
    pub async fn stop(&self, id: &str) -> Result<TunnelInfo> {
        let entry = self
            .inner
            .entries
            .get(id)
            .map(|r| r.value().clone())
            .ok_or_else(|| WsError::NotFound(format!("tunnel not found: {id}")))?;

        let _ = entry.shutdown_tx.send(true);
        let handle = {
            let mut guard = entry.task.lock().await;
            guard.take()
        };
        if let Some(handle) = handle {
            let _ = handle.await;
        }
        if let Ok(mut st) = entry.run_state.lock() {
            st.status = TunnelStatus::Stopped;
        }
        Ok(entry.snapshot())
    }

    /// Stop all currently tracked tunnels.
    pub async fn stop_all(&self) {
        let ids: Vec<String> = self.inner.entries.iter().map(|e| e.key().clone()).collect();
        for id in ids {
            let _ = self.stop(&id).await;
        }
    }

    /// Snapshot a single tunnel by id.
    pub fn get(&self, id: &str) -> Option<TunnelInfo> {
        self.inner.entries.get(id).map(|e| e.value().snapshot())
    }

    /// List all tunnels ordered deterministically by creation time then id.
    pub fn list(&self) -> Vec<TunnelInfo> {
        let mut out: Vec<TunnelInfo> = self
            .inner
            .entries
            .iter()
            .map(|e| e.value().snapshot())
            .collect();
        out.sort_by(|a, b| {
            a.created_at_ms
                .cmp(&b.created_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }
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

/// Wrapper around an upstream stream that counts bytes read from upstream (`rx`)
/// and bytes written to upstream (`tx`) in real time.
struct CountingStream<T> {
    inner: T,
    rx: Arc<AtomicU64>,
    tx: Arc<AtomicU64>,
}

impl<T> CountingStream<T> {
    fn new(inner: T, rx: Arc<AtomicU64>, tx: Arc<AtomicU64>) -> Self {
        Self { inner, rx, tx }
    }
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

pub(crate) fn is_transient_accept_error(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::ConnectionRefused
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::WouldBlock
    )
}

fn is_benign_close(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::BrokenPipe
            | std::io::ErrorKind::NotConnected
            | std::io::ErrorKind::UnexpectedEof
    )
}

pub(crate) async fn wait_shutdown(shutdown: &mut watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|&stopped| stopped).await;
}

/// Relay bytes bidirectionally between a local client stream and an upstream stream,
/// updating `stats` live and terminating cleanly on `shutdown`.
pub(crate) async fn relay_bidirectional<S>(
    mut client: S,
    upstream: TunnelStream,
    stats: Arc<TunnelStats>,
    mut shutdown: watch::Receiver<bool>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let _guard = ActiveConnGuard::new(&stats);
    let mut counted = CountingStream::new(upstream, stats.rx_bytes.clone(), stats.tx_bytes.clone());

    tokio::select! {
        _ = wait_shutdown(&mut shutdown) => {
            let _ = client.shutdown().await;
            let _ = counted.shutdown().await;
            Ok(())
        }
        res = tokio::io::copy_bidirectional(&mut client, &mut counted) => {
            match res {
                Ok(_) => Ok(()),
                Err(e) if is_benign_close(&e) => Ok(()),
                Err(e) => Err(WsError::Io(e)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ws_core::model::ShellProfile;
    use ws_shell::JsonDriver;
    use ws_traffic::find_codec;
    use ws_transport::{HttpClientConfig, PlainHttpChannel};

    fn dummy_session() -> Arc<ShellSession> {
        let profile = ShellProfile {
            id: "s-test".into(),
            url: "http://127.0.0.1:1/endpoint".into(),
            cryption: "xor".into(),
            ..Default::default()
        };
        let codec = find_codec("xor").unwrap();
        let channel =
            Arc::new(PlainHttpChannel::new(HttpClientConfig::from_profile(&profile)).unwrap());
        Arc::new(ShellSession::new(
            profile,
            codec,
            channel,
            Arc::new(JsonDriver),
        ))
    }

    #[test]
    fn build_module_params_matches_tcp_proxy_envelope() {
        let raw = build_module_params(
            "connect",
            serde_json::json!({
                "host": "10.0.0.2",
                "port": 445,
                "tls": false,
                "timeout": 10000,
            }),
        );
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["method"], "connect");
        assert_eq!(parsed["args"]["host"], "10.0.0.2");
        assert_eq!(parsed["args"]["port"], 445);
        assert_eq!(parsed["args"]["tls"], false);
        assert_eq!(parsed["args"]["timeout"], 10000);
    }

    #[test]
    fn parse_connect_response_cases() {
        assert_eq!(
            parse_connect_response(r#"{"success":true,"channelId":"ch-42"}"#).unwrap(),
            "ch-42"
        );

        let err = parse_connect_response(
            r#"{"success":false,"error":{"code":"ECONNREFUSED","message":"connection refused"}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("ECONNREFUSED"), "{err}");
        assert!(err.contains("connection refused"), "{err}");

        assert!(parse_connect_response(r#"{"success":true}"#).is_err());
        assert!(parse_connect_response(r#"{"success":true,"channelId":""}"#).is_err());
        assert!(parse_connect_response(r#"{"channelId":"ch-42"}"#).is_err());
        assert!(parse_connect_response("not-json").is_err());
        assert!(parse_connect_response("[1,2,3]").is_err());
    }

    #[test]
    fn parse_send_response_cases() {
        assert_eq!(
            parse_send_response(r#"{"success":true,"bytesSent":128}"#).unwrap(),
            128
        );
        let err = parse_send_response(
            r#"{"success":false,"error":{"code":"CLOSED","message":"channel closed"}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("CLOSED"), "{err}");
        assert!(err.contains("channel closed"), "{err}");

        assert!(parse_send_response(r#"{"success":true}"#).is_err());
        assert!(parse_send_response(r#"{"bytesSent":12}"#).is_err());
    }

    #[test]
    fn parse_recv_response_cases() {
        let encoded = b64_encode(b"hello tcp_proxy");
        let resp = parse_recv_response(&format!(
            r#"{{"success":true,"data":"{encoded}","bytesRead":15,"eof":false}}"#
        ))
        .unwrap();
        assert_eq!(resp.data, b"hello tcp_proxy");
        assert_eq!(resp.bytes_read, 15);
        assert!(!resp.eof);

        let eof =
            parse_recv_response(r#"{"success":true,"data":"","bytesRead":0,"eof":true}"#).unwrap();
        assert!(eof.data.is_empty());
        assert_eq!(eof.bytes_read, 0);
        assert!(eof.eof);

        let minimal = parse_recv_response(r#"{"success":true}"#).unwrap();
        assert!(minimal.data.is_empty());
        assert_eq!(minimal.bytes_read, 0);
        assert!(!minimal.eof);

        assert!(parse_recv_response(r#"{"success":true,"data":"!!!bad-b64!!!"}"#).is_err());
        assert!(parse_recv_response(r#"{"success":true,"data":123}"#).is_err());
        assert!(parse_recv_response(r#"{"success":true,"eof":"yes"}"#).is_err());
        let err = parse_recv_response(r#"{"success":false,"error":"timeout"}"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("timeout"), "{err}");
    }

    #[test]
    fn parse_close_response_cases() {
        assert!(parse_close_response(r#"{"success":true}"#).is_ok());
        assert!(
            parse_close_response(r#"{"success":false,"error":{"message":"missing"}}"#).is_err()
        );
        assert!(parse_close_response(r#"{}"#).is_err());
    }

    #[tokio::test]
    async fn session_tunnel_connector_builders_and_dynamic_guard() {
        let session = dummy_session();
        let target = TargetAddr::Domain("internal.local".into(), 8080);

        let fixed = SessionTunnelConnector::fixed(session.clone(), target.clone());
        assert_eq!(fixed.module(), "tcp_proxy");
        assert_eq!(fixed.fixed_target(), Some(&target));

        let custom = fixed.with_module("custom_proxy");
        assert_eq!(custom.module(), "custom_proxy");

        let dynamic = SessionTunnelConnector::dynamic(session);
        assert_eq!(dynamic.module(), "tcp_proxy");
        assert_eq!(dynamic.fixed_target(), None);
        assert!(dynamic.connect().await.is_err());
    }
}
