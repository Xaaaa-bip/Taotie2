use std::collections::HashSet;

use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::model::RuntimeKind;
use ws_core::{Result, WsError};
use ws_shell::{Operation, OperationResult};

use crate::registry::{schema_object, AccessMode, Plugin, PluginCtx, PluginMeta, PluginOutput};
use crate::task::TaskHandle;

use super::{meta, param_str};

pub const MAX_SCAN_PORTS: usize = 200;
const DEFAULT_SCAN_TIMEOUT_MS: u64 = 500;
const DEFAULT_PROBE_TIMEOUT_MS: u64 = 3000;
const MAX_ERROR_LEN: usize = 160;

// ---------------------------------------------------------------------------
// Port parsing & TCP proxy probing helpers
// ---------------------------------------------------------------------------

fn parse_single_port(token: &str) -> Result<u16> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
        return Err(WsError::Validation(format!("invalid port: '{token}'")));
    }
    let port: u16 = token
        .parse()
        .map_err(|_| WsError::Validation(format!("port out of range (1..=65535): '{token}'")))?;
    if port == 0 {
        return Err(WsError::Validation(
            "port must be between 1 and 65535".into(),
        ));
    }
    Ok(port)
}

/// Parse a comma-separated port specification supporting individual ports and inclusive ranges
/// (e.g. `"80,443,8000-8010"`). Deduplicates while preserving order and enforces `1..=200` ports.
pub fn parse_ports(spec: &str) -> Result<Vec<u16>> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(WsError::Validation(
            "ports specification cannot be empty".into(),
        ));
    }

    let mut ports = Vec::new();
    let mut seen = HashSet::new();

    for segment in trimmed.split(',') {
        let token = segment.trim();
        if token.is_empty() {
            return Err(WsError::Validation(
                "ports specification contains an empty segment".into(),
            ));
        }

        if let Some((start_raw, end_raw)) = token.split_once('-') {
            let start = parse_single_port(start_raw.trim())?;
            let end = parse_single_port(end_raw.trim())?;
            if start > end {
                return Err(WsError::Validation(format!(
                    "invalid port range: {start}-{end}"
                )));
            }
            let span = usize::from(end - start) + 1;
            if span > MAX_SCAN_PORTS {
                return Err(WsError::Validation(format!(
                    "port count exceeds maximum of {MAX_SCAN_PORTS}"
                )));
            }
            for port in start..=end {
                if seen.insert(port) {
                    if ports.len() >= MAX_SCAN_PORTS {
                        return Err(WsError::Validation(format!(
                            "port count exceeds maximum of {MAX_SCAN_PORTS}"
                        )));
                    }
                    ports.push(port);
                }
            }
        } else {
            let port = parse_single_port(token)?;
            if seen.insert(port) {
                if ports.len() >= MAX_SCAN_PORTS {
                    return Err(WsError::Validation(format!(
                        "port count exceeds maximum of {MAX_SCAN_PORTS}"
                    )));
                }
                ports.push(port);
            }
        }
    }

    if ports.is_empty() {
        return Err(WsError::Validation(
            "ports specification must contain at least 1 port".into(),
        ));
    }
    Ok(ports)
}

fn param_host(params: &Value) -> Result<String> {
    let host = param_str(params, "host")?;
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return Err(WsError::Validation(
            "parameter 'host' cannot be empty".into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn param_port(params: &Value, key: &str) -> Result<u16> {
    let n = params
        .get(key)
        .and_then(|v| v.as_u64())
        .ok_or_else(|| WsError::Validation(format!("missing integer parameter: {key}")))?;
    if n == 0 || n > u64::from(u16::MAX) {
        return Err(WsError::Validation(format!(
            "parameter '{key}' must be between 1 and 65535"
        )));
    }
    Ok(n as u16)
}

fn param_timeout_ms(params: &Value, default_ms: u64) -> Result<u64> {
    match params.get("timeout_ms") {
        None | Some(Value::Null) => Ok(default_ms),
        Some(v) => match v.as_u64() {
            Some(ms) if ms > 0 => Ok(ms),
            _ => Err(WsError::Validation(
                "parameter 'timeout_ms' must be a positive integer".into(),
            )),
        },
    }
}

fn truncate_error(msg: &str) -> String {
    let trimmed = msg.trim();
    if trimmed.chars().count() <= MAX_ERROR_LEN {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(MAX_ERROR_LEN).collect();
        out.push_str("...");
        out
    }
}

fn extract_error_summary(value: &Value) -> String {
    match value.get("error") {
        Some(Value::String(s)) if !s.trim().is_empty() => truncate_error(s),
        Some(Value::Object(map)) => {
            let code = map.get("code").and_then(|v| match v {
                Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            });
            let message = map
                .get("message")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let combined = match (code, message) {
                (Some(c), Some(m)) => format!("{c}: {m}"),
                (Some(c), None) => c,
                (None, Some(m)) => m.to_string(),
                (None, None) => Value::Object(map.clone()).to_string(),
            };
            truncate_error(&combined)
        }
        Some(other) if !other.is_null() => truncate_error(&other.to_string()),
        _ => "tcp_proxy connect failed".to_string(),
    }
}

struct TcpProbeOutcome {
    ok: bool,
    channel_id: Option<String>,
    error: Option<String>,
}

async fn probe_tcp_port(
    ctx: &PluginCtx,
    host: &str,
    port: u16,
    timeout_ms: u64,
) -> TcpProbeOutcome {
    let connect_params = json!({
        "method": "connect",
        "args": {
            "host": host,
            "port": port,
            "timeout": timeout_ms,
            "tls": false
        }
    })
    .to_string();

    let exec_res = ctx
        .exec(Operation::ModuleInvoke {
            module: "tcp_proxy".into(),
            params_json: connect_params,
        })
        .await;

    let raw_json = match exec_res {
        Ok(OperationResult::Json { json }) => json,
        Ok(other) => {
            return TcpProbeOutcome {
                ok: false,
                channel_id: None,
                error: Some(truncate_error(&format!(
                    "unexpected tcp_proxy result: {other:?}"
                ))),
            };
        }
        Err(err) => {
            return TcpProbeOutcome {
                ok: false,
                channel_id: None,
                error: Some(truncate_error(&err.to_string())),
            };
        }
    };

    let value: Value = match serde_json::from_str(&raw_json) {
        Ok(v) => v,
        Err(err) => {
            return TcpProbeOutcome {
                ok: false,
                channel_id: None,
                error: Some(truncate_error(&format!(
                    "invalid tcp_proxy JSON response: {err}"
                ))),
            };
        }
    };

    let explicit_fail = value.get("success").and_then(|v| v.as_bool()) == Some(false);
    let has_error = value.get("error").is_some_and(|v| !v.is_null());
    if explicit_fail || has_error {
        return TcpProbeOutcome {
            ok: false,
            channel_id: None,
            error: Some(extract_error_summary(&value)),
        };
    }

    if let Some(channel_id) = value
        .get("channelId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
    {
        let close_params = json!({
            "method": "close",
            "args": { "channelId": channel_id }
        })
        .to_string();
        let _ = ctx
            .exec(Operation::ModuleInvoke {
                module: "tcp_proxy".into(),
                params_json: close_params,
            })
            .await;

        TcpProbeOutcome {
            ok: true,
            channel_id: Some(channel_id),
            error: None,
        }
    } else {
        TcpProbeOutcome {
            ok: false,
            channel_id: None,
            error: Some("tcp_proxy connect response missing channelId".into()),
        }
    }
}

// ---------------------------------------------------------------------------
// Network plugins
// ---------------------------------------------------------------------------

pub struct NetworkPortScanPlugin;

#[async_trait]
impl Plugin for NetworkPortScanPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "network.port_scan",
            "TCP port scan",
            "network",
            "Scan target TCP ports sequentially via the tcp_proxy module",
            AccessMode::Mutating,
            schema_object(
                json!({
                    "host": { "type": "string" },
                    "ports": {
                        "type": "string",
                        "description": "Comma-separated ports and ranges (e.g. 80,443,8000-8010), 1..=200 ports"
                    },
                    "timeout_ms": {
                        "type": "integer",
                        "minimum": 1,
                        "default": DEFAULT_SCAN_TIMEOUT_MS
                    }
                }),
                &["host", "ports"],
            ),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let host = param_host(&params)?;
        let ports_spec = param_str(&params, "ports")?;
        let ports = parse_ports(&ports_spec)?;
        let timeout_ms = param_timeout_ms(&params, DEFAULT_SCAN_TIMEOUT_MS)?;

        // Node.js payloads implement a native concurrent `portscan` module instead of
        // the JVM/C# `tcp_proxy` module used by other runtimes.
        if ctx.session.client.profile.runtime == RuntimeKind::NodeJs {
            let params_json = json!({
                "method": "scan",
                "args": {
                    "host": host,
                    "ports": ports_spec,
                    "timeoutMs": timeout_ms,
                }
            })
            .to_string();
            let res = ctx
                .exec(Operation::ModuleInvoke {
                    module: "portscan".into(),
                    params_json,
                })
                .await?;
            let data = match res {
                OperationResult::Json { json } => serde_json::from_str::<Value>(&json)?,
                other => {
                    return Err(WsError::Session(format!(
                        "unexpected portscan result: {other:?}"
                    )))
                }
            };
            if data.get("success").and_then(Value::as_bool) == Some(false) {
                return Ok(PluginOutput::Json(data));
            }
            let raw_rows = data
                .get("results")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut open_ports: Vec<u16> = Vec::new();
            let mut open_rows: Vec<Value> = Vec::new();
            for row in raw_rows {
                if let Some(port) = row.get("port").and_then(Value::as_u64) {
                    let port = port as u16;
                    if !open_ports.contains(&port) {
                        open_ports.push(port);
                        let mut normalized = row;
                        normalized["open"] = Value::Bool(true);
                        open_rows.push(normalized);
                    }
                }
            }
            let mut closed_ports = Vec::new();
            let mut results: Vec<Value> = Vec::new();
            for port in &ports {
                if open_ports.contains(port) {
                    if let Some(row) = open_rows
                        .iter()
                        .find(|r| r.get("port").and_then(Value::as_u64) == Some(u64::from(*port)))
                    {
                        results.push(row.clone());
                    }
                } else {
                    closed_ports.push(*port);
                    results.push(json!({ "port": port, "open": false }));
                }
            }
            task.progress(1, Some(1), "done");
            return Ok(PluginOutput::Json(json!({
                "host": host,
                "open": open_ports,
                "closed": closed_ports,
                "results": results,
            })));
        }

        let total = ports.len() as u64;
        let mut open = Vec::new();
        let mut closed = Vec::new();
        let mut results = Vec::with_capacity(ports.len());
        let mut cancelled = false;

        for (idx, port) in ports.into_iter().enumerate() {
            if task.cancelled() {
                cancelled = true;
                break;
            }

            let outcome = probe_tcp_port(ctx, &host, port, timeout_ms).await;
            if outcome.ok {
                open.push(port);
                results.push(json!({
                    "port": port,
                    "open": true
                }));
            } else {
                closed.push(port);
                let mut entry = json!({
                    "port": port,
                    "open": false
                });
                if let Some(error) = outcome.error {
                    entry["error"] = Value::String(error);
                }
                results.push(entry);
            }

            task.progress((idx + 1) as u64, Some(total), "scanning");
        }

        let mut out = json!({
            "host": host,
            "open": open,
            "closed": closed,
            "results": results
        });
        if cancelled {
            out["cancelled"] = Value::Bool(true);
        }
        Ok(PluginOutput::Json(out))
    }
}

pub struct NetworkTcpProbePlugin;

#[async_trait]
impl Plugin for NetworkTcpProbePlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "network.tcp_probe",
            "TCP port probe",
            "network",
            "Probe connectivity to a single host:port via the tcp_proxy module",
            AccessMode::ReadOnly,
            schema_object(
                json!({
                    "host": { "type": "string" },
                    "port": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 65535
                    },
                    "timeout_ms": {
                        "type": "integer",
                        "minimum": 1,
                        "default": DEFAULT_PROBE_TIMEOUT_MS
                    }
                }),
                &["host", "port"],
            ),
        )
    }

    async fn execute(
        &self,
        ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let host = param_host(&params)?;
        let port = param_port(&params, "port")?;
        let timeout_ms = param_timeout_ms(&params, DEFAULT_PROBE_TIMEOUT_MS)?;

        if ctx.session.client.profile.runtime == RuntimeKind::NodeJs {
            let params_json = json!({
                "method": "scan",
                "args": {
                    "host": host,
                    "ports": format!("{port}"),
                    "timeoutMs": timeout_ms,
                    "threads": 1,
                }
            })
            .to_string();
            let res = ctx
                .exec(Operation::ModuleInvoke {
                    module: "portscan".into(),
                    params_json,
                })
                .await?;
            let data = match res {
                OperationResult::Json { json } => serde_json::from_str::<Value>(&json)?,
                other => {
                    return Err(WsError::Session(format!(
                        "unexpected tcp probe result: {other:?}"
                    )))
                }
            };
            let ok = data.get("success").and_then(Value::as_bool) != Some(false)
                && data
                    .get("results")
                    .and_then(Value::as_array)
                    .is_some_and(|rows| !rows.is_empty());
            let mut out = json!({ "ok": ok, "host": host, "port": port });
            if ok {
                if let Some(first) = data
                    .get("results")
                    .and_then(Value::as_array)
                    .and_then(|rows| rows.first())
                {
                    if let Some(latency) = first.get("latencyMs") {
                        out["latencyMs"] = latency.clone();
                    }
                }
            } else if let Some(err) = data
                .get("error")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                out["error"] = Value::String(err.to_string());
            } else {
                out["error"] = Value::String("connection refused or timed out".to_string());
            }
            return Ok(PluginOutput::Json(out));
        }

        let outcome = probe_tcp_port(ctx, &host, port, timeout_ms).await;
        let mut out = json!({ "ok": outcome.ok });
        if let Some(channel_id) = outcome.channel_id {
            out["channelId"] = Value::String(channel_id);
        }
        if let Some(error) = outcome.error {
            out["error"] = Value::String(error);
        }
        Ok(PluginOutput::Json(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ports_accepts_single_list_ranges_and_dedups() {
        assert_eq!(parse_ports("80").unwrap(), vec![80]);
        assert_eq!(
            parse_ports("80,443,8000-8002").unwrap(),
            vec![80, 443, 8000, 8001, 8002]
        );
        assert_eq!(
            parse_ports(" 22 , 80 - 82 , 22 , 81 ").unwrap(),
            vec![22, 80, 81, 82]
        );
        assert_eq!(parse_ports("65535").unwrap(), vec![65535]);
        let boundary = parse_ports("1-200").unwrap();
        assert_eq!(boundary.len(), 200);
        assert_eq!(boundary[0], 1);
        assert_eq!(boundary[199], 200);
    }

    #[test]
    fn parse_ports_rejects_over_limit_with_validation_error() {
        for spec in ["1-201", "1-65535", "1-100,200-300"] {
            let err = parse_ports(spec).unwrap_err();
            assert!(
                matches!(err, WsError::Validation(_)),
                "expected Validation for {spec}, got {err:?}"
            );
        }
    }

    #[test]
    fn parse_ports_rejects_invalid_inputs() {
        for spec in [
            "",
            "   ",
            ",",
            "80,,443",
            "80,",
            "0",
            "65536",
            "8010-8000",
            "80-90-100",
            "-80",
            "80-",
            "+80",
            "abc",
            "80,xyz",
            "0-10",
        ] {
            let err = parse_ports(spec).unwrap_err();
            assert!(
                matches!(err, WsError::Validation(_)),
                "expected Validation for '{spec}', got {err:?}"
            );
        }
    }
}
