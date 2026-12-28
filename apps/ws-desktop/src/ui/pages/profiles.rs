//! TrafficProfile / C2Profile management page: master-detail list with a structured
//! Godzilla-style form editor and a synced raw-YAML editor.

use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui};

use crate::backend::{C2ProfileDoc, C2ProfileSummary, PendingResult};
use crate::ui::components::{
    danger_button, error_banner, ghost_button, primary_button, secondary_button, status_badge,
    underline_tab, BadgeTone,
};
use crate::ui::pages::{
    compact_toolbar, copy_with_toast, ctrl_f_pressed, hline, numbered_code_area, responsive_bar,
    save_page_state, search_input_focusable, take_page_state, vline, CodeAreaSpec, CodeLang,
};
use crate::ui::state::{DesktopAppState, UiEvent};
use crate::ui::theme::{self, metrics, Palette};

const STATE_KEY: &str = "page:profiles";
const CHANNEL_TOKEN: &str = "@@@CHANNEL";

const CHAIN_STEPS: &[&str] = &[
    "raw",
    "base64",
    "hex",
    "url",
    "xor",
    "rc4",
    "aes128",
    "aes256",
    "gzip",
    "json",
    "form",
    "xml",
    "datauri",
    "pngidat",
    "gifdata",
    "pdfstream",
    "pngpixels",
];

const CHAIN_PRESETS: &[(&str, &str)] = &[
    ("xor → gzip → base64 → json", "xor->gzip->base64->json"),
    ("xor → base64", "xor->base64"),
    ("xor → hex", "xor->hex"),
    ("rc4 → base64 → json", "rc4->base64->json"),
    ("aes128 → hex", "aes128->hex"),
    ("aes256 → base64", "aes256->base64"),
    ("base64 → pngidat", "base64->pngidat"),
    ("xor", "xor"),
    ("base64", "base64"),
    ("raw", "raw"),
];

const NEW_PROFILE_TEMPLATE: &str = concat!(
    "supportPayload:\n",
    "  - java\n",
    "requestEncryptionChain: xor->base64\n",
    "responseDecryptionChain: xor->base64\n",
    "staticVars:\n",
    "  xorKey: \"0123456789abcdef\"\n",
    "request:\n",
    "  requestMethod: POST\n",
    "  requestBody: \"@@@CHANNEL\"\n",
    "response:\n",
    "  responseCode: 200\n",
    "  responseBody: \"@@@CHANNEL\"\n",
);

const EXTRA_SAMPLES: &[(&str, &str)] = &[
    (
        "xor_raw",
        concat!(
            "supportPayload:\n",
            "  - java\n",
            "requestEncryptionChain: xor\n",
            "responseDecryptionChain: xor\n",
            "staticVars:\n",
            "  xorKey: \"689d8c242be5f6f0\"\n",
            "request:\n",
            "  requestMethod: POST\n",
            "  requestHeaders:\n",
            "    Content-Type: application/octet-stream\n",
            "  requestBody: \"@@@CHANNEL\"\n",
            "response:\n",
            "  responseCode: 200\n",
            "  responseBody: \"@@@CHANNEL\"\n",
        ),
    ),
    (
        "aes128_hex_png_form",
        concat!(
            "supportPayload:\n",
            "  - java\n",
            "requestEncryptionChain: aes128->hex\n",
            "responseDecryptionChain: base64->pngidat\n",
            "staticVars:\n",
            "  aes128Key: \"0123456789abcdef\"\n",
            "request:\n",
            "  requestMethod: POST\n",
            "  requestBodyEnum: FormParameters\n",
            "  requestFormParameters:\n",
            "    payload: \"@@@CHANNEL\"\n",
            "  requestHeaders:\n",
            "    User-Agent: Mozilla/5.0\n",
            "response:\n",
            "  responseCode: 200\n",
            "  responseBodyStartAppend: \"PREFIX:\"\n",
            "  responseBody: \"@@@CHANNEL\"\n",
            "  responseBodyEndAppend: \":SUFFIX\"\n",
        ),
    ),
    (
        "xor_header_hex",
        concat!(
            "supportPayload:\n",
            "  - java\n",
            "requestEncryptionChain: xor->hex\n",
            "responseDecryptionChain: xor->base64\n",
            "staticVars:\n",
            "  xorKey: \"0123456789abcdef\"\n",
            "request:\n",
            "  requestMethod: POST\n",
            "  requestBody: \"\"\n",
            "  requestHeaders:\n",
            "    X-Data: \"@@@CHANNEL\"\n",
            "response:\n",
            "  responseCode: 200\n",
            "  responseHeaders:\n",
            "    X-Result: \"@@@CHANNEL\"\n",
        ),
    ),
    (
        "rc4_json",
        concat!(
            "supportPayload:\n",
            "  - java\n",
            "requestEncryptionChain: rc4->base64->json\n",
            "responseDecryptionChain: rc4->base64->json\n",
            "staticVars:\n",
            "  rc4Key: \"rc4-key-01234567\"\n",
            "  bindKey: \"session-data\"\n",
            "request:\n",
            "  requestMethod: POST\n",
            "  requestBody: \"@@@CHANNEL\"\n",
            "response:\n",
            "  responseCode: 200\n",
            "  responseBody: \"@@@CHANNEL\"\n",
        ),
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum EditorTab {
    #[default]
    Form,
    Yaml,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ReqChannelKind {
    #[default]
    RawBody,
    FormParam,
    QueryString,
    UrlParam,
    Header,
    Cookie,
}

impl ReqChannelKind {
    const ALL: [ReqChannelKind; 6] = [
        ReqChannelKind::RawBody,
        ReqChannelKind::FormParam,
        ReqChannelKind::QueryString,
        ReqChannelKind::UrlParam,
        ReqChannelKind::Header,
        ReqChannelKind::Cookie,
    ];

    fn label(self) -> &'static str {
        match self {
            ReqChannelKind::RawBody => "请求体原始 Body",
            ReqChannelKind::FormParam => "表单参数 POST Form",
            ReqChannelKind::QueryString => "查询字符串 Query",
            ReqChannelKind::UrlParam => "URL 参数",
            ReqChannelKind::Header => "请求头 Header",
            ReqChannelKind::Cookie => "请求 Cookie",
        }
    }

    fn needs_name(self) -> bool {
        matches!(
            self,
            ReqChannelKind::FormParam
                | ReqChannelKind::UrlParam
                | ReqChannelKind::Header
                | ReqChannelKind::Cookie
        )
    }

    fn default_name(self) -> &'static str {
        match self {
            ReqChannelKind::FormParam => "pass",
            ReqChannelKind::UrlParam => "id",
            ReqChannelKind::Header => "X-Data",
            ReqChannelKind::Cookie => "sid",
            ReqChannelKind::RawBody | ReqChannelKind::QueryString => "",
        }
    }

    fn is_ascii_channel(self) -> bool {
        self != ReqChannelKind::RawBody
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum RespChannelKind {
    #[default]
    Body,
    Header,
    Cookie,
}

impl RespChannelKind {
    const ALL: [RespChannelKind; 3] = [
        RespChannelKind::Body,
        RespChannelKind::Header,
        RespChannelKind::Cookie,
    ];

    fn label(self) -> &'static str {
        match self {
            RespChannelKind::Body => "响应体 Body",
            RespChannelKind::Header => "响应头 Header",
            RespChannelKind::Cookie => "响应 Cookie",
        }
    }

    fn needs_name(self) -> bool {
        self != RespChannelKind::Body
    }

    fn default_name(self) -> &'static str {
        match self {
            RespChannelKind::Header => "X-Result",
            RespChannelKind::Cookie => "session_data",
            RespChannelKind::Body => "",
        }
    }
}

fn default_response_code() -> String {
    "200".to_string()
}

fn default_request_method() -> String {
    "POST".to_string()
}

/// Structured representation of a Godzilla-compatible C2 profile (form <-> YAML).
#[derive(Debug, Clone)]
struct ProfileForm {
    support_payloads: String,
    request_method: String,
    request_chain: Vec<String>,
    response_chain: Vec<String>,

    xor_key: String,
    rc4_key: String,
    aes128_key: String,
    aes256_key: String,
    aes256_iv: String,
    bind_key: String,

    req_kind: ReqChannelKind,
    req_name: String,
    req_template: String,
    req_body_fixed: String,
    req_start_append: String,
    req_end_append: String,
    req_headers: Vec<(String, String)>,
    req_cookies: Vec<(String, String)>,
    req_url_params: Vec<(String, String)>,
    req_form_params: Vec<(String, String)>,

    resp_kind: RespChannelKind,
    resp_name: String,
    response_code: String,
    resp_body_template: String,
    resp_body_start: String,
    resp_body_end: String,
    resp_start_append: String,
    resp_end_append: String,
    resp_headers: Vec<(String, String)>,
    resp_cookies: Vec<(String, String)>,

    request_check: String,
    merge_basic_header: bool,
    merge_response_cookie: bool,
    random_ua_enabled: bool,
    random_ua_list: String,
    balance_uris_enabled: bool,
    balance_uris: String,
    balance_proxys_enabled: bool,
    balance_proxys: String,
    use_http_chunk: bool,
    http_chunk_len: String,
    enabled_err_retry: bool,
    err_retry_num: String,
}

impl Default for ProfileForm {
    fn default() -> Self {
        Self {
            support_payloads: "java".to_string(),
            request_method: default_request_method(),
            request_chain: vec!["xor".to_string(), "base64".to_string()],
            response_chain: vec!["xor".to_string(), "base64".to_string()],
            xor_key: String::new(),
            rc4_key: String::new(),
            aes128_key: String::new(),
            aes256_key: String::new(),
            aes256_iv: String::new(),
            bind_key: String::new(),
            req_kind: ReqChannelKind::RawBody,
            req_name: String::new(),
            req_template: CHANNEL_TOKEN.to_string(),
            req_body_fixed: String::new(),
            req_start_append: String::new(),
            req_end_append: String::new(),
            req_headers: Vec::new(),
            req_cookies: Vec::new(),
            req_url_params: Vec::new(),
            req_form_params: Vec::new(),
            resp_kind: RespChannelKind::Body,
            resp_name: String::new(),
            response_code: default_response_code(),
            resp_body_template: CHANNEL_TOKEN.to_string(),
            resp_body_start: String::new(),
            resp_body_end: String::new(),
            resp_start_append: String::new(),
            resp_end_append: String::new(),
            resp_headers: Vec::new(),
            resp_cookies: Vec::new(),
            request_check: String::new(),
            merge_basic_header: true,
            merge_response_cookie: true,
            random_ua_enabled: false,
            random_ua_list: String::new(),
            balance_uris_enabled: false,
            balance_uris: String::new(),
            balance_proxys_enabled: false,
            balance_proxys: String::new(),
            use_http_chunk: false,
            http_chunk_len: String::new(),
            enabled_err_retry: true,
            err_retry_num: "5".to_string(),
        }
    }
}

fn yaml_scalar_text(v: Option<&serde_yaml::Value>) -> Option<String> {
    match v? {
        serde_yaml::Value::String(s) => Some(s.clone()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        serde_yaml::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn yaml_bytes_text(v: Option<&serde_yaml::Value>) -> Option<String> {
    match v? {
        serde_yaml::Value::String(s) => Some(s.clone()),
        serde_yaml::Value::Sequence(seq) => {
            let bytes: Vec<u8> = seq
                .iter()
                .filter_map(|x| x.as_u64().map(|n| n as u8))
                .collect();
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        other => yaml_scalar_text(Some(other)),
    }
}

fn yaml_pairs(v: Option<&serde_yaml::Value>) -> Vec<(String, String)> {
    let Some(serde_yaml::Value::Mapping(m)) = v else {
        return Vec::new();
    };
    m.iter()
        .filter_map(|(k, val)| {
            let key = yaml_scalar_text(Some(k))?;
            let value = match val {
                serde_yaml::Value::Sequence(seq) => {
                    yaml_scalar_text(seq.first()).unwrap_or_default()
                }
                other => yaml_scalar_text(Some(other)).unwrap_or_default(),
            };
            Some((key, value))
        })
        .collect()
}

fn take_channel_pair(rows: &mut Vec<(String, String)>) -> Option<(String, String)> {
    let idx = rows.iter().position(|(_, v)| v.contains(CHANNEL_TOKEN))?;
    Some(rows.remove(idx))
}

fn yaml_str(s: &str) -> serde_yaml::Value {
    serde_yaml::Value::String(s.to_string())
}

fn yaml_map(rows: &[(String, String)]) -> serde_yaml::Mapping {
    let mut m = serde_yaml::Mapping::new();
    for (k, v) in rows {
        let k = k.trim();
        if k.is_empty() {
            continue;
        }
        m.insert(yaml_str(k), yaml_str(v));
    }
    m
}

fn split_chain(spec: &str) -> Vec<String> {
    let s = spec.trim();
    if s.is_empty() {
        return vec!["raw".to_string()];
    }
    s.split("->")
        .map(|p| p.trim().to_ascii_lowercase())
        .filter(|p| !p.is_empty())
        .collect()
}

fn chain_spec(steps: &[String]) -> String {
    let steps: Vec<&str> = steps
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if steps.is_empty() {
        "raw".to_string()
    } else {
        steps.join("->")
    }
}

fn split_items(s: &str) -> Vec<String> {
    s.split(['\n', ',', ';'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

impl ProfileForm {
    fn from_yaml(yaml: &str) -> Result<Self, String> {
        let root: serde_yaml::Value =
            serde_yaml::from_str(yaml).map_err(|e| format!("YAML 解析失败: {e}"))?;
        if !root.is_mapping() {
            return Err("YAML 根节点必须是映射".to_string());
        }
        let req = root.get("request");
        let resp = root.get("response");
        let basic = root.get("basicConfig");
        let sv = root.get("staticVars");

        let mut f = ProfileForm::default();
        if let Some(seq) = root.get("supportPayload").and_then(|v| v.as_sequence()) {
            let items: Vec<String> = seq
                .iter()
                .filter_map(|x| yaml_scalar_text(Some(x)))
                .filter(|s| !s.is_empty())
                .collect();
            if !items.is_empty() {
                f.support_payloads = items.join(", ");
            }
        }
        f.request_method = yaml_scalar_text(req.and_then(|r| r.get("requestMethod")))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(default_request_method);
        f.request_chain =
            split_chain(&yaml_scalar_text(root.get("requestEncryptionChain")).unwrap_or_default());
        f.response_chain =
            split_chain(&yaml_scalar_text(root.get("responseDecryptionChain")).unwrap_or_default());

        f.xor_key = yaml_bytes_text(sv.and_then(|v| v.get("xorKey"))).unwrap_or_default();
        f.rc4_key = yaml_bytes_text(sv.and_then(|v| v.get("rc4Key"))).unwrap_or_default();
        f.aes128_key = yaml_bytes_text(sv.and_then(|v| v.get("aes128Key"))).unwrap_or_default();
        f.aes256_key = yaml_bytes_text(sv.and_then(|v| v.get("aes256Key"))).unwrap_or_default();
        f.aes256_iv = yaml_bytes_text(sv.and_then(|v| v.get("aes256IV"))).unwrap_or_default();
        f.bind_key = yaml_scalar_text(sv.and_then(|v| v.get("bindKey"))).unwrap_or_default();

        // Request channel: mirrors the Godzilla carrier precedence.
        let body_text = yaml_bytes_text(req.and_then(|r| r.get("requestBody")))
            .unwrap_or_else(|| CHANNEL_TOKEN.to_string());
        let body_is_form = yaml_scalar_text(req.and_then(|r| r.get("requestBodyEnum")))
            .map(|s| s.eq_ignore_ascii_case("FormParameters"))
            .unwrap_or(false);
        let query =
            yaml_scalar_text(req.and_then(|r| r.get("requestQueryString"))).unwrap_or_default();
        let mut headers = yaml_pairs(req.and_then(|r| r.get("requestHeaders")));
        let mut cookies = yaml_pairs(req.and_then(|r| r.get("requestCookies")));
        let mut url_params = yaml_pairs(req.and_then(|r| r.get("requestUrlParameters")));
        let mut form_params = yaml_pairs(req.and_then(|r| r.get("requestFormParameters")));

        if let Some((k, v)) = take_channel_pair(&mut url_params) {
            f.req_kind = ReqChannelKind::UrlParam;
            f.req_name = k;
            f.req_template = v;
            f.req_body_fixed = if body_text == CHANNEL_TOKEN {
                String::new()
            } else {
                body_text
            };
        } else if query.contains(CHANNEL_TOKEN) {
            f.req_kind = ReqChannelKind::QueryString;
            f.req_template = query;
            f.req_body_fixed = if body_text == CHANNEL_TOKEN {
                String::new()
            } else {
                body_text
            };
        } else if let Some((k, v)) = take_channel_pair(&mut headers) {
            f.req_kind = ReqChannelKind::Header;
            f.req_name = k;
            f.req_template = v;
            f.req_body_fixed = if body_text == CHANNEL_TOKEN {
                String::new()
            } else {
                body_text
            };
        } else if let Some((k, v)) = take_channel_pair(&mut cookies) {
            f.req_kind = ReqChannelKind::Cookie;
            f.req_name = k;
            f.req_template = v;
            f.req_body_fixed = if body_text == CHANNEL_TOKEN {
                String::new()
            } else {
                body_text
            };
        } else if body_is_form {
            if let Some((k, v)) = take_channel_pair(&mut form_params) {
                f.req_kind = ReqChannelKind::FormParam;
                f.req_name = k;
                f.req_template = v;
            } else if body_text.contains(CHANNEL_TOKEN) {
                f.req_kind = ReqChannelKind::RawBody;
                f.req_template = body_text;
            } else {
                f.req_kind = ReqChannelKind::FormParam;
                f.req_name = "data".to_string();
                f.req_template = CHANNEL_TOKEN.to_string();
            }
            f.req_body_fixed = String::new();
        } else {
            f.req_kind = ReqChannelKind::RawBody;
            f.req_template = if body_text.is_empty() {
                CHANNEL_TOKEN.to_string()
            } else {
                body_text
            };
        }
        f.req_headers = headers;
        f.req_cookies = cookies;
        f.req_url_params = url_params;
        f.req_form_params = form_params;
        f.req_start_append = yaml_bytes_text(req.and_then(|r| r.get("requestChannelStartAppend")))
            .unwrap_or_default();
        f.req_end_append =
            yaml_bytes_text(req.and_then(|r| r.get("requestChannelEndAppend"))).unwrap_or_default();

        // Response channel.
        let resp_body = yaml_bytes_text(resp.and_then(|r| r.get("responseBody")))
            .unwrap_or_else(|| CHANNEL_TOKEN.to_string());
        let mut resp_headers = yaml_pairs(resp.and_then(|r| r.get("responseHeaders")));
        let mut resp_cookies = yaml_pairs(resp.and_then(|r| r.get("responseCookies")));
        if let Some((k, v)) = take_channel_pair(&mut resp_headers) {
            f.resp_kind = RespChannelKind::Header;
            f.resp_name = k;
            f.resp_body_template = if v.is_empty() {
                CHANNEL_TOKEN.to_string()
            } else {
                v
            };
        } else if let Some((k, v)) = take_channel_pair(&mut resp_cookies) {
            f.resp_kind = RespChannelKind::Cookie;
            f.resp_name = k;
            f.resp_body_template = if v.is_empty() {
                CHANNEL_TOKEN.to_string()
            } else {
                v
            };
        } else {
            f.resp_kind = RespChannelKind::Body;
            f.resp_body_template = if resp_body.is_empty() {
                CHANNEL_TOKEN.to_string()
            } else {
                resp_body
            };
        }
        f.resp_headers = resp_headers;
        f.resp_cookies = resp_cookies;
        f.response_code =
            yaml_scalar_text(resp.and_then(|r| r.get("responseCode"))).unwrap_or_default();
        f.resp_body_start = yaml_bytes_text(resp.and_then(|r| r.get("responseBodyStartAppend")))
            .unwrap_or_default();
        f.resp_body_end =
            yaml_bytes_text(resp.and_then(|r| r.get("responseBodyEndAppend"))).unwrap_or_default();
        f.resp_start_append =
            yaml_bytes_text(resp.and_then(|r| r.get("responseChannelStartAppend")))
                .unwrap_or_default();
        f.resp_end_append = yaml_bytes_text(resp.and_then(|r| r.get("responseChannelEndAppend")))
            .unwrap_or_default();

        f.request_check =
            yaml_scalar_text(req.and_then(|r| r.get("requestCheck"))).unwrap_or_default();
        f.merge_basic_header = basic
            .and_then(|b| b.get("mergeBasicHeader"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        f.merge_response_cookie = basic
            .and_then(|b| b.get("mergeResponseCookie"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        f.random_ua_enabled = req
            .and_then(|r| r.get("enabledRandomUserAgent"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        f.random_ua_list = root_lines(req.and_then(|r| r.get("randomUserAgentList")));
        f.balance_uris_enabled = basic
            .and_then(|b| b.get("enabledBalanceUris"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        f.balance_uris = root_lines(basic.and_then(|b| b.get("uris")));
        f.balance_proxys_enabled = basic
            .and_then(|b| b.get("enabledBalanceProxys"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        f.balance_proxys = root_lines(basic.and_then(|b| b.get("proxys")));
        f.use_http_chunk = basic
            .and_then(|b| b.get("useHttpChunk"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        f.http_chunk_len =
            yaml_scalar_text(basic.and_then(|b| b.get("httpChunkLen"))).unwrap_or_default();
        let core = root.get("coreConfig");
        f.enabled_err_retry = core
            .and_then(|c| c.get("enabledErrRetry"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        f.err_retry_num = yaml_scalar_text(core.and_then(|c| c.get("errRetryNum")))
            .unwrap_or_else(|| "5".to_string());
        Ok(f)
    }

    fn to_yaml(&self, name: &str) -> String {
        let mut root = serde_yaml::Mapping::new();
        if !name.trim().is_empty() {
            root.insert(yaml_str("name"), yaml_str(name.trim()));
        }
        let payloads = split_items(&self.support_payloads);
        if !payloads.is_empty() {
            root.insert(
                yaml_str("supportPayload"),
                serde_yaml::Value::Sequence(payloads.into_iter().map(|s| yaml_str(&s)).collect()),
            );
        }
        root.insert(
            yaml_str("requestEncryptionChain"),
            yaml_str(&chain_spec(&self.request_chain)),
        );
        root.insert(
            yaml_str("responseDecryptionChain"),
            yaml_str(&chain_spec(&self.response_chain)),
        );

        let mut sv = serde_yaml::Mapping::new();
        for (k, v) in [
            ("xorKey", &self.xor_key),
            ("rc4Key", &self.rc4_key),
            ("aes128Key", &self.aes128_key),
            ("aes256Key", &self.aes256_key),
            ("aes256IV", &self.aes256_iv),
            ("bindKey", &self.bind_key),
        ] {
            if !v.is_empty() {
                sv.insert(yaml_str(k), yaml_str(v));
            }
        }
        if !sv.is_empty() {
            root.insert(yaml_str("staticVars"), serde_yaml::Value::Mapping(sv));
        }

        // ---- request ----
        let mut req = serde_yaml::Mapping::new();
        let method = if self.request_method.trim().is_empty() {
            "POST"
        } else {
            self.request_method.trim()
        };
        req.insert(yaml_str("requestMethod"), yaml_str(method));
        let mut headers = self.req_headers.clone();
        let mut cookies = self.req_cookies.clone();
        let mut url_params = self.req_url_params.clone();
        let mut form_params = self.req_form_params.clone();
        let ch_name = |name: &str, default: &str| -> String {
            let n = name.trim();
            if n.is_empty() {
                default.to_string()
            } else {
                n.to_string()
            }
        };
        let ch_tmpl = |tmpl: &str| -> String {
            if tmpl.is_empty() {
                CHANNEL_TOKEN.to_string()
            } else {
                tmpl.to_string()
            }
        };
        match self.req_kind {
            ReqChannelKind::RawBody => {
                let tmpl = ch_tmpl(&self.req_template);
                req.insert(yaml_str("requestBodyEnum"), yaml_str("RAW"));
                req.insert(yaml_str("requestBody"), yaml_str(&tmpl));
            }
            ReqChannelKind::FormParam => {
                req.insert(yaml_str("requestBodyEnum"), yaml_str("FormParameters"));
                form_params.push((
                    ch_name(&self.req_name, ReqChannelKind::FormParam.default_name()),
                    ch_tmpl(&self.req_template),
                ));
                req.insert(yaml_str("requestBody"), yaml_str(&self.req_body_fixed));
            }
            ReqChannelKind::QueryString => {
                req.insert(yaml_str("requestBody"), yaml_str(&self.req_body_fixed));
                req.insert(
                    yaml_str("requestQueryString"),
                    yaml_str(&ch_tmpl(&self.req_template)),
                );
            }
            ReqChannelKind::UrlParam => {
                req.insert(yaml_str("requestBody"), yaml_str(&self.req_body_fixed));
                url_params.push((
                    ch_name(&self.req_name, ReqChannelKind::UrlParam.default_name()),
                    ch_tmpl(&self.req_template),
                ));
            }
            ReqChannelKind::Header => {
                req.insert(yaml_str("requestBody"), yaml_str(&self.req_body_fixed));
                headers.push((
                    ch_name(&self.req_name, ReqChannelKind::Header.default_name()),
                    ch_tmpl(&self.req_template),
                ));
            }
            ReqChannelKind::Cookie => {
                req.insert(yaml_str("requestBody"), yaml_str(&self.req_body_fixed));
                cookies.push((
                    ch_name(&self.req_name, ReqChannelKind::Cookie.default_name()),
                    ch_tmpl(&self.req_template),
                ));
            }
        }
        let put_map = |m: &mut serde_yaml::Mapping, key: &str, rows: &[(String, String)]| {
            let map = yaml_map(rows);
            if !map.is_empty() {
                m.insert(yaml_str(key), serde_yaml::Value::Mapping(map));
            }
        };
        put_map(&mut req, "requestUrlParameters", &url_params);
        put_map(&mut req, "requestFormParameters", &form_params);
        put_map(&mut req, "requestHeaders", &headers);
        put_map(&mut req, "requestCookies", &cookies);
        if !self.req_start_append.is_empty() {
            req.insert(
                yaml_str("requestChannelStartAppend"),
                yaml_str(&self.req_start_append),
            );
        }
        if !self.req_end_append.is_empty() {
            req.insert(
                yaml_str("requestChannelEndAppend"),
                yaml_str(&self.req_end_append),
            );
        }
        if self.random_ua_enabled {
            req.insert(
                yaml_str("enabledRandomUserAgent"),
                serde_yaml::Value::Bool(true),
            );
            let uas = split_items(&self.random_ua_list);
            if !uas.is_empty() {
                req.insert(
                    yaml_str("randomUserAgentList"),
                    serde_yaml::Value::Sequence(uas.into_iter().map(|s| yaml_str(&s)).collect()),
                );
            }
        }
        if !self.request_check.trim().is_empty() {
            req.insert(
                yaml_str("requestCheck"),
                yaml_str(self.request_check.trim()),
            );
        }
        root.insert(yaml_str("request"), serde_yaml::Value::Mapping(req));

        // ---- response ----
        let mut resp = serde_yaml::Mapping::new();
        if let Ok(code) = self.response_code.trim().parse::<u64>() {
            resp.insert(
                yaml_str("responseCode"),
                serde_yaml::Value::Number(code.into()),
            );
        }
        let mut resp_headers = self.resp_headers.clone();
        let mut resp_cookies = self.resp_cookies.clone();
        match self.resp_kind {
            RespChannelKind::Body => {
                resp.insert(
                    yaml_str("responseBody"),
                    yaml_str(&ch_tmpl(&self.resp_body_template)),
                );
            }
            RespChannelKind::Header => {
                resp_headers.push((
                    ch_name(&self.resp_name, RespChannelKind::Header.default_name()),
                    ch_tmpl(&self.resp_body_template),
                ));
            }
            RespChannelKind::Cookie => {
                resp_cookies.push((
                    ch_name(&self.resp_name, RespChannelKind::Cookie.default_name()),
                    ch_tmpl(&self.resp_body_template),
                ));
            }
        }
        if !self.resp_body_start.is_empty() {
            resp.insert(
                yaml_str("responseBodyStartAppend"),
                yaml_str(&self.resp_body_start),
            );
        }
        if !self.resp_body_end.is_empty() {
            resp.insert(
                yaml_str("responseBodyEndAppend"),
                yaml_str(&self.resp_body_end),
            );
        }
        if !self.resp_start_append.is_empty() {
            resp.insert(
                yaml_str("responseChannelStartAppend"),
                yaml_str(&self.resp_start_append),
            );
        }
        if !self.resp_end_append.is_empty() {
            resp.insert(
                yaml_str("responseChannelEndAppend"),
                yaml_str(&self.resp_end_append),
            );
        }
        put_map(&mut resp, "responseHeaders", &resp_headers);
        put_map(&mut resp, "responseCookies", &resp_cookies);
        root.insert(yaml_str("response"), serde_yaml::Value::Mapping(resp));

        // ---- basicConfig ----
        let mut basic = serde_yaml::Mapping::new();
        basic.insert(
            yaml_str("mergeBasicHeader"),
            serde_yaml::Value::Bool(self.merge_basic_header),
        );
        basic.insert(
            yaml_str("mergeResponseCookie"),
            serde_yaml::Value::Bool(self.merge_response_cookie),
        );
        let uris = split_items(&self.balance_uris);
        if self.balance_uris_enabled || !uris.is_empty() {
            basic.insert(
                yaml_str("enabledBalanceUris"),
                serde_yaml::Value::Bool(self.balance_uris_enabled),
            );
            basic.insert(
                yaml_str("uris"),
                serde_yaml::Value::Sequence(uris.iter().map(|s| yaml_str(s)).collect()),
            );
        }
        let proxys = split_items(&self.balance_proxys);
        if self.balance_proxys_enabled || !proxys.is_empty() {
            basic.insert(
                yaml_str("enabledBalanceProxys"),
                serde_yaml::Value::Bool(self.balance_proxys_enabled),
            );
            basic.insert(
                yaml_str("proxys"),
                serde_yaml::Value::Sequence(proxys.iter().map(|s| yaml_str(s)).collect()),
            );
        }
        if self.use_http_chunk || !self.http_chunk_len.trim().is_empty() {
            basic.insert(
                yaml_str("useHttpChunk"),
                serde_yaml::Value::Bool(self.use_http_chunk),
            );
            if let Ok(n) = self.http_chunk_len.trim().parse::<u64>() {
                basic.insert(
                    yaml_str("httpChunkLen"),
                    serde_yaml::Value::Number(n.into()),
                );
            }
        }
        root.insert(yaml_str("basicConfig"), serde_yaml::Value::Mapping(basic));

        // Godzilla coreConfig: load-balancer retry attempts.
        let mut core = serde_yaml::Mapping::new();
        core.insert(
            yaml_str("enabledErrRetry"),
            serde_yaml::Value::Bool(self.enabled_err_retry),
        );
        let attempts = self
            .err_retry_num
            .trim()
            .parse::<u64>()
            .unwrap_or(5)
            .min(3000);
        core.insert(
            yaml_str("errRetryNum"),
            serde_yaml::Value::Number(attempts.into()),
        );
        root.insert(yaml_str("coreConfig"), serde_yaml::Value::Mapping(core));

        serde_yaml::to_string(&serde_yaml::Value::Mapping(root))
            .unwrap_or_else(|_| self.to_yaml_fallback())
    }

    fn to_yaml_fallback(&self) -> String {
        format!(
            "requestEncryptionChain: {}\nresponseDecryptionChain: {}\n",
            chain_spec(&self.request_chain),
            chain_spec(&self.response_chain)
        )
    }

    fn request_channel_is_ascii_safe(&self) -> bool {
        if !self.req_kind.is_ascii_channel() {
            return true;
        }
        let last = self.request_chain.last().map(|s| s.trim()).unwrap_or("raw");
        matches!(last, "base64" | "hex" | "url")
    }

    fn response_channel_is_ascii_safe(&self) -> bool {
        if !self.resp_kind.needs_name() {
            return true;
        }
        let last = self
            .response_chain
            .last()
            .map(|s| s.trim())
            .unwrap_or("raw");
        matches!(last, "base64" | "hex" | "url")
    }
}

fn root_lines(v: Option<&serde_yaml::Value>) -> String {
    let Some(seq) = v.and_then(|x| x.as_sequence()) else {
        return String::new();
    };
    seq.iter()
        .filter_map(|x| yaml_scalar_text(Some(x)))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StaticVarKey {
    XorKey,
    Rc4Key,
    Aes128Key,
    Aes256Key,
    Aes256Iv,
    BindKey,
}

impl StaticVarKey {
    const ALL: [StaticVarKey; 6] = [
        StaticVarKey::XorKey,
        StaticVarKey::Rc4Key,
        StaticVarKey::Aes128Key,
        StaticVarKey::Aes256Key,
        StaticVarKey::Aes256Iv,
        StaticVarKey::BindKey,
    ];

    fn yaml_name(self) -> &'static str {
        match self {
            StaticVarKey::XorKey => "xorKey",
            StaticVarKey::Rc4Key => "rc4Key",
            StaticVarKey::Aes128Key => "aes128Key",
            StaticVarKey::Aes256Key => "aes256Key",
            StaticVarKey::Aes256Iv => "aes256IV",
            StaticVarKey::BindKey => "bindKey",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            StaticVarKey::XorKey => "16+ chars",
            StaticVarKey::Rc4Key => "可留空沿用 xorKey",
            StaticVarKey::Aes128Key => "16 bytes",
            StaticVarKey::Aes256Key => "32 bytes",
            StaticVarKey::Aes256Iv => "16 bytes",
            StaticVarKey::BindKey => "wsnext-bind-key!",
        }
    }

    fn byte_hint(self, byte_len: usize, palette: &Palette) -> (String, egui::Color32) {
        match self {
            StaticVarKey::XorKey => {
                if byte_len == 0 {
                    (
                        "留空沿用目标密钥（推荐 ≥16 B）".to_string(),
                        palette.text_muted,
                    )
                } else if byte_len < 16 {
                    (format!("{byte_len} B · MD5 派生"), palette.warning)
                } else {
                    (format!("{byte_len} B"), palette.text_muted)
                }
            }
            StaticVarKey::Rc4Key => {
                if byte_len == 0 {
                    ("留空沿用 xorKey".to_string(), palette.text_muted)
                } else {
                    (format!("{byte_len} B"), palette.text_muted)
                }
            }
            StaticVarKey::Aes128Key => {
                if byte_len == 0 {
                    (
                        "留空沿用目标密钥（推荐 16 B）".to_string(),
                        palette.text_muted,
                    )
                } else if byte_len == 16 {
                    ("16 B".to_string(), palette.text_muted)
                } else {
                    (format!("{byte_len} B · MD5→16 B"), palette.warning)
                }
            }
            StaticVarKey::Aes256Iv => {
                if byte_len == 0 {
                    (
                        "留空使用默认 IV（推荐 16 B）".to_string(),
                        palette.text_muted,
                    )
                } else if byte_len == 16 {
                    ("16 B".to_string(), palette.text_muted)
                } else {
                    (format!("{byte_len} B · MD5→16 B"), palette.warning)
                }
            }
            StaticVarKey::Aes256Key => {
                if byte_len == 0 {
                    (
                        "留空沿用目标密钥（推荐 32 B）".to_string(),
                        palette.text_muted,
                    )
                } else if byte_len == 32 {
                    ("32 B".to_string(), palette.text_muted)
                } else {
                    (format!("{byte_len} B · MD5→32 B"), palette.warning)
                }
            }
            StaticVarKey::BindKey => {
                if byte_len == 0 {
                    ("留空使用默认绑定键".to_string(), palette.text_muted)
                } else {
                    (format!("{byte_len} B"), palette.text_muted)
                }
            }
        }
    }
}

fn required_static_keys(request_chain: &[String], response_chain: &[String]) -> Vec<&'static str> {
    let mut need_xor = false;
    let mut need_rc4 = false;
    let mut need_aes128 = false;
    let mut need_aes256 = false;
    let mut need_bind = false;

    for step in request_chain.iter().chain(response_chain.iter()) {
        match step.trim().to_ascii_lowercase().as_str() {
            "xor" => need_xor = true,
            "rc4" => need_rc4 = true,
            "aes128" => need_aes128 = true,
            "aes256" => need_aes256 = true,
            "json" | "form" | "xml" => need_bind = true,
            _ => {}
        }
    }

    let mut out = Vec::new();
    if need_xor {
        out.push("xorKey");
    }
    if need_rc4 {
        out.push("rc4Key");
    }
    if need_aes128 {
        out.push("aes128Key");
    }
    if need_aes256 {
        out.push("aes256Key");
        out.push("aes256IV");
    }
    if need_bind {
        out.push("bindKey");
    }
    out
}

impl ProfileForm {
    fn required_static_keys(&self) -> Vec<&'static str> {
        required_static_keys(&self.request_chain, &self.response_chain)
    }

    fn key_value(&self, key: StaticVarKey) -> &str {
        match key {
            StaticVarKey::XorKey => &self.xor_key,
            StaticVarKey::Rc4Key => &self.rc4_key,
            StaticVarKey::Aes128Key => &self.aes128_key,
            StaticVarKey::Aes256Key => &self.aes256_key,
            StaticVarKey::Aes256Iv => &self.aes256_iv,
            StaticVarKey::BindKey => &self.bind_key,
        }
    }

    fn key_value_mut(&mut self, key: StaticVarKey) -> &mut String {
        match key {
            StaticVarKey::XorKey => &mut self.xor_key,
            StaticVarKey::Rc4Key => &mut self.rc4_key,
            StaticVarKey::Aes128Key => &mut self.aes128_key,
            StaticVarKey::Aes256Key => &mut self.aes256_key,
            StaticVarKey::Aes256Iv => &mut self.aes256_iv,
            StaticVarKey::BindKey => &mut self.bind_key,
        }
    }

    fn visible_static_keys(&self, show_all: bool) -> Vec<StaticVarKey> {
        if show_all {
            return StaticVarKey::ALL.to_vec();
        }
        let req = self.required_static_keys();
        StaticVarKey::ALL
            .into_iter()
            .filter(|k| req.contains(&k.yaml_name()) || !self.key_value(*k).is_empty())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingSwitch {
    SavedProfile(String),
    Preset { name: String, body: String },
    NewBlank,
    NewFromTemplate { name: String, body: String },
    DuplicateSaved(String),
}

impl PendingSwitch {
    fn label(&self) -> String {
        match self {
            PendingSwitch::SavedProfile(name) => format!("配置 \"{name}\""),
            PendingSwitch::Preset { name, .. } => format!("预设 \"{name}\""),
            PendingSwitch::NewBlank => "新建配置".to_string(),
            PendingSwitch::NewFromTemplate { name, .. } => format!("新建 \"{name}\""),
            PendingSwitch::DuplicateSaved(name) => format!("复制 \"{name}\""),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PostGetAction {
    #[default]
    Edit,
    Duplicate,
    Export,
}

fn next_custom_name(existing: &[String]) -> String {
    let mut n = existing.len() + 1;
    loop {
        let cand = format!("custom_{n}");
        if !existing.iter().any(|p| p == &cand) {
            return cand;
        }
        n += 1;
    }
}

fn unique_profile_name(existing: &[String], base: &str) -> String {
    let stem = base.trim();
    let prefix = if stem.is_empty() { "custom" } else { stem };
    let first = format!("{prefix}_copy");
    if !existing.iter().any(|p| p == &first) {
        return first;
    }
    for i in 2..1000 {
        let cand = format!("{prefix}_copy_{i}");
        if !existing.iter().any(|p| p == &cand) {
            return cand;
        }
    }
    first
}

fn export_yaml_dialog(state: &mut DesktopAppState, suggested_name: &str, body: &str) {
    if body.is_empty() {
        return;
    }
    let fname = if suggested_name.trim().is_empty() {
        "profile.yaml".to_string()
    } else {
        format!("{}.yaml", suggested_name.trim())
    };
    if let Some(path) = rfd::FileDialog::new()
        .set_title("导出 C2Profile YAML")
        .set_file_name(&fname)
        .save_file()
    {
        match std::fs::write(&path, body.as_bytes()) {
            Ok(_) => state.toast_success(format!("已导出至 {}", path.display())),
            Err(e) => state.toast_error(format!("导出失败: {e}")),
        }
    }
}

#[derive(Default)]
struct ProfilesPageState {
    initialized: bool,
    profiles: Vec<String>,
    filter_text: String,

    active_name: String,
    yaml_body: String,
    original_body: String,
    dirty: bool,
    viewing_sample: bool,
    wrap_lines: bool,
    confirm_delete: Option<String>,
    pending_switch: Option<PendingSwitch>,
    switch_after_save: Option<PendingSwitch>,
    post_get_action: PostGetAction,

    editor_tab: EditorTab,
    form: Option<ProfileForm>,
    form_parse_error: Option<String>,
    show_all_keys: bool,

    last_summary: Option<C2ProfileSummary>,
    error_message: Option<String>,

    pending_list: Option<PendingResult<Vec<String>>>,
    pending_get: Option<PendingResult<C2ProfileDoc>>,
    pending_validate: Option<PendingResult<C2ProfileSummary>>,
    pending_save: Option<PendingResult<C2ProfileSummary>>,
    pending_delete: Option<PendingResult<bool>>,
}

impl ProfilesPageState {
    fn sync_form_from_yaml(&mut self) {
        match ProfileForm::from_yaml(&self.yaml_body) {
            Ok(f) => {
                self.form = Some(f);
                self.form_parse_error = None;
            }
            Err(err) => {
                self.form = None;
                self.form_parse_error = Some(err);
            }
        }
    }

    /// Dirty switch guard: records `pending_switch` instead of discarding edits when `dirty`.
    fn guard_or_take_switch(&mut self, target: PendingSwitch) -> Option<PendingSwitch> {
        if self.dirty {
            self.pending_switch = Some(target);
            None
        } else {
            self.pending_switch = None;
            Some(target)
        }
    }

    fn request_switch(&mut self, target: PendingSwitch, state: &mut DesktopAppState) {
        if let Some(immediate) = self.guard_or_take_switch(target) {
            self.apply_switch(immediate, state);
        }
    }

    fn apply_switch(&mut self, target: PendingSwitch, state: &mut DesktopAppState) {
        self.pending_switch = None;
        self.switch_after_save = None;
        match target {
            PendingSwitch::SavedProfile(name) => {
                self.post_get_action = PostGetAction::Edit;
                self.active_name = name.clone();
                self.viewing_sample = false;
                self.pending_get = Some(state.backend.get_c2_profile(name));
            }
            PendingSwitch::DuplicateSaved(name) => {
                self.post_get_action = PostGetAction::Duplicate;
                self.pending_get = Some(state.backend.get_c2_profile(name));
            }
            PendingSwitch::Preset { name, body } => {
                self.active_name = name.clone();
                self.yaml_body = body.clone();
                self.original_body = body.clone();
                self.dirty = false;
                self.viewing_sample = true;
                self.error_message = None;
                self.last_summary = None;
                self.sync_form_from_yaml();
                self.pending_validate = Some(state.backend.validate_c2_profile(name, body));
            }
            PendingSwitch::NewBlank => {
                let next_name = next_custom_name(&self.profiles);
                self.active_name = next_name.clone();
                self.yaml_body = NEW_PROFILE_TEMPLATE.to_string();
                self.original_body = self.yaml_body.clone();
                self.dirty = true;
                self.viewing_sample = false;
                self.error_message = None;
                self.last_summary = None;
                self.editor_tab = EditorTab::Form;
                self.sync_form_from_yaml();
                self.pending_validate = Some(
                    state
                        .backend
                        .validate_c2_profile(next_name, self.yaml_body.clone()),
                );
            }
            PendingSwitch::NewFromTemplate { name, body } => {
                self.active_name = name.clone();
                self.yaml_body = body.clone();
                self.original_body = body.clone();
                self.dirty = true;
                self.viewing_sample = false;
                self.error_message = None;
                self.last_summary = None;
                self.editor_tab = EditorTab::Form;
                self.sync_form_from_yaml();
                self.pending_validate = Some(state.backend.validate_c2_profile(name, body));
            }
        }
    }
}

pub fn render(ui: &mut Ui, state: &mut DesktopAppState) {
    let mut page = take_page_state::<ProfilesPageState>(state, STATE_KEY);

    if !page.initialized {
        page.initialized = true;
        page.pending_list = Some(state.backend.list_c2_profiles());
    }

    poll_pending(state, &mut page);

    // Support Ctrl+S quick save when editor has valid name + body
    if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S))
        && !page.active_name.trim().is_empty()
        && !page.yaml_body.trim().is_empty()
        && page.pending_save.is_none()
    {
        let name = page.active_name.trim().to_string();
        page.pending_save = Some(state.backend.save_c2_profile(name, page.yaml_body.clone()));
    }

    let palette = state.palette();

    if let Some(err) = page.error_message.clone() {
        Frame::NONE
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                if error_banner(ui, &palette, &err) {
                    page.error_message = None;
                }
            });
    }

    if let Some(target_del) = page.confirm_delete.clone() {
        Frame::NONE
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                Frame::NONE
                    .fill(palette.danger_soft)
                    .stroke(Stroke::new(
                        metrics::STROKE_UI,
                        palette.danger.linear_multiply(0.55),
                    ))
                    .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("确认删除流量配置 \"{target_del}\" 吗？"))
                                    .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                                    .color(palette.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if secondary_button(ui, &palette, "取消").clicked() {
                                    page.confirm_delete = None;
                                }
                                if danger_button(ui, &palette, "确认删除").clicked() {
                                    page.pending_delete =
                                        Some(state.backend.delete_c2_profile(target_del));
                                    page.confirm_delete = None;
                                }
                            });
                        });
                    });
            });
    }

    let avail_w = ui.available_width();
    let avail_h = ui.available_height().max(320.0);

    if avail_w >= 760.0 {
        let orig_spacing = ui.spacing().item_spacing;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let left_w = (avail_w * 0.23)
                .clamp(224.0, 276.0)
                .min((avail_w - 380.0).max(180.0));
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.spacing_mut().item_spacing = orig_spacing;
                    render_left_sidebar(ui, &palette, state, &mut page, avail_h, None);
                },
            );
            vline(ui, &palette);
            ui.allocate_ui_with_layout(
                egui::vec2((avail_w - left_w - 1.0).max(320.0), avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.spacing_mut().item_spacing = orig_spacing;
                    render_editor_pane(ui, &palette, state, &mut page, Some(avail_h), 180.0);
                },
            );
        });
    } else {
        egui::ScrollArea::vertical()
            .id_salt("profiles_compact_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                render_left_sidebar(ui, &palette, state, &mut page, 220.0, Some(156.0));
                hline(ui, &palette);
                render_editor_pane(ui, &palette, state, &mut page, None, 360.0);
            });
    }

    save_page_state(state, STATE_KEY, page);
}

fn poll_pending(state: &mut DesktopAppState, page: &mut ProfilesPageState) {
    if let Some(res) = PendingResult::poll_slot(&mut page.pending_list) {
        match res {
            Ok(list) => {
                page.profiles = list.clone();
                page.error_message = None;
                if page.active_name.is_empty() && page.yaml_body.is_empty() {
                    if let Some(first) = list.first().cloned() {
                        page.post_get_action = PostGetAction::Edit;
                        page.active_name = first.clone();
                        page.pending_get = Some(state.backend.get_c2_profile(first));
                    } else if let Some(sample) =
                        state.backend.sample_c2_profiles().into_iter().next()
                    {
                        page.active_name = sample.name.clone();
                        page.yaml_body = sample.body.clone();
                        page.original_body = sample.body.clone();
                        page.dirty = false;
                        page.viewing_sample = true;
                        page.sync_form_from_yaml();
                        page.pending_validate =
                            Some(state.backend.validate_c2_profile(sample.name, sample.body));
                    }
                }
            }
            Err(e) => {
                page.error_message = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_get) {
        let action = std::mem::take(&mut page.post_get_action);
        match res {
            Ok(doc) => match action {
                PostGetAction::Edit => {
                    page.active_name = doc.name.clone();
                    page.yaml_body = doc.body.clone();
                    page.original_body = doc.body.clone();
                    page.dirty = false;
                    page.viewing_sample = false;
                    page.error_message = None;
                    page.sync_form_from_yaml();
                    page.pending_validate =
                        Some(state.backend.validate_c2_profile(doc.name, doc.body));
                }
                PostGetAction::Duplicate => {
                    let copy_name = unique_profile_name(&page.profiles, &doc.name);
                    page.active_name = copy_name.clone();
                    page.yaml_body = doc.body.clone();
                    page.original_body = doc.body.clone();
                    page.dirty = true;
                    page.viewing_sample = false;
                    page.error_message = None;
                    page.last_summary = None;
                    page.editor_tab = EditorTab::Form;
                    page.sync_form_from_yaml();
                    page.pending_validate =
                        Some(state.backend.validate_c2_profile(copy_name, doc.body));
                }
                PostGetAction::Export => {
                    export_yaml_dialog(state, &doc.name, &doc.body);
                }
            },
            Err(e) => {
                page.error_message = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_validate) {
        match res {
            Ok(summary) => {
                page.last_summary = Some(summary);
            }
            Err(e) => {
                page.error_message = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_save) {
        match res {
            Ok(summary) => {
                page.dirty = false;
                page.viewing_sample = false;
                page.original_body = page.yaml_body.clone();
                page.error_message = None;
                let saved_name = summary.name.clone();
                page.last_summary = Some(summary);
                state.toast_success(format!("流量配置 \"{saved_name}\" 已校验并保存"));
                page.pending_list = Some(state.backend.list_c2_profiles());
                state.emit_event(UiEvent::RefreshC2Profiles);
                if let Some(next_target) = page.switch_after_save.take() {
                    page.apply_switch(next_target, state);
                }
            }
            Err(e) => {
                if let Some(queued) = page.switch_after_save.take() {
                    page.pending_switch = Some(queued);
                }
                page.error_message = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_delete) {
        match res {
            Ok(removed) => {
                if removed {
                    state.toast_success("已删除流量配置");
                    page.active_name.clear();
                    page.yaml_body.clear();
                    page.original_body.clear();
                    page.last_summary = None;
                    page.form = None;
                    page.form_parse_error = None;
                    page.dirty = false;
                    page.viewing_sample = false;
                    page.pending_switch = None;
                    page.switch_after_save = None;
                } else {
                    state.toast_warning("未找到要删除的配置");
                }
                page.pending_list = Some(state.backend.list_c2_profiles());
                state.emit_event(UiEvent::RefreshC2Profiles);
            }
            Err(e) => {
                page.error_message = Some(e.to_string());
            }
        }
    }
}

fn render_left_sidebar(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut ProfilesPageState,
    avail_h: f32,
    scroll_cap: Option<f32>,
) {
    Frame::NONE.fill(palette.bg_elevated).show(ui, |ui| {
        ui.set_min_height(avail_h);
        ui.spacing_mut().item_spacing.y = 0.0;

        // Flat elevated header strip matching toolbar_strip height (TOOLBAR_H) + 1px bottom hairline
        let pad_y = ((metrics::TOOLBAR_H - metrics::CONTROL_H) * 0.5)
            .round()
            .clamp(1.0, 6.0) as i8;
        let inner_min_h = (metrics::TOOLBAR_H - f32::from(pad_y) * 2.0).max(metrics::CONTROL_H);
        let hdr_resp = Frame::NONE
            .fill(palette.bg_elevated)
            .inner_margin(Margin::symmetric(8, pad_y))
            .show(ui, |ui| {
                let w = ui.available_width();
                if w.is_finite() && w > 0.0 {
                    ui.set_min_width(w);
                }
                ui.set_min_height(inner_min_h);
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                ui.horizontal(|ui| {
                    ui.set_height(metrics::CONTROL_H);
                    ui.label(
                        RichText::new("配置列表")
                            .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                            .color(palette.text_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button(ui, palette, "刷新")
                            .on_hover_text("重新加载已保存的流量配置")
                            .clicked()
                            && page.pending_list.is_none()
                        {
                            page.pending_list = Some(state.backend.list_c2_profiles());
                        }
                        if primary_button(ui, palette, "新建")
                            .on_hover_text("新建空白流量配置")
                            .clicked()
                        {
                            page.request_switch(PendingSwitch::NewBlank, state);
                        }
                    });
                });
            });
        let hr = hdr_resp.response.rect;
        ui.painter().line_segment(
            [
                egui::pos2(hr.left(), hr.bottom()),
                egui::pos2(hr.right(), hr.bottom()),
            ],
            Stroke::new(metrics::STROKE_UI, palette.divider),
        );

        Frame::NONE
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                let focus_search = ctrl_f_pressed(ui);
                let search_w = ui.available_width().max(120.0);
                search_input_focusable(
                    ui,
                    &mut page.filter_text,
                    search_w,
                    "过滤配置与预设...",
                    focus_search,
                );
            });

        let q = page.filter_text.trim().to_ascii_lowercase();
        let filtered_saved: Vec<String> = page
            .profiles
            .iter()
            .filter(|n| q.is_empty() || n.to_ascii_lowercase().contains(&q))
            .cloned()
            .collect();

        let mut all_samples = state.backend.sample_c2_profiles();
        for (name, body) in EXTRA_SAMPLES {
            if !all_samples.iter().any(|s| s.name == *name) {
                all_samples.push(C2ProfileDoc {
                    name: (*name).to_string(),
                    body: (*body).to_string(),
                });
            }
        }
        let filtered_samples: Vec<C2ProfileDoc> = all_samples
            .into_iter()
            .filter(|s| !page.profiles.iter().any(|n| n == &s.name))
            .filter(|s| q.is_empty() || s.name.to_ascii_lowercase().contains(&q))
            .collect();

        let scroll_h = scroll_cap.unwrap_or_else(|| ui.available_height().max(120.0));
        egui::ScrollArea::vertical()
            .id_salt("profiles_sidebar_scroll")
            .max_height(scroll_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let item_w = ui.available_width().max(96.0);
                profile_sidebar_section_header(ui, palette, "已保存配置", filtered_saved.len());

                if filtered_saved.is_empty() {
                    let empty_msg = if q.is_empty() {
                        "暂无已保存配置"
                    } else {
                        "无匹配已保存配置"
                    };
                    Frame::NONE
                        .inner_margin(Margin {
                            left: 16,
                            right: 12,
                            top: 4,
                            bottom: 6,
                        })
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(empty_msg)
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        });
                } else {
                    for name in filtered_saved {
                        let selected = !page.viewing_sample && page.active_name == name;
                        let is_dirty = selected && page.dirty;
                        let resp =
                            sidebar_profile_item(ui, palette, item_w, &name, selected, is_dirty);
                        if resp.clicked() && !selected {
                            page.request_switch(PendingSwitch::SavedProfile(name.clone()), state);
                        }
                        resp.context_menu(|ui| {
                            if ui.button("载入编辑").clicked() {
                                if !selected || !page.dirty {
                                    page.request_switch(
                                        PendingSwitch::SavedProfile(name.clone()),
                                        state,
                                    );
                                }
                                ui.close_menu();
                            }
                            if ui.button("复制为新配置").clicked() {
                                if selected {
                                    let copy_name = unique_profile_name(&page.profiles, &name);
                                    page.request_switch(
                                        PendingSwitch::NewFromTemplate {
                                            name: copy_name,
                                            body: page.yaml_body.clone(),
                                        },
                                        state,
                                    );
                                } else {
                                    page.request_switch(
                                        PendingSwitch::DuplicateSaved(name.clone()),
                                        state,
                                    );
                                }
                                ui.close_menu();
                            }
                            if ui.button("导出 YAML...").clicked() {
                                if selected {
                                    export_yaml_dialog(state, &name, &page.yaml_body);
                                } else {
                                    page.post_get_action = PostGetAction::Export;
                                    page.pending_get =
                                        Some(state.backend.get_c2_profile(name.clone()));
                                }
                                ui.close_menu();
                            }
                            if ui.button("复制名称").clicked() {
                                copy_with_toast(state, name.clone());
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui
                                .button(RichText::new("删除").color(palette.danger))
                                .clicked()
                            {
                                page.confirm_delete = Some(name.clone());
                                ui.close_menu();
                            }
                        });
                    }
                }

                ui.add_space(10.0);
                Frame::NONE
                    .inner_margin(Margin::symmetric(16, 0))
                    .show(ui, |ui| {
                        hline(ui, palette);
                    });
                ui.add_space(6.0);
                profile_sidebar_section_header(ui, palette, "内置预设模板", filtered_samples.len());

                if filtered_samples.is_empty() {
                    Frame::NONE
                        .inner_margin(Margin {
                            left: 16,
                            right: 12,
                            top: 4,
                            bottom: 6,
                        })
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("无匹配预设模板")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        });
                } else {
                    for sample in filtered_samples {
                        let is_active = page.viewing_sample && page.active_name == sample.name;
                        let is_dirty = is_active && page.dirty;
                        let resp = sidebar_profile_item(
                            ui,
                            palette,
                            item_w,
                            &sample.name,
                            is_active,
                            is_dirty,
                        );
                        if resp.clicked() && !is_active {
                            page.request_switch(
                                PendingSwitch::Preset {
                                    name: sample.name.clone(),
                                    body: sample.body.clone(),
                                },
                                state,
                            );
                        }
                        resp.context_menu(|ui| {
                            if ui.button("载入预设").clicked() {
                                page.request_switch(
                                    PendingSwitch::Preset {
                                        name: sample.name.clone(),
                                        body: sample.body.clone(),
                                    },
                                    state,
                                );
                                ui.close_menu();
                            }
                            if ui.button("基于此预设新建").clicked() {
                                let next_name = unique_profile_name(&page.profiles, &sample.name);
                                page.request_switch(
                                    PendingSwitch::NewFromTemplate {
                                        name: next_name,
                                        body: sample.body.clone(),
                                    },
                                    state,
                                );
                                ui.close_menu();
                            }
                            if ui.button("导出 YAML...").clicked() {
                                export_yaml_dialog(state, &sample.name, &sample.body);
                                ui.close_menu();
                            }
                            if ui.button("复制名称").clicked() {
                                copy_with_toast(state, sample.name.clone());
                                ui.close_menu();
                            }
                        });
                    }
                }
                ui.add_space(8.0);
            });
    });
}

fn layout_truncated_single_line(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    max_w: f32,
) -> std::sync::Arc<egui::Galley> {
    let full = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), color));
    if full.size().x <= max_w || max_w <= 12.0 {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut cand: String = chars[..mid].iter().collect();
        cand.push('…');
        let w = ui.fonts(|f| f.layout_no_wrap(cand, font.clone(), color).size().x);
        if w <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let truncated = if lo == 0 {
        "…".to_string()
    } else {
        let mut s: String = chars[..lo].iter().collect();
        s.push('…');
        s
    };
    ui.fonts(|f| f.layout_no_wrap(truncated, font, color))
}

fn profile_sidebar_section_header(ui: &mut Ui, palette: &Palette, title: &str, count: usize) {
    Frame::NONE
        .inner_margin(Margin {
            left: 12,
            right: 10,
            top: 3,
            bottom: 3,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold_font_for(ui, metrics::FONT_XS))
                        .color(palette.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    status_badge(ui, palette, &count.to_string(), BadgeTone::Neutral);
                });
            });
        });
    ui.add_space(3.0);
}

fn sidebar_profile_item(
    ui: &mut Ui,
    palette: &Palette,
    width: f32,
    label: &str,
    selected: bool,
    is_dirty: bool,
) -> egui::Response {
    let row_h = metrics::TAB_H_SUB + 4.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, row_h), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let inner = rect.shrink2(egui::vec2(6.0, 2.0));
        let bg = if selected {
            palette.bg_selected
        } else if hovered {
            palette.bg_hover
        } else {
            egui::Color32::TRANSPARENT
        };
        if bg != egui::Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(inner, CornerRadius::same(metrics::RADIUS_CTRL), bg);
        }
        if selected {
            let bar = egui::Rect::from_min_max(
                egui::pos2(inner.left(), inner.top() + 3.0),
                egui::pos2(inner.left() + 2.5, inner.bottom() - 3.0),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::same(1), palette.accent);
        }

        let left_pad = 10.0;
        let right_pad = if is_dirty { 18.0 } else { 10.0 };
        let text_max_w = (inner.width() - left_pad - right_pad).max(16.0);
        let font = egui::FontId::monospace(metrics::FONT_SM);
        let fg = if selected || hovered {
            palette.text_primary
        } else {
            palette.status_fg
        };
        let galley = layout_truncated_single_line(ui, label, font, fg, text_max_w);
        let text_y = inner.center().y - galley.size().y * 0.5;
        ui.painter()
            .galley(egui::pos2(inner.left() + left_pad, text_y), galley, fg);

        if is_dirty {
            ui.painter().circle_filled(
                egui::pos2(inner.right() - 9.0, inner.center().y),
                3.0,
                palette.warning,
            );
        }
    }
    let tip = if is_dirty {
        format!("{label}（未保存修改）")
    } else {
        label.to_string()
    };
    resp.on_hover_text(tip)
}

fn render_editor_pane(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut ProfilesPageState,
    pane_h: Option<f32>,
    min_editor_h: f32,
) {
    Frame::NONE.fill(palette.bg_surface).show(ui, |ui| {
        if let Some(h) = pane_h {
            ui.set_min_height(h);
        }
        ui.spacing_mut().item_spacing.y = 0.0;

        let mut name_draft = page.active_name.clone();
        let mut name_changed = false;
        let is_dirty = page.dirty;
        let is_sample = page.viewing_sample;
        compact_toolbar(ui, palette, |ui| {
            responsive_bar(
                ui,
                660.0,
                |ui| {
                    name_changed =
                        render_profile_name_bar(ui, palette, &mut name_draft, is_dirty, is_sample);
                },
                |ui| render_profile_actions_bar(ui, palette, state, page),
            );
        });
        if name_changed {
            page.active_name = name_draft;
            page.dirty = true;
        }

        if let Some(target_switch) = page.pending_switch.clone() {
            let current_lbl = if page.active_name.trim().is_empty() {
                "当前草稿".to_string()
            } else {
                page.active_name.trim().to_string()
            };
            let prompt_text = format!(
                "\"{current_lbl}\" 有未保存修改，切换至 {} 前请选择：",
                target_switch.label()
            );
            Frame::NONE
                .inner_margin(Margin {
                    left: 16,
                    right: 16,
                    top: 6,
                    bottom: 2,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                    Frame::NONE
                        .fill(palette.warning_soft)
                        .stroke(Stroke::new(
                            metrics::STROKE_UI,
                            palette.warning.linear_multiply(0.55),
                        ))
                        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            responsive_bar(
                                ui,
                                640.0,
                                |ui| {
                                    ui.label(
                                        RichText::new(prompt_text.as_str())
                                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                            .color(palette.text_primary),
                                    );
                                },
                                |ui| {
                                    let rtl =
                                        ui.layout().main_dir() == egui::Direction::RightToLeft;
                                    let order = [0u8, 1u8, 2u8];
                                    for step in 0..order.len() {
                                        let idx = if rtl {
                                            order[order.len() - 1 - step]
                                        } else {
                                            order[step]
                                        };
                                        match idx {
                                            0 => {
                                                if secondary_button(ui, palette, "取消").clicked()
                                                {
                                                    page.pending_switch = None;
                                                }
                                            }
                                            1 => {
                                                if danger_button(
                                                    ui,
                                                    palette,
                                                    "放弃未保存修改并切换",
                                                )
                                                .clicked()
                                                {
                                                    page.apply_switch(target_switch.clone(), state);
                                                }
                                            }
                                            _ => {
                                                let can_save = !page.active_name.trim().is_empty()
                                                    && !page.yaml_body.trim().is_empty()
                                                    && page.pending_save.is_none();
                                                if ui
                                                    .add_enabled_ui(can_save, |ui| {
                                                        primary_button(ui, palette, "先保存")
                                                    })
                                                    .inner
                                                    .clicked()
                                                {
                                                    let name = page.active_name.trim().to_string();
                                                    page.switch_after_save =
                                                        page.pending_switch.take();
                                                    page.pending_save =
                                                        Some(state.backend.save_c2_profile(
                                                            name,
                                                            page.yaml_body.clone(),
                                                        ));
                                                }
                                            }
                                        }
                                    }
                                },
                            );
                        });
                });
        }

        // Editor tabs (strictly 2 tabs: 表单配置 | YAML 源码) + restrained validation summary on right
        Frame::NONE
            .fill(palette.bg_surface)
            .inner_margin(Margin {
                left: 6,
                right: 8,
                top: 2,
                bottom: 0,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(metrics::TAB_H_SUB);
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if underline_tab(ui, palette, "表单配置", page.editor_tab == EditorTab::Form)
                        .clicked()
                        && page.editor_tab != EditorTab::Form
                    {
                        page.editor_tab = EditorTab::Form;
                        page.sync_form_from_yaml();
                    }
                    if underline_tab(ui, palette, "YAML 源码", page.editor_tab == EditorTab::Yaml)
                        .clicked()
                    {
                        page.editor_tab = EditorTab::Yaml;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if let Some(ref sum) = page.last_summary {
                            if sum.valid {
                                let req_c = sum.request_chain.replace("->", " → ");
                                let resp_c = sum.response_chain.replace("->", " → ");
                                let detail = if req_c == resp_c {
                                    format!("{} · {} · {}", sum.method, sum.response_channel, req_c)
                                } else {
                                    format!(
                                        "{} · {} · {} / {}",
                                        sum.method, sum.response_channel, req_c, resp_c
                                    )
                                };
                                let max_detail_w = (ui.available_width() - 98.0).max(0.0);
                                if max_detail_w >= 48.0 {
                                    let detail_w = ui
                                        .fonts(|f| {
                                            f.layout_no_wrap(
                                                detail.clone(),
                                                egui::FontId::proportional(metrics::FONT_SM),
                                                palette.text_muted,
                                            )
                                            .size()
                                            .x
                                        })
                                        .ceil();
                                    let slot_w = (detail_w + 2.0).min(max_detail_w);
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(slot_w, metrics::TAB_H_SUB),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.set_max_width(slot_w);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(detail.clone())
                                                        .size(metrics::FONT_SM)
                                                        .color(palette.text_muted),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(detail);
                                        },
                                    );
                                }
                                status_badge(ui, palette, "校验通过", BadgeTone::Success);
                            } else {
                                status_badge(ui, palette, "校验失败", BadgeTone::Danger);
                            }
                        } else if page.pending_validate.is_some() {
                            ui.label(
                                RichText::new("校验中...")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        }
                    });
                });
            });
        hline(ui, palette);

        // Compact single-line validation error strip (not duplicated into error_message)
        if let Some(err) = page
            .last_summary
            .as_ref()
            .filter(|s| !s.valid)
            .and_then(|s| s.error.as_deref())
        {
            Frame::NONE
                .inner_margin(Margin {
                    left: 16,
                    right: 16,
                    top: 6,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                    Frame::NONE
                        .fill(palette.danger_soft)
                        .stroke(Stroke::new(
                            metrics::STROKE_UI,
                            palette.danger.linear_multiply(0.45),
                        ))
                        .corner_radius(CornerRadius::same(metrics::RADIUS_INSET))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.set_min_height((metrics::SUB_BAR_H - 6.0).max(18.0));
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("校验失败:")
                                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.danger),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(err)
                                            .size(metrics::FONT_SM)
                                            .color(palette.text_primary),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(err);
                            });
                        });
                });
        }

        let editor_h = ui.available_height().max(min_editor_h);
        match page.editor_tab {
            EditorTab::Form => render_form_tab(ui, palette, page, editor_h),
            EditorTab::Yaml => render_yaml_tab(ui, palette, state, page, editor_h),
        }
    });
}

/// Elevated card frame for a form section (restrained border, consistent padding).
fn profile_card<R>(ui: &mut Ui, palette: &Palette, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::NONE
        .fill(palette.bg_elevated)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_WIN))
        .inner_margin(Margin {
            left: 12,
            right: 12,
            top: 10,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            add_contents(ui)
        })
        .inner
}

/// Section title row inside a card: semibold title, optional muted hint, hairline divider.
fn profile_section_header(ui: &mut Ui, palette: &Palette, title: &str, hint: Option<&str>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new(title)
                    .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                    .color(palette.text_primary),
            );
            if let Some(hint) = hint {
                ui.add(
                    egui::Label::new(
                        RichText::new(hint)
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    )
                    .truncate(),
                );
            }
        });
        hline(ui, palette);
    });
}

fn render_form_tab(ui: &mut Ui, palette: &Palette, page: &mut ProfilesPageState, editor_h: f32) {
    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
    let Some(mut form) = page.form.take() else {
        if page.yaml_body.trim().is_empty() && page.form_parse_error.is_none() {
            Frame::NONE
                .inner_margin(Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("请从左侧选择已有配置、内置预设，或点击「新建」开始编辑。")
                            .size(metrics::FONT_MD)
                            .color(palette.text_muted),
                    );
                });
            return;
        }
        let err_detail = page.form_parse_error.clone().unwrap_or_else(|| {
            "YAML 无法解析为结构化表单，请在「YAML 源码」中检查语法。".to_string()
        });
        let mut retry = false;
        let mut goto_yaml = false;
        Frame::NONE
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                Frame::NONE
                    .fill(palette.danger_soft)
                    .stroke(Stroke::new(
                        metrics::STROKE_UI,
                        palette.danger.linear_multiply(0.5),
                    ))
                    .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new("YAML 解析失败，无法渲染结构化表单")
                                .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                                .color(palette.danger),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(err_detail.as_str())
                                .font(egui::FontId::monospace(metrics::FONT_SM))
                                .color(palette.text_primary),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, palette, "重试解析").clicked() {
                                retry = true;
                            }
                            if secondary_button(ui, palette, "切换到 YAML 源码").clicked() {
                                goto_yaml = true;
                            }
                        });
                    });
            });
        if retry {
            page.sync_form_from_yaml();
        }
        if goto_yaml {
            page.editor_tab = EditorTab::Yaml;
        }
        return;
    };

    let mut changed = false;
    egui::ScrollArea::vertical()
        .id_salt("profiles_form_scroll")
        .auto_shrink([false, false])
        .max_height(editor_h)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .show(ui, |ui| {
            Frame::NONE
                .inner_margin(Margin {
                    left: 14,
                    right: 14,
                    top: 10,
                    bottom: 16,
                })
                .show(ui, |ui| {
                    profile_card(ui, palette, |ui| {
                        changed |= render_basic_section(ui, palette, &mut form);
                    });
                    ui.add_space(10.0);
                    profile_card(ui, palette, |ui| {
                        changed |= render_chain_section(ui, palette, &mut form);
                    });
                    ui.add_space(10.0);
                    profile_card(ui, palette, |ui| {
                        changed |=
                            render_keys_section(ui, palette, &mut form, &mut page.show_all_keys);
                    });
                    ui.add_space(10.0);
                    changed |= render_channels_pair(ui, palette, &mut form);
                    ui.add_space(10.0);
                    profile_card(ui, palette, |ui| {
                        changed |= render_advanced_section(ui, palette, &mut form);
                    });
                    ui.add_space(6.0);
                });
        });

    if changed {
        let name = page.active_name.trim().to_string();
        page.yaml_body = form.to_yaml(&name);
        page.dirty = true;
        page.last_summary = None;
        page.form_parse_error = None;
    }
    page.form = Some(form);
}

fn render_yaml_tab(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut ProfilesPageState,
    editor_h: f32,
) {
    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
    let line_cnt = page.yaml_body.split('\n').count().max(1);
    let byte_cnt = page.yaml_body.len();
    let mut wrap_toggle = page.wrap_lines;
    let mut format_clicked = false;
    let body_h = (editor_h - 60.0).max(140.0);
    let changed = Frame::NONE
        .inner_margin(Margin {
            left: 14,
            right: 14,
            top: 10,
            bottom: 14,
        })
        .show(ui, |ui| {
            numbered_code_area(
                ui,
                palette,
                CodeAreaSpec {
                    id_salt: "profiles_yaml_editor_scroll",
                    title: "YAML 源码",
                    editable: true,
                    show_copy: true,
                    max_height: body_h,
                    lang: CodeLang::Yaml,
                    wrap: page.wrap_lines,
                },
                &mut page.yaml_body,
                |ui| {
                    if secondary_button(ui, palette, "格式化").clicked() {
                        format_clicked = true;
                    }
                    ui.checkbox(&mut wrap_toggle, "自动换行");
                    ui.label(
                        RichText::new(format!("{line_cnt} 行 · {byte_cnt} B"))
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                },
            )
        })
        .inner;
    page.wrap_lines = wrap_toggle;
    if changed {
        page.dirty = true;
        page.last_summary = None;
        page.sync_form_from_yaml();
    }
    if format_clicked {
        match serde_yaml::from_str::<serde_yaml::Value>(&page.yaml_body) {
            Ok(val) => match serde_yaml::to_string(&val) {
                Ok(formatted) => {
                    if formatted != page.yaml_body {
                        page.yaml_body = formatted;
                        page.dirty = true;
                        page.last_summary = None;
                        page.sync_form_from_yaml();
                        state.toast_success("YAML 已格式化");
                    } else {
                        state.toast_success("YAML 已是标准格式");
                    }
                }
                Err(e) => state.toast_warning(format!("YAML 格式化失败: {e}")),
            },
            Err(e) => state.toast_warning(format!("YAML 语法错误，无法格式化: {e}")),
        }
    }
}

const FORM_LABEL_W: f32 = 80.0;
const HTTP_METHODS: &[&str] = &["POST", "GET", "PUT", "PATCH"];

fn status_dot_label(
    ui: &mut Ui,
    dot_color: egui::Color32,
    text: &str,
    text_color: egui::Color32,
) -> egui::Response {
    let font = egui::FontId::proportional(metrics::FONT_SM);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, text_color));
    let dot_d = 6.0;
    let gap = 5.0;
    let total_w = dot_d + gap + galley.size().x;
    let total_h = galley.size().y.max(metrics::CONTROL_H);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w, total_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let dot_center = egui::pos2(rect.left() + dot_d * 0.5, rect.center().y);
        ui.painter()
            .circle_filled(dot_center, dot_d * 0.5, dot_color);
        let text_pos = egui::pos2(
            rect.left() + dot_d + gap,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, text_color);
    }
    resp
}

fn quiet_text_action(
    ui: &mut Ui,
    palette: &Palette,
    text: &str,
    use_accent: bool,
) -> egui::Response {
    let font = egui::FontId::proportional(metrics::FONT_SM);
    let base_fg = if use_accent {
        palette.accent_text
    } else {
        palette.text_muted
    };
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), base_fg));
    let pad_x = 4.0;
    let size = egui::vec2(galley.size().x + pad_x * 2.0, metrics::CONTROL_H - 2.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered() || resp.has_focus();
        if hovered {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_hover,
            );
        }
        let fg = if hovered {
            if use_accent {
                palette.accent_text
            } else {
                palette.text_primary
            }
        } else {
            base_fg
        };
        let draw_galley = if fg == base_fg {
            galley
        } else {
            ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, fg))
        };
        let text_pos = egui::pos2(
            rect.left() + pad_x,
            rect.center().y - draw_galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, draw_galley, fg);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn form_label(ui: &mut Ui, palette: &Palette, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(FORM_LABEL_W, metrics::CONTROL_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                )
                .truncate(),
            );
        },
    );
}

fn form_text_row(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    hint: &str,
    value: &mut String,
    width: f32,
) -> bool {
    form_label(ui, palette, label);
    let resp = ui.add_sized(
        [width, metrics::CONTROL_H],
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .vertical_align(Align::Center),
    );
    ui.end_row();
    resp.changed()
}

fn render_method_combo(ui: &mut Ui, form: &mut ProfileForm, width: f32) -> bool {
    let mut changed = false;
    let current = form.request_method.trim().to_string();
    let display = if current.is_empty() {
        "POST"
    } else {
        current.as_str()
    };
    let is_custom = !current.is_empty()
        && !HTTP_METHODS
            .iter()
            .any(|m| m.eq_ignore_ascii_case(&current));
    egui::ComboBox::from_id_salt("profile_req_method")
        .selected_text(display)
        .width(width)
        .show_ui(ui, |ui| {
            for method in HTTP_METHODS {
                let selected = display.eq_ignore_ascii_case(method);
                if ui.selectable_label(selected, *method).clicked() && !selected {
                    form.request_method = (*method).to_string();
                    changed = true;
                }
            }
            if is_custom {
                ui.separator();
                let _ = ui.selectable_label(true, current.as_str());
            }
        });
    changed
}

fn render_basic_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    profile_section_header(
        ui,
        palette,
        "基础配置",
        Some("载荷类型 · 请求方式 · 响应校验"),
    );
    ui.add_space(7.0);

    let avail_w = ui.available_width();
    if avail_w >= 632.0 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            form_label(ui, palette, "支持载荷");
            changed |= ui
                .add_sized(
                    [196.0, metrics::CONTROL_H],
                    egui::TextEdit::singleline(&mut form.support_payloads)
                        .hint_text("java, JavaDynamicPayload")
                        .vertical_align(Align::Center),
                )
                .changed();

            ui.add_space(8.0);
            form_label(ui, palette, "请求方式");
            changed |= render_method_combo(ui, form, 88.0);

            ui.add_space(8.0);
            form_label(ui, palette, "响应码");
            changed |= ui
                .add_sized(
                    [64.0, metrics::CONTROL_H],
                    egui::TextEdit::singleline(&mut form.response_code)
                        .hint_text("200")
                        .vertical_align(Align::Center),
                )
                .on_hover_text("期望 HTTP 响应状态码（0 = 不校验）")
                .changed();
        });
    } else {
        let field_w = (avail_w - FORM_LABEL_W - 12.0).clamp(140.0, 260.0);
        egui::Grid::new("profile_form_basic_narrow")
            .num_columns(2)
            .spacing([8.0, 5.0])
            .show(ui, |ui| {
                changed |= form_text_row(
                    ui,
                    palette,
                    "支持载荷",
                    "java, JavaDynamicPayload",
                    &mut form.support_payloads,
                    field_w,
                );
                form_label(ui, palette, "请求方式");
                changed |= render_method_combo(ui, form, 100.0);
                ui.end_row();
                form_label(ui, palette, "响应码");
                changed |= ui
                    .add_sized(
                        [72.0, metrics::CONTROL_H],
                        egui::TextEdit::singleline(&mut form.response_code)
                            .hint_text("200")
                            .vertical_align(Align::Center),
                    )
                    .on_hover_text("期望 HTTP 响应状态码（0 = 不校验）")
                    .changed();
                ui.end_row();
            });
    }
    changed
}

fn render_ascii_warning_bar(
    ui: &mut Ui,
    palette: &Palette,
    message: &str,
    steps: &mut Vec<String>,
) -> bool {
    let mut fixed = false;
    ui.add_space(4.0);
    Frame::NONE
        .fill(palette.danger_soft)
        .stroke(Stroke::new(
            metrics::STROKE_UI,
            palette.danger.linear_multiply(0.5),
        ))
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(message)
                        .size(metrics::FONT_SM)
                        .color(palette.danger),
                );
                if secondary_button(ui, palette, "+ 追加 base64").clicked() {
                    steps.push("base64".to_string());
                    fixed = true;
                }
            });
        });
    fixed
}

fn render_chain_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    profile_section_header(
        ui,
        palette,
        "加密链",
        Some("按顺序执行；非 Raw Body 信道链尾需输出 base64 / hex / url"),
    );
    ui.add_space(7.0);

    let avail_w = ui.available_width();
    if avail_w >= 640.0 {
        let orig_spacing = ui.spacing().item_spacing;
        let col_w = ((avail_w - 16.0) * 0.5).floor().max(260.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(col_w);
                    ui.spacing_mut().item_spacing = orig_spacing;
                    let req_unsafe = !form.request_channel_is_ascii_safe();
                    let (c, sync) = render_chain_column(
                        ui,
                        palette,
                        "req_chain",
                        "请求加密链",
                        &mut form.request_chain,
                        req_unsafe,
                        Some("同步至响应 →"),
                    );
                    changed |= c;
                    if sync {
                        form.response_chain = form.request_chain.clone();
                        changed = true;
                    }
                    if !form.request_channel_is_ascii_safe() {
                        changed |= render_ascii_warning_bar(
                            ui,
                            palette,
                            "当前请求信道非原始 Body，链尾必须是 base64 / hex / url",
                            &mut form.request_chain,
                        );
                    }
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(col_w);
                    ui.spacing_mut().item_spacing = orig_spacing;
                    let resp_unsafe = !form.response_channel_is_ascii_safe();
                    let (c, _) = render_chain_column(
                        ui,
                        palette,
                        "resp_chain",
                        "响应加密链",
                        &mut form.response_chain,
                        resp_unsafe,
                        None,
                    );
                    changed |= c;
                    if !form.response_channel_is_ascii_safe() {
                        changed |= render_ascii_warning_bar(
                            ui,
                            palette,
                            "当前响应信道为 Header / Cookie，链尾必须是 base64 / hex / url",
                            &mut form.response_chain,
                        );
                    }
                },
            );
        });
    } else {
        let req_unsafe = !form.request_channel_is_ascii_safe();
        let (c, sync) = render_chain_column(
            ui,
            palette,
            "req_chain",
            "请求加密链",
            &mut form.request_chain,
            req_unsafe,
            Some("同步至响应 →"),
        );
        changed |= c;
        if sync {
            form.response_chain = form.request_chain.clone();
            changed = true;
        }
        if !form.request_channel_is_ascii_safe() {
            changed |= render_ascii_warning_bar(
                ui,
                palette,
                "当前请求信道非原始 Body，链尾必须是 base64 / hex / url",
                &mut form.request_chain,
            );
        }

        ui.add_space(10.0);
        let resp_unsafe = !form.response_channel_is_ascii_safe();
        let (c, _) = render_chain_column(
            ui,
            palette,
            "resp_chain",
            "响应加密链",
            &mut form.response_chain,
            resp_unsafe,
            None,
        );
        changed |= c;
        if !form.response_channel_is_ascii_safe() {
            changed |= render_ascii_warning_bar(
                ui,
                palette,
                "当前响应信道为 Header / Cookie，链尾必须是 base64 / hex / url",
                &mut form.response_chain,
            );
        }
    }
    changed
}

fn render_chain_column(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: &str,
    title: &str,
    steps: &mut Vec<String>,
    ascii_unsafe: bool,
    sync_label: Option<&str>,
) -> (bool, bool) {
    let mut changed = false;
    let mut sync_clicked = false;

    ui.push_id(id_salt, |ui| {
        // Compact 1-row header (24px): left title + count, right quiet controls
        ui.horizontal(|ui| {
            ui.set_height(metrics::CONTROL_H);
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(
                RichText::new(format!("{title} ({})", steps.len()))
                    .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                    .color(palette.text_primary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                compact_chain_menu_button(
                    ui,
                    palette,
                    RichText::new("+ 添加")
                        .size(metrics::FONT_SM)
                        .color(palette.text_primary),
                    |ui| {
                        ui.set_min_width(136.0);
                        egui::ScrollArea::vertical()
                            .id_salt(format!("{id_salt}_add_scroll"))
                            .max_height(260.0)
                            .show(ui, |ui| {
                                for step in CHAIN_STEPS {
                                    if ui
                                        .button(
                                            RichText::new(*step)
                                                .font(egui::FontId::monospace(metrics::FONT_SM))
                                                .color(palette.text_primary),
                                        )
                                        .clicked()
                                    {
                                        steps.push((*step).to_string());
                                        changed = true;
                                        ui.close_menu();
                                    }
                                }
                            });
                    },
                );

                let mut preset_job = egui::text::LayoutJob::default();
                preset_job.append(
                    "组合 ",
                    0.0,
                    egui::TextFormat::simple(
                        egui::FontId::proportional(metrics::FONT_SM),
                        palette.text_primary,
                    ),
                );
                preset_job.append(
                    "▼",
                    0.0,
                    egui::TextFormat::simple(
                        egui::FontId::proportional(metrics::FONT_XS),
                        palette.text_muted,
                    ),
                );
                compact_chain_menu_button(ui, palette, preset_job, |ui| {
                    ui.set_min_width(216.0);
                    for (label, spec) in CHAIN_PRESETS {
                        if ui
                            .button(
                                RichText::new(*label)
                                    .font(egui::FontId::monospace(metrics::FONT_SM))
                                    .color(palette.text_primary),
                            )
                            .clicked()
                        {
                            *steps = spec.split("->").map(str::to_string).collect();
                            changed = true;
                            ui.close_menu();
                        }
                    }
                });

                if let Some(lbl) = sync_label {
                    if ghost_button(ui, palette, lbl, false)
                        .on_hover_text("将请求加密链同步至响应加密链")
                        .clicked()
                    {
                        sync_clicked = true;
                    }
                }
            });
        });

        ui.add_space(3.0);

        // Flat 1px-bordered ordered step list (zero colored chips, zero decorative arrows)
        let mut move_up: Option<usize> = None;
        let mut move_down: Option<usize> = None;
        let mut remove: Option<usize> = None;
        let total = steps.len();

        Frame::NONE
            .fill(palette.bg_surface)
            .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
            .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
            .inner_margin(Margin::same(1))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

                if steps.is_empty() {
                    let row_w = ui.available_width().max(120.0);
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(row_w, 26.0), Sense::hover());
                    if ui.is_rect_visible(rect) {
                        ui.painter().text(
                            egui::pos2(rect.left() + 10.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            "无加密步骤（明文直传）",
                            egui::FontId::proportional(metrics::FONT_SM),
                            palette.text_muted,
                        );
                    }
                } else {
                    for (idx, step) in steps.iter().enumerate() {
                        let is_unsafe_tail = ascii_unsafe && idx + 1 == total;
                        let row_w = ui.available_width().max(120.0);
                        let row_rect = egui::Rect::from_min_size(
                            ui.cursor().min,
                            egui::vec2(row_w, metrics::CONTROL_H),
                        );
                        let row_hovered =
                            ui.is_rect_visible(row_rect) && ui.rect_contains_pointer(row_rect);
                        if ui.is_rect_visible(row_rect) {
                            if row_hovered {
                                ui.painter().rect_filled(row_rect, 0.0, palette.bg_hover);
                            }
                            if idx + 1 < total {
                                let y = row_rect.bottom() - 0.5;
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(row_rect.left(), y),
                                        egui::pos2(row_rect.right(), y),
                                    ],
                                    Stroke::new(metrics::STROKE_UI, palette.divider),
                                );
                            }
                        }

                        ui.allocate_ui_with_layout(
                            egui::vec2(row_w, metrics::CONTROL_H),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                ui.add_space(8.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(26.0, metrics::CONTROL_H),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!("{}", idx + 1))
                                                .font(egui::FontId::monospace(metrics::FONT_SM))
                                                .color(palette.text_muted),
                                        );
                                    },
                                );
                                let step_color = if is_unsafe_tail {
                                    palette.danger
                                } else {
                                    palette.text_primary
                                };
                                let step_lbl = ui.label(
                                    RichText::new(step.as_str())
                                        .font(egui::FontId::monospace(metrics::FONT_SM))
                                        .color(step_color),
                                );
                                if is_unsafe_tail {
                                    step_lbl.on_hover_text(
                                        "当前信道要求链尾步骤输出 ASCII 文本（base64 / hex / url）",
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    ui.add_space(4.0);
                                    if flat_icon_button(ui, palette, "×", true, true)
                                        .on_hover_text("移除步骤")
                                        .clicked()
                                    {
                                        remove = Some(idx);
                                    }
                                    if flat_icon_button(ui, palette, "↓", idx + 1 < total, false)
                                        .on_hover_text("下移")
                                        .clicked()
                                    {
                                        move_down = Some(idx);
                                    }
                                    if flat_icon_button(ui, palette, "↑", idx > 0, false)
                                        .on_hover_text("上移")
                                        .clicked()
                                    {
                                        move_up = Some(idx);
                                    }
                                });
                            },
                        );
                    }
                }
            });

        if let Some(i) = move_up {
            steps.swap(i, i - 1);
            changed = true;
        }
        if let Some(i) = move_down {
            steps.swap(i, i + 1);
            changed = true;
        }
        if let Some(i) = remove {
            steps.remove(i);
            changed = true;
        }
    });

    (changed, sync_clicked)
}

fn compact_chain_menu_button(
    ui: &mut Ui,
    palette: &Palette,
    title: impl Into<egui::WidgetText>,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = palette.bg_elevated;
        w.inactive.bg_fill = palette.bg_elevated;
        w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
        w.hovered.weak_bg_fill = palette.bg_hover;
        w.hovered.bg_fill = palette.bg_hover;
        w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border_strong);
        w.open.weak_bg_fill = palette.bg_hover;
        w.open.bg_fill = palette.bg_hover;
        w.open.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border_strong);
        ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
        ui.menu_button(title, add_contents);
    });
}

fn flat_icon_button(
    ui: &mut Ui,
    palette: &Palette,
    icon: &str,
    enabled: bool,
    danger_hover: bool,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), sense);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && (resp.hovered() || resp.has_focus());
        if hovered {
            let fill = if danger_hover {
                palette.danger_soft
            } else {
                palette.bg_hover
            };
            ui.painter()
                .rect_filled(rect, CornerRadius::same(metrics::RADIUS_INSET), fill);
        }
        let fg = if !enabled {
            palette.text_disabled
        } else if hovered && danger_hover {
            palette.danger
        } else if hovered {
            palette.text_primary
        } else if palette.mode.is_dark() {
            palette.status_fg
        } else {
            palette.text_muted
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            egui::FontId::proportional(metrics::FONT_SM),
            fg,
        );
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn render_keys_section(
    ui: &mut Ui,
    palette: &Palette,
    form: &mut ProfileForm,
    show_all_keys: &mut bool,
) -> bool {
    let mut changed = false;
    let visible_count = form.visible_static_keys(false).len();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("静态变量")
                    .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                    .color(palette.text_primary),
            )
            .on_hover_text("YAML 字段: staticVars");
            ui.label(
                RichText::new("按当前加密链显示所需密钥")
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let toggle_lbl = if *show_all_keys {
                    format!(
                        "▼ 收起扩展变量 ({}/{})",
                        StaticVarKey::ALL.len(),
                        StaticVarKey::ALL.len()
                    )
                } else {
                    format!(
                        "▸ 展开全部变量 ({}/{})",
                        visible_count,
                        StaticVarKey::ALL.len()
                    )
                };
                if quiet_text_action(ui, palette, &toggle_lbl, false).clicked() {
                    *show_all_keys = !*show_all_keys;
                }
            });
        });
        hline(ui, palette);
    });
    ui.add_space(6.0);

    let visible = form.visible_static_keys(*show_all_keys);
    if visible.is_empty() {
        ui.label(
            RichText::new("当前加密链无需静态密钥")
                .size(metrics::FONT_SM)
                .color(palette.text_muted),
        );
        return false;
    }

    let input_w = (ui.available_width() - FORM_LABEL_W - 196.0).clamp(150.0, 280.0);
    egui::Grid::new("profile_form_keys")
        .num_columns(3)
        .spacing([8.0, 5.0])
        .show(ui, |ui| {
            for key in visible {
                form_label(ui, palette, key.yaml_name());
                let val = form.key_value_mut(key);
                if ui
                    .add_sized(
                        [input_w, metrics::CONTROL_H],
                        egui::TextEdit::singleline(val)
                            .hint_text(key.hint())
                            .font(egui::FontId::monospace(metrics::FONT_SM))
                            .vertical_align(Align::Center),
                    )
                    .changed()
                {
                    changed = true;
                }
                let byte_len = val.len();
                let (hint_text, hint_color) = key.byte_hint(byte_len, palette);
                let hint_rt = if byte_len == 0 {
                    RichText::new(hint_text)
                        .size(metrics::FONT_SM)
                        .color(hint_color)
                } else {
                    RichText::new(hint_text)
                        .font(egui::FontId::monospace(metrics::FONT_SM))
                        .color(hint_color)
                };
                ui.label(hint_rt);
                ui.end_row();
            }
        });
    changed
}

fn render_channels_pair(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    let avail_w = ui.available_width();
    if avail_w >= 700.0 {
        let orig_spacing = ui.spacing().item_spacing;
        let col_w = ((avail_w - 10.0) * 0.5).floor().max(280.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(col_w);
                    ui.spacing_mut().item_spacing = orig_spacing;
                    profile_card(ui, palette, |ui| {
                        changed |= render_request_section(ui, palette, form);
                    });
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(col_w);
                    ui.spacing_mut().item_spacing = orig_spacing;
                    profile_card(ui, palette, |ui| {
                        changed |= render_response_section(ui, palette, form);
                    });
                },
            );
        });
    } else {
        profile_card(ui, palette, |ui| {
            changed |= render_request_section(ui, palette, form);
        });
        ui.add_space(10.0);
        profile_card(ui, palette, |ui| {
            changed |= render_response_section(ui, palette, form);
        });
    }
    changed
}

fn render_template_row(
    ui: &mut Ui,
    palette: &Palette,
    template: &mut String,
    field_w: f32,
) -> bool {
    let mut changed = false;
    form_label(ui, palette, "信道模板");
    ui.vertical(|ui| {
        changed |= ui
            .add_sized(
                [field_w, metrics::CONTROL_H],
                egui::TextEdit::singleline(template)
                    .hint_text(CHANNEL_TOKEN)
                    .font(egui::FontId::proportional(metrics::FONT_SM))
                    .vertical_align(Align::Center),
            )
            .changed();
        if !template.contains(CHANNEL_TOKEN) {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("缺少 @@@CHANNEL")
                        .size(metrics::FONT_SM)
                        .color(palette.warning),
                );
                if secondary_button(ui, palette, "插入 @@@CHANNEL").clicked() {
                    if template.is_empty() {
                        *template = CHANNEL_TOKEN.to_string();
                    } else {
                        template.push_str(CHANNEL_TOKEN);
                    }
                    changed = true;
                }
            });
        }
    });
    ui.end_row();
    changed
}

fn render_request_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    profile_section_header(
        ui,
        palette,
        "请求信道",
        Some("请求体 / 参数 / 请求头 / Cookie"),
    );
    ui.add_space(7.0);

    let field_w = (ui.available_width() - FORM_LABEL_W - 12.0).clamp(150.0, 320.0);
    egui::Grid::new("profile_form_req")
        .num_columns(2)
        .spacing([8.0, 5.0])
        .show(ui, |ui| {
            form_label(ui, palette, "信道载体");
            egui::ComboBox::from_id_salt("profile_req_channel")
                .selected_text(form.req_kind.label())
                .width(field_w)
                .show_ui(ui, |ui| {
                    for kind in ReqChannelKind::ALL {
                        if ui
                            .selectable_value(&mut form.req_kind, kind, kind.label())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
            ui.end_row();

            if form.req_kind.needs_name() {
                changed |= form_text_row(
                    ui,
                    palette,
                    "载体参数名",
                    form.req_kind.default_name(),
                    &mut form.req_name,
                    field_w,
                );
            }
            changed |= render_template_row(ui, palette, &mut form.req_template, field_w);
            changed |= form_text_row(
                ui,
                palette,
                "信道前缀",
                "可留空，支持 \\xNN",
                &mut form.req_start_append,
                field_w,
            );
            changed |= form_text_row(
                ui,
                palette,
                "信道后缀",
                "可留空，支持 \\xNN",
                &mut form.req_end_append,
                field_w,
            );
            if form.req_kind.is_ascii_channel() {
                changed |= form_text_row(
                    ui,
                    palette,
                    "固定请求体",
                    "非信道载体，可留空",
                    &mut form.req_body_fixed,
                    field_w,
                );
            }
        });

    ui.add_space(6.0);
    changed |= kv_collapsing(
        ui,
        palette,
        KvSpec {
            id_salt: "req_headers",
            title: "请求头",
            key_hint: "Header 名",
            val_hint: "值",
        },
        &mut form.req_headers,
    );
    changed |= kv_collapsing(
        ui,
        palette,
        KvSpec {
            id_salt: "req_cookies",
            title: "Cookie",
            key_hint: "Cookie 名",
            val_hint: "值",
        },
        &mut form.req_cookies,
    );
    changed |= kv_collapsing(
        ui,
        palette,
        KvSpec {
            id_salt: "req_url_params",
            title: "URL 参数",
            key_hint: "参数名",
            val_hint: "值",
        },
        &mut form.req_url_params,
    );
    changed |= kv_collapsing(
        ui,
        palette,
        KvSpec {
            id_salt: "req_form_params",
            title: "表单参数",
            key_hint: "参数名",
            val_hint: "值",
        },
        &mut form.req_form_params,
    );
    changed
}

fn render_response_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    profile_section_header(ui, palette, "响应信道", Some("响应体 / 响应头 / Cookie"));
    ui.add_space(7.0);

    let field_w = (ui.available_width() - FORM_LABEL_W - 12.0).clamp(150.0, 320.0);
    egui::Grid::new("profile_form_resp")
        .num_columns(2)
        .spacing([8.0, 5.0])
        .show(ui, |ui| {
            form_label(ui, palette, "响应载体");
            egui::ComboBox::from_id_salt("profile_resp_channel")
                .selected_text(form.resp_kind.label())
                .width(field_w)
                .show_ui(ui, |ui| {
                    for kind in RespChannelKind::ALL {
                        if ui
                            .selectable_value(&mut form.resp_kind, kind, kind.label())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
            ui.end_row();

            if form.resp_kind.needs_name() {
                form_label(ui, palette, "载体名称");
                let resp = ui
                    .add_sized(
                        [field_w, metrics::CONTROL_H],
                        egui::TextEdit::singleline(&mut form.resp_name)
                            .hint_text(form.resp_kind.default_name())
                            .vertical_align(Align::Center),
                    )
                    .on_hover_text("响应 Header 或 Cookie 名称");
                ui.end_row();
                changed |= resp.changed();
            }
            changed |= render_template_row(ui, palette, &mut form.resp_body_template, field_w);
            if form.resp_kind == RespChannelKind::Body {
                changed |= form_text_row(
                    ui,
                    palette,
                    "响应体前缀",
                    "可留空",
                    &mut form.resp_body_start,
                    field_w,
                );
                changed |= form_text_row(
                    ui,
                    palette,
                    "响应体后缀",
                    "可留空",
                    &mut form.resp_body_end,
                    field_w,
                );
            }
            changed |= form_text_row(
                ui,
                palette,
                "信道前缀",
                "可留空",
                &mut form.resp_start_append,
                field_w,
            );
            changed |= form_text_row(
                ui,
                palette,
                "信道后缀",
                "可留空",
                &mut form.resp_end_append,
                field_w,
            );
        });

    ui.add_space(6.0);
    changed |= kv_collapsing(
        ui,
        palette,
        KvSpec {
            id_salt: "resp_headers",
            title: "响应头",
            key_hint: "Header 名",
            val_hint: "值",
        },
        &mut form.resp_headers,
    );
    changed |= kv_collapsing(
        ui,
        palette,
        KvSpec {
            id_salt: "resp_cookies",
            title: "响应 Cookie",
            key_hint: "Cookie 名",
            val_hint: "值",
        },
        &mut form.resp_cookies,
    );
    changed
}

fn advanced_summary(form: &ProfileForm) -> String {
    let mut active = Vec::new();
    if !form.request_check.trim().is_empty() {
        active.push("请求过滤");
    }
    if form.merge_basic_header {
        active.push("合并基础头");
    }
    if form.merge_response_cookie {
        active.push("合并Cookie");
    }
    if form.random_ua_enabled {
        active.push("随机UA");
    }
    if form.balance_uris_enabled {
        active.push("均衡URI");
    }
    if form.balance_proxys_enabled {
        active.push("均衡代理");
    }
    if form.use_http_chunk {
        active.push("Chunk");
    }
    if form.enabled_err_retry {
        active.push("错误重试");
    }
    if active.is_empty() {
        "未启用".to_string()
    } else {
        active.join(" · ")
    }
}

fn render_advanced_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    let summary = advanced_summary(form);
    let heading = format!("高级配置 / 伪装  ·  {summary}");
    egui::CollapsingHeader::new(
        RichText::new(heading)
            .font(theme::semibold_font_for(ui, metrics::FONT_MD))
            .color(palette.text_primary),
    )
    .id_salt("profile_form_advanced_collapse")
    .default_open(false)
    .show(ui, |ui| {
        hline(ui, palette);
        ui.add_space(6.0);
        let field_w = (ui.available_width() - FORM_LABEL_W - 24.0).clamp(160.0, 320.0);
        egui::Grid::new("profile_form_advanced")
            .num_columns(2)
            .spacing([8.0, 5.0])
            .show(ui, |ui| {
                changed |= form_text_row(
                    ui,
                    palette,
                    "请求检查",
                    "GetParameter->loginName == admin",
                    &mut form.request_check,
                    field_w,
                );
                form_label(ui, palette, "头 / Cookie");
                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .checkbox(&mut form.merge_basic_header, "合并基础请求头")
                        .on_hover_text("mergeBasicHeader")
                        .changed();
                    changed |= ui
                        .checkbox(&mut form.merge_response_cookie, "合并响应 Cookie")
                        .on_hover_text("mergeResponseCookie")
                        .changed();
                });
                ui.end_row();

                form_label(ui, palette, "随机 UA");
                changed |= ui
                    .checkbox(&mut form.random_ua_enabled, "启用随机 User-Agent")
                    .on_hover_text("enabledRandomUserAgent")
                    .changed();
                ui.end_row();
                if form.random_ua_enabled {
                    form_label(ui, palette, "UA 列表");
                    changed |= ui
                        .add(
                            egui::TextEdit::multiline(&mut form.random_ua_list)
                                .hint_text("每行一个 User-Agent")
                                .desired_rows(2)
                                .desired_width(field_w)
                                .font(egui::FontId::monospace(metrics::FONT_SM)),
                        )
                        .changed();
                    ui.end_row();
                }

                form_label(ui, palette, "均衡 / 分块");
                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .checkbox(&mut form.balance_uris_enabled, "均衡 URI")
                        .changed();
                    changed |= ui
                        .checkbox(&mut form.balance_proxys_enabled, "均衡代理")
                        .changed();
                    changed |= ui
                        .checkbox(&mut form.use_http_chunk, "HTTP Chunk")
                        .changed();
                });
                ui.end_row();
                if form.balance_uris_enabled {
                    form_label(ui, palette, "URI 列表");
                    changed |= ui
                        .add(
                            egui::TextEdit::multiline(&mut form.balance_uris)
                                .hint_text("每行一个，支持 /*")
                                .desired_rows(2)
                                .desired_width(field_w)
                                .font(egui::FontId::monospace(metrics::FONT_SM)),
                        )
                        .changed();
                    ui.end_row();
                }
                if form.balance_proxys_enabled {
                    form_label(ui, palette, "代理列表");
                    changed |= ui
                        .add(
                            egui::TextEdit::multiline(&mut form.balance_proxys)
                                .hint_text("每行一个，http/socks5")
                                .desired_rows(2)
                                .desired_width(field_w)
                                .font(egui::FontId::monospace(metrics::FONT_SM)),
                        )
                        .changed();
                    ui.end_row();
                }
                if form.use_http_chunk {
                    changed |= form_text_row(
                        ui,
                        palette,
                        "分块长度",
                        "102400",
                        &mut form.http_chunk_len,
                        140.0,
                    );
                }

                form_label(ui, palette, "错误重试");
                changed |= ui
                    .checkbox(&mut form.enabled_err_retry, "启用错误重试")
                    .on_hover_text("enabledErrRetry")
                    .changed();
                ui.end_row();
                if form.enabled_err_retry {
                    changed |= form_text_row(
                        ui,
                        palette,
                        "尝试次数",
                        "5（1 = 不重试）",
                        &mut form.err_retry_num,
                        120.0,
                    );
                }
            });
    });
    changed
}

struct KvSpec<'a> {
    id_salt: &'a str,
    title: &'a str,
    key_hint: &'a str,
    val_hint: &'a str,
}

fn kv_collapsing(
    ui: &mut Ui,
    palette: &Palette,
    spec: KvSpec<'_>,
    rows: &mut Vec<(String, String)>,
) -> bool {
    let mut changed = false;
    let heading = format!("{} ({})", spec.title, rows.len());
    egui::CollapsingHeader::new(RichText::new(heading).size(metrics::FONT_SM).color(
        if rows.is_empty() {
            palette.text_muted
        } else {
            palette.text_primary
        },
    ))
    .id_salt(format!("profile_kv_{}", spec.id_salt))
    .default_open(!rows.is_empty())
    .show(ui, |ui| {
        changed |= kv_editor(
            ui,
            palette,
            spec.id_salt,
            rows,
            spec.key_hint,
            spec.val_hint,
        );
    });
    changed
}

fn kv_editor(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: &str,
    rows: &mut Vec<(String, String)>,
    key_hint: &str,
    val_hint: &str,
) -> bool {
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        let avail = ui.available_width().max(220.0);
        let key_w = (avail * 0.36).clamp(90.0, 150.0);
        let val_w = (avail - key_w - 38.0).clamp(100.0, 240.0);
        let mut remove: Option<usize> = None;
        for (idx, (k, v)) in rows.iter_mut().enumerate() {
            ui.push_id(idx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add_sized(
                            [key_w, metrics::CONTROL_H],
                            egui::TextEdit::singleline(k)
                                .hint_text(key_hint)
                                .vertical_align(Align::Center),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .add_sized(
                            [val_w, metrics::CONTROL_H],
                            egui::TextEdit::singleline(v)
                                .hint_text(val_hint)
                                .vertical_align(Align::Center),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if flat_icon_button(ui, palette, "×", true, true)
                        .on_hover_text("移除")
                        .clicked()
                    {
                        remove = Some(idx);
                    }
                });
            });
        }
        if let Some(i) = remove {
            rows.remove(i);
            changed = true;
        }
        if secondary_button(ui, palette, "+ 添加").clicked() {
            rows.push((String::new(), String::new()));
            changed = true;
        }
    });
    changed
}

fn toolbar_sep(ui: &mut Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(5.0, 16.0), Sense::hover());
    ui.painter().line_segment(
        [
            egui::pos2(rect.center().x, rect.top() + 1.0),
            egui::pos2(rect.center().x, rect.bottom() - 1.0),
        ],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
}

fn render_profile_name_bar(
    ui: &mut Ui,
    palette: &Palette,
    active_name: &mut String,
    dirty: bool,
    viewing_sample: bool,
) -> bool {
    ui.label(
        RichText::new("配置名称")
            .size(metrics::FONT_SM)
            .color(palette.text_muted),
    );
    let changed = ui
        .add_sized(
            [210.0, metrics::CONTROL_H],
            egui::TextEdit::singleline(active_name)
                .hint_text("profile_name")
                .vertical_align(Align::Center),
        )
        .changed();
    if dirty {
        status_dot_label(ui, palette.warning, "未保存修改", palette.text_muted);
    } else if viewing_sample {
        ui.scope(|ui| {
            status_badge(ui, palette, "内置预设", BadgeTone::Neutral);
        })
        .response
        .on_hover_text("内置预设可直接编辑；保存后写入数据库并覆盖内置默认内容");
    } else if !active_name.trim().is_empty() {
        status_dot_label(ui, palette.success, "已保存", palette.text_muted);
    }
    changed
}

fn secondary_button_enabled(
    ui: &mut Ui,
    palette: &Palette,
    enabled: bool,
    text: &str,
) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        if !enabled {
            let ni = &mut ui.visuals_mut().widgets.noninteractive;
            ni.weak_bg_fill = palette.bg_elevated;
            ni.bg_fill = palette.bg_elevated;
            ni.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border_strong);
        }
        secondary_button(ui, palette, text)
    })
    .inner
}

fn render_profile_actions_bar(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut ProfilesPageState,
) {
    // Visual order (left-to-right): [删除(L2)] | [导入][导出][还原] | [校验] [保存(主)]
    // Inside responsive_bar wide mode (Layout::right_to_left), emit in reverse so primary
    // Save anchors cleanly on the far right.
    #[derive(Clone, Copy)]
    enum ActionItem {
        Delete,
        SepAfterDelete,
        Import,
        Export,
        Revert,
        SepBeforeValidate,
        Validate,
        Save,
    }

    let can_delete = !page.active_name.trim().is_empty()
        && page.profiles.iter().any(|p| p == page.active_name.trim());
    let order = [
        ActionItem::Delete,
        ActionItem::SepAfterDelete,
        ActionItem::Import,
        ActionItem::Export,
        ActionItem::Revert,
        ActionItem::SepBeforeValidate,
        ActionItem::Validate,
        ActionItem::Save,
    ];
    let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
    let len = order.len();

    for step in 0..len {
        let item = if rtl {
            order[len - 1 - step]
        } else {
            order[step]
        };
        match item {
            ActionItem::Delete => {
                if can_delete
                    && danger_button(ui, palette, "删除")
                        .on_hover_text("删除当前已保存的流量配置")
                        .clicked()
                {
                    page.confirm_delete = Some(page.active_name.trim().to_string());
                }
            }
            ActionItem::SepAfterDelete => {
                if can_delete {
                    toolbar_sep(ui, palette);
                }
            }
            ActionItem::Import => {
                if secondary_button(ui, palette, "导入")
                    .on_hover_text("从 YAML 文件导入配置")
                    .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_title("导入 C2Profile YAML")
                        .add_filter("Profile / YAML", &["yaml", "yml", "profile", "txt"])
                        .pick_file()
                    {
                        match std::fs::read_to_string(&path) {
                            Ok(text) => {
                                let stem = path
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("imported_profile")
                                    .to_string();
                                page.active_name = stem.clone();
                                page.yaml_body = text.clone();
                                page.original_body = text.clone();
                                page.dirty = true;
                                page.viewing_sample = false;
                                page.pending_switch = None;
                                page.error_message = None;
                                page.last_summary = None;
                                page.sync_form_from_yaml();
                                page.pending_validate =
                                    Some(state.backend.validate_c2_profile(stem, text));
                            }
                            Err(e) => state.toast_error(format!("读取失败: {e}")),
                        }
                    }
                }
            }
            ActionItem::Export => {
                let can_export = !page.yaml_body.is_empty();
                if secondary_button_enabled(ui, palette, can_export, "导出").clicked() {
                    export_yaml_dialog(state, &page.active_name, &page.yaml_body);
                }
            }
            ActionItem::Revert => {
                let can_revert =
                    !page.original_body.is_empty() && page.yaml_body != page.original_body;
                if secondary_button_enabled(ui, palette, can_revert, "还原")
                    .on_hover_text("还原为上次载入/保存的 YAML 内容")
                    .clicked()
                {
                    page.yaml_body = page.original_body.clone();
                    page.dirty = false;
                    page.pending_switch = None;
                    page.error_message = None;
                    page.last_summary = None;
                    page.sync_form_from_yaml();
                    if !page.active_name.trim().is_empty() {
                        page.pending_validate =
                            Some(state.backend.validate_c2_profile(
                                page.active_name.clone(),
                                page.yaml_body.clone(),
                            ));
                    }
                }
            }
            ActionItem::SepBeforeValidate => {
                toolbar_sep(ui, palette);
            }
            ActionItem::Validate => {
                let can_validate =
                    !page.yaml_body.trim().is_empty() && page.pending_validate.is_none();
                if secondary_button_enabled(ui, palette, can_validate, "校验")
                    .on_hover_text("校验当前 YAML 配置")
                    .clicked()
                {
                    let name = if page.active_name.trim().is_empty() {
                        "draft".to_string()
                    } else {
                        page.active_name.trim().to_string()
                    };
                    page.pending_validate = Some(
                        state
                            .backend
                            .validate_c2_profile(name, page.yaml_body.clone()),
                    );
                }
            }
            ActionItem::Save => {
                let can_save = !page.active_name.trim().is_empty()
                    && !page.yaml_body.trim().is_empty()
                    && page.pending_save.is_none();
                if ui
                    .add_enabled_ui(can_save, |ui| {
                        let save_lbl = if page.pending_save.is_some() {
                            "保存中..."
                        } else {
                            "保存"
                        };
                        primary_button(ui, palette, save_lbl)
                    })
                    .inner
                    .on_hover_text("校验并保存流量配置 (Ctrl+S)")
                    .clicked()
                {
                    let name = page.active_name.trim().to_string();
                    page.pending_save =
                        Some(state.backend.save_c2_profile(name, page.yaml_body.clone()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::BackendHandle;
    use crate::ui::theme::ThemeMode;

    #[test]
    fn extra_and_new_c2_profile_samples_parse_non_raw_chains() {
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let new_sum = backend
            .validate_c2_profile("custom_1", NEW_PROFILE_TEMPLATE)
            .wait_blocking()
            .expect("validate new profile");
        assert!(new_sum.valid);
        assert_ne!(new_sum.request_chain, "Raw");

        for (name, body) in EXTRA_SAMPLES {
            let sum = backend
                .validate_c2_profile(*name, *body)
                .wait_blocking()
                .expect("validate extra sample");
            assert!(sum.valid, "sample {name} should be valid: {:?}", sum.error);
            assert_ne!(sum.request_chain, "Raw", "sample {name} request_chain");
            assert_ne!(sum.response_chain, "Raw", "sample {name} response_chain");
        }
    }

    #[test]
    fn form_yaml_roundtrip_stays_valid() {
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut samples: Vec<(String, String)> =
            vec![("new".to_string(), NEW_PROFILE_TEMPLATE.to_string())];
        for (name, body) in EXTRA_SAMPLES {
            samples.push(((*name).to_string(), (*body).to_string()));
        }
        for s in backend.sample_c2_profiles() {
            samples.push((s.name, s.body));
        }
        for (name, body) in samples {
            let form = ProfileForm::from_yaml(&body).unwrap_or_else(|e| panic!("{name}: {e}"));
            let regenerated = form.to_yaml(&name);
            let sum = backend
                .validate_c2_profile(&name, &regenerated)
                .wait_blocking()
                .expect("validate regenerated");
            assert!(
                sum.valid,
                "{name} regenerated invalid: {:?}\n{regenerated}",
                sum.error
            );
            let form2 = ProfileForm::from_yaml(&regenerated).unwrap();
            assert_eq!(form.request_chain, form2.request_chain, "{name} chain");
            assert_eq!(form.req_kind, form2.req_kind, "{name} req_kind");
            assert_eq!(form.resp_kind, form2.resp_kind, "{name} resp_kind");
        }
    }

    fn collect_shape_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::epaint::Shape::Vec(v) => {
                for child in v {
                    collect_shape_texts(child, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn required_static_keys_and_no_id_salt_leak_and_dirty_switch_guard() {
        // 1. Required & visible staticVars resolution from chains
        assert_eq!(
            required_static_keys(
                &["xor".to_string(), "base64".to_string()],
                &["xor".to_string(), "base64".to_string()],
            ),
            vec!["xorKey"]
        );
        assert_eq!(
            required_static_keys(
                &["rc4".to_string(), "base64".to_string(), "json".to_string()],
                &["rc4".to_string(), "json".to_string()],
            ),
            vec!["rc4Key", "bindKey"]
        );
        assert_eq!(
            required_static_keys(
                &["aes128".to_string(), "hex".to_string()],
                &["base64".to_string(), "pngidat".to_string()],
            ),
            vec!["aes128Key"]
        );
        assert_eq!(
            required_static_keys(
                &["aes256".to_string(), "base64".to_string()],
                &["xml".to_string()],
            ),
            vec!["aes256Key", "aes256IV", "bindKey"]
        );
        assert!(required_static_keys(&["raw".to_string()], &["base64".to_string()]).is_empty());

        let sample_form = ProfileForm {
            request_chain: vec!["xor".to_string(), "base64".to_string()],
            response_chain: vec!["xor".to_string(), "base64".to_string()],
            xor_key: "0123456789abcdef".to_string(),
            bind_key: "non-empty-bind".to_string(),
            ..ProfileForm::default()
        };
        assert_eq!(
            sample_form.visible_static_keys(false),
            vec![StaticVarKey::XorKey, StaticVarKey::BindKey]
        );
        assert_eq!(sample_form.visible_static_keys(true).len(), 6);

        // 2. Headless render (Dark & Light) must render kv_editor without leaking ({id_salt})
        let yaml_with_headers = concat!(
            "supportPayload:\n",
            "  - java\n",
            "requestEncryptionChain: xor->base64\n",
            "responseDecryptionChain: xor->base64\n",
            "staticVars:\n",
            "  xorKey: \"0123456789abcdef\"\n",
            "request:\n",
            "  requestMethod: POST\n",
            "  requestBodyEnum: FormParameters\n",
            "  requestFormParameters:\n",
            "    payload: \"@@@CHANNEL\"\n",
            "  requestHeaders:\n",
            "    X-Custom-Req: \"1\"\n",
            "response:\n",
            "  responseCode: 200\n",
            "  responseBody: \"@@@CHANNEL\"\n",
            "  responseHeaders:\n",
            "    X-Custom-Resp: \"1\"\n",
        );

        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let saved = backend
            .save_c2_profile("hdr_test", yaml_with_headers)
            .wait_blocking()
            .expect("save hdr_test");
        assert!(saved.valid, "hdr_test invalid: {:?}", saved.error);

        let mut state = DesktopAppState::new(backend);
        let mut seeded = ProfilesPageState {
            initialized: true,
            profiles: vec!["hdr_test".to_string()],
            active_name: "hdr_test".to_string(),
            yaml_body: yaml_with_headers.to_string(),
            original_body: yaml_with_headers.to_string(),
            editor_tab: EditorTab::Form,
            ..Default::default()
        };
        seeded.sync_form_from_yaml();
        assert!(seeded.form.is_some());
        save_page_state(&mut state, STATE_KEY, seeded);

        let ctx = egui::Context::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 1200.0),
            )),
            ..Default::default()
        };

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            state.theme = mode;
            theme::apply_theme(&ctx, mode);
            let out = ctx.run(raw_input.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render(ui, &mut state);
                });
            });
            let mut texts = Vec::new();
            for clipped in &out.shapes {
                collect_shape_texts(&clipped.shape, &mut texts);
            }
            assert!(
                texts.iter().any(|t| t == "+ 添加"),
                "expected clean '+ 添加' button in {mode:?}; got {:?}",
                texts
            );
            for leak in [
                "(req_headers)",
                "(resp_headers)",
                "(req_cookies)",
                "(resp_cookies)",
                "(req_url_params)",
                "(req_form_params)",
            ] {
                assert!(
                    !texts.iter().any(|t| t.contains(leak)),
                    "leaked debug id_salt '{leak}' in {mode:?}"
                );
            }
        }

        // 3. Dirty switch guard records pending_switch without silently discarding edits
        let mut page = take_page_state::<ProfilesPageState>(&mut state, STATE_KEY);
        page.yaml_body = "edited_unsaved_yaml".to_string();
        page.dirty = true;
        page.request_switch(
            PendingSwitch::SavedProfile("other_profile".to_string()),
            &mut state,
        );
        assert_eq!(page.active_name, "hdr_test");
        assert_eq!(page.yaml_body, "edited_unsaved_yaml");
        assert!(page.dirty);
        assert_eq!(
            page.pending_switch,
            Some(PendingSwitch::SavedProfile("other_profile".to_string()))
        );

        page.request_switch(
            PendingSwitch::Preset {
                name: "xor_raw".to_string(),
                body: "preset_body".to_string(),
            },
            &mut state,
        );
        assert_eq!(page.active_name, "hdr_test");
        assert_eq!(page.yaml_body, "edited_unsaved_yaml");
        assert_eq!(
            page.pending_switch,
            Some(PendingSwitch::Preset {
                name: "xor_raw".to_string(),
                body: "preset_body".to_string(),
            })
        );

        save_page_state(&mut state, STATE_KEY, page);
        let out = ctx.run(raw_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, &mut state);
            });
        });
        let mut guard_texts = Vec::new();
        for clipped in &out.shapes {
            collect_shape_texts(&clipped.shape, &mut guard_texts);
        }
        assert!(
            guard_texts
                .iter()
                .any(|t| t.contains("放弃未保存修改并切换")),
            "expected dirty switch confirmation bar; got {:?}",
            guard_texts
        );
        assert!(
            guard_texts.iter().any(|t| t == "先保存"),
            "expected '先保存' action on dirty switch bar"
        );

        let mut clean_page = ProfilesPageState::default();
        assert_eq!(
            clean_page.guard_or_take_switch(PendingSwitch::SavedProfile("beta".to_string())),
            Some(PendingSwitch::SavedProfile("beta".to_string()))
        );
        assert!(clean_page.pending_switch.is_none());
    }
}
