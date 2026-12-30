//! `ChainCodec`: adapts a named sequence of `ChainStep` primitives to `TrafficCodec`.

use ws_core::blockcipher::md5_hex;
use ws_core::Result;

use crate::chain::{
    apply_decode, apply_encode, normalize_xor_key, parse_chain, ChainKeys, ChainStep,
};
use crate::context::{CodecContext, TrafficCodec};

/// A `TrafficCodec` implemented purely as a composable chain of [`ChainStep`] primitives.
#[derive(Debug, Clone)]
pub struct ChainCodec {
    id: &'static str,
    steps: Vec<ChainStep>,
}

impl ChainCodec {
    pub fn new(id: &'static str, steps: Vec<ChainStep>) -> Self {
        Self { id, steps }
    }

    pub fn from_spec(id: &'static str, spec: &str) -> Result<Self> {
        Ok(Self {
            id,
            steps: parse_chain(spec)?,
        })
    }

    pub fn steps(&self) -> &[ChainStep] {
        &self.steps
    }

    fn keys_from_context(&self, ctx: &CodecContext) -> ChainKeys {
        let needs_aes128 = self.steps.contains(&ChainStep::Aes128);
        let needs_aes256 = self.steps.contains(&ChainStep::Aes256);
        let (aes128_key, aes256_key, aes256_iv) =
            if (needs_aes128 || needs_aes256) && !ctx.key.is_empty() {
                let digest = md5_hex(&ctx.key);
                let k128 = if needs_aes128 {
                    digest.as_bytes()[..16].to_vec()
                } else {
                    Vec::new()
                };
                let (k256, iv256) = if needs_aes256 {
                    (
                        digest.as_bytes()[..16].to_vec(),
                        digest.as_bytes()[16..32].to_vec(),
                    )
                } else {
                    (Vec::new(), Vec::new())
                };
                (k128, k256, iv256)
            } else {
                (Vec::new(), Vec::new(), Vec::new())
            };
        ChainKeys {
            xor_key: normalize_xor_key(&ctx.key),
            rc4_key: ctx.key.clone(),
            aes128_key,
            aes256_key,
            aes256_iv,
            bind_key: ctx.bind_key.clone(),
        }
    }
}

impl TrafficCodec for ChainCodec {
    fn id(&self) -> &'static str {
        self.id
    }

    fn encode(&self, ctx: &CodecContext, data: &[u8]) -> Result<Vec<u8>> {
        let keys = self.keys_from_context(ctx);
        apply_encode(&self.steps, &keys, data)
    }

    fn decode(&self, ctx: &CodecContext, data: &[u8]) -> Result<Vec<u8>> {
        let keys = self.keys_from_context(ctx);
        apply_decode(&self.steps, &keys, data)
    }
}
