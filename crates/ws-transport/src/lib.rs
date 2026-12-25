//! ws-transport: HTTP request channel abstraction and reqwest-backed plain HTTP channel.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use rand::Rng;
use reqwest::cookie::{CookieStore, Jar};
use ws_core::model::{ProxyConfig, ShellProfile, Timeouts};
pub mod profile;
pub mod soap;

pub use profile::ProfileChannel;
pub use soap::SoapWrap;

use ws_core::{Result, WsError};

#[derive(Debug, Clone)]
pub struct RawRequest {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub timeout: Option<Duration>,
}

impl RawRequest {
    pub fn post(url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            url: url.into(),
            method: "POST".to_string(),
            headers: Vec::new(),
            body,
            timeout: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RawResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub cookies: Vec<String>,
}

impl RawResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[async_trait]
pub trait RequestChannel: Send + Sync {
    async fn send(&self, request: RawRequest) -> Result<RawResponse>;

    /// Total attempts per logical request for load-balancer retry (Godzilla
    /// `coreConfig.errRetryNum`); 1 means no retry.
    fn max_attempts(&self) -> u32 {
        1
    }
}

#[derive(Debug, Clone)]
pub struct HttpClientConfig {
    pub connect_timeout_ms: u64,
    pub read_timeout_ms: u64,
    /// Full proxy URL, e.g. `http://127.0.0.1:8080`.
    pub proxy: Option<String>,
    pub follow_redirects: bool,
    pub default_headers: Vec<(String, String)>,
}

impl Default for HttpClientConfig {
    fn default() -> Self {
        Self {
            connect_timeout_ms: 60_000,
            read_timeout_ms: 60_000,
            proxy: None,
            follow_redirects: false,
            default_headers: Vec::new(),
        }
    }
}

impl HttpClientConfig {
    pub fn from_parts(
        proxy: &ProxyConfig,
        timeouts: &Timeouts,
        default_headers: Vec<(String, String)>,
    ) -> Self {
        Self {
            connect_timeout_ms: timeouts.connect_ms,
            read_timeout_ms: timeouts.read_ms,
            proxy: proxy_url(proxy),
            follow_redirects: false,
            default_headers,
        }
    }

    pub fn from_profile(profile: &ShellProfile) -> Self {
        Self::from_parts(
            &profile.proxy,
            &profile.timeouts,
            profile.default_request_headers(),
        )
    }
}

pub fn proxy_url(proxy: &ProxyConfig) -> Option<String> {
    let (scheme, host, port, username, password) = proxy.resolved()?;
    if username.is_empty() {
        Some(format!("{scheme}://{host}:{port}"))
    } else {
        Some(format!("{scheme}://{username}:{password}@{host}:{port}"))
    }
}

/// Assemble the request body: `req_left || encoded || req_right`.
pub fn assemble_body(req_left: &str, encoded: &[u8], req_right: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(req_left.len() + encoded.len() + req_right.len());
    body.extend_from_slice(req_left.as_bytes());
    body.extend_from_slice(encoded);
    body.extend_from_slice(req_right.as_bytes());
    body
}

/// Replace a trailing `/*` wildcard with a random API path segment.
pub fn resolve_rand_path(url: &str) -> String {
    let (base, query) = match url.find('?') {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, ""),
    };
    if !base.ends_with("/*") {
        return url.to_string();
    }
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::thread_rng();
    let mut seg = String::with_capacity(12);
    for _ in 0..12 {
        seg.push(CHARS[rng.gen_range(0..CHARS.len())] as char);
    }
    format!("{}{}{}", &base[..base.len() - 1], seg, query)
}

/// Chrome HTTP/1.1 request header order (before fetch/custom headers).
const HEADER_ORDER_BEFORE_CUSTOM: &[&str] = &["cache-control", "pragma", "sec-ch-ua"];

/// Chrome HTTP/1.1 request header order (after custom headers, before tail).
const HEADER_ORDER_AFTER_CUSTOM: &[&str] = &[
    "content-type",
    "sec-ch-ua-mobile",
    "user-agent",
    "sec-ch-ua-platform",
    "upgrade-insecure-requests",
    "accept",
    "origin",
    "sec-fetch-site",
    "sec-fetch-mode",
    "sec-fetch-user",
    "sec-fetch-dest",
    "referer",
];

/// Chrome tail order: Accept-Encoding, Accept-Language, then Cookie last.
const HEADER_ORDER_TAIL: &[&str] = &["accept-encoding", "accept-language", "cookie"];

fn merge_cookie_values(existing: &str, incoming: &str) -> String {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for part in existing.split(';').chain(incoming.split(';')) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let name = part.split('=').next().unwrap_or(part).trim().to_string();
        if let Some(found) = pairs.iter_mut().find(|(n, _)| *n == name) {
            // Later values (request / response jar) override earlier ones by name.
            found.1 = part.to_string();
        } else {
            pairs.push((name, part.to_string()));
        }
    }
    pairs
        .into_iter()
        .map(|(_, p)| p)
        .collect::<Vec<_>>()
        .join("; ")
}

pub(crate) fn merge_cookie_header_into(headers: &mut Vec<(String, String)>, jar_cookie: &str) {
    if jar_cookie.trim().is_empty() {
        return;
    }
    if let Some(existing) = headers
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
    {
        existing.1 = merge_cookie_values(jar_cookie, &existing.1);
    } else {
        headers.push(("Cookie".to_string(), jar_cookie.to_string()));
    }
}

/// Merge default + request headers (request wins on duplicate names, cookies are merged
/// without duplicates) and put them in a deterministic browser-like order with
/// `Host` / `Connection` / `Content-Length` first.
fn ordered_request_headers(
    url: &reqwest::Url,
    method: &str,
    default_headers: &[(String, String)],
    request_headers: &[(String, String)],
    body_len: usize,
) -> Vec<(String, String)> {
    let mut merged: Vec<(String, String)> = Vec::new();
    for (k, v) in default_headers.iter().chain(request_headers.iter()) {
        if k.eq_ignore_ascii_case("cookie") {
            if let Some(existing) = merged
                .iter_mut()
                .find(|(ek, _)| ek.eq_ignore_ascii_case("cookie"))
            {
                existing.1 = merge_cookie_values(&existing.1, v);
            } else {
                merged.push((k.clone(), v.clone()));
            }
            continue;
        }
        if let Some(existing) = merged.iter_mut().find(|(ek, _)| ek.eq_ignore_ascii_case(k)) {
            existing.1 = v.clone();
        } else {
            merged.push((k.clone(), v.clone()));
        }
    }
    let take = |merged: &mut Vec<(String, String)>, name: &str| -> Option<String> {
        let pos = merged
            .iter()
            .position(|(k, _)| k.eq_ignore_ascii_case(name))?;
        Some(merged.remove(pos).1)
    };
    let host = take(&mut merged, "host");
    let connection = take(&mut merged, "connection");
    let content_length = take(&mut merged, "content-length");

    let default_host = match url.host_str() {
        Some(host) => match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_string(),
        },
        None => String::new(),
    };
    let method_upper = method.to_ascii_uppercase();
    let wants_length =
        !matches!(method_upper.as_str(), "GET" | "HEAD" | "DELETE" | "OPTIONS") || body_len > 0;

    let mut out: Vec<(String, String)> = Vec::new();
    if !default_host.is_empty() || host.is_some() {
        out.push(("Host".to_string(), host.unwrap_or(default_host)));
    }
    out.push((
        "Connection".to_string(),
        connection.unwrap_or_else(|| "keep-alive".to_string()),
    ));
    if wants_length || content_length.is_some() {
        out.push((
            "Content-Length".to_string(),
            content_length.unwrap_or_else(|| body_len.to_string()),
        ));
    }

    let mut before_buckets: Vec<Vec<(String, String)>> =
        vec![Vec::new(); HEADER_ORDER_BEFORE_CUSTOM.len()];
    let mut after_buckets: Vec<Vec<(String, String)>> =
        vec![Vec::new(); HEADER_ORDER_AFTER_CUSTOM.len()];
    let mut tail_buckets: Vec<Vec<(String, String)>> = vec![Vec::new(); HEADER_ORDER_TAIL.len()];
    let mut custom: Vec<(String, String)> = Vec::new();
    for (k, v) in merged {
        if let Some(pos) = HEADER_ORDER_BEFORE_CUSTOM
            .iter()
            .position(|h| k.eq_ignore_ascii_case(h))
        {
            before_buckets[pos].push((k, v));
        } else if let Some(pos) = HEADER_ORDER_AFTER_CUSTOM
            .iter()
            .position(|h| k.eq_ignore_ascii_case(h))
        {
            after_buckets[pos].push((k, v));
        } else if let Some(pos) = HEADER_ORDER_TAIL
            .iter()
            .position(|h| k.eq_ignore_ascii_case(h))
        {
            tail_buckets[pos].push((k, v));
        } else {
            custom.push((k, v));
        }
    }
    out.extend(before_buckets.into_iter().flatten());
    out.extend(custom);
    out.extend(after_buckets.into_iter().flatten());
    out.extend(tail_buckets.into_iter().flatten());
    out
}

/// Plain HTTP(S) channel backed by `reqwest` (rustls).
///
/// Transport behaviour mirrors Godzilla's OkHttp sender:
/// * redirects (HTTP and HTTPS) are never followed automatically;
/// * certificates / hostnames are not verified (trust-all, like Godzilla's miTM trust manager);
/// * no keep-alive connection pool (fresh connection per request);
/// * `Content-Encoding: gzip` responses are decompressed;
/// * responses are returned as-is for any HTTP status (the profile decides what is valid);
/// * outgoing headers use title-case names in a deterministic browser-like order.
pub struct PlainHttpChannel {
    client: reqwest::Client,
    jar: Arc<Jar>,
    config: HttpClientConfig,
    persist_cookies: bool,
}

impl PlainHttpChannel {
    pub fn new(config: HttpClientConfig) -> Result<Self> {
        Self::new_with_cookie_store(config, true)
    }

    pub fn new_with_cookie_store(config: HttpClientConfig, persist_cookies: bool) -> Result<Self> {
        let jar = Arc::new(Jar::default());
        let mut builder = reqwest::Client::builder()
            .http1_title_case_headers()
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .pool_max_idle_per_host(0)
            .connect_timeout(Duration::from_millis(config.connect_timeout_ms.max(1)))
            .timeout(Duration::from_millis(config.read_timeout_ms.max(1)))
            .redirect(if config.follow_redirects {
                reqwest::redirect::Policy::limited(5)
            } else {
                reqwest::redirect::Policy::none()
            });
        if persist_cookies {
            builder = builder.cookie_provider(jar.clone());
        }
        if let Some(p) = &config.proxy {
            let proxy = reqwest::Proxy::all(p)
                .map_err(|e| WsError::Transport(format!("invalid proxy url {p}: {e}")))?;
            builder = builder.proxy(proxy);
        }
        let client = builder
            .build()
            .map_err(|e| WsError::Transport(format!("http client build failed: {e}")))?;
        Ok(Self {
            client,
            jar,
            config,
            persist_cookies,
        })
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    pub fn config(&self) -> &HttpClientConfig {
        &self.config
    }

    /// Current persisted jar cookies formatted as a `Cookie` header value for `url`.
    pub fn jar_cookie_header(&self, url: &str) -> Option<String> {
        let parsed = reqwest::Url::parse(url).ok()?;
        self.jar
            .cookies(&parsed)
            .and_then(|v| v.to_str().ok().map(|s| s.to_string()))
    }
}

#[async_trait]
impl RequestChannel for PlainHttpChannel {
    async fn send(&self, request: RawRequest) -> Result<RawResponse> {
        let url = resolve_rand_path(&request.url);
        let parsed = reqwest::Url::parse(&url)
            .map_err(|e| WsError::Transport(format!("invalid url {url}: {e}")))?;
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|e| WsError::Transport(format!("invalid method: {e}")))?;
        let mut rb = self.client.request(method, parsed.clone());
        if let Some(t) = request.timeout {
            rb = rb.timeout(t);
        }
        let mut req_headers = request.headers.clone();
        if self.persist_cookies {
            if let Some(jar_cookie) = self.jar_cookie_header(&url) {
                merge_cookie_header_into(&mut req_headers, &jar_cookie);
            }
        }
        let ordered = ordered_request_headers(
            &parsed,
            &request.method,
            &self.config.default_headers,
            &req_headers,
            request.body.len(),
        );
        for (k, v) in &ordered {
            rb = rb.header(k.as_str(), v.as_str());
        }
        rb = rb.body(request.body);

        let resp = rb
            .send()
            .await
            .map_err(|e| WsError::Transport(format!("request failed: {e}")))?;
        let status = resp.status().as_u16();
        let content_encoding = resp
            .headers()
            .get("content-encoding")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let headers = resp
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_string(),
                    v.to_str().unwrap_or_default().to_string(),
                )
            })
            .collect::<Vec<_>>();
        let cookies = resp
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_string))
            .collect::<Vec<_>>();
        let mut body = resp
            .bytes()
            .await
            .map_err(|e| WsError::Transport(format!("read body failed: {e}")))?
            .to_vec();
        if content_encoding.contains("gzip") && !body.is_empty() {
            use std::io::Read;
            let mut dec = flate2::read::GzDecoder::new(&body[..]);
            let mut out = Vec::new();
            if dec.read_to_end(&mut out).is_ok() {
                body = out;
            }
        } else if content_encoding.contains("deflate") && !body.is_empty() {
            use std::io::Read;
            let mut out = Vec::new();
            if flate2::read::ZlibDecoder::new(&body[..])
                .read_to_end(&mut out)
                .is_ok()
            {
                body = out;
            } else {
                let mut raw_out = Vec::new();
                if flate2::read::DeflateDecoder::new(&body[..])
                    .read_to_end(&mut raw_out)
                    .is_ok()
                {
                    body = raw_out;
                }
            }
        }
        Ok(RawResponse {
            status,
            headers,
            body,
            cookies,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn spawn_one_shot(
        status_line: &'static str,
        response_body: &'static [u8],
    ) -> (String, tokio::task::JoinHandle<(String, Vec<u8>)>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 1024];
            let header_end = loop {
                let n = sock.read(&mut tmp).await.unwrap();
                assert!(n > 0, "connection closed before headers");
                buf.extend_from_slice(&tmp[..n]);
                if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break p + 4;
                }
            };
            let headers = String::from_utf8_lossy(&buf[..header_end]).into_owned();
            let content_length = headers
                .lines()
                .find_map(|l| {
                    let lower = l.to_ascii_lowercase();
                    lower
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            while buf.len() < header_end + content_length {
                let n = sock.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            let body = buf[header_end..buf.len().min(header_end + content_length)].to_vec();
            let resp_head = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                response_body.len()
            );
            sock.write_all(resp_head.as_bytes()).await.unwrap();
            sock.write_all(response_body).await.unwrap();
            sock.flush().await.unwrap();
            (headers, body)
        });
        (format!("http://{addr}/api"), handle)
    }

    #[tokio::test]
    async fn plain_channel_posts_body_and_headers() {
        let (url, handle) = spawn_one_shot("200 OK", b"pong").await;
        let cfg = HttpClientConfig {
            default_headers: vec![("X-Default".to_string(), "1".to_string())],
            ..Default::default()
        };
        let ch = PlainHttpChannel::new(cfg).unwrap();
        let req = RawRequest {
            url: url.clone(),
            method: "POST".into(),
            headers: vec![("X-Test".to_string(), "abc".to_string())],
            body: b"ping".to_vec(),
            timeout: None,
        };
        let resp = ch.send(req).await.unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, b"pong");
        let (headers, body) = handle.await.unwrap();
        assert!(headers.contains("x-test: abc") || headers.contains("X-Test: abc"));
        assert!(headers.contains("x-default: 1") || headers.contains("X-Default: 1"));
        assert_eq!(body, b"ping");
    }

    #[tokio::test]
    async fn plain_channel_orders_and_deduplicates_headers() {
        let (url, handle) = spawn_one_shot("200 OK", b"pong").await;
        let cfg = HttpClientConfig {
            default_headers: vec![
                ("sec-ch-ua".to_string(), "Chromium".to_string()),
                ("sec-ch-ua-mobile".to_string(), "?0".to_string()),
                ("sec-ch-ua-platform".to_string(), "Windows".to_string()),
                ("User-Agent".to_string(), "DefaultUA/1.0".to_string()),
                ("Accept-Language".to_string(), "zh-CN,zh;q=0.9".to_string()),
                ("Accept-Encoding".to_string(), "gzip, deflate".to_string()),
                ("Cookie".to_string(), "a=1".to_string()),
            ],
            ..Default::default()
        };
        let ch = PlainHttpChannel::new(cfg).unwrap();
        let req = RawRequest {
            url,
            method: "POST".into(),
            headers: vec![
                ("X-Custom".to_string(), "v".to_string()),
                ("Content-Type".to_string(), "application/json".to_string()),
                ("User-Agent".to_string(), "ProfileUA/2.0".to_string()),
                ("Accept".to_string(), "*/*".to_string()),
                ("Cookie".to_string(), "b=2".to_string()),
            ],
            body: b"ping".to_vec(),
            timeout: None,
        };
        ch.send(req).await.unwrap();
        let (headers, _) = handle.await.unwrap();
        let names: Vec<&str> = headers
            .lines()
            .skip(1)
            .take_while(|l| !l.is_empty())
            .map(|l| l.split(':').next().unwrap_or_default())
            .collect();
        assert_eq!(
            names,
            vec![
                "Host",
                "Connection",
                "Content-Length",
                "Sec-Ch-Ua",
                "X-Custom",
                "Content-Type",
                "Sec-Ch-Ua-Mobile",
                "User-Agent",
                "Sec-Ch-Ua-Platform",
                "Accept",
                "Accept-Encoding",
                "Accept-Language",
                "Cookie"
            ],
            "raw headers:\n{headers}"
        );
        assert!(!headers.to_ascii_lowercase().contains("user-agent: default"));
        assert!(headers.contains("User-Agent: ProfileUA/2.0"));
        assert!(
            headers.contains("Cookie: a=1; b=2"),
            "raw headers:\n{headers}"
        );
    }

    #[tokio::test]
    async fn plain_channel_does_not_follow_redirects() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await.unwrap();
            let resp =
                "HTTP/1.1 302 Found\r\nLocation: https://example.test/other\r\nContent-Length: 5\r\nConnection: close\r\n\r\nmoved";
            sock.write_all(resp.as_bytes()).await.unwrap();
        });
        let ch = PlainHttpChannel::new(HttpClientConfig::default()).unwrap();
        let resp = ch
            .send(RawRequest::post(
                format!("http://{addr}/api"),
                b"hi".to_vec(),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status, 302);
        assert_eq!(resp.body, b"moved");
        assert_eq!(resp.header("location"), Some("https://example.test/other"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn plain_channel_decompresses_gzip_response() {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;

        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(b"gzip payload body").unwrap();
        let compressed = enc.finish().unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await.unwrap();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                compressed.len()
            );
            sock.write_all(head.as_bytes()).await.unwrap();
            sock.write_all(&compressed).await.unwrap();
        });
        let ch = PlainHttpChannel::new(HttpClientConfig::default()).unwrap();
        let resp = ch
            .send(RawRequest::post(
                format!("http://{addr}/api"),
                b"hi".to_vec(),
            ))
            .await
            .unwrap();
        assert_eq!(resp.body, b"gzip payload body");
        server.await.unwrap();
    }

    #[test]
    fn assemble_body_places_prefix_suffix() {
        assert_eq!(assemble_body("a=", b"XYZ", "&b"), b"a=XYZ&b");
        assert_eq!(assemble_body("", b"XYZ", ""), b"XYZ");
    }

    #[test]
    fn wildcard_path_replaced() {
        let u = resolve_rand_path("https://example.test/a/*?x=1");
        assert!(u.starts_with("https://example.test/a/"));
        assert!(u.ends_with("?x=1"));
        assert_ne!(u, "https://example.test/a/*?x=1");
        assert_eq!(
            resolve_rand_path("https://example.test/a"),
            "https://example.test/a"
        );
    }

    #[test]
    fn proxy_url_formats() {
        let p = ProxyConfig {
            kind: "http".into(),
            host: "127.0.0.1".into(),
            port: 8080,
            ..Default::default()
        };
        assert_eq!(proxy_url(&p).unwrap(), "http://127.0.0.1:8080");
        let off = ProxyConfig::default();
        assert!(proxy_url(&off).is_none());
        // A full URL pasted into the host field must still resolve.
        let pasted = ProxyConfig {
            kind: "http".into(),
            host: "http://127.0.0.1".into(),
            port: 8081,
            ..Default::default()
        };
        assert_eq!(proxy_url(&pasted).unwrap(), "http://127.0.0.1:8081");
        let with_port = ProxyConfig {
            kind: "http".into(),
            host: "http://127.0.0.1:8081".into(),
            port: 0,
            ..Default::default()
        };
        assert_eq!(proxy_url(&with_port).unwrap(), "http://127.0.0.1:8081");
        let socks = ProxyConfig {
            kind: "socks5".into(),
            host: "socks5://127.0.0.1:1080".into(),
            port: 0,
            ..Default::default()
        };
        assert_eq!(proxy_url(&socks).unwrap(), "socks5://127.0.0.1:1080");
    }
}
