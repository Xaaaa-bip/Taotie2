//! Session factory: wires a `ShellProfile` (and optional C2 profile) to the codec,
//! channel and runtime driver selected via `ws_runtime::registry`.

use std::sync::Arc;

use ws_core::model::{RuntimeKind, ShellProfile};
use ws_core::{Result, WsError};
use ws_runtime::registry;
use ws_runtime::RuntimeDriver;
use ws_traffic::{find_codec, C2Profile, ChainCodec, ProfileCodec, TrafficCodec};
use ws_transport::{HttpClientConfig, PlainHttpChannel, ProfileChannel, RequestChannel};

use crate::session::ShellSession;

/// Default runtime driver for a runtime kind (delegates to `ws_runtime::registry`).
pub fn driver_for_runtime(runtime: RuntimeKind) -> Arc<dyn RuntimeDriver> {
    registry::driver_for_runtime(runtime)
}

/// Build a session from a profile. When `c2_profile` is supplied the request chain,
/// HTTP envelope and response extraction all follow the C2 profile.
pub fn build_session(
    profile: ShellProfile,
    c2_profile: Option<Arc<C2Profile>>,
) -> Result<ShellSession> {
    profile.validate()?;
    if ws_core::model::is_sqlserver_database_url(&profile.url) {
        let driver: Arc<dyn RuntimeDriver> = Arc::new(ws_runtime::DotnetWsDriver::new());
        let codec: Arc<dyn TrafficCodec> = Arc::new(ChainCodec::from_spec("dbraw", "raw")?);
        let channel =
            Arc::new(ws_runtime::SqlServerDbChannel::new(&profile)?) as Arc<dyn RequestChannel>;
        let mut profile = profile;
        profile.req_left.clear();
        profile.req_right.clear();
        return Ok(ShellSession::new(profile, codec, channel, driver));
    }
    if ws_core::model::is_oracle_database_url(&profile.url) {
        #[cfg(target_pointer_width = "64")]
        {
            let driver: Arc<dyn RuntimeDriver> = Arc::new(ws_runtime::WsDriver::new());
            let codec: Arc<dyn TrafficCodec> = Arc::new(ChainCodec::from_spec("dbraw", "raw")?);
            let channel =
                Arc::new(ws_runtime::OracleDbChannel::new(&profile)?) as Arc<dyn RequestChannel>;
            let mut profile = profile;
            profile.req_left.clear();
            profile.req_right.clear();
            return Ok(ShellSession::new(profile, codec, channel, driver));
        }
        #[cfg(not(target_pointer_width = "64"))]
        {
            return Err(WsError::Validation(
                "Oracle database shell requires a 64-bit build".into(),
            ));
        }
    }
    let driver = registry::driver_for_profile(&profile);
    if let Some(c2) = c2_profile {
        let codec: Arc<dyn TrafficCodec> = Arc::new(ProfileCodec::new(c2.clone()));
        let cfg = HttpClientConfig::from_profile(&profile);
        let headers = profile.default_request_headers();
        let channel = Arc::new(ProfileChannel::new_with_bind_key(
            c2,
            profile.url.clone(),
            cfg,
            headers,
            &profile.auth.password,
        )?) as Arc<dyn RequestChannel>;
        let mut profile = profile;
        profile.req_left.clear();
        profile.req_right.clear();
        Ok(ShellSession::new(profile, codec, channel, driver))
    } else {
        let codec = find_codec(&profile.cryption)
            .ok_or_else(|| WsError::Codec(format!("unknown codec: {}", profile.cryption)))?;
        let cfg = HttpClientConfig::from_profile(&profile);
        let channel = Arc::new(PlainHttpChannel::new(cfg)?) as Arc<dyn RequestChannel>;
        Ok(ShellSession::new(profile, codec, channel, driver))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_codec_is_rejected() {
        let p = ShellProfile {
            id: "s1".into(),
            url: "https://example.test/x".into(),
            cryption: "no-such-codec".into(),
            ..Default::default()
        };
        let err = match build_session(p, None) {
            Err(e) => e,
            Ok(_) => panic!("expected codec error"),
        };
        assert!(matches!(err, WsError::Codec(_)));
    }

    #[test]
    fn driver_available_for_every_runtime() {
        for rt in [
            RuntimeKind::Java,
            RuntimeKind::NetFramework,
            RuntimeKind::NetCore,
            RuntimeKind::NodeJs,
            RuntimeKind::Php,
            RuntimeKind::Asp,
            RuntimeKind::Aspx,
        ] {
            let _ = driver_for_runtime(rt);
        }
    }
}
