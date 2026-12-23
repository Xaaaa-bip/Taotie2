//! ws-traffic: traffic encoding layer (`TrafficCodec` trait + composable chain primitives),
//! built-in chain presets, and C2 profile envelopes.

pub mod c2profile;
pub mod chain;
pub mod chain_codec;
pub mod context;
pub mod registry;

pub mod traffic {
    pub use crate::chain::{pngpixels_decode, pngpixels_encode, xor_cycle};
    pub use crate::chain_codec::ChainCodec;
    pub use crate::context::{CodecContext, TrafficCodec};
    pub use crate::registry::{
        codec_chain_spec, codec_names, find_codec, java_chain_preset_names, normalize_codec_name,
    };
}

pub use c2profile::{
    C2Profile, C2ProfileContext, C2RequestParts, ProfileCodec, RequestCarrier, RequestCarrierKind,
    ResolvedChainKeys, ResponseChannelKind,
};
pub use chain::{
    apply_decode, apply_encode, format_chain, java_url_decode_bytes, java_url_encode_bytes,
    normalize_aes128_key, normalize_aes256_iv, normalize_aes256_key, normalize_xor_key,
    parse_chain, pngpixels_decode, pngpixels_encode, rc4_apply, xor_cycle, ChainKeys, ChainStep,
};
pub use chain_codec::ChainCodec;
pub use context::{CodecContext, TrafficCodec};
pub use registry::{
    codec_chain_spec, codec_names, find_codec, java_chain_preset_names, normalize_codec_name,
};
