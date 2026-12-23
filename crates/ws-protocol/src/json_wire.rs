//! Generic JSON wire protocol codec used by `ws-runtime::JsonDriver`.
//!
//! Wire format matches `serde_json` serialization of `ws_runtime::Operation` and
//! `ws_runtime::OperationResult` (externally tagged `snake_case` JSON):
//! - Unit operation/result (no payload): JSON string, e.g. `"test"`, `"info"`, `"netstat"`, `"ok"`.
//! - Parameterized operation/result: single-key JSON object, e.g.
//!   `{"cmd":{"command":"id"}}`, `{"file_write":{"path":"/tmp/a","data_b64":"..."}}`,
//!   `{"basic":{"os":"linux","user":"www-data","arch":"x86_64","hostname":"host"}}`,
//!   `{"files":[...]}`.
//!
//! Provides both strongly-typed serde helpers (`encode_request` / `decode_request` /
//! `encode_response` / `decode_response`) for drivers and untyped externally-tagged
//! frame helpers (`JsonFrame`, `encode_frame` / `decode_frame`) for transport-only callers.

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::{ProtocolError, Result};

/// Untyped representation of an externally-tagged `JsonDriver` wire frame.
///
/// - Unit variant (`"test"`, `"ok"`): `params` is `None`.
/// - Tagged payload (`{"cmd":{"command":"id"}}`, `{"files":[...]}`): `params` is `Some(value)`.
#[derive(Debug, Clone, PartialEq)]
pub struct JsonFrame {
    pub op: String,
    pub params: Option<Value>,
}

impl JsonFrame {
    pub fn unit(op: impl Into<String>) -> Self {
        Self {
            op: op.into(),
            params: None,
        }
    }

    pub fn with_params(op: impl Into<String>, params: Value) -> Self {
        Self {
            op: op.into(),
            params: Some(params),
        }
    }
}

/// Encode a typed JSON wire request (e.g. `ws_runtime::Operation`) into UTF-8 JSON bytes.
pub fn encode_request<T: Serialize>(op: &T) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(op)?)
}

/// Decode a typed JSON wire request (e.g. `ws_runtime::Operation`) from JSON bytes.
pub fn decode_request<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    if data.iter().all(|b| b.is_ascii_whitespace()) {
        return Err(ProtocolError::JsonWire("empty request frame".into()));
    }
    Ok(serde_json::from_slice(data)?)
}

/// Encode a typed JSON wire response (e.g. `ws_runtime::OperationResult`) into UTF-8 JSON bytes.
pub fn encode_response<T: Serialize>(result: &T) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(result)?)
}

/// Decode a typed JSON wire response (e.g. `ws_runtime::OperationResult`) from JSON bytes.
///
/// Empty or whitespace-only payloads return `ProtocolError::EmptyResponse`.
pub fn decode_response<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    if data.iter().all(|b| b.is_ascii_whitespace()) {
        return Err(ProtocolError::EmptyResponse);
    }
    Ok(serde_json::from_slice(data)?)
}

/// Encode an untyped operation/result tag and optional JSON payload into the exact
/// externally-tagged `JsonDriver` wire format:
/// - `params = None` -> `"<op>"`
/// - `params = Some(v)` -> `{"<op>": <v>}`
pub fn encode_frame(op: &str, params: Option<&Value>) -> Result<Vec<u8>> {
    if op.is_empty() {
        return Err(ProtocolError::JsonWire(
            "frame tag must not be empty".into(),
        ));
    }
    let value = match params {
        None => Value::String(op.to_owned()),
        Some(payload) => {
            let mut map = Map::with_capacity(1);
            map.insert(op.to_owned(), payload.clone());
            Value::Object(map)
        }
    };
    Ok(serde_json::to_vec(&value)?)
}

/// Decode an externally-tagged `JsonDriver` wire frame into a [`JsonFrame`].
///
/// Accepts either a non-empty JSON string (`"test"`, `"ok"`) or a single-key JSON object
/// (`{"cmd":{"command":"id"}}`). Empty/whitespace input returns `ProtocolError::EmptyResponse`.
pub fn decode_frame(data: &[u8]) -> Result<JsonFrame> {
    if data.iter().all(|b| b.is_ascii_whitespace()) {
        return Err(ProtocolError::EmptyResponse);
    }
    let value: Value = serde_json::from_slice(data)?;
    match value {
        Value::String(tag) if !tag.is_empty() => Ok(JsonFrame {
            op: tag,
            params: None,
        }),
        Value::Object(map) if map.len() == 1 => {
            let (tag, payload) = map.into_iter().next().expect("map len == 1");
            if tag.is_empty() {
                return Err(ProtocolError::JsonWire(
                    "frame tag must not be empty".into(),
                ));
            }
            Ok(JsonFrame {
                op: tag,
                params: Some(payload),
            })
        }
        other => Err(ProtocolError::JsonWire(format!(
            "expected non-empty JSON string or single-key object frame, got {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    use super::*;

    /// Wire-compatible mirror of `ws_runtime::Operation` for protocol-layer verification.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum WireOp {
        Test,
        Info,
        Cmd { command: String },
        Netstat,
        FileList { path: String },
        FileRead { path: String },
        FileWrite { path: String, data_b64: String },
        FileMkdir { path: String },
        FileDelete { path: String },
        ModuleInvoke { module: String, params_json: String },
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct WireBasicInfo {
        os: String,
        user: String,
        arch: String,
        hostname: String,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct WireFileEntry {
        name: String,
        path: String,
        is_dir: bool,
        size: u64,
    }

    /// Wire-compatible mirror of `ws_runtime::OperationResult`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum WireResult {
        Basic(WireBasicInfo),
        Cmd { exit_code: i32, stdout: String },
        Files(Vec<WireFileEntry>),
        FileData { data_b64: String },
        Text { text: String },
        Json { json: String },
        Ok,
    }

    #[test]
    fn roundtrip_typed_requests_and_wire_bytes() {
        let test_bytes = encode_request(&WireOp::Test).unwrap();
        assert_eq!(test_bytes, br#""test""#);
        assert_eq!(decode_request::<WireOp>(&test_bytes).unwrap(), WireOp::Test);

        let cmd = WireOp::Cmd {
            command: "whoami".into(),
        };
        let cmd_bytes = encode_request(&cmd).unwrap();
        assert_eq!(cmd_bytes, br#"{"cmd":{"command":"whoami"}}"#);
        assert_eq!(decode_request::<WireOp>(&cmd_bytes).unwrap(), cmd);

        let ops = vec![
            WireOp::Info,
            WireOp::Netstat,
            WireOp::FileList {
                path: "/tmp".into(),
            },
            WireOp::FileRead {
                path: "/etc/hosts".into(),
            },
            WireOp::FileWrite {
                path: "/tmp/a.bin".into(),
                data_b64: "AQID".into(),
            },
            WireOp::FileMkdir {
                path: "/tmp/sub".into(),
            },
            WireOp::FileDelete {
                path: "/tmp/a.bin".into(),
            },
            WireOp::ModuleInvoke {
                module: "db".into(),
                params_json: r#"{"sql":"SELECT 1"}"#.into(),
            },
        ];
        for op in ops {
            let bytes = encode_request(&op).unwrap();
            let decoded: WireOp = decode_request(&bytes).unwrap();
            assert_eq!(decoded, op);
        }
    }

    #[test]
    fn roundtrip_typed_responses_and_wire_bytes() {
        let ok_bytes = encode_response(&WireResult::Ok).unwrap();
        assert_eq!(ok_bytes, br#""ok""#);
        assert_eq!(
            decode_response::<WireResult>(&ok_bytes).unwrap(),
            WireResult::Ok
        );

        let results = vec![
            WireResult::Basic(WireBasicInfo {
                os: "linux".into(),
                user: "www-data".into(),
                arch: "x86_64".into(),
                hostname: "mock-host".into(),
            }),
            WireResult::Cmd {
                exit_code: 0,
                stdout: "uid=33(www-data)\n".into(),
            },
            WireResult::Files(vec![WireFileEntry {
                name: "a.txt".into(),
                path: "/tmp/a.txt".into(),
                is_dir: false,
                size: 12,
            }]),
            WireResult::FileData {
                data_b64: "aGVsbG8=".into(),
            },
            WireResult::Text {
                text: "LISTEN 0.0.0.0:80".into(),
            },
            WireResult::Json {
                json: r#"{"ok":true}"#.into(),
            },
        ];
        for res in results {
            let bytes = encode_response(&res).unwrap();
            let decoded: WireResult = decode_response(&bytes).unwrap();
            assert_eq!(decoded, res);
        }
    }

    #[test]
    fn untyped_frame_is_byte_compatible_with_typed_codec() {
        // Unit request: "test"
        let frame_bytes = encode_frame("test", None).unwrap();
        assert_eq!(frame_bytes, encode_request(&WireOp::Test).unwrap());
        assert_eq!(decode_frame(&frame_bytes).unwrap(), JsonFrame::unit("test"));
        assert_eq!(
            decode_request::<WireOp>(&frame_bytes).unwrap(),
            WireOp::Test
        );

        // Parameterized request: {"cmd":{"command":"id"}}
        let params = json!({ "command": "id" });
        let cmd_frame = encode_frame("cmd", Some(&params)).unwrap();
        let typed_cmd = encode_request(&WireOp::Cmd {
            command: "id".into(),
        })
        .unwrap();
        assert_eq!(cmd_frame, typed_cmd);
        assert_eq!(
            decode_frame(&cmd_frame).unwrap(),
            JsonFrame::with_params("cmd", params)
        );
        assert_eq!(
            decode_request::<WireOp>(&cmd_frame).unwrap(),
            WireOp::Cmd {
                command: "id".into()
            }
        );

        // Multi-field request encoded via encode_frame decodes cleanly as WireOp
        let write_frame = encode_frame(
            "file_write",
            Some(&json!({ "path": "/tmp/x", "data_b64": "YWJj" })),
        )
        .unwrap();
        assert_eq!(
            decode_request::<WireOp>(&write_frame).unwrap(),
            WireOp::FileWrite {
                path: "/tmp/x".into(),
                data_b64: "YWJj".into(),
            }
        );

        // Response encoded via encode_response decodes cleanly via decode_frame
        let resp_bytes = encode_response(&WireResult::Files(vec![WireFileEntry {
            name: "etc".into(),
            path: "/etc".into(),
            is_dir: true,
            size: 4096,
        }]))
        .unwrap();
        let decoded = decode_frame(&resp_bytes).unwrap();
        assert_eq!(decoded.op, "files");
        assert_eq!(
            decoded.params,
            Some(json!([{ "name": "etc", "path": "/etc", "is_dir": true, "size": 4096 }]))
        );
    }

    #[test]
    fn error_cases_empty_and_malformed_frames() {
        assert!(matches!(
            decode_response::<WireResult>(b""),
            Err(ProtocolError::EmptyResponse)
        ));
        assert!(matches!(
            decode_response::<WireResult>(b"  \r\n\t "),
            Err(ProtocolError::EmptyResponse)
        ));
        assert!(matches!(
            decode_frame(b""),
            Err(ProtocolError::EmptyResponse)
        ));
        assert!(matches!(
            decode_request::<WireOp>(b"   "),
            Err(ProtocolError::JsonWire(_))
        ));
        assert!(matches!(
            decode_response::<WireResult>(b"{not valid json"),
            Err(ProtocolError::Json(_))
        ));
        assert!(matches!(
            encode_frame("", None),
            Err(ProtocolError::JsonWire(_))
        ));

        for bad in [
            br#""""#.as_slice(),
            br#"{"":1}"#.as_slice(),
            br#"{}"#.as_slice(),
            br#"{"a":1,"b":2}"#.as_slice(),
            br#"[1,2]"#.as_slice(),
            br#"42"#.as_slice(),
        ] {
            assert!(
                matches!(decode_frame(bad), Err(ProtocolError::JsonWire(_))),
                "input={:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }
}
