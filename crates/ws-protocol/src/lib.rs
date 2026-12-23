//! ws-protocol: wire-level protocol codecs decoupled from transport,
//! including generic JSON operation framing (`json_wire`).

pub mod json_wire;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("json wire error: {0}")]
    JsonWire(String),
    #[error("empty response")]
    EmptyResponse,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("base64 error: {0}")]
    Base64(#[from] base64::DecodeError),
}

pub type Result<T> = std::result::Result<T, ProtocolError>;

impl From<ProtocolError> for ws_core::WsError {
    fn from(err: ProtocolError) -> Self {
        match err {
            ProtocolError::Io(e) => ws_core::WsError::Io(e),
            ProtocolError::Json(e) => ws_core::WsError::Json(e),
            other => ws_core::WsError::Codec(other.to_string()),
        }
    }
}
