//! C2 profile:
//! declarative HTTP envelope + encryption chain + stego chain.

use std::sync::Arc;

use rand::seq::SliceRandom;
use rand::Rng;
use serde_yaml::Value;

use ws_core::{Result, WsError};

use crate::chain::{
    apply_decode, apply_encode, normalize_aes128_key, normalize_aes256_iv, normalize_aes256_key,
    normalize_xor_key, parse_chain, url_decode_bytes, url_encode_bytes, ChainKeys, ChainStep,
};
use crate::context::{CodecContext, TrafficCodec};

pub const CHANNEL_TOKEN: &str = "@@@CHANNEL";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ResponseChannelKind {
    #[default]
    Body,
    Header(String),
    Cookie(String),
}

#[derive(Debug, Clone)]
pub struct C2Profile {
    pub name: String,
    pub support_payloads: Vec<String>,
    pub request_method: String,
    pub request_query: String,
    pub request_url_params: Vec<(String, String)>,
    pub request_form_params: Vec<(String, String)>,
    pub request_cookies: Vec<(String, String)>,
    pub request_headers: Vec<(String, String)>,
    pub request_body: Vec<u8>,
    pub request_body_is_form: bool,
    pub request_channel_start: Vec<u8>,
    pub request_channel_end: Vec<u8>,
    pub response_body: Vec<u8>,
    pub response_body_start: Vec<u8>,
    pub response_body_end: Vec<u8>,
    pub response_channel_start: Vec<u8>,
    pub response_channel_end: Vec<u8>,
    pub response_channel: ResponseChannelKind,
    pub response_headers: Vec<(String, String)>,
    pub response_cookies: Vec<(String, String)>,
    pub request_chain: Vec<ChainStep>,
    pub response_chain: Vec<ChainStep>,
    pub keys: ChainKeys,
    pub merge_basic_header: bool,
    pub merge_response_cookie: bool,
    pub enabled_balance_uris: bool,
    pub uris: Vec<String>,
    pub enabled_balance_proxys: bool,
    pub proxys: Vec<String>,
    pub use_http_chunk: bool,
    pub http_chunk_len: usize,
    pub enabled_random_user_agent: bool,
    pub random_user_agent_list: Vec<String>,
    pub response_code: u16,
    pub request_check: String,
    /// Godzilla `coreConfig.enabledErrRetry` (default true).
    pub enabled_err_retry: bool,
    /// Godzilla `coreConfig.errRetryNum`: total attempts per logical request (0..=3000, default 5).
    pub err_retry_num: u32,
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct C2RequestParts {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

fn vstr(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn vstr_list(v: Option<&Value>) -> Vec<String> {
    v.and_then(|val| val.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|x| vstr(Some(x)))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn vu64(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn decode_yaml_escaped_bytes(s: &str) -> Vec<u8> {
    if !s.contains('\\') {
        return s.as_bytes().to_vec();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'x' if i + 3 < bytes.len() => {
                    let hi = (bytes[i + 2] as char).to_digit(16);
                    let lo = (bytes[i + 3] as char).to_digit(16);
                    if let (Some(h), Some(l)) = (hi, lo) {
                        out.push(((h << 4) | l) as u8);
                        i += 4;
                        continue;
                    }
                }
                b'n' => {
                    out.push(b'\n');
                    i += 2;
                    continue;
                }
                b'r' => {
                    out.push(b'\r');
                    i += 2;
                    continue;
                }
                b't' => {
                    out.push(b'\t');
                    i += 2;
                    continue;
                }
                b'\\' => {
                    out.push(b'\\');
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn vbytes(v: Option<&Value>) -> Option<Vec<u8>> {
    match v? {
        Value::String(s) => Some(decode_yaml_escaped_bytes(s)),
        Value::Sequence(seq) => Some(
            seq.iter()
                .filter_map(|x| x.as_u64().map(|n| n as u8))
                .collect(),
        ),
        _ => None,
    }
}

fn vmap_pairs(v: Option<&Value>) -> Vec<(String, String)> {
    match v {
        Some(Value::Mapping(m)) => m
            .iter()
            .filter_map(|(k, val)| {
                let ks = vstr(Some(k))?;
                let vs = match val {
                    Value::Sequence(seq) => {
                        seq.first().and_then(|x| vstr(Some(x))).unwrap_or_default()
                    }
                    other => vstr(Some(other)).unwrap_or_default(),
                };
                Some((ks, vs))
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

fn replace_bytes(hay: &[u8], needle: &[u8], replacement: &[u8]) -> Option<Vec<u8>> {
    let pos = find_sub(hay, needle)?;
    let mut out = Vec::with_capacity(hay.len() + replacement.len());
    out.extend_from_slice(&hay[..pos]);
    out.extend_from_slice(replacement);
    out.extend_from_slice(&hay[pos + needle.len()..]);
    Some(out)
}

fn percent_encode_str(s: &str) -> String {
    String::from_utf8_lossy(&url_encode_bytes(s.as_bytes())).into_owned()
}

impl C2Profile {
    pub fn parse(name: &str, yaml_text: &str) -> Result<Self> {
        let root: Value = serde_yaml::from_str(yaml_text)
            .map_err(|e| WsError::Validation(format!("invalid c2 profile {name}: {e}")))?;
        if !root.is_mapping() {
            return Err(WsError::Validation(format!(
                "c2 profile {name}: root is not a mapping"
            )));
        }
        let support_payloads = root
            .get("supportPayload")
            .and_then(|v| v.as_sequence())
            .map(|s| s.iter().filter_map(|x| vstr(Some(x))).collect())
            .unwrap_or_default();
        let static_vars = root.get("staticVars");
        let keys = ChainKeys {
            xor_key: static_vars
                .and_then(|v| v.get("xorKey"))
                .and_then(|v| vbytes(Some(v)))
                .unwrap_or_default(),
            rc4_key: static_vars
                .and_then(|v| v.get("rc4Key"))
                .and_then(|v| vbytes(Some(v)))
                .unwrap_or_default(),
            aes128_key: static_vars
                .and_then(|v| v.get("aes128Key"))
                .and_then(|v| vbytes(Some(v)))
                .unwrap_or_default(),
            aes256_key: static_vars
                .and_then(|v| v.get("aes256Key"))
                .and_then(|v| vbytes(Some(v)))
                .unwrap_or_default(),
            aes256_iv: static_vars
                .and_then(|v| v.get("aes256IV"))
                .and_then(|v| vbytes(Some(v)))
                .unwrap_or_default(),
            bind_key: static_vars
                .and_then(|v| v.get("bindKey"))
                .and_then(|v| vstr(Some(v)))
                .unwrap_or_default(),
        };
        let basic = root.get("basicConfig");
        let merge_basic_header = basic
            .and_then(|b| b.get("mergeBasicHeader"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let merge_response_cookie = basic
            .and_then(|b| b.get("mergeResponseCookie"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let enabled_balance_uris = basic
            .and_then(|b| b.get("enabledBalanceUris"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let uris = vstr_list(basic.and_then(|b| b.get("uris")));
        let enabled_balance_proxys = basic
            .and_then(|b| b.get("enabledBalanceProxys"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let proxys = vstr_list(basic.and_then(|b| b.get("proxys")));
        let use_http_chunk = basic
            .and_then(|b| b.get("useHttpChunk"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let http_chunk_len = vu64(basic.and_then(|b| b.get("httpChunkLen")))
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0);

        let request_chain =
            parse_chain(&vstr(root.get("requestEncryptionChain")).unwrap_or_default())?;
        let response_chain =
            parse_chain(&vstr(root.get("responseDecryptionChain")).unwrap_or_default())?;

        let req = root.get("request");
        let resp = root.get("response");

        let request_method =
            vstr(req.and_then(|r| r.get("requestMethod"))).unwrap_or_else(|| "POST".into());
        let request_body_is_form = vstr(req.and_then(|r| r.get("requestBodyEnum")))
            .map(|s| s.eq_ignore_ascii_case("FormParameters"))
            .unwrap_or(false);
        let request_body = vbytes(req.and_then(|r| r.get("requestBody")))
            .unwrap_or_else(|| CHANNEL_TOKEN.as_bytes().to_vec());
        let enabled_random_user_agent = req
            .and_then(|r| r.get("enabledRandomUserAgent"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let random_user_agent_list = vstr_list(req.and_then(|r| r.get("randomUserAgentList")));
        let request_check = vstr(req.and_then(|r| r.get("requestCheck"))).unwrap_or_default();

        let response_code = vu64(resp.and_then(|r| r.get("responseCode")))
            .and_then(|n| u16::try_from(n).ok())
            .unwrap_or(0);
        let response_body = vbytes(resp.and_then(|r| r.get("responseBody")))
            .unwrap_or_else(|| CHANNEL_TOKEN.as_bytes().to_vec());
        let response_headers = vmap_pairs(resp.and_then(|r| r.get("responseHeaders")));
        let response_cookies = vmap_pairs(resp.and_then(|r| r.get("responseCookies")));
        let response_channel = response_headers
            .iter()
            .find(|(_, v)| v.contains(CHANNEL_TOKEN))
            .map(|(k, _)| ResponseChannelKind::Header(k.clone()))
            .or_else(|| {
                response_cookies
                    .iter()
                    .find(|(_, v)| v.contains(CHANNEL_TOKEN))
                    .map(|(k, _)| ResponseChannelKind::Cookie(k.clone()))
            })
            .unwrap_or(ResponseChannelKind::Body);

        // Godzilla coreConfig: load-balancer retry attempts.
        let core = root.get("coreConfig");
        let enabled_err_retry = core
            .and_then(|c| c.get("enabledErrRetry"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let err_retry_raw = core
            .and_then(|c| c.get("errRetryNum"))
            .and_then(|v| match v {
                Value::Number(n) => n.as_i64().or_else(|| n.as_u64().map(|u| u as i64)),
                Value::String(s) => s.trim().parse::<i64>().ok(),
                _ => None,
            })
            .unwrap_or(5);
        if enabled_err_retry && !(0..=3000).contains(&err_retry_raw) {
            return Err(WsError::Validation(format!(
                "c2 profile {name}: coreConfig.errRetryNum must be 0..=3000"
            )));
        }
        let err_retry_num = err_retry_raw.clamp(0, 3000) as u32;

        let profile = Self {
            name: name.to_string(),
            support_payloads,
            request_method,
            request_query: vstr(req.and_then(|r| r.get("requestQueryString"))).unwrap_or_default(),
            request_url_params: vmap_pairs(req.and_then(|r| r.get("requestUrlParameters"))),
            request_form_params: vmap_pairs(req.and_then(|r| r.get("requestFormParameters"))),
            request_cookies: vmap_pairs(req.and_then(|r| r.get("requestCookies"))),
            request_headers: vmap_pairs(req.and_then(|r| r.get("requestHeaders"))),
            request_body,
            request_body_is_form,
            request_channel_start: vbytes(req.and_then(|r| r.get("requestChannelStartAppend")))
                .unwrap_or_default(),
            request_channel_end: vbytes(req.and_then(|r| r.get("requestChannelEndAppend")))
                .unwrap_or_default(),
            response_body,
            response_body_start: vbytes(resp.and_then(|r| r.get("responseBodyStartAppend")))
                .unwrap_or_default(),
            response_body_end: vbytes(resp.and_then(|r| r.get("responseBodyEndAppend")))
                .unwrap_or_default(),
            response_channel_start: vbytes(resp.and_then(|r| r.get("responseChannelStartAppend")))
                .unwrap_or_default(),
            response_channel_end: vbytes(resp.and_then(|r| r.get("responseChannelEndAppend")))
                .unwrap_or_default(),
            response_channel,
            response_headers,
            response_cookies,
            request_chain,
            response_chain,
            keys,
            merge_basic_header,
            merge_response_cookie,
            enabled_balance_uris,
            uris,
            enabled_balance_proxys,
            proxys,
            use_http_chunk,
            http_chunk_len,
            enabled_random_user_agent,
            random_user_agent_list,
            response_code,
            request_check,
            enabled_err_retry,
            err_retry_num,
            raw: yaml_text.to_string(),
        };
        profile.validate_channel_chains()?;
        Ok(profile)
    }

    /// Pick the request carrier that holds the `@@@CHANNEL` payload.
    pub fn request_carrier(&self) -> Result<RequestCarrier> {
        pick_request_carrier(self)
    }

    /// Godzilla channel/chain compatibility check: when the HTTP carrier is not the raw
    /// body (query/url param/form/header/cookie), the encoded payload must be ASCII-safe,
    /// so the last step of the corresponding chain must be `base64`, `hex` or `url`.
    pub fn validate_channel_chains(&self) -> Result<()> {
        fn ascii_safe(step: ChainStep) -> bool {
            matches!(step, ChainStep::Base64 | ChainStep::Hex | ChainStep::Url)
        }
        let carrier = self.request_carrier()?;
        if carrier.kind != RequestCarrierKind::RawBody {
            let last = self.request_chain.last().copied().unwrap_or(ChainStep::Raw);
            if !ascii_safe(last) {
                return Err(WsError::Validation(format!(
                    "profile '{}': request channel {:?} needs an ASCII-safe requestEncryptionChain ending in base64/hex/url (got '{}')",
                    self.name,
                    carrier.kind,
                    last.as_str()
                )));
            }
        }
        let resp_channel_name = match &self.response_channel {
            ResponseChannelKind::Body => None,
            ResponseChannelKind::Header(n) => Some(format!("header:{n}")),
            ResponseChannelKind::Cookie(n) => Some(format!("cookie:{n}")),
        };
        if let Some(channel) = resp_channel_name {
            let last = self
                .response_chain
                .last()
                .copied()
                .unwrap_or(ChainStep::Raw);
            if !ascii_safe(last) {
                return Err(WsError::Validation(format!(
                    "profile '{}': response channel {channel} needs an ASCII-safe responseDecryptionChain ending in base64/hex/url (got '{}')",
                    self.name,
                    last.as_str()
                )));
            }
        }
        Ok(())
    }

    /// Raw server-side request check expression (stored for inspection only; not evaluated client-side).
    pub fn request_check(&self) -> &str {
        &self.request_check
    }

    /// Pick a random balance proxy URL when `enabled_balance_proxys` is true and `proxys` is non-empty.
    pub fn pick_balance_proxy(&self) -> Option<String> {
        if !self.enabled_balance_proxys || self.proxys.is_empty() {
            return None;
        }
        self.proxys.choose(&mut rand::thread_rng()).cloned()
    }

    /// Validate HTTP response status against `response_code` (0 means skip check).
    pub fn check_response_code(&self, status: u16) -> Result<()> {
        if self.response_code == 0 || self.response_code == status {
            Ok(())
        } else {
            Err(WsError::Transport(format!(
                "unexpected response status {status}, expected {}",
                self.response_code
            )))
        }
    }

    /// Build the HTTP request parts around an already chain-encoded channel payload.
    pub fn build_request(
        &self,
        base_url: &str,
        channel_payload: &[u8],
        basic_headers: &[(String, String)],
    ) -> C2RequestParts {
        let token = CHANNEL_TOKEN.as_bytes();
        let blob = {
            let mut b = Vec::with_capacity(
                self.request_channel_start.len()
                    + channel_payload.len()
                    + self.request_channel_end.len(),
            );
            b.extend_from_slice(&self.request_channel_start);
            b.extend_from_slice(channel_payload);
            b.extend_from_slice(&self.request_channel_end);
            b
        };
        // Byte-exact percent-encoding (never round-trip binary through lossy UTF-8).
        let blob_enc = String::from_utf8_lossy(&url_encode_bytes(&blob)).into_owned();

        // URL + balance URI + query
        let mut url = if self.enabled_balance_uris {
            if let Some(uri) = self.uris.choose(&mut rand::thread_rng()) {
                replace_url_path(base_url, uri)
            } else {
                base_url.to_string()
            }
        } else {
            base_url.to_string()
        };
        let mut query_parts: Vec<String> = Vec::new();
        if !self.request_query.is_empty() {
            let q = if self.request_query.contains(CHANNEL_TOKEN) {
                self.request_query.replace(CHANNEL_TOKEN, &blob_enc)
            } else {
                self.request_query.clone()
            };
            query_parts.push(q);
        }
        for (k, v) in &self.request_url_params {
            let val = if v.contains(CHANNEL_TOKEN) {
                v.replace(CHANNEL_TOKEN, &blob_enc)
            } else {
                percent_encode_str(v)
            };
            query_parts.push(format!("{}={}", percent_encode_str(k), val));
        }
        if !query_parts.is_empty() {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&query_parts.join("&"));
        }

        // Body: only the selected carrier receives the payload; other carriers keep their
        // fixed content (a header/query/cookie channel must not duplicate the blob in body).
        let carrier_kind = self
            .request_carrier()
            .map(|c| c.kind)
            .unwrap_or(RequestCarrierKind::RawBody);
        let body: Vec<u8> = match carrier_kind {
            RequestCarrierKind::FormParam => {
                let mut parts: Vec<String> = Vec::new();
                for (k, v) in &self.request_form_params {
                    if v.contains(CHANNEL_TOKEN) {
                        let val = v.replace(CHANNEL_TOKEN, &blob_enc);
                        parts.push(format!("{}={}", percent_encode_str(k), val));
                    } else {
                        parts.push(format!(
                            "{}={}",
                            percent_encode_str(k),
                            percent_encode_str(v)
                        ));
                    }
                }
                if parts.is_empty() {
                    format!("data={}", blob_enc).into_bytes()
                } else {
                    parts.join("&").into_bytes()
                }
            }
            RequestCarrierKind::RawBody => {
                if let Some(b) = replace_bytes(&self.request_body, token, &blob) {
                    b
                } else if self.request_body.is_empty() {
                    blob
                } else {
                    self.request_body.clone()
                }
            }
            _ => self.request_body.clone(),
        };

        // Headers: basic (optional) + profile overlay
        let mut headers: Vec<(String, String)> = Vec::new();
        if self.merge_basic_header {
            headers.extend_from_slice(basic_headers);
        }
        for (k, v) in &self.request_headers {
            let val = if v.contains(CHANNEL_TOKEN) {
                v.replace(CHANNEL_TOKEN, &blob_enc)
            } else {
                v.clone()
            };
            set_header(&mut headers, k, &val);
        }
        if self.enabled_random_user_agent {
            if let Some(ua) = self.random_user_agent_list.choose(&mut rand::thread_rng()) {
                set_header(&mut headers, "User-Agent", ua);
            }
        }
        // Cookies
        if !self.request_cookies.is_empty() {
            let cookie_val: Vec<String> = self
                .request_cookies
                .iter()
                .map(|(k, v)| {
                    if v.contains(CHANNEL_TOKEN) {
                        format!("{}={}", k, v.replace(CHANNEL_TOKEN, &blob_enc))
                    } else {
                        format!("{}={}", k, percent_encode_str(v))
                    }
                })
                .collect();
            let merged = match headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| v.clone())
            {
                Some(existing) if !existing.is_empty() => {
                    format!("{existing}; {}", cookie_val.join("; "))
                }
                _ => cookie_val.join("; "),
            };
            set_header(&mut headers, "Cookie", &merged);
        }
        if self.request_body_is_form
            && !headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            headers.push((
                "Content-Type".to_string(),
                "application/x-www-form-urlencoded".to_string(),
            ));
        }

        C2RequestParts {
            url,
            method: self.request_method.to_uppercase(),
            headers,
            body,
        }
    }

    fn strip_channel_appends(&self, mut channel: Vec<u8>) -> Vec<u8> {
        if !self.response_channel_start.is_empty() {
            if let Some(p) = find_sub(&channel, &self.response_channel_start) {
                channel = channel[p + self.response_channel_start.len()..].to_vec();
            }
        }
        if !self.response_channel_end.is_empty() {
            if let Some(p) = find_sub(&channel, &self.response_channel_end) {
                channel.truncate(p);
            }
        }
        channel
    }

    /// Extract the channel payload bytes from the raw HTTP response body.
    pub fn extract_response(&self, body: &[u8]) -> Result<Vec<u8>> {
        let token = CHANNEL_TOKEN.as_bytes();
        let token_pos = find_sub(&self.response_body, token).ok_or_else(|| {
            WsError::Codec(format!(
                "profile {} responseBody has no channel token",
                self.name
            ))
        })?;
        let mut prefix = Vec::new();
        prefix.extend_from_slice(&self.response_body_start);
        prefix.extend_from_slice(&self.response_body[..token_pos]);
        let mut suffix = Vec::new();
        suffix.extend_from_slice(&self.response_body[token_pos + token.len()..]);
        suffix.extend_from_slice(&self.response_body_end);

        let start = if prefix.is_empty() {
            0
        } else {
            let p = find_sub(body, &prefix)
                .ok_or_else(|| WsError::Codec("profile response prefix not found".into()))?;
            p + prefix.len()
        };
        let end = if suffix.is_empty() {
            body.len()
        } else {
            match find_sub(&body[start..], &suffix) {
                Some(p) => start + p,
                None => body.len(),
            }
        };
        let channel = body.get(start..end).unwrap_or(&[]).to_vec();
        Ok(self.strip_channel_appends(channel))
    }

    /// Extract the channel payload bytes from response headers, cookies, or body
    /// according to [`Self::response_channel`].
    pub fn extract_response_parts(
        &self,
        headers: &[(String, String)],
        cookies: &[String],
        body: &[u8],
    ) -> Result<Vec<u8>> {
        match &self.response_channel {
            ResponseChannelKind::Body => self.extract_response(body),
            ResponseChannelKind::Header(name) => {
                let (_, val) = headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(name))
                    .ok_or_else(|| {
                        WsError::Codec(format!(
                            "profile {} response header {name} not found",
                            self.name
                        ))
                    })?;
                Ok(self.strip_channel_appends(val.as_bytes().to_vec()))
            }
            ResponseChannelKind::Cookie(name) => {
                let val = extract_cookie_value(cookies, headers, name).ok_or_else(|| {
                    WsError::Codec(format!(
                        "profile {} response cookie {name} not found",
                        self.name
                    ))
                })?;
                let bytes = if val.as_bytes().contains(&b'%') {
                    url_decode_bytes(val.as_bytes())
                } else {
                    val.into_bytes()
                };
                Ok(self.strip_channel_appends(bytes))
            }
        }
    }

    /// Decode a raw body via the response decryption chain (convenience).
    pub fn decode_response(&self, body: &[u8]) -> Result<Vec<u8>> {
        let channel = self.extract_response(body)?;
        apply_decode(&self.response_chain, &self.keys, &channel)
    }

    /// Encode payload bytes through the request encryption chain (convenience).
    pub fn encode_request(&self, data: &[u8]) -> Result<Vec<u8>> {
        apply_encode(&self.request_chain, &self.keys, data)
    }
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

fn extract_origin(url_without_query: &str) -> Option<&str> {
    let scheme_end = url_without_query.find("://")?;
    let after_scheme = scheme_end + 3;
    match url_without_query[after_scheme..].find('/') {
        Some(rel_slash) => Some(&url_without_query[..after_scheme + rel_slash]),
        None => Some(url_without_query),
    }
}

fn resolve_uri_wildcard(uri: &str) -> String {
    let (path, query) = match uri.find('?') {
        Some(i) => (&uri[..i], &uri[i..]),
        None => (uri, ""),
    };
    let Some(prefix) = path.strip_suffix("/*") else {
        return uri.to_string();
    };
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::thread_rng();
    let mut seg = String::with_capacity(12);
    for _ in 0..12 {
        seg.push(CHARS[rng.gen_range(0..CHARS.len())] as char);
    }
    format!("{prefix}/{seg}{query}")
}

fn replace_url_path(base_url: &str, uri: &str) -> String {
    let (base_no_query, base_query) = match base_url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (base_url, None),
    };
    let resolved = resolve_uri_wildcard(uri);
    let normalized = if resolved.starts_with('/') {
        resolved
    } else {
        format!("/{resolved}")
    };
    let mut out = match extract_origin(base_no_query) {
        Some(origin) => format!("{origin}{normalized}"),
        None => normalized,
    };
    if let Some(q) = base_query {
        if !q.is_empty() {
            out.push(if out.contains('?') { '&' } else { '?' });
            out.push_str(q);
        }
    }
    out
}

fn extract_cookie_value(
    cookies: &[String],
    headers: &[(String, String)],
    name: &str,
) -> Option<String> {
    for raw in cookies {
        let first = raw.split(';').next().unwrap_or(raw);
        if let Some((k, v)) = first.split_once('=') {
            if k.trim() == name {
                return Some(v.trim().to_string());
            }
        }
    }
    for (hk, hv) in headers {
        if hk.eq_ignore_ascii_case("cookie") {
            for part in hv.split(';') {
                if let Some((k, v)) = part.split_once('=') {
                    if k.trim() == name {
                        return Some(v.trim().to_string());
                    }
                }
            }
        }
    }
    None
}

/// A `TrafficCodec` backed by a C2 profile's encryption chains.
/// Which HTTP carrier holds the `@@@CHANNEL` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestCarrierKind {
    RawBody,
    FormParam,
    UrlParam,
    QueryRaw,
    Header,
    Cookie,
}

/// Resolved request-channel carrier for a C2 profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestCarrier {
    pub kind: RequestCarrierKind,
    pub name: String,
    pub template: String,
}

/// Effective key material for a profile after applying user fallbacks.
#[derive(Debug, Clone, Default)]
pub struct ResolvedChainKeys {
    pub xor_key: Vec<u8>,
    pub rc4_key: Vec<u8>,
    pub aes128_key: Vec<u8>,
    pub aes256_key: Vec<u8>,
    pub aes256_iv: Vec<u8>,
    pub bind_key: String,
}

/// Parsed C2 profile execution context: holds the
/// profile, its chain pipeline, resolved request carrier and key material so the
/// client codec/channel and the payload generator share one pipeline view.
#[derive(Debug, Clone)]
pub struct C2ProfileContext {
    profile: Arc<C2Profile>,
}

impl C2ProfileContext {
    pub fn new(profile: Arc<C2Profile>) -> Self {
        Self { profile }
    }

    pub fn profile(&self) -> &C2Profile {
        &self.profile
    }

    pub fn request_chain(&self) -> &[ChainStep] {
        &self.profile.request_chain
    }

    pub fn response_chain(&self) -> &[ChainStep] {
        &self.profile.response_chain
    }

    /// Effective runtime keys: `staticVars` first, falling back to the shell's
    /// codec context key/bind key, then applying Godzilla-compatible derivations.
    pub fn effective_keys(&self, ctx: &CodecContext) -> ChainKeys {
        let mut keys = self.profile.keys.clone();
        if keys.xor_key.is_empty() {
            keys.xor_key = ctx.key.clone();
        }
        keys.xor_key = normalize_xor_key(&keys.xor_key);
        if keys.rc4_key.is_empty() {
            keys.rc4_key = keys.xor_key.clone();
        }
        keys.aes128_key = normalize_aes128_key(&keys.aes128_key);
        keys.aes256_key = normalize_aes256_key(&keys.aes256_key);
        keys.aes256_iv = normalize_aes256_iv(&keys.aes256_iv);
        if keys.bind_key.is_empty() {
            keys.bind_key = ctx.bind_key.clone();
        }
        keys
    }

    /// Resolve static keys with explicit user key/bind fallbacks (generator side)
    /// and validate that every key-using chain step has key material.
    pub fn resolve_keys(&self, user_key: &str, user_bind_key: &str) -> Result<ResolvedChainKeys> {
        let all: Vec<ChainStep> = self
            .request_chain()
            .iter()
            .chain(self.response_chain().iter())
            .copied()
            .collect();
        let uses = |pred: &dyn Fn(ChainStep) -> bool| all.iter().copied().any(pred);
        let uses_xor = uses(&|s| matches!(s, ChainStep::Xor | ChainStep::Rc4));
        let uses_aes128 = uses(&|s| matches!(s, ChainStep::Aes128));
        let uses_aes256 = uses(&|s| matches!(s, ChainStep::Aes256));

        let raw_xor = if !self.profile.keys.xor_key.is_empty() {
            self.profile.keys.xor_key.clone()
        } else {
            user_key.as_bytes().to_vec()
        };
        if uses_xor && raw_xor.is_empty() {
            return Err(WsError::Validation(format!(
                "profile '{}' uses xor/rc4 but has no staticVars.xorKey and no key was provided",
                self.profile.name
            )));
        }
        let xor_key = normalize_xor_key(&raw_xor);
        let rc4_key = if !self.profile.keys.rc4_key.is_empty() {
            self.profile.keys.rc4_key.clone()
        } else {
            xor_key.clone()
        };
        let mut bind_key = if !self.profile.keys.bind_key.is_empty() {
            self.profile.keys.bind_key.clone()
        } else {
            user_bind_key.to_string()
        };
        if bind_key.is_empty() {
            bind_key = "wsnext-bind-key!".to_string();
        }
        if uses_aes128 && self.profile.keys.aes128_key.is_empty() {
            return Err(WsError::Validation(format!(
                "profile '{}' uses aes128 but has no staticVars.aes128Key",
                self.profile.name
            )));
        }
        if uses_aes256
            && (self.profile.keys.aes256_key.is_empty() || self.profile.keys.aes256_iv.is_empty())
        {
            return Err(WsError::Validation(format!(
                "profile '{}' uses aes256 but is missing staticVars.aes256Key/aes256IV",
                self.profile.name
            )));
        }
        Ok(ResolvedChainKeys {
            xor_key,
            rc4_key,
            aes128_key: normalize_aes128_key(&self.profile.keys.aes128_key),
            aes256_key: normalize_aes256_key(&self.profile.keys.aes256_key),
            aes256_iv: normalize_aes256_iv(&self.profile.keys.aes256_iv),
            bind_key,
        })
    }

    /// Pick the request carrier that holds the `@@@CHANNEL` payload, mirroring the
    /// client-side `build_request` precedence.
    pub fn request_carrier(&self) -> Result<RequestCarrier> {
        pick_request_carrier(&self.profile)
    }
}

/// Pick the request carrier that holds the `@@@CHANNEL` payload, following Godzilla's
/// precedence: URL param -> query string -> header -> cookie -> form parameter -> raw body.
fn pick_request_carrier(p: &C2Profile) -> Result<RequestCarrier> {
    let token = CHANNEL_TOKEN;
    let body_text = String::from_utf8_lossy(&p.request_body).into_owned();
    if let Some((k, v)) = p.request_url_params.iter().find(|(_, v)| v.contains(token)) {
        return Ok(RequestCarrier {
            kind: RequestCarrierKind::UrlParam,
            name: k.clone(),
            template: v.clone(),
        });
    }
    if p.request_query.contains(token) {
        return Ok(RequestCarrier {
            kind: RequestCarrierKind::QueryRaw,
            name: String::new(),
            template: p.request_query.clone(),
        });
    }
    if let Some((k, v)) = p.request_headers.iter().find(|(_, v)| v.contains(token)) {
        return Ok(RequestCarrier {
            kind: RequestCarrierKind::Header,
            name: k.clone(),
            template: v.clone(),
        });
    }
    if let Some((k, v)) = p.request_cookies.iter().find(|(_, v)| v.contains(token)) {
        return Ok(RequestCarrier {
            kind: RequestCarrierKind::Cookie,
            name: k.clone(),
            template: v.clone(),
        });
    }
    if p.request_body_is_form {
        if let Some((k, v)) = p
            .request_form_params
            .iter()
            .find(|(_, v)| v.contains(token))
        {
            return Ok(RequestCarrier {
                kind: RequestCarrierKind::FormParam,
                name: k.clone(),
                template: v.clone(),
            });
        }
        if body_text.contains(token) {
            return Ok(RequestCarrier {
                kind: RequestCarrierKind::RawBody,
                name: String::new(),
                template: body_text,
            });
        }
        if p.request_body.is_empty() {
            return Ok(RequestCarrier {
                kind: RequestCarrierKind::FormParam,
                name: "data".to_string(),
                template: token.to_string(),
            });
        }
        return Ok(RequestCarrier {
            kind: RequestCarrierKind::RawBody,
            name: String::new(),
            template: body_text,
        });
    }
    if p.request_body.is_empty() || body_text.contains(token) {
        return Ok(RequestCarrier {
            kind: RequestCarrierKind::RawBody,
            name: String::new(),
            template: if body_text.contains(token) {
                body_text
            } else {
                token.to_string()
            },
        });
    }
    Err(WsError::Validation(
        "C2 profile request has no @@@CHANNEL carrier (body/form/query/url/header/cookie)"
            .to_string(),
    ))
}

pub struct ProfileCodec {
    context: C2ProfileContext,
}

impl ProfileCodec {
    pub fn new(profile: Arc<C2Profile>) -> Self {
        Self {
            context: C2ProfileContext::new(profile),
        }
    }

    pub fn profile(&self) -> &C2Profile {
        self.context.profile()
    }

    pub fn context(&self) -> &C2ProfileContext {
        &self.context
    }
}

impl TrafficCodec for ProfileCodec {
    fn id(&self) -> &'static str {
        "c2profile"
    }

    fn encode(&self, ctx: &CodecContext, data: &[u8]) -> Result<Vec<u8>> {
        let keys = self.context.effective_keys(ctx);
        apply_encode(self.context.request_chain(), &keys, data)
    }

    fn decode(&self, ctx: &CodecContext, data: &[u8]) -> Result<Vec<u8>> {
        let keys = self.context.effective_keys(ctx);
        apply_decode(self.context.response_chain(), &keys, data)
    }

    fn effective_bind_key(&self, ctx: &CodecContext) -> String {
        self.context.effective_keys(ctx).bind_key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROFILE: &str = r#"
supportPayload:
- JavaDynamicPayload
basicConfig:
  mergeBasicHeader: true
  mergeResponseCookie: true
staticVars:
  xorKey: "xor-key-01234567"
  aes128Key: "0123456789abcdef"
  aes256Key: "0123456789abcdef0123456789abcdef"
  aes256IV: "fedcba9876543210"
requestEncryptionChain: aes128->hex
responseDecryptionChain: base64->pngidat
request:
  requestMethod: POST
  requestQueryString: ''
  requestBodyEnum: FormParameters
  requestUrlParameters:
    id: "42"
  requestFormParameters:
    payload: "@@@CHANNEL"
  requestCookies:
    sid: "sess-1"
  requestHeaders:
    User-Agent:
    - TestAgent/1.0
  requestBody: "@@@CHANNEL"
response:
  responseBodyStartAppend: "PREFIX:"
  responseBody: "@@@CHANNEL"
  responseBodyEndAppend: ":SUFFIX"
"#;

    #[test]
    fn parse_profile_fields() {
        let p = C2Profile::parse("test", PROFILE).unwrap();
        assert_eq!(p.support_payloads, vec!["JavaDynamicPayload"]);
        assert_eq!(p.request_method, "POST");
        assert!(p.request_body_is_form);
        assert_eq!(
            p.request_url_params,
            vec![("id".to_string(), "42".to_string())]
        );
        assert_eq!(
            p.request_headers,
            vec![("User-Agent".to_string(), "TestAgent/1.0".to_string())]
        );
        assert_eq!(p.request_chain, vec![ChainStep::Aes128, ChainStep::Hex]);
        assert_eq!(
            p.response_chain,
            vec![ChainStep::Base64, ChainStep::PngIdat]
        );
        assert_eq!(p.response_body_start, b"PREFIX:");
        assert_eq!(p.response_body_end, b":SUFFIX");
    }

    #[test]
    fn codec_and_envelope_roundtrip() {
        let p = Arc::new(C2Profile::parse("test", PROFILE).unwrap());
        let codec = ProfileCodec::new(p.clone());
        let ctx = CodecContext::new(Vec::new(), "");
        let data = b"profile payload data 12345".to_vec();

        // Client -> server
        let encoded = codec.encode(&ctx, &data).unwrap();
        let parts = p.build_request(
            "https://example.test/end",
            &encoded,
            &[("X-Basic".into(), "1".into())],
        );
        assert_eq!(parts.method, "POST");
        assert!(parts.url.contains("id=42"));
        assert!(parts
            .headers
            .iter()
            .any(|(k, v)| k == "X-Basic" && v == "1"));
        assert!(parts
            .headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("User-Agent") && v == "TestAgent/1.0"));
        assert!(parts
            .headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("Cookie") && v.contains("sid=sess-1")));
        let body_str = String::from_utf8(parts.body).unwrap();
        assert!(body_str.starts_with("payload="));
        assert!(!body_str.contains(CHANNEL_TOKEN));

        // Server -> client: prefix + response-chain-encoded data + suffix
        let resp_channel = apply_encode(&p.response_chain, &p.keys, &data).unwrap();
        let mut http_body = b"PREFIX:".to_vec();
        http_body.extend_from_slice(&resp_channel);
        http_body.extend_from_slice(b":SUFFIX trailing");
        let extracted = p.extract_response(&http_body).unwrap();
        let decoded = codec.decode(&ctx, &extracted).unwrap();
        assert_eq!(decoded, data);
        assert_eq!(p.decode_response(&http_body).unwrap(), data);
    }

    #[test]
    fn raw_body_and_channel_markers() {
        let yaml = r#"
request:
  requestMethod: POST
  requestBodyEnum: RAW
  requestBody: "@@@CHANNEL"
  requestChannelStartAppend: "AAA"
  requestChannelEndAppend: "ZZZ"
response:
  responseBodyStartAppend: ""
  responseBody: "@@@CHANNEL"
  responseBodyEndAppend: ""
  responseChannelStartAppend: "START"
  responseChannelEndAppend: "END"
"#;
        let p = C2Profile::parse("raw", yaml).unwrap();
        let parts = p.build_request("https://example.test/a", b"XYZ", &[]);
        assert_eq!(parts.body, b"AAAXYZZZZ");
        let extracted = p.extract_response(b"junkSTARTpayloadENDjunk").unwrap();
        assert_eq!(extracted, b"payload");
    }

    #[test]
    fn form_body_without_channel_param_falls_back() {
        let yaml = r#"
request:
  requestBodyEnum: FormParameters
  requestFormParameters:
    a: "1"
  requestBody: "@@@CHANNEL"
"#;
        let p = C2Profile::parse("p", yaml).unwrap();
        let parts = p.build_request("https://e.test/x", b"BIN", &[]);
        assert_eq!(parts.body, b"BIN");
    }

    #[test]
    fn invalid_yaml_rejected() {
        assert!(C2Profile::parse("bad", "request: [unclosed").is_err());
        assert!(C2Profile::parse("bad2", "requestEncryptionChain: aes128->nope").is_err());
    }

    #[test]
    fn non_raw_channels_require_ascii_safe_chain_tail() {
        // Form-parameter request channel with a binary xor tail must be rejected.
        let bad_req = r#"
requestEncryptionChain: xor
responseDecryptionChain: xor
request:
  requestBodyEnum: FormParameters
  requestFormParameters:
    pass: "@@@CHANNEL"
response:
  responseBody: "@@@CHANNEL"
"#;
        assert!(C2Profile::parse("bad-form", bad_req).is_err());

        let good_req = r#"
requestEncryptionChain: xor->base64
responseDecryptionChain: xor
request:
  requestBodyEnum: FormParameters
  requestFormParameters:
    pass: "@@@CHANNEL"
response:
  responseBody: "@@@CHANNEL"
"#;
        assert!(C2Profile::parse("good-form", good_req).is_ok());

        // Header response channel requires an ASCII-safe response chain tail.
        let bad_resp = r#"
requestEncryptionChain: base64
responseDecryptionChain: xor
request:
  requestBody: "@@@CHANNEL"
response:
  responseHeaders:
    X-Data: "@@@CHANNEL"
"#;
        assert!(C2Profile::parse("bad-hdr", bad_resp).is_err());

        let good_resp = r#"
requestEncryptionChain: base64
responseDecryptionChain: xor->hex
request:
  requestBody: "@@@CHANNEL"
response:
  responseHeaders:
    X-Data: "@@@CHANNEL"
"#;
        assert!(C2Profile::parse("good-hdr", good_resp).is_ok());
    }

    #[test]
    fn parse_static_vars_rc4_and_bind_key_and_ctx_fallback() {
        let with_vars = r#"
staticVars:
  rc4Key: "prof-rc4"
  bindKey: "prof-bind"
requestEncryptionChain: rc4->base64->json
responseDecryptionChain: rc4->base64->json
"#;
        let p = Arc::new(C2Profile::parse("vars", with_vars).unwrap());
        assert_eq!(p.keys.rc4_key, b"prof-rc4");
        assert_eq!(p.keys.bind_key, "prof-bind");
        let codec = ProfileCodec::new(p);
        let empty_ctx = CodecContext::new(Vec::new(), "");
        let enc = codec.encode(&empty_ctx, b"secret-msg").unwrap();
        let v: serde_json::Value = serde_json::from_slice(&enc).unwrap();
        assert!(v.get("prof-bind").is_some());
        assert_eq!(codec.decode(&empty_ctx, &enc).unwrap(), b"secret-msg");

        // Chain-only profile falls back to CodecContext key and bind_key (and rc4 falls back to xor).
        let chain_only = r#"
requestEncryptionChain: rc4->base64->json
responseDecryptionChain: rc4->base64->json
"#;
        let p2 = Arc::new(C2Profile::parse("fallback", chain_only).unwrap());
        let codec2 = ProfileCodec::new(p2);
        let ctx = CodecContext::new(b"shell-secret".to_vec(), "shell-bind");
        let enc2 = codec2.encode(&ctx, b"hello").unwrap();
        let v2: serde_json::Value = serde_json::from_slice(&enc2).unwrap();
        assert!(v2.get("shell-bind").is_some());
        assert_eq!(codec2.decode(&ctx, &enc2).unwrap(), b"hello");

        // Profile xorKey serves as rc4Key fallback when rc4Key is omitted.
        let xor_only = r#"
staticVars:
  xorKey: "prof-xor"
requestEncryptionChain: rc4->hex
responseDecryptionChain: rc4->hex
"#;
        let p3 = Arc::new(C2Profile::parse("xor-fallback", xor_only).unwrap());
        let codec3 = ProfileCodec::new(p3);
        let enc3 = codec3.encode(&empty_ctx, b"abc").unwrap();
        let derived_key = crate::chain::normalize_xor_key(b"prof-xor");
        let direct = crate::chain::rc4_apply(&derived_key, b"abc").unwrap();
        assert_eq!(enc3, hex::encode(direct).into_bytes());
        assert_eq!(codec3.decode(&empty_ctx, &enc3).unwrap(), b"abc");
    }

    #[test]
    fn extract_response_parts_body_header_and_cookie() {
        let body_yaml = r#"
response:
  responseBodyStartAppend: "P:"
  responseBody: "@@@CHANNEL"
  responseBodyEndAppend: ":S"
  responseChannelStartAppend: "["
  responseChannelEndAppend: "]"
"#;
        let pb = C2Profile::parse("body", body_yaml).unwrap();
        assert_eq!(pb.response_channel, ResponseChannelKind::Body);
        assert_eq!(
            pb.extract_response_parts(&[], &[], b"P:[body-data]:S")
                .unwrap(),
            b"body-data"
        );

        let header_yaml = r#"
responseDecryptionChain: base64
response:
  responseHeaders:
    X-Resp-Data: "@@@CHANNEL"
  responseChannelStartAppend: "<"
  responseChannelEndAppend: ">"
"#;
        let ph = C2Profile::parse("hdr", header_yaml).unwrap();
        assert_eq!(
            ph.response_channel,
            ResponseChannelKind::Header("X-Resp-Data".into())
        );
        assert_eq!(
            ph.extract_response_parts(
                &[("x-resp-data".into(), "junk<hdr-val>tail".into())],
                &[],
                b""
            )
            .unwrap(),
            b"hdr-val"
        );
        assert!(ph.extract_response_parts(&[], &[], b"").is_err());

        let cookie_yaml = r#"
responseDecryptionChain: base64
response:
  responseCookies:
    session_data: "@@@CHANNEL"
  responseChannelStartAppend: "{"
  responseChannelEndAppend: "}"
"#;
        let pc = C2Profile::parse("ck", cookie_yaml).unwrap();
        assert_eq!(
            pc.response_channel,
            ResponseChannelKind::Cookie("session_data".into())
        );
        // Set-Cookie list takes priority and URL-decodes '%' sequences.
        assert_eq!(
            pc.extract_response_parts(
                &[("Cookie".into(), "session_data=from_hdr".into())],
                &["session_data=%7Bck%2Bval%3D%7D; Path=/; HttpOnly".into()],
                b"",
            )
            .unwrap(),
            b"ck+val="
        );
        // Falls back to Cookie header when cookies list has no match.
        assert_eq!(
            pc.extract_response_parts(
                &[("cookie".into(), "a=1; session_data={hdr_ck}; b=2".into())],
                &["other=xyz; Path=/".into()],
                b"",
            )
            .unwrap(),
            b"hdr_ck"
        );
        assert!(pc.extract_response_parts(&[], &[], b"").is_err());
    }

    #[test]
    fn parse_extended_profile_fields_and_defaults() {
        let full_yaml = r#"
basicConfig:
  enabledBalanceUris: true
  uris:
  - /login
  - /run
  - /api/*
  enabledBalanceProxys: true
  proxys:
  - http://127.0.0.1:8080
  - socks5://127.0.0.1:1088
  useHttpChunk: true
  httpChunkLen: 102400
request:
  requestMethod: POST
  enabledRandomUserAgent: true
  randomUserAgentList:
  - UA-Alpha/1.0
  - UA-Beta/2.0
  requestCheck: "GetParameter->loginName == admin"
response:
  responseCode: 201
"#;
        let p = C2Profile::parse("ext", full_yaml).unwrap();
        assert!(p.enabled_balance_uris);
        assert_eq!(p.uris, vec!["/login", "/run", "/api/*"]);
        assert!(p.enabled_balance_proxys);
        assert_eq!(
            p.proxys,
            vec!["http://127.0.0.1:8080", "socks5://127.0.0.1:1088"]
        );
        assert!(p.use_http_chunk);
        assert_eq!(p.http_chunk_len, 102400);
        assert!(p.enabled_random_user_agent);
        assert_eq!(
            p.random_user_agent_list,
            vec!["UA-Alpha/1.0", "UA-Beta/2.0"]
        );
        assert_eq!(p.response_code, 201);
        assert_eq!(p.request_check(), "GetParameter->loginName == admin");

        let minimal = C2Profile::parse("defaults", PROFILE).unwrap();
        assert!(!minimal.enabled_balance_uris);
        assert!(minimal.uris.is_empty());
        assert!(!minimal.enabled_balance_proxys);
        assert!(minimal.proxys.is_empty());
        assert!(!minimal.use_http_chunk);
        assert_eq!(minimal.http_chunk_len, 0);
        assert!(!minimal.enabled_random_user_agent);
        assert!(minimal.random_user_agent_list.is_empty());
        assert_eq!(minimal.response_code, 0);
        assert_eq!(minimal.request_check(), "");
    }

    #[test]
    fn random_user_agent_override_and_insert() {
        let single_override = r#"
request:
  enabledRandomUserAgent: true
  randomUserAgentList:
  - CustomUA/9.9
  requestHeaders:
    User-Agent:
    - StaticUA/1.0
"#;
        let p = C2Profile::parse("ua-override", single_override).unwrap();
        let parts = p.build_request("http://127.0.0.1/api", b"hi", &[]);
        let uas: Vec<&str> = parts
            .headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(uas, vec!["CustomUA/9.9"]);

        let single_insert = r#"
request:
  enabledRandomUserAgent: true
  randomUserAgentList:
  - InsertedUA/1.0
"#;
        let p2 = C2Profile::parse("ua-insert", single_insert).unwrap();
        let parts2 = p2.build_request("http://127.0.0.1/api", b"hi", &[]);
        assert!(parts2
            .headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("user-agent") && v == "InsertedUA/1.0"));

        let multi_yaml = r#"
request:
  enabledRandomUserAgent: true
  randomUserAgentList:
  - UA-One
  - UA-Two
  - UA-Three
"#;
        let p3 = C2Profile::parse("ua-multi", multi_yaml).unwrap();
        for _ in 0..20 {
            let parts3 = p3.build_request("http://127.0.0.1/api", b"hi", &[]);
            let ua = parts3
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
                .map(|(_, v)| v.as_str())
                .unwrap();
            assert!(["UA-One", "UA-Two", "UA-Three"].contains(&ua));
        }

        let disabled_yaml = r#"
request:
  enabledRandomUserAgent: false
  randomUserAgentList:
  - ShouldNotBeUsed
  requestHeaders:
    User-Agent:
    - KeepStatic/1.0
"#;
        let p4 = C2Profile::parse("ua-off", disabled_yaml).unwrap();
        let parts4 = p4.build_request("http://127.0.0.1/api", b"hi", &[]);
        assert!(parts4
            .headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("user-agent") && v == "KeepStatic/1.0"));
    }

    #[test]
    fn balance_uris_replace_path_and_wildcard() {
        let yaml = r#"
basicConfig:
  enabledBalanceUris: true
  uris:
  - /login
  - /run
request:
  requestQueryString: "q=1"
  requestUrlParameters:
    id: "42"
"#;
        let p = C2Profile::parse("uri-bal", yaml).unwrap();
        for _ in 0..20 {
            let parts =
                p.build_request("https://example.test:8443/old/path?orig=yes", b"body", &[]);
            assert!(
                parts.url == "https://example.test:8443/login?orig=yes&q=1&id=42"
                    || parts.url == "https://example.test:8443/run?orig=yes&q=1&id=42",
                "unexpected url: {}",
                parts.url
            );
        }

        let wildcard_yaml = r#"
basicConfig:
  enabledBalanceUris: true
  uris:
  - /api/*
request:
  requestQueryString: "k=v"
"#;
        let pw = C2Profile::parse("uri-wild", wildcard_yaml).unwrap();
        let parts = pw.build_request("http://127.0.0.1:8080/orig?a=1", b"body", &[]);
        let rest = parts
            .url
            .strip_prefix("http://127.0.0.1:8080/api/")
            .expect("prefix preserved");
        let seg = rest.strip_suffix("?a=1&k=v").expect("query preserved");
        assert_eq!(seg.len(), 12);
        assert!(seg.bytes().all(|b| b.is_ascii_alphanumeric()));

        let root_wild_yaml = r#"
basicConfig:
  enabledBalanceUris: true
  uris:
  - /*
"#;
        let prw = C2Profile::parse("uri-root-wild", root_wild_yaml).unwrap();
        let parts2 = prw.build_request("http://127.0.0.1:8080/orig", b"body", &[]);
        let seg2 = parts2
            .url
            .strip_prefix("http://127.0.0.1:8080/")
            .expect("origin preserved");
        assert_eq!(seg2.len(), 12);
        assert!(seg2.bytes().all(|b| b.is_ascii_alphanumeric()));

        let disabled_yaml = r#"
basicConfig:
  enabledBalanceUris: false
  uris:
  - /should-not-replace
"#;
        let pd = C2Profile::parse("uri-off", disabled_yaml).unwrap();
        let parts3 = pd.build_request("http://127.0.0.1:8080/keep", b"body", &[]);
        assert_eq!(parts3.url, "http://127.0.0.1:8080/keep");
    }

    #[test]
    fn pick_balance_proxy_toggle() {
        let off = C2Profile::parse(
            "px-off",
            r#"
basicConfig:
  enabledBalanceProxys: false
  proxys:
  - http://127.0.0.1:8080
"#,
        )
        .unwrap();
        assert_eq!(off.pick_balance_proxy(), None);

        let empty = C2Profile::parse(
            "px-empty",
            r#"
basicConfig:
  enabledBalanceProxys: true
  proxys: []
"#,
        )
        .unwrap();
        assert_eq!(empty.pick_balance_proxy(), None);

        let on = C2Profile::parse(
            "px-on",
            r#"
basicConfig:
  enabledBalanceProxys: true
  proxys:
  - http://127.0.0.1:8080
  - socks5://127.0.0.1:1088
"#,
        )
        .unwrap();
        for _ in 0..20 {
            let picked = on.pick_balance_proxy().expect("proxy selected");
            assert!(picked == "http://127.0.0.1:8080" || picked == "socks5://127.0.0.1:1088");
        }
    }

    #[test]
    fn core_config_retry_defaults_and_validation() {
        let default = C2Profile::parse("def", "response:\n  responseCode: 0\n").unwrap();
        assert!(default.enabled_err_retry);
        assert_eq!(default.err_retry_num, 5);

        let custom = C2Profile::parse(
            "custom",
            "coreConfig:\n  enabledErrRetry: true\n  errRetryNum: 10\n",
        )
        .unwrap();
        assert!(custom.enabled_err_retry);
        assert_eq!(custom.err_retry_num, 10);

        // Godzilla rejects out-of-range retry counts while enabled.
        assert!(C2Profile::parse(
            "bad-hi",
            "coreConfig:\n  enabledErrRetry: true\n  errRetryNum: 3001\n",
        )
        .is_err());
        assert!(C2Profile::parse(
            "bad-neg",
            "coreConfig:\n  enabledErrRetry: true\n  errRetryNum: -1\n",
        )
        .is_err());

        // Disabled retry ignores the count and is clamped to the safe range.
        let disabled = C2Profile::parse(
            "off",
            "coreConfig:\n  enabledErrRetry: false\n  errRetryNum: 9999\n",
        )
        .unwrap();
        assert!(!disabled.enabled_err_retry);
        assert_eq!(disabled.err_retry_num, 3000);
    }

    #[test]
    fn check_response_code_validation() {
        let skip = C2Profile::parse("rc-skip", "response:\n  responseCode: 0\n").unwrap();
        assert!(skip.check_response_code(200).is_ok());
        assert!(skip.check_response_code(404).is_ok());
        assert!(skip.check_response_code(500).is_ok());

        let exact = C2Profile::parse("rc-200", "response:\n  responseCode: 200\n").unwrap();
        assert!(exact.check_response_code(200).is_ok());
        assert!(matches!(
            exact.check_response_code(201),
            Err(WsError::Transport(_))
        ));
        assert!(matches!(
            exact.check_response_code(404),
            Err(WsError::Transport(_))
        ));
    }
}
