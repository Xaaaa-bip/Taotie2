use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use ws_core::model::ShellProfile;
use ws_core::Result;
use ws_traffic::{CodecContext, TrafficCodec};
use ws_transport::{assemble_body, RawRequest, RequestChannel};

use crate::operation::{Operation, OperationResult};

/// One encoded round-trip against a target endpoint:
/// `encode -> req_left || encoded || req_right -> channel.send -> decode`.
pub struct ShellClient {
    pub profile: ShellProfile,
    pub codec: Arc<dyn TrafficCodec>,
    pub channel: Arc<dyn RequestChannel>,
    pub codec_ctx: CodecContext,
    pub headers: Vec<(String, String)>,
}

impl ShellClient {
    pub fn new(
        profile: ShellProfile,
        codec: Arc<dyn TrafficCodec>,
        channel: Arc<dyn RequestChannel>,
    ) -> Self {
        let codec_ctx = CodecContext::new(
            profile.auth.secret_key.as_bytes().to_vec(),
            profile.auth.password.clone(),
        );
        let headers = profile.default_request_headers();
        Self {
            profile,
            codec,
            channel,
            codec_ctx,
            headers,
        }
    }

    /// One logical request with Godzilla-style load-balancer retry: retries on transport /
    /// decode errors up to `channel.max_attempts()` total attempts.
    pub async fn roundtrip(&self, payload: &[u8]) -> Result<Vec<u8>> {
        // Shell-level override (new/edit connection dialog) wins when > 0; 0 follows the
        // selected C2 profile's coreConfig (channel.max_attempts).
        let attempts = if self.profile.err_retry_num > 0 {
            self.profile.err_retry_num.min(3000)
        } else {
            self.channel.max_attempts()
        };
        self.roundtrip_with_attempts(payload, attempts).await
    }

    /// Single-attempt variant (used for non-idempotent commands like command execution).
    pub async fn roundtrip_once(&self, payload: &[u8]) -> Result<Vec<u8>> {
        self.roundtrip_with_attempts(payload, 1).await
    }

    async fn roundtrip_with_attempts(&self, payload: &[u8], attempts: u32) -> Result<Vec<u8>> {
        let attempts = attempts.max(1);
        let mut last_err = None;
        for attempt in 0..attempts {
            match self.roundtrip_attempt(payload).await {
                Ok(response) => return Ok(response),
                Err(err) => {
                    last_err = Some(err);
                    if attempt + 1 < attempts {
                        continue;
                    }
                }
            }
        }
        Err(last_err.unwrap_or_else(|| ws_core::WsError::Transport("request failed".to_string())))
    }

    async fn roundtrip_attempt(&self, payload: &[u8]) -> Result<Vec<u8>> {
        let encoded = self.codec.encode(&self.codec_ctx, payload)?;
        let body = assemble_body(&self.profile.req_left, &encoded, &self.profile.req_right);
        let request = RawRequest {
            url: self.profile.url.clone(),
            method: "POST".to_string(),
            headers: self.headers.clone(),
            body,
            timeout: Some(Duration::from_millis(self.profile.timeouts.read_ms.max(1))),
        };
        let response = self.channel.send(request).await?;
        if response.body.is_empty() {
            // Empty channel payload (e.g. on-demand loader bootstrap request);
            // skip codec decoding so strict chains (json/aes/...) don't fail.
            return Ok(Vec::new());
        }
        self.codec.decode(&self.codec_ctx, &response.body)
    }
}

/// Translates a language-neutral `Operation` into the wire protocol of a target runtime.
#[async_trait]
pub trait RuntimeDriver: Send + Sync {
    async fn execute(&self, client: &ShellClient, op: Operation) -> Result<OperationResult>;
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use ws_core::model::ShellProfile;
    use ws_traffic::{ChainCodec, ChainStep};
    use ws_transport::{RawRequest, RawResponse};

    struct FlakyChannel {
        fail_first: usize,
        max_attempts: u32,
        calls: AtomicUsize,
    }

    #[async_trait]
    impl RequestChannel for FlakyChannel {
        async fn send(&self, _request: RawRequest) -> Result<RawResponse> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            if n < self.fail_first {
                return Err(ws_core::WsError::Transport(format!("lb-node-fail-{n}")));
            }
            Ok(RawResponse {
                status: 200,
                headers: Vec::new(),
                body: b"ok".to_vec(),
                cookies: Vec::new(),
            })
        }

        fn max_attempts(&self) -> u32 {
            self.max_attempts
        }
    }

    fn client_with(channel: Arc<FlakyChannel>) -> ShellClient {
        let codec: Arc<dyn TrafficCodec> = Arc::new(ChainCodec::new("raw", vec![ChainStep::Raw]));
        ShellClient::new(ShellProfile::default(), codec, channel)
    }

    #[tokio::test]
    async fn roundtrip_retries_until_success() {
        let ch = Arc::new(FlakyChannel {
            fail_first: 2,
            max_attempts: 4,
            calls: AtomicUsize::new(0),
        });
        let client = client_with(ch.clone());
        assert_eq!(client.roundtrip(b"ping").await.unwrap(), b"ok");
        assert_eq!(ch.calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn shell_level_retry_override_wins_over_channel() {
        let ch = Arc::new(FlakyChannel {
            fail_first: 10,
            max_attempts: 5,
            calls: AtomicUsize::new(0),
        });
        let mut client = client_with(ch.clone());
        client.profile.err_retry_num = 2;
        assert!(client.roundtrip(b"ping").await.is_err());
        assert_eq!(ch.calls.load(Ordering::SeqCst), 2);

        // 0 = follow channel/profile coreConfig attempts (5 here).
        ch.calls.store(0, Ordering::SeqCst);
        client.profile.err_retry_num = 0;
        assert!(client.roundtrip(b"ping").await.is_err());
        assert_eq!(ch.calls.load(Ordering::SeqCst), 5);
    }

    #[tokio::test]
    async fn roundtrip_gives_up_after_max_attempts_and_once_does_not_retry() {
        let ch = Arc::new(FlakyChannel {
            fail_first: 10,
            max_attempts: 3,
            calls: AtomicUsize::new(0),
        });
        let client = client_with(ch.clone());
        assert!(client.roundtrip(b"ping").await.is_err());
        assert_eq!(ch.calls.load(Ordering::SeqCst), 3);

        ch.calls.store(0, Ordering::SeqCst);
        assert!(client.roundtrip_once(b"ping").await.is_err());
        assert_eq!(ch.calls.load(Ordering::SeqCst), 1);
    }
}
