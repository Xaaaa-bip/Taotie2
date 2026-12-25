use ws_core::{Result, WsError};

/// Context passed to a codec: traffic crypto key + bind/parameter key.
#[derive(Debug, Clone)]
pub struct CodecContext {
    /// Key bytes used by XOR and key derivation.
    pub key: Vec<u8>,
    /// Bind key / parameter name.
    pub bind_key: String,
}

impl CodecContext {
    pub fn new(key: impl Into<Vec<u8>>, bind_key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            bind_key: bind_key.into(),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn require_key(&self, codec: &str) -> Result<&[u8]> {
        if self.key.is_empty() {
            return Err(WsError::Codec(format!("{codec} key is empty")));
        }
        Ok(&self.key)
    }

    #[allow(dead_code)]
    pub(crate) fn require_bind_key(&self, codec: &str) -> Result<&str> {
        if self.bind_key.is_empty() {
            return Err(WsError::Codec(format!("{codec} bind key is empty")));
        }
        Ok(&self.bind_key)
    }
}

pub trait TrafficCodec: Send + Sync {
    fn id(&self) -> &'static str;
    fn encode(&self, ctx: &CodecContext, data: &[u8]) -> Result<Vec<u8>>;
    fn decode(&self, ctx: &CodecContext, data: &[u8]) -> Result<Vec<u8>>;
    /// Resolved bind key used by payloads generated for this codec/profile.
    fn effective_bind_key(&self, ctx: &CodecContext) -> String {
        ctx.bind_key.clone()
    }
}
