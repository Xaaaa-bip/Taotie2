//! Generic tunnel byte send/recv helpers over [`ShellSession`].
//!
//! Dispatches `connect`, `send`, `recv`, and `close` calls via
//! [`Operation::ModuleInvoke`] targeting the runtime `tcp_proxy` module by default.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ws_core::encoding::{b64_decode, b64_encode};
use ws_core::{Result, WsError};
use ws_runtime::{Operation, OperationResult};

use crate::session::ShellSession;

const DEFAULT_TUNNEL_MODULE: &str = "tcp_proxy";
const CONNECT_TIMEOUT_MS: u64 = 10_000;
const RECV_TIMEOUT_MS: u64 = 5_000;

/// Target endpoint and runtime module configuration for a tunneled byte stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelConfig {
    pub target_host: String,
    pub target_port: u16,
    pub module_name: String,
}

impl TunnelConfig {
    /// Create a tunnel configuration targeting `target_host:target_port` using the
    /// default `"tcp_proxy"` runtime module name.
    pub fn new(target_host: impl Into<String>, target_port: u16) -> Self {
        Self {
            target_host: target_host.into(),
            target_port,
            module_name: DEFAULT_TUNNEL_MODULE.to_string(),
        }
    }

    /// Override the runtime module name used to dispatch tunnel frames.
    pub fn with_module(mut self, module_name: impl Into<String>) -> Self {
        self.module_name = module_name.into();
        self
    }
}

/// Lifecycle state of a [`TunnelHandle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelState {
    Idle,
    Open,
    Closed,
}

/// Stateful handle representing a single logical byte-stream tunnel multiplexed over
/// a [`ShellSession`].
pub struct TunnelHandle<'a> {
    session: &'a ShellSession,
    tunnel_id: String,
    config: TunnelConfig,
    state: TunnelState,
}

impl<'a> TunnelHandle<'a> {
    /// Construct a new tunnel handle in [`TunnelState::Idle`].
    pub fn new(
        session: &'a ShellSession,
        tunnel_id: impl Into<String>,
        config: TunnelConfig,
    ) -> Self {
        Self {
            session,
            tunnel_id: tunnel_id.into(),
            config,
            state: TunnelState::Idle,
        }
    }

    /// Borrow the underlying [`ShellSession`].
    pub fn session(&self) -> &ShellSession {
        self.session
    }

    /// Logical identifier assigned to this tunnel stream.
    pub fn tunnel_id(&self) -> &str {
        &self.tunnel_id
    }

    /// Tunnel target and module configuration.
    pub fn config(&self) -> &TunnelConfig {
        &self.config
    }

    /// Current lifecycle state of the handle.
    pub fn state(&self) -> TunnelState {
        self.state
    }

    /// Open the remote tunnel stream via `Operation::ModuleInvoke` and store the
    /// returned `channelId` on this handle (replacing the initial `tunnel_id`).
    pub async fn open(&mut self) -> Result<()> {
        let channel_id = open_tunnel(self.session, &self.config).await?;
        self.tunnel_id = channel_id;
        self.state = TunnelState::Open;
        Ok(())
    }

    /// Send raw bytes through the tunnel stream.
    pub async fn send(&self, data: &[u8]) -> Result<usize> {
        send_bytes_with_module(
            self.session,
            &self.config.module_name,
            &self.tunnel_id,
            data,
        )
        .await
    }

    /// Receive up to `max_bytes` raw bytes from the tunnel stream.
    pub async fn recv(&self, max_bytes: usize) -> Result<Vec<u8>> {
        recv_bytes_with_module(
            self.session,
            &self.config.module_name,
            &self.tunnel_id,
            max_bytes,
        )
        .await
    }

    /// Close the remote tunnel stream.
    pub async fn close(&mut self) -> Result<()> {
        close_tunnel_with_module(self.session, &self.config.module_name, &self.tunnel_id).await?;
        self.state = TunnelState::Closed;
        Ok(())
    }
}

fn format_tunnel_error(method: &str, value: &Value) -> String {
    match value.get("error") {
        Some(Value::Object(err)) => {
            let code = err.get("code").and_then(|v| match v {
                Value::String(s) if !s.is_empty() => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            });
            let message = err
                .get("message")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            match (code, message) {
                (Some(c), Some(m)) => format!("tcp_proxy.{method} failed ({c}): {m}"),
                (Some(c), None) => format!("tcp_proxy.{method} failed ({c})"),
                (None, Some(m)) => format!("tcp_proxy.{method} failed: {m}"),
                (None, None) => {
                    format!("tcp_proxy.{method} failed: {}", Value::Object(err.clone()))
                }
            }
        }
        Some(Value::String(s)) if !s.is_empty() => {
            format!("tcp_proxy.{method} failed: {s}")
        }
        _ => format!("tcp_proxy.{method} failed"),
    }
}

fn parse_module_response(method: &str, result: OperationResult) -> Result<Value> {
    let raw = match result {
        OperationResult::Json { json } => json,
        OperationResult::Text { text } => text,
        other => {
            return Err(WsError::Session(format!(
                "tcp_proxy.{method} unexpected operation result: {other:?}"
            )));
        }
    };
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| WsError::Session(format!("invalid tcp_proxy.{method} JSON response: {e}")))?;
    if !value.is_object() {
        return Err(WsError::Session(format!(
            "tcp_proxy.{method} response must be a JSON object"
        )));
    }
    let failed = value.get("success").and_then(Value::as_bool) == Some(false);
    let has_error = matches!(value.get("error"), Some(Value::Object(_)))
        || matches!(value.get("error"), Some(Value::String(s)) if !s.is_empty());
    if failed || has_error {
        return Err(WsError::Session(format_tunnel_error(method, &value)));
    }
    Ok(value)
}

fn parse_connect_response(value: &Value) -> Result<String> {
    value
        .get("channelId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| WsError::Session("tcp_proxy.connect response missing channelId".into()))
}

fn parse_send_response(value: &Value, fallback_len: usize) -> usize {
    value
        .get("bytesSent")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(fallback_len)
}

fn parse_recv_response(value: &Value) -> Result<Vec<u8>> {
    // Note: `tcp_proxy.recv` sets `eof: true` when the remote peer closes the stream.
    // This byte-slice helper returns `Ok(Vec::new())` when `eof` is true with no data
    // (or when `data` is missing/empty), while preserving any trailing bytes sent
    // alongside `eof: true`. Callers that must distinguish an idle read timeout from
    // remote EOF should inspect the raw JSON `eof` flag via `shell_ops::invoke_module`.
    match value.get("data").and_then(Value::as_str) {
        Some(s) if !s.is_empty() => b64_decode(s),
        _ => Ok(Vec::new()),
    }
}

async fn invoke_tunnel(
    session: &ShellSession,
    module: &str,
    method: &str,
    args: Value,
) -> Result<Value> {
    let params_json = json!({
        "method": method,
        "args": args,
    })
    .to_string();
    let result = session
        .execute(Operation::ModuleInvoke {
            module: module.to_string(),
            params_json,
        })
        .await?;
    parse_module_response(method, result)
}

async fn send_bytes_with_module(
    session: &ShellSession,
    module: &str,
    tunnel_id: &str,
    data: &[u8],
) -> Result<usize> {
    let value = invoke_tunnel(
        session,
        module,
        "send",
        json!({
            "channelId": tunnel_id,
            "data": b64_encode(data),
        }),
    )
    .await?;
    Ok(parse_send_response(&value, data.len()))
}

async fn recv_bytes_with_module(
    session: &ShellSession,
    module: &str,
    tunnel_id: &str,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let value = invoke_tunnel(
        session,
        module,
        "recv",
        json!({
            "channelId": tunnel_id,
            "timeout": RECV_TIMEOUT_MS,
            "maxBytes": max_bytes,
        }),
    )
    .await?;
    parse_recv_response(&value)
}

async fn close_tunnel_with_module(
    session: &ShellSession,
    module: &str,
    tunnel_id: &str,
) -> Result<()> {
    let _ = invoke_tunnel(
        session,
        module,
        "close",
        json!({
            "channelId": tunnel_id,
        }),
    )
    .await?;
    Ok(())
}

/// Open a remote tunnel stream via `Operation::ModuleInvoke` (`connect`) and return its `channelId`.
pub async fn open_tunnel(session: &ShellSession, config: &TunnelConfig) -> Result<String> {
    let value = invoke_tunnel(
        session,
        &config.module_name,
        "connect",
        json!({
            "host": config.target_host,
            "port": config.target_port,
            "tls": false,
            "timeout": CONNECT_TIMEOUT_MS,
        }),
    )
    .await?;
    parse_connect_response(&value)
}

/// Send raw bytes on an existing `tcp_proxy` tunnel stream and return bytes sent.
pub async fn send_bytes(session: &ShellSession, tunnel_id: &str, data: &[u8]) -> Result<usize> {
    send_bytes_with_module(session, DEFAULT_TUNNEL_MODULE, tunnel_id, data).await
}

/// Receive up to `max_bytes` from an existing `tcp_proxy` tunnel stream.
///
/// Returns `Ok(Vec::new())` when no bytes are available, including when `eof: true`
/// is returned with empty/missing `data`.
pub async fn recv_bytes(
    session: &ShellSession,
    tunnel_id: &str,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    recv_bytes_with_module(session, DEFAULT_TUNNEL_MODULE, tunnel_id, max_bytes).await
}

/// Close an existing `tcp_proxy` tunnel stream.
pub async fn close_tunnel(session: &ShellSession, tunnel_id: &str) -> Result<()> {
    close_tunnel_with_module(session, DEFAULT_TUNNEL_MODULE, tunnel_id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_config_defaults_to_tcp_proxy_and_allows_override() {
        let default_cfg = TunnelConfig::new("10.0.0.1", 443);
        assert_eq!(default_cfg.module_name, "tcp_proxy");
        assert_eq!(default_cfg.target_host, "10.0.0.1");
        assert_eq!(default_cfg.target_port, 443);

        let custom_cfg = default_cfg.with_module("custom_proxy");
        assert_eq!(custom_cfg.module_name, "custom_proxy");
    }

    #[test]
    fn parse_module_response_accepts_json_and_text_objects() {
        let from_json = parse_module_response(
            "connect",
            OperationResult::Json {
                json: r#"{"success":true,"channelId":"ch-1"}"#.into(),
            },
        )
        .unwrap();
        assert_eq!(parse_connect_response(&from_json).unwrap(), "ch-1");

        let from_text = parse_module_response(
            "close",
            OperationResult::Text {
                text: r#"{"success":true,"error":null}"#.into(),
            },
        )
        .unwrap();
        assert_eq!(from_text["success"], json!(true));
    }

    #[test]
    fn parse_module_response_rejects_unexpected_variant_and_non_object_json() {
        let err = parse_module_response("connect", OperationResult::Ok).unwrap_err();
        assert!(
            matches!(err, WsError::Session(msg) if msg.contains("unexpected operation result"))
        );

        let err = parse_module_response(
            "connect",
            OperationResult::Json {
                json: "[1,2,3]".into(),
            },
        )
        .unwrap_err();
        assert!(matches!(err, WsError::Session(msg) if msg.contains("JSON object")));

        let err = parse_module_response(
            "recv",
            OperationResult::Json {
                json: "{bad json".into(),
            },
        )
        .unwrap_err();
        assert!(
            matches!(err, WsError::Session(msg) if msg.contains("invalid tcp_proxy.recv JSON"))
        );
    }

    #[test]
    fn parse_module_response_maps_failure_and_error_objects_to_session_error() {
        let err = parse_module_response(
            "connect",
            OperationResult::Json {
                json: r#"{"success":false,"error":{"code":"ECONNREFUSED","message":"refused"}}"#
                    .into(),
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            WsError::Session(msg) if msg.contains("ECONNREFUSED") && msg.contains("refused")
        ));

        let err = parse_module_response(
            "send",
            OperationResult::Json {
                json: r#"{"error":{"code":500,"detail":"boom"}}"#.into(),
            },
        )
        .unwrap_err();
        assert!(matches!(err, WsError::Session(msg) if msg.contains("500")));

        let err = parse_module_response(
            "recv",
            OperationResult::Json {
                json: r#"{"success":false,"error":{"detail":"unknown"}}"#.into(),
            },
        )
        .unwrap_err();
        assert!(matches!(err, WsError::Session(msg) if msg.contains("unknown")));

        let err = parse_module_response(
            "close",
            OperationResult::Json {
                json: r#"{"success":false}"#.into(),
            },
        )
        .unwrap_err();
        assert!(matches!(err, WsError::Session(msg) if msg.contains("tcp_proxy.close failed")));
    }

    #[test]
    fn parse_connect_send_and_recv_payloads() {
        let missing_id = json!({"success": true});
        assert!(matches!(
            parse_connect_response(&missing_id),
            Err(WsError::Session(msg)) if msg.contains("channelId")
        ));

        let empty_id = json!({"success": true, "channelId": ""});
        assert!(matches!(
            parse_connect_response(&empty_id),
            Err(WsError::Session(msg)) if msg.contains("channelId")
        ));

        assert_eq!(
            parse_send_response(&json!({"success": true, "bytesSent": 7}), 10),
            7
        );
        assert_eq!(parse_send_response(&json!({"success": true}), 10), 10);

        let data = b64_encode(b"hello");
        assert_eq!(
            parse_recv_response(&json!({"success": true, "data": data, "eof": true})).unwrap(),
            b"hello"
        );
        assert!(parse_recv_response(
            &json!({"success": true, "data": "", "bytesRead": 0, "eof": true})
        )
        .unwrap()
        .is_empty());
        assert!(parse_recv_response(&json!({"success": true, "eof": true}))
            .unwrap()
            .is_empty());
        assert!(matches!(
            parse_recv_response(&json!({"success": true, "data": "!!!invalid!!!"})),
            Err(WsError::Encoding(_))
        ));
    }
}
