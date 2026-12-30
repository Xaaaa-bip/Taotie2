//! `ProfileChannel`: sends `RawRequest.body` through a C2 profile HTTP envelope and
//! extracts the channel payload from the HTTP response.

use std::sync::Arc;

use async_trait::async_trait;
use ws_core::Result;
use ws_traffic::{C2Profile, C2ProfileContext};

use crate::{HttpClientConfig, PlainHttpChannel, RawRequest, RawResponse, RequestChannel};

pub struct ProfileChannel {
    context: C2ProfileContext,
    inner: PlainHttpChannel,
    config: HttpClientConfig,
    base_url: String,
    basic_headers: Vec<(String, String)>,
    /// ASMX/SOAP envelope wrapper (auto-enabled when the URL ends in `.asmx`/`.soap`).
    soap: Option<crate::soap::SoapWrap>,
}

impl ProfileChannel {
    pub fn new(
        profile: Arc<C2Profile>,
        base_url: impl Into<String>,
        config: HttpClientConfig,
        basic_headers: Vec<(String, String)>,
    ) -> Result<Self> {
        Self::new_with_bind_key(profile, base_url, config, basic_headers, "")
    }

    /// Like [`Self::new`], with an explicit shell bind key used to derive the SOAP
    /// WebMethod name when the profile does not declare `staticVars.bindKey`.
    pub fn new_with_bind_key(
        profile: Arc<C2Profile>,
        base_url: impl Into<String>,
        config: HttpClientConfig,
        basic_headers: Vec<(String, String)>,
        bind_key: &str,
    ) -> Result<Self> {
        // Godzilla's `basicConfig.mergeResponseCookie`: when disabled, response cookies
        // are only used for cookie-channel extraction and never persisted for later requests.
        let persist_cookies = profile.merge_response_cookie;
        let inner = PlainHttpChannel::new_with_cookie_store(config.clone(), persist_cookies)?;
        let base = base_url.into();
        let soap = if is_soap_url(&base) {
            Some(crate::soap::SoapWrap::from_profile_with_bind_key(
                &profile, bind_key,
            ))
        } else {
            None
        };
        Ok(Self {
            context: C2ProfileContext::new(profile),
            inner,
            config,
            base_url: base,
            basic_headers,
            soap,
        })
    }

    /// Force-enable or disable the ASMX/SOAP envelope wrapper.
    pub fn with_soap(mut self, enabled: bool) -> Self {
        if enabled {
            self.soap = Some(crate::soap::SoapWrap::from_profile(self.profile()));
        } else {
            self.soap = None;
        }
        self
    }

    pub fn soap_method(&self) -> Option<String> {
        self.soap.as_ref().map(|s| s.method().to_string())
    }

    pub fn profile(&self) -> &C2Profile {
        self.context.profile()
    }

    pub fn context(&self) -> &C2ProfileContext {
        &self.context
    }

    /// Build a cloned `HttpClientConfig` with `proxy` overridden when balance proxies are enabled.
    pub fn balance_proxy_config(&self) -> Option<HttpClientConfig> {
        let proxy_url = self.context.profile().pick_balance_proxy()?;
        let mut cfg = self.config.clone();
        cfg.proxy = Some(proxy_url);
        Some(cfg)
    }
}

impl ProfileChannel {
    /// Godzilla `coreConfig.enabledErrRetry` / `errRetryNum`: total attempts per
    /// logical request (1 when disabled or num == 0).
    fn retry_attempts(&self) -> u32 {
        let p = self.context.profile();
        if p.enabled_err_retry && p.err_retry_num > 0 {
            p.err_retry_num.min(3000)
        } else {
            1
        }
    }
}

#[async_trait]
impl RequestChannel for ProfileChannel {
    async fn send(&self, request: RawRequest) -> Result<RawResponse> {
        let profile = self.context.profile();
        let parts = profile.build_request(&self.base_url, &request.body, &self.basic_headers);
        let (method, mut headers, body) = match &self.soap {
            Some(soap) => {
                let mut hdrs = parts.headers.clone();
                set_header(&mut hdrs, "Content-Type", "text/xml; charset=utf-8");
                set_header(
                    &mut hdrs,
                    "SOAPAction",
                    &format!("\"{}{}\"", crate::soap::SOAP_NAMESPACE, soap.method()),
                );
                let body = soap.wrap_request(&parts.body);
                (parts.method, hdrs, body)
            }
            None => (parts.method, parts.headers, parts.body),
        };
        let _ = &mut headers;
        let raw = RawRequest {
            url: parts.url,
            method,
            headers,
            body,
            timeout: request.timeout,
        };
        let resp = if let Some(cfg) = self.balance_proxy_config() {
            let transient =
                PlainHttpChannel::new_with_cookie_store(cfg, profile.merge_response_cookie)?;
            transient.send(raw).await?
        } else {
            self.inner.send(raw).await?
        };
        // Like Godzilla: a profile's declared responseCode is enforced, otherwise any
        // status is accepted and the response channel is still extracted/decoded.
        profile.check_response_code(resp.status)?;
        let body_for_extract: Vec<u8> = match &self.soap {
            Some(soap) => soap.unwrap_response(&resp.body)?,
            None => resp.body.clone(),
        };
        let channel =
            profile.extract_response_parts(&resp.headers, &resp.cookies, &body_for_extract)?;
        Ok(RawResponse {
            status: resp.status,
            headers: resp.headers,
            body: channel,
            cookies: resp.cookies,
        })
    }

    fn max_attempts(&self) -> u32 {
        self.retry_attempts()
    }
}

fn is_soap_url(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or(url).trim_end_matches('/');
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".asmx") || lower.ends_with(".soap")
}

fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    if let Some(pos) = headers
        .iter()
        .position(|(k, _)| k.eq_ignore_ascii_case(name))
    {
        headers[pos].1 = value.to_string();
    } else {
        headers.push((name.to_string(), value.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use ws_core::WsError;
    use ws_traffic::{
        apply_decode, apply_encode, parse_chain, CodecContext, ProfileCodec, TrafficCodec,
    };

    const PROFILE: &str = r#"
requestEncryptionChain: xor->hex
responseDecryptionChain: base64->gifdata
staticVars:
  xorKey: "xor-key-01234567"
request:
  requestMethod: POST
  requestBodyEnum: RAW
  requestBody: "P:@@@CHANNEL:E"
  requestChannelStartAppend: "S"
  requestChannelEndAppend: "T"
  requestHeaders:
    X-Profile: "yes"
response:
  responseBodyStartAppend: "HEAD"
  responseBody: "@@@CHANNEL"
  responseBodyEndAppend: "TAIL"
"#;

    #[tokio::test]
    async fn profile_channel_end_to_end() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let profile = Arc::new(C2Profile::parse("t", PROFILE).unwrap());
        let server_profile = profile.clone();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 2048];
            let header_end = loop {
                let n = sock.read(&mut tmp).await.unwrap();
                buf.extend_from_slice(&tmp[..n]);
                if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break p + 4;
                }
            };
            let headers = String::from_utf8_lossy(&buf[..header_end]).into_owned();
            let cl = headers
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            while buf.len() < header_end + cl {
                let n = sock.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            let body = &buf[header_end..header_end + cl];
            assert!(headers.to_ascii_lowercase().contains("x-profile: yes"));
            let inner = body
                .strip_prefix(b"P:")
                .and_then(|b| b.strip_suffix(b":E"))
                .expect("profile body envelope");
            let inner = inner
                .strip_prefix(b"S")
                .and_then(|b| b.strip_suffix(b"T"))
                .expect("channel start/end appends");
            let req_data = apply_decode(
                &parse_chain("xor->hex").unwrap(),
                &server_profile.keys,
                inner,
            )
            .unwrap();
            assert_eq!(req_data, b"ping from test");

            let resp_payload = apply_encode(
                &parse_chain("base64->gifdata").unwrap(),
                &server_profile.keys,
                b"pong to test",
            )
            .unwrap();
            let mut out = b"HEAD".to_vec();
            out.extend_from_slice(&resp_payload);
            out.extend_from_slice(b"TAIL extra");
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                out.len()
            );
            sock.write_all(head.as_bytes()).await.unwrap();
            sock.write_all(&out).await.unwrap();
        });

        let cfg = HttpClientConfig {
            connect_timeout_ms: 3000,
            read_timeout_ms: 3000,
            ..Default::default()
        };
        let ch = ProfileChannel::new(
            profile.clone(),
            format!("http://{addr}/api"),
            cfg,
            vec![("X-Basic".into(), "1".into())],
        )
        .unwrap();

        let codec = ProfileCodec::new(profile.clone());
        let ctx = CodecContext::new(Vec::new(), "");
        let encoded = codec.encode(&ctx, b"ping from test").unwrap();
        let resp = ch
            .send(RawRequest::post(format!("http://{addr}/api"), encoded))
            .await
            .unwrap();
        let decoded = codec.decode(&ctx, &resp.body).unwrap();
        assert_eq!(decoded, b"pong to test");
        server.await.unwrap();
    }

    async fn run_response_channel_loopback(
        profile_yaml: &str,
        extra_response_headers: &str,
        use_header_payload: bool,
        use_cookie_payload: bool,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let profile = Arc::new(C2Profile::parse("ch-test", profile_yaml).unwrap());
        let server_profile = profile.clone();
        let extra = extra_response_headers.to_string();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 2048];
            let header_end = loop {
                let n = sock.read(&mut tmp).await.unwrap();
                buf.extend_from_slice(&tmp[..n]);
                if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break p + 4;
                }
            };
            let headers = String::from_utf8_lossy(&buf[..header_end]).into_owned();
            let cl = headers
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            while buf.len() < header_end + cl {
                let n = sock.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            let body = &buf[header_end..header_end + cl];
            // Server side mirrors the generator: static keys go through Godzilla-style derivation.
            let server_keys = ws_traffic::C2ProfileContext::new(server_profile.clone())
                .effective_keys(&CodecContext::new(Vec::new(), ""));
            let req_data = apply_decode(&server_profile.request_chain, &server_keys, body).unwrap();
            assert_eq!(req_data, b"ping channel");

            let resp_payload = apply_encode(
                &server_profile.response_chain,
                &server_keys,
                b"pong channel",
            )
            .unwrap();
            let resp_text = String::from_utf8(resp_payload).unwrap();
            let mut head = String::from("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n");
            if use_header_payload {
                head.push_str(&format!("{extra}: <{resp_text}>\r\n"));
            } else if use_cookie_payload {
                let encoded = ws_traffic::chain::form_urlencode(&format!("{{{resp_text}}}"));
                head.push_str(&format!("Set-Cookie: {extra}={encoded}; Path=/\r\n"));
            }
            head.push_str("Connection: close\r\n\r\n");
            sock.write_all(head.as_bytes()).await.unwrap();
        });

        let cfg = HttpClientConfig {
            connect_timeout_ms: 3000,
            read_timeout_ms: 3000,
            ..Default::default()
        };
        let ch = ProfileChannel::new(
            profile.clone(),
            format!("http://{addr}/api"),
            cfg,
            Vec::new(),
        )
        .unwrap();
        let codec = ProfileCodec::new(profile);
        let ctx = CodecContext::new(Vec::new(), "");
        let encoded = codec.encode(&ctx, b"ping channel").unwrap();
        let resp = ch
            .send(RawRequest::post(format!("http://{addr}/api"), encoded))
            .await
            .unwrap();
        let decoded = codec.decode(&ctx, &resp.body).unwrap();
        assert_eq!(decoded, b"pong channel");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn profile_channel_header_response_end_to_end() {
        let yaml = r#"
requestEncryptionChain: rc4->hex
responseDecryptionChain: rc4->base64
staticVars:
  rc4Key: "rc4-hdr-key"
request:
  requestMethod: POST
  requestBodyEnum: RAW
  requestBody: "@@@CHANNEL"
response:
  responseHeaders:
    X-Payload: "@@@CHANNEL"
  responseChannelStartAppend: "<"
  responseChannelEndAppend: ">"
"#;
        run_response_channel_loopback(yaml, "X-Payload", true, false).await;
    }

    #[tokio::test]
    async fn profile_channel_cookie_response_end_to_end() {
        let yaml = r#"
requestEncryptionChain: xor->hex
responseDecryptionChain: xor->base64
staticVars:
  xorKey: "xor-cookie-key"
request:
  requestMethod: POST
  requestBodyEnum: RAW
  requestBody: "@@@CHANNEL"
response:
  responseCookies:
    tok: "@@@CHANNEL"
  responseChannelStartAppend: "{"
  responseChannelEndAppend: "}"
"#;
        run_response_channel_loopback(yaml, "tok", false, true).await;
    }

    #[tokio::test]
    async fn profile_channel_response_code_mismatch_fails() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let yaml = r#"
request:
  requestMethod: POST
  requestBodyEnum: RAW
  requestBody: "@@@CHANNEL"
response:
  responseCode: 200
  responseBody: "@@@CHANNEL"
"#;
        let profile = Arc::new(C2Profile::parse("rc-mismatch", yaml).unwrap());

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await.unwrap();
            let resp = "HTTP/1.1 201 Created\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        let cfg = HttpClientConfig {
            connect_timeout_ms: 3000,
            read_timeout_ms: 3000,
            ..Default::default()
        };
        let ch =
            ProfileChannel::new(profile, format!("http://{addr}/api"), cfg, Vec::new()).unwrap();
        let err = ch
            .send(RawRequest::post(
                format!("http://{addr}/api"),
                b"hi".to_vec(),
            ))
            .await
            .unwrap_err();
        assert!(
            matches!(err, WsError::Transport(ref msg) if msg.contains("201") && msg.contains("200")),
            "unexpected error: {err:?}"
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn profile_channel_custom_non_2xx_response_code_succeeds() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let yaml = r#"
request:
  requestMethod: POST
  requestBodyEnum: RAW
  requestBody: "@@@CHANNEL"
response:
  responseCode: 404
  responseBody: "@@@CHANNEL"
"#;
        let profile = Arc::new(C2Profile::parse("rc-404", yaml).unwrap());

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await.unwrap();
            let resp =
                "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\npong";
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        let cfg = HttpClientConfig {
            connect_timeout_ms: 3000,
            read_timeout_ms: 3000,
            ..Default::default()
        };
        let ch =
            ProfileChannel::new(profile, format!("http://{addr}/api"), cfg, Vec::new()).unwrap();
        let resp = ch
            .send(RawRequest::post(
                format!("http://{addr}/api"),
                b"hi".to_vec(),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status, 404);
        assert_eq!(resp.body, b"pong");
        server.await.unwrap();
    }

    #[test]
    fn profile_channel_balance_proxy_config_clone() {
        let base_cfg = HttpClientConfig {
            connect_timeout_ms: 1234,
            read_timeout_ms: 5678,
            proxy: Some("http://127.0.0.1:9999".into()),
            follow_redirects: true,
            default_headers: vec![("X-Default".into(), "keep".into())],
        };

        let disabled_profile = Arc::new(
            C2Profile::parse(
                "bp-off",
                r#"
basicConfig:
  enabledBalanceProxys: false
  proxys:
  - http://127.0.0.1:8080
"#,
            )
            .unwrap(),
        );
        let ch_off = ProfileChannel::new(
            disabled_profile,
            "http://127.0.0.1/api",
            base_cfg.clone(),
            Vec::new(),
        )
        .unwrap();
        assert!(ch_off.balance_proxy_config().is_none());

        let enabled_profile = Arc::new(
            C2Profile::parse(
                "bp-on",
                r#"
basicConfig:
  enabledBalanceProxys: true
  proxys:
  - http://127.0.0.1:8080
  - http://127.0.0.1:8081
"#,
            )
            .unwrap(),
        );
        let ch_on = ProfileChannel::new(
            enabled_profile,
            "http://127.0.0.1/api",
            base_cfg,
            Vec::new(),
        )
        .unwrap();
        let cloned = ch_on
            .balance_proxy_config()
            .expect("balance proxy config should be returned");
        assert!(
            cloned.proxy.as_deref() == Some("http://127.0.0.1:8080")
                || cloned.proxy.as_deref() == Some("http://127.0.0.1:8081")
        );
        assert_eq!(cloned.connect_timeout_ms, 1234);
        assert_eq!(cloned.read_timeout_ms, 5678);
        assert!(cloned.follow_redirects);
        assert_eq!(
            cloned.default_headers,
            vec![("X-Default".to_string(), "keep".to_string())]
        );
        assert!(PlainHttpChannel::new(cloned).is_ok());
    }

    #[tokio::test]
    async fn profile_channel_retry_attempts_from_core_config() {
        use crate::RequestChannel as _;
        let mk = |extra: &str| {
            let yaml = format!(
                "request:
  requestBody: \"@@@CHANNEL\"
response:
  responseBody: \"@@@CHANNEL\"
{extra}"
            );
            let profile = Arc::new(C2Profile::parse("r", &yaml).unwrap());
            let cfg = HttpClientConfig {
                connect_timeout_ms: 1000,
                read_timeout_ms: 1000,
                ..Default::default()
            };
            ProfileChannel::new(profile, "http://127.0.0.1:1/api", cfg, Vec::new()).unwrap()
        };
        // Default coreConfig: Godzilla enabledErrRetry=true, errRetryNum=5.
        assert_eq!(mk("").max_attempts(), 5);
        assert_eq!(
            mk("coreConfig:
  enabledErrRetry: true
  errRetryNum: 12
")
            .max_attempts(),
            12
        );
        assert_eq!(
            mk("coreConfig:
  enabledErrRetry: false
  errRetryNum: 12
")
            .max_attempts(),
            1
        );
        assert_eq!(
            mk("coreConfig:
  enabledErrRetry: true
  errRetryNum: 0
")
            .max_attempts(),
            1
        );
    }
}
