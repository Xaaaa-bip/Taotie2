//! TrafficProfile / C2Profile management page: master-detail list with a structured
//! Godzilla-style form editor and a synced raw-YAML editor.

use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui};

use crate::backend::{C2ProfileDoc, C2ProfileSummary, PendingResult};
use crate::ui::components::{
    danger_button, error_banner, primary_button, secondary_button, status_badge, underline_tab,
    BadgeTone,
};
use crate::ui::pages::{
    compact_toolbar, copy_with_toast, ctrl_f_pressed, hline, numbered_code_area, save_page_state,
    search_input_focusable, take_page_state, vline, CodeAreaSpec, CodeLang,
};
use crate::ui::state::{DesktopAppState, UiEvent};
use crate::ui::theme::Palette;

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

    editor_tab: EditorTab,
    form: Option<ProfileForm>,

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
            Ok(f) => self.form = Some(f),
            Err(_) => self.form = None,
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
        if error_banner(ui, &palette, &err) {
            page.error_message = None;
        }
        ui.add_space(4.0);
    }

    if let Some(target_del) = page.confirm_delete.clone() {
        Frame::NONE
            .fill(palette.danger_soft)
            .stroke(Stroke::new(1.0_f32, palette.danger))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("确认删除流量配置 \"{target_del}\" 吗？"))
                            .size(12.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button(ui, &palette, "取消").clicked() {
                            page.confirm_delete = None;
                        }
                        if danger_button(ui, &palette, "确认删除").clicked() {
                            page.pending_delete = Some(state.backend.delete_c2_profile(target_del));
                            page.confirm_delete = None;
                        }
                    });
                });
            });
        ui.add_space(6.0);
    }

    let avail_w = ui.available_width();
    let avail_h = ui.available_height().max(380.0);

    if avail_w >= 760.0 {
        ui.horizontal_top(|ui| {
            let left_w = 232.0;
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_left_sidebar(ui, &palette, state, &mut page, avail_h);
                },
            );
            vline(ui, &palette);
            ui.add_space(4.0);
            ui.allocate_ui_with_layout(
                egui::vec2((avail_w - left_w - 8.0).max(340.0), avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_editor_pane(ui, &palette, state, &mut page, avail_h);
                },
            );
        });
    } else {
        egui::ScrollArea::vertical()
            .id_salt("profiles_compact_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                render_left_sidebar(ui, &palette, state, &mut page, 240.0);
                ui.add_space(8.0);
                render_editor_pane(ui, &palette, state, &mut page, 400.0);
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
        match res {
            Ok(doc) => {
                page.active_name = doc.name.clone();
                page.yaml_body = doc.body.clone();
                page.original_body = doc.body.clone();
                page.dirty = false;
                page.viewing_sample = false;
                page.error_message = None;
                page.sync_form_from_yaml();
                page.pending_validate = Some(state.backend.validate_c2_profile(doc.name, doc.body));
            }
            Err(e) => {
                page.error_message = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_validate) {
        match res {
            Ok(summary) => {
                if !summary.valid {
                    page.error_message = summary.error.clone();
                } else {
                    page.error_message = None;
                }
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
            }
            Err(e) => {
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
                    page.dirty = false;
                    page.viewing_sample = false;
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
) {
    Frame::NONE.fill(palette.bg_surface).show(ui, |ui| {
        ui.set_min_height(avail_h);

        compact_toolbar(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(24.0);
                ui.label(
                    RichText::new("配置列表")
                        .size(13.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if secondary_button(ui, palette, "刷新").clicked()
                        && page.pending_list.is_none()
                    {
                        page.pending_list = Some(state.backend.list_c2_profiles());
                    }
                    if secondary_button(ui, palette, "新建").clicked() {
                        let next_name = format!("custom_{}", page.profiles.len() + 1);
                        page.active_name = next_name.clone();
                        page.yaml_body = NEW_PROFILE_TEMPLATE.to_string();
                        page.original_body = page.yaml_body.clone();
                        page.dirty = true;
                        page.viewing_sample = false;
                        page.error_message = None;
                        page.last_summary = None;
                        page.editor_tab = EditorTab::Form;
                        page.sync_form_from_yaml();
                        page.pending_validate = Some(
                            state
                                .backend
                                .validate_c2_profile(next_name, page.yaml_body.clone()),
                        );
                    }
                });
            });
        });

        Frame::NONE
            .inner_margin(Margin::symmetric(8, 8))
            .show(ui, |ui| {
                let focus_search = ctrl_f_pressed(ui);
                let search_w = ui.available_width().max(150.0);
                search_input_focusable(
                    ui,
                    &mut page.filter_text,
                    search_w,
                    "过滤名称...",
                    focus_search,
                );
                ui.add_space(6.0);

                let q = page.filter_text.trim().to_ascii_lowercase();
                let filtered: Vec<_> = page
                    .profiles
                    .iter()
                    .filter(|n| q.is_empty() || n.to_ascii_lowercase().contains(&q))
                    .cloned()
                    .collect();

                let item_w = ui.available_width().max(120.0);
                egui::ScrollArea::vertical()
                    .id_salt("profiles_saved_list")
                    .max_height(210.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if filtered.is_empty() {
                            ui.label(
                                RichText::new("暂无已保存配置，可新建或选用预设模板")
                                    .size(11.5)
                                    .color(palette.text_muted),
                            );
                        } else {
                            for name in filtered {
                                let selected = !page.viewing_sample && page.active_name == name;
                                let resp = sidebar_profile_item(
                                    ui,
                                    palette,
                                    (item_w - 22.0).max(90.0),
                                    &name,
                                    selected,
                                    "载入该配置至编辑器",
                                );
                                if resp.clicked() {
                                    page.active_name = name.clone();
                                    page.viewing_sample = false;
                                    page.pending_get =
                                        Some(state.backend.get_c2_profile(name.clone()));
                                }
                                resp.context_menu(|ui| {
                                    if ui.button("载入编辑").clicked() {
                                        page.active_name = name.clone();
                                        page.viewing_sample = false;
                                        page.pending_get =
                                            Some(state.backend.get_c2_profile(name.clone()));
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
                                ui.add_space(2.0);
                            }
                        }
                    });

                ui.add_space(8.0);
                hline(ui, palette);
                ui.add_space(6.0);

                ui.label(
                    RichText::new("内置预设模板")
                        .size(12.0)
                        .strong()
                        .color(palette.text_muted),
                );
                ui.add_space(4.0);

                let mut samples = state.backend.sample_c2_profiles();
                for (name, body) in EXTRA_SAMPLES {
                    if !samples.iter().any(|s| s.name == *name) {
                        samples.push(C2ProfileDoc {
                            name: (*name).to_string(),
                            body: (*body).to_string(),
                        });
                    }
                }

                for sample in samples {
                    let is_active = page.viewing_sample && page.active_name == sample.name;
                    let resp = sidebar_profile_item(
                        ui,
                        palette,
                        item_w,
                        &sample.name,
                        is_active,
                        "载入该预设模板至编辑器",
                    );
                    if resp.clicked() {
                        page.active_name = sample.name.clone();
                        page.yaml_body = sample.body.clone();
                        page.original_body = sample.body.clone();
                        page.dirty = false;
                        page.viewing_sample = true;
                        page.error_message = None;
                        page.last_summary = None;
                        page.sync_form_from_yaml();
                        page.pending_validate =
                            Some(state.backend.validate_c2_profile(sample.name, sample.body));
                    }
                    ui.add_space(2.0);
                }
            });
    });
}

fn sidebar_profile_item(
    ui: &mut Ui,
    palette: &Palette,
    width: f32,
    label: &str,
    selected: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 25.0), Sense::click());
    let hovered = resp.hovered();
    let bg = if selected {
        palette.bg_selected
    } else if hovered {
        palette.bg_hover
    } else {
        egui::Color32::TRANSPARENT
    };
    if bg != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(3), bg);
    }
    if selected {
        let bar = egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + 2.5, rect.max.y));
        ui.painter()
            .rect_filled(bar, CornerRadius::same(1), palette.accent);
    }
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    ui.painter().text(
        egui::pos2(rect.min.x + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        palette.text_primary,
    );
    resp.on_hover_text(tooltip)
}

fn render_editor_pane(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut ProfilesPageState,
    avail_h: f32,
) {
    compact_toolbar(ui, palette, |ui| {
        if ui.available_width() >= 680.0 {
            ui.horizontal(|ui| {
                render_profile_name_bar(ui, palette, page);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.horizontal(|ui| render_profile_actions_bar(ui, palette, state, page));
                });
            });
        } else {
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| render_profile_name_bar(ui, palette, page));
                ui.horizontal_wrapped(|ui| render_profile_actions_bar(ui, palette, state, page));
            });
        }
    });

    ui.add_space(6.0);

    // Inline single-line validation strip
    if let Some(ref sum) = page.last_summary {
        ui.horizontal_wrapped(|ui| {
            let (dot_pos, _) = ui.allocate_exact_size(egui::vec2(8.0, 14.0), egui::Sense::hover());
            let dot_color = if sum.valid {
                palette.success
            } else {
                palette.danger
            };
            ui.painter().circle_filled(dot_pos.center(), 3.5, dot_color);

            if sum.valid {
                ui.label(
                    RichText::new("校验通过")
                        .size(12.0)
                        .strong()
                        .color(palette.success),
                );
                ui.label(
                    RichText::new(format!(
                        "·  {}  ·  信道: {}  ·  请求链: {}  ·  响应链: {}",
                        sum.method, sum.response_channel, sum.request_chain, sum.response_chain
                    ))
                    .size(12.0)
                    .color(palette.text_muted),
                );
            } else {
                ui.label(
                    RichText::new("校验失败")
                        .size(12.0)
                        .strong()
                        .color(palette.danger),
                );
                if let Some(ref e) = sum.error {
                    ui.label(RichText::new(e).size(12.0).color(palette.danger));
                }
            }
        });
        ui.add_space(6.0);
    }

    // Editor tabs: structured form vs raw YAML source.
    ui.horizontal(|ui| {
        if underline_tab(ui, palette, "表单配置", page.editor_tab == EditorTab::Form).clicked()
            && page.editor_tab != EditorTab::Form
        {
            page.editor_tab = EditorTab::Form;
            page.sync_form_from_yaml();
        }
        if underline_tab(ui, palette, "YAML 源码", page.editor_tab == EditorTab::Yaml).clicked() {
            page.editor_tab = EditorTab::Yaml;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(if page.dirty {
                    "已修改 · 未保存"
                } else {
                    "已同步"
                })
                .size(11.5)
                .color(if page.dirty {
                    palette.warning
                } else {
                    palette.text_muted
                }),
            );
        });
    });
    hline(ui, palette);
    ui.add_space(6.0);

    let editor_h = (ui.available_height() - 38.0)
        .max(avail_h - 106.0)
        .max(240.0);

    match page.editor_tab {
        EditorTab::Form => render_form_tab(ui, palette, page, editor_h),
        EditorTab::Yaml => render_yaml_tab(ui, palette, page, editor_h),
    }
}

fn render_form_tab(ui: &mut Ui, palette: &Palette, page: &mut ProfilesPageState, editor_h: f32) {
    let Some(mut form) = page.form.take() else {
        let mut retry = false;
        Frame::NONE
            .fill(palette.bg_surface)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(
                        "当前 YAML 无法解析为结构化表单，请先在「YAML 源码」中修正语法。",
                    )
                    .size(12.5)
                    .color(palette.danger),
                );
                if secondary_button(ui, palette, "重试解析").clicked() {
                    retry = true;
                }
            });
        if retry {
            page.sync_form_from_yaml();
        }
        return;
    };

    let mut changed = false;
    egui::ScrollArea::vertical()
        .id_salt("profiles_form_scroll")
        .auto_shrink([false, false])
        .max_height(editor_h)
        .show(ui, |ui| {
            changed |= render_basic_section(ui, palette, &mut form);
            ui.add_space(8.0);
            changed |= render_chain_section(ui, palette, &mut form);
            ui.add_space(8.0);
            changed |= render_keys_section(ui, palette, &mut form);
            ui.add_space(8.0);
            changed |= render_request_section(ui, palette, &mut form);
            ui.add_space(8.0);
            changed |= render_response_section(ui, palette, &mut form);
            ui.add_space(8.0);
            changed |= render_advanced_section(ui, palette, &mut form);
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "提示：信道模板中必须包含 @@@CHANNEL；非 Raw Body 的请求信道 / 非 Body 的响应信道要求链尾为 base64 / hex / url；静态密钥短于约定长度时按 MD5 派生。",
                )
                .size(11.5)
                .color(palette.text_muted),
            );
        });

    if changed {
        let name = page.active_name.trim().to_string();
        page.yaml_body = form.to_yaml(&name);
        page.dirty = true;
        page.last_summary = None;
    }
    page.form = Some(form);
}

fn render_yaml_tab(ui: &mut Ui, palette: &Palette, page: &mut ProfilesPageState, editor_h: f32) {
    let line_cnt = page.yaml_body.split('\n').count().max(1);
    let byte_cnt = page.yaml_body.len();
    let mut wrap_toggle = page.wrap_lines;
    let changed = numbered_code_area(
        ui,
        palette,
        CodeAreaSpec {
            id_salt: "profiles_yaml_editor_scroll",
            title: "YAML 配置",
            editable: true,
            show_copy: true,
            max_height: editor_h,
            lang: CodeLang::Yaml,
            wrap: page.wrap_lines,
        },
        &mut page.yaml_body,
        |ui| {
            ui.checkbox(&mut wrap_toggle, "自动换行");
            ui.label(
                RichText::new(format!("{line_cnt} 行 · {byte_cnt} B"))
                    .size(11.5)
                    .color(palette.text_muted),
            );
        },
    );
    page.wrap_lines = wrap_toggle;
    if changed {
        page.dirty = true;
        page.last_summary = None;
        page.sync_form_from_yaml();
    }
}

fn form_section(
    ui: &mut Ui,
    palette: &Palette,
    title: &str,
    add_contents: impl FnOnce(&mut Ui, &mut bool),
) -> bool {
    let mut changed = false;
    Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.label(
                RichText::new(title)
                    .size(12.5)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.add_space(4.0);
            add_contents(ui, &mut changed);
        });
    changed
}

fn form_text_row(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    hint: &str,
    value: &mut String,
    width: f32,
) -> bool {
    ui.label(RichText::new(label).size(12.0).color(palette.text_muted));
    let resp = ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(width),
    );
    ui.end_row();
    resp.changed()
}

fn render_basic_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    form_section(ui, palette, "基础配置", |ui, changed| {
        egui::Grid::new("profile_form_basic")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                *changed |= form_text_row(
                    ui,
                    palette,
                    "支持载荷 supportPayload",
                    "java, JavaDynamicPayload",
                    &mut form.support_payloads,
                    240.0,
                );
                *changed |= form_text_row(
                    ui,
                    palette,
                    "请求方式 requestMethod",
                    "POST / GET / PUT ...",
                    &mut form.request_method,
                    120.0,
                );
            });
    })
}

fn render_chain_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    form_section(
        ui,
        palette,
        "加密链（YAML 顺序 = 发送端编码顺序）",
        |ui, changed| {
            ui.label(
                RichText::new("请求加密链 requestEncryptionChain（客户端按此顺序加密）")
                    .size(11.5)
                    .color(palette.text_muted),
            );
            *changed |= chain_editor(ui, palette, "req_chain", &mut form.request_chain);
            if !form.request_channel_is_ascii_safe() {
                ui.label(
                    RichText::new("当前请求信道不是原始 Body，链尾必须是 base64 / hex / url")
                        .size(11.5)
                        .color(palette.danger),
                );
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new("响应加密链 responseDecryptionChain（服务端按此顺序加密）")
                    .size(11.5)
                    .color(palette.text_muted),
            );
            *changed |= chain_editor(ui, palette, "resp_chain", &mut form.response_chain);
            if !form.response_channel_is_ascii_safe() {
                ui.label(
                    RichText::new("当前响应信道是 Header / Cookie，链尾必须是 base64 / hex / url")
                        .size(11.5)
                        .color(palette.danger),
                );
            }
        },
    )
}

fn chain_editor(ui: &mut Ui, palette: &Palette, id_salt: &str, steps: &mut Vec<String>) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        if steps.is_empty() {
            ui.label(
                RichText::new("(空 = raw)")
                    .size(11.5)
                    .color(palette.text_muted),
            );
        }
        let mut move_left: Option<usize> = None;
        let mut move_right: Option<usize> = None;
        let mut remove: Option<usize> = None;
        for (idx, step) in steps.iter().enumerate() {
            Frame::NONE
                .fill(palette.bg_elevated)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{}. {}", idx + 1, step))
                                .monospace()
                                .size(12.0)
                                .color(palette.text_primary),
                        );
                        if idx > 0 && ui.small_button("◀").on_hover_text("前移").clicked() {
                            move_left = Some(idx);
                        }
                        if idx + 1 < steps.len()
                            && ui.small_button("▶").on_hover_text("后移").clicked()
                        {
                            move_right = Some(idx);
                        }
                        if ui.small_button("✕").on_hover_text("移除").clicked() {
                            remove = Some(idx);
                        }
                    });
                });
        }
        if let Some(i) = move_left {
            steps.swap(i, i - 1);
            changed = true;
        }
        if let Some(i) = move_right {
            steps.swap(i, i + 1);
            changed = true;
        }
        if let Some(i) = remove {
            steps.remove(i);
            changed = true;
        }
    });
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(format!("{id_salt}_add"))
            .selected_text("添加步骤...")
            .width(120.0)
            .show_ui(ui, |ui| {
                for step in CHAIN_STEPS {
                    if ui.button(*step).clicked() {
                        steps.push((*step).to_string());
                        changed = true;
                    }
                }
            });
        egui::ComboBox::from_id_salt(format!("{id_salt}_preset"))
            .selected_text("常用组合...")
            .width(170.0)
            .show_ui(ui, |ui| {
                for (label, spec) in CHAIN_PRESETS {
                    if ui.button(*label).clicked() {
                        *steps = spec.split("->").map(str::to_string).collect();
                        changed = true;
                    }
                }
            });
    });
    changed
}

fn render_keys_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    form_section(
        ui,
        palette,
        "静态变量 staticVars（密钥 / 绑定键）",
        |ui, changed| {
            egui::Grid::new("profile_form_keys")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "xorKey（<16 字节将 MD5 派生）",
                        "16+ chars",
                        &mut form.xor_key,
                        280.0,
                    );
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "rc4Key（可留空沿用 xorKey）",
                        "optional",
                        &mut form.rc4_key,
                        280.0,
                    );
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "aes128Key（非 16 字节将 MD5 派生）",
                        "16 bytes",
                        &mut form.aes128_key,
                        280.0,
                    );
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "aes256Key（非 32 字节将 MD5 派生）",
                        "32 bytes",
                        &mut form.aes256_key,
                        280.0,
                    );
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "aes256IV（非 16 字节将 MD5 派生）",
                        "16 bytes",
                        &mut form.aes256_iv,
                        280.0,
                    );
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "bindKey（json / form / xml 绑定键）",
                        "wsnext-bind-key!",
                        &mut form.bind_key,
                        280.0,
                    );
                });
        },
    )
}

fn render_request_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    form_section(ui, palette, "请求信道 request", |ui, changed| {
        egui::Grid::new("profile_form_req")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(
                    RichText::new("信道载体")
                        .size(12.0)
                        .color(palette.text_muted),
                );
                egui::ComboBox::from_id_salt("profile_req_channel")
                    .selected_text(form.req_kind.label())
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for kind in ReqChannelKind::ALL {
                            if ui
                                .selectable_value(&mut form.req_kind, kind, kind.label())
                                .changed()
                            {
                                *changed = true;
                            }
                        }
                    });
                ui.end_row();

                if form.req_kind.needs_name() {
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "参数 / 头 / Cookie 名称",
                        form.req_kind.default_name(),
                        &mut form.req_name,
                        220.0,
                    );
                }
                *changed |= form_text_row(
                    ui,
                    palette,
                    "信道模板（须含 @@@CHANNEL）",
                    "@@@CHANNEL",
                    &mut form.req_template,
                    340.0,
                );
                *changed |= form_text_row(
                    ui,
                    palette,
                    "信道前追加 requestChannelStartAppend",
                    "可留空，支持 \\xNN",
                    &mut form.req_start_append,
                    220.0,
                );
                *changed |= form_text_row(
                    ui,
                    palette,
                    "信道后追加 requestChannelEndAppend",
                    "可留空，支持 \\xNN",
                    &mut form.req_end_append,
                    220.0,
                );
                if form.req_kind.is_ascii_channel() {
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "固定请求体（非信道载体）",
                        "可留空",
                        &mut form.req_body_fixed,
                        280.0,
                    );
                }
            });

        if !form.req_kind.is_ascii_channel() {
            ui.add_space(4.0);
            ui.label(
                RichText::new("请求头 requestHeaders")
                    .size(11.5)
                    .color(palette.text_muted),
            );
            *changed |= kv_editor(ui, "req_headers", &mut form.req_headers, "Header 名", "值");
            ui.add_space(4.0);
            ui.label(
                RichText::new("Cookie requestCookies")
                    .size(11.5)
                    .color(palette.text_muted),
            );
            *changed |= kv_editor(ui, "req_cookies", &mut form.req_cookies, "Cookie 名", "值");
            ui.add_space(4.0);
            ui.label(
                RichText::new("URL 参数 requestUrlParameters")
                    .size(11.5)
                    .color(palette.text_muted),
            );
            *changed |= kv_editor(
                ui,
                "req_url_params",
                &mut form.req_url_params,
                "参数名",
                "值",
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("表单参数 requestFormParameters")
                    .size(11.5)
                    .color(palette.text_muted),
            );
            *changed |= kv_editor(
                ui,
                "req_form_params",
                &mut form.req_form_params,
                "参数名",
                "值",
            );
        }
    })
}

fn render_response_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    form_section(ui, palette, "响应信道 response", |ui, changed| {
        egui::Grid::new("profile_form_resp")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                *changed |= form_text_row(
                    ui,
                    palette,
                    "响应状态码 responseCode",
                    "200（0 = 不校验）",
                    &mut form.response_code,
                    120.0,
                );
                ui.label(
                    RichText::new("响应信道")
                        .size(12.0)
                        .color(palette.text_muted),
                );
                egui::ComboBox::from_id_salt("profile_resp_channel")
                    .selected_text(form.resp_kind.label())
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        for kind in RespChannelKind::ALL {
                            if ui
                                .selectable_value(&mut form.resp_kind, kind, kind.label())
                                .changed()
                            {
                                *changed = true;
                            }
                        }
                    });
                ui.end_row();

                if form.resp_kind.needs_name() {
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "响应头 / Cookie 名称",
                        form.resp_kind.default_name(),
                        &mut form.resp_name,
                        220.0,
                    );
                }
                *changed |= form_text_row(
                    ui,
                    palette,
                    "信道模板（须含 @@@CHANNEL）",
                    "@@@CHANNEL",
                    &mut form.resp_body_template,
                    340.0,
                );
                if form.resp_kind == RespChannelKind::Body {
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "响应体前缀 responseBodyStartAppend",
                        "可留空",
                        &mut form.resp_body_start,
                        240.0,
                    );
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "响应体后缀 responseBodyEndAppend",
                        "可留空",
                        &mut form.resp_body_end,
                        240.0,
                    );
                }
                *changed |= form_text_row(
                    ui,
                    palette,
                    "信道前缀 responseChannelStartAppend",
                    "可留空",
                    &mut form.resp_start_append,
                    220.0,
                );
                *changed |= form_text_row(
                    ui,
                    palette,
                    "信道后缀 responseChannelEndAppend",
                    "可留空",
                    &mut form.resp_end_append,
                    220.0,
                );
            });
        ui.add_space(4.0);
        ui.label(
            RichText::new("响应头 responseHeaders（非信道条目）")
                .size(11.5)
                .color(palette.text_muted),
        );
        *changed |= kv_editor(
            ui,
            "resp_headers",
            &mut form.resp_headers,
            "Header 名",
            "值",
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new("响应 Cookie responseCookies（非信道条目）")
                .size(11.5)
                .color(palette.text_muted),
        );
        *changed |= kv_editor(
            ui,
            "resp_cookies",
            &mut form.resp_cookies,
            "Cookie 名",
            "值",
        );
    })
}

fn render_advanced_section(ui: &mut Ui, palette: &Palette, form: &mut ProfileForm) -> bool {
    form_section(ui, palette, "高级配置 / 伪装", |ui, changed| {
        egui::Grid::new("profile_form_advanced")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                *changed |= form_text_row(
                    ui,
                    palette,
                    "请求检查 requestCheck（内存马过滤）",
                    "GetParameter->loginName == admin",
                    &mut form.request_check,
                    320.0,
                );
                ui.label(
                    RichText::new("基础头 / Cookie 合并")
                        .size(12.0)
                        .color(palette.text_muted),
                );
                ui.horizontal(|ui| {
                    *changed |= ui
                        .checkbox(&mut form.merge_basic_header, "mergeBasicHeader")
                        .changed();
                    *changed |= ui
                        .checkbox(&mut form.merge_response_cookie, "mergeResponseCookie")
                        .changed();
                });
                ui.end_row();
                ui.label(
                    RichText::new("随机 User-Agent")
                        .size(12.0)
                        .color(palette.text_muted),
                );
                *changed |= ui
                    .checkbox(&mut form.random_ua_enabled, "启用 enabledRandomUserAgent")
                    .changed();
                ui.end_row();
                if form.random_ua_enabled {
                    ui.label(
                        RichText::new("UA 列表（每行一个）")
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                    *changed |= ui
                        .add(
                            egui::TextEdit::multiline(&mut form.random_ua_list)
                                .desired_rows(2)
                                .desired_width(320.0)
                                .font(egui::TextStyle::Monospace),
                        )
                        .changed();
                    ui.end_row();
                }
                ui.label(
                    RichText::new("均衡 URI / 代理")
                        .size(12.0)
                        .color(palette.text_muted),
                );
                ui.horizontal(|ui| {
                    *changed |= ui
                        .checkbox(&mut form.balance_uris_enabled, "均衡 URI")
                        .changed();
                    *changed |= ui
                        .checkbox(&mut form.balance_proxys_enabled, "均衡代理")
                        .changed();
                    *changed |= ui
                        .checkbox(&mut form.use_http_chunk, "HTTP Chunk")
                        .changed();
                });
                ui.end_row();
                if form.balance_uris_enabled {
                    ui.label(
                        RichText::new("URIs（每行一个，支持 /*）")
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                    *changed |= ui
                        .add(
                            egui::TextEdit::multiline(&mut form.balance_uris)
                                .desired_rows(2)
                                .desired_width(320.0)
                                .font(egui::TextStyle::Monospace),
                        )
                        .changed();
                    ui.end_row();
                }
                if form.balance_proxys_enabled {
                    ui.label(
                        RichText::new("代理列表（每行一个，http/socks5）")
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                    *changed |= ui
                        .add(
                            egui::TextEdit::multiline(&mut form.balance_proxys)
                                .desired_rows(2)
                                .desired_width(320.0)
                                .font(egui::TextStyle::Monospace),
                        )
                        .changed();
                    ui.end_row();
                }
                if form.use_http_chunk {
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "分块长度 httpChunkLen",
                        "102400",
                        &mut form.http_chunk_len,
                        140.0,
                    );
                }
                ui.label(
                    RichText::new("错误重试 / 负载均衡重连")
                        .size(12.0)
                        .color(palette.text_muted),
                );
                *changed |= ui
                    .checkbox(&mut form.enabled_err_retry, "启用 enabledErrRetry")
                    .changed();
                ui.end_row();
                if form.enabled_err_retry {
                    *changed |= form_text_row(
                        ui,
                        palette,
                        "总尝试次数 errRetryNum（1=不重试）",
                        "5",
                        &mut form.err_retry_num,
                        120.0,
                    );
                }
            });
    })
}

fn kv_editor(
    ui: &mut Ui,
    id_salt: &str,
    rows: &mut Vec<(String, String)>,
    key_hint: &str,
    val_hint: &str,
) -> bool {
    let mut changed = false;
    let mut remove: Option<usize> = None;
    let mut add = false;
    for (idx, (k, v)) in rows.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(k)
                        .hint_text(key_hint)
                        .desired_width(150.0),
                )
                .changed()
            {
                changed = true;
            }
            if ui
                .add(
                    egui::TextEdit::singleline(v)
                        .hint_text(val_hint)
                        .desired_width(240.0),
                )
                .changed()
            {
                changed = true;
            }
            if ui.small_button("✕").on_hover_text("移除").clicked() {
                remove = Some(idx);
            }
        });
    }
    if let Some(i) = remove {
        rows.remove(i);
        changed = true;
    }
    ui.horizontal(|ui| {
        if ui.button(format!("+ 添加 ({id_salt})")).clicked() {
            add = true;
        }
    });
    if add {
        rows.push((String::new(), String::new()));
        changed = true;
    }
    changed
}

fn render_profile_name_bar(ui: &mut Ui, palette: &Palette, page: &mut ProfilesPageState) {
    ui.label(
        RichText::new("配置名称:")
            .size(12.5)
            .color(palette.text_muted),
    );
    if ui
        .add_sized(
            [165.0, 24.0],
            egui::TextEdit::singleline(&mut page.active_name).hint_text("profile_name"),
        )
        .changed()
    {
        page.dirty = true;
    }
    if page.dirty {
        status_badge(ui, palette, "未保存", BadgeTone::Warning);
    } else if page.viewing_sample {
        status_badge(ui, palette, "内置预设 · 可另存", BadgeTone::Info);
    }
}

fn render_profile_actions_bar(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut ProfilesPageState,
) {
    let can_save = !page.active_name.trim().is_empty()
        && !page.yaml_body.trim().is_empty()
        && page.pending_save.is_none();
    if ui
        .add_enabled_ui(can_save, |ui| {
            let save_lbl = if page.pending_save.is_some() {
                "保存中..."
            } else if page.viewing_sample && !page.dirty {
                "另存为配置"
            } else {
                "校验并保存"
            };
            primary_button(ui, palette, save_lbl)
        })
        .inner
        .on_hover_text("校验并保存流量配置 (Ctrl+S)")
        .clicked()
    {
        let name = page.active_name.trim().to_string();
        page.pending_save = Some(state.backend.save_c2_profile(name, page.yaml_body.clone()));
    }

    let can_validate = !page.yaml_body.trim().is_empty() && page.pending_validate.is_none();
    if ui
        .add_enabled_ui(can_validate, |ui| secondary_button(ui, palette, "校验"))
        .inner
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

    let can_delete = !page.active_name.trim().is_empty()
        && page.profiles.iter().any(|p| p == page.active_name.trim());
    if can_delete && danger_button(ui, palette, "删除").clicked() {
        page.confirm_delete = Some(page.active_name.trim().to_string());
    }

    if secondary_button(ui, palette, "导出...").clicked() && !page.yaml_body.is_empty() {
        let fname = if page.active_name.trim().is_empty() {
            "profile.yaml".to_string()
        } else {
            format!("{}.yaml", page.active_name.trim())
        };
        if let Some(path) = rfd::FileDialog::new()
            .set_title("导出 C2Profile YAML")
            .set_file_name(&fname)
            .save_file()
        {
            match std::fs::write(&path, page.yaml_body.as_bytes()) {
                Ok(_) => state.toast_success(format!("已导出至 {}", path.display())),
                Err(e) => state.toast_error(format!("导出失败: {e}")),
            }
        }
    }

    if secondary_button(ui, palette, "导入...").clicked() {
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
                    page.error_message = None;
                    page.last_summary = None;
                    page.sync_form_from_yaml();
                    page.pending_validate = Some(state.backend.validate_c2_profile(stem, text));
                }
                Err(e) => state.toast_error(format!("读取失败: {e}")),
            }
        }
    }

    let can_revert = !page.original_body.is_empty() && page.yaml_body != page.original_body;
    if ui
        .add_enabled_ui(can_revert, |ui| secondary_button(ui, palette, "还原"))
        .inner
        .on_hover_text("还原为上次载入/保存的 YAML 内容")
        .clicked()
    {
        page.yaml_body = page.original_body.clone();
        page.dirty = false;
        page.error_message = None;
        page.last_summary = None;
        page.sync_form_from_yaml();
        if !page.active_name.trim().is_empty() {
            page.pending_validate = Some(
                state
                    .backend
                    .validate_c2_profile(page.active_name.clone(), page.yaml_body.clone()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::BackendHandle;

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
}
