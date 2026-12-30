use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use ws_core::encoding::{b64_decode, b64_encode};
use ws_core::{Result, WsError};
use ws_traffic::{find_codec, CodecContext, TrafficCodec};

use crate::registry::{schema_object, AccessMode, Plugin, PluginCtx, PluginMeta, PluginOutput};
use crate::task::TaskHandle;

use super::{meta, param_str};

// ---------------------------------------------------------------------------
// Utility: codec encode/decode
// ---------------------------------------------------------------------------

pub struct CodecToolPlugin;

#[async_trait]
impl Plugin for CodecToolPlugin {
    fn meta(&self) -> PluginMeta {
        meta(
            "util.codec",
            "Codec tool",
            "utility",
            "Encode/decode data locally using any registered traffic codec",
            AccessMode::ReadOnly,
            schema_object(
                json!({
                    "codec": { "type": "string" },
                    "mode": { "type": "string", "enum": ["encode", "decode"] },
                    "key": { "type": "string" },
                    "bind_key": { "type": "string" },
                    "data_b64": { "type": "string" }
                }),
                &["codec", "mode", "data_b64"],
            ),
        )
    }

    async fn execute(
        &self,
        _ctx: &PluginCtx,
        params: Value,
        _task: &TaskHandle,
    ) -> Result<PluginOutput> {
        let codec_name = param_str(&params, "codec")?;
        let mode = param_str(&params, "mode")?;
        let data_b64 = param_str(&params, "data_b64")?;
        let data = b64_decode(&data_b64)?;
        let codec: Arc<dyn TrafficCodec> = find_codec(&codec_name)
            .ok_or_else(|| WsError::Codec(format!("unknown codec: {codec_name}")))?;
        let ctx = CodecContext::new(
            params
                .get("key")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .as_bytes()
                .to_vec(),
            params
                .get("bind_key")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        );
        let out = match mode.as_str() {
            "encode" => codec.encode(&ctx, &data)?,
            "decode" => codec.decode(&ctx, &data)?,
            other => return Err(WsError::Validation(format!("invalid mode: {other}"))),
        };
        Ok(PluginOutput::Json(json!({
            "codec": codec.id(),
            "mode": mode,
            "out_b64": b64_encode(&out),
            "out_len": out.len(),
        })))
    }
}
