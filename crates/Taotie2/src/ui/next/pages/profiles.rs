//! TrafficProfile / C2Profile management page: master-detail list with a structured
//! Godzilla-style form editor and a synced raw-YAML editor (cpui port of the egui
//! page, layout preserved).

use cpui::{Color, FileDialog, FileDialogOutcome, Shortcut, Ui};

use crate::backend::{C2ProfileDoc, C2ProfileSummary, PendingResult};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::state::{DesktopAppState, UiEvent};
use crate::ui::next::theme::Palette;

const STATE_KEY: &str = "page:profiles";
const CHANNEL_TOKEN: &str = "@@@CHANNEL";
const EXPORT_DIALOG_KEY: &str = "profiles_export_yaml";
const IMPORT_DIALOG_KEY: &str = "profiles_import_yaml";
const FORM_LABEL_W: f32 = 80.0;
const HTTP_METHODS: &[&str] = &["POST", "GET", "PUT", "PATCH"];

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

    fn byte_hint(self, byte_len: usize, palette: &Palette) -> (String, Color) {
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

    pending_export: Option<(String, String)>,
    export_in_flight: Option<String>,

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

pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let mut page = take_page_state(state);

    if !page.initialized {
        page.initialized = true;
        page.pending_list = Some(state.backend.list_c2_profiles());
    }

    poll_pending(state, &mut page);

    // File dialog results (cpui dialogs are non-blocking).
    if let Some(outcome) = ui.file_dialog_outcome(EXPORT_DIALOG_KEY) {
        match outcome {
            FileDialogOutcome::Chosen(paths) => {
                if let Some(path) = paths.first().cloned() {
                    if let Some(body) = page.export_in_flight.take() {
                        match std::fs::write(&path, body.as_bytes()) {
                            Ok(_) => state.toast_success(format!("已导出至 {}", path.display())),
                            Err(e) => state.toast_error(format!("导出失败: {e}")),
                        }
                    }
                } else {
                    page.export_in_flight = None;
                }
            }
            _ => {
                page.export_in_flight = None;
            }
        }
    }
    if let Some((suggested_name, body)) = page.pending_export.take() {
        if !body.is_empty() {
            let fname = if suggested_name.trim().is_empty() {
                "profile.yaml".to_string()
            } else {
                format!("{}.yaml", suggested_name.trim())
            };
            ui.show_file_dialog(
                EXPORT_DIALOG_KEY,
                FileDialog::save_file()
                    .title("导出 C2Profile YAML")
                    .file_name(fname),
            );
            page.export_in_flight = Some(body);
        }
    }
    if let Some(path) = ui
        .file_dialog_result(IMPORT_DIALOG_KEY)
        .and_then(|paths| paths.first().cloned())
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
                page.pending_validate = Some(state.backend.validate_c2_profile(stem, text));
            }
            Err(e) => state.toast_error(format!("读取失败: {e}")),
        }
    }

    // Support Ctrl+S quick save when editor has valid name + body.
    if ui.shortcut_pressed(Shortcut::command('s'))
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
    }

    if let Some(target_del) = page.confirm_delete.clone() {
        ui.column().w_fill().px(8).py(4).children(|ui| {
            ui.row()
                .w_fill()
                .bg(palette.danger_soft)
                .border(1.0, palette.danger)
                .rounded(3.0)
                .px(8)
                .py(4)
                .items_center()
                .gap(6)
                .children(|ui| {
                    ui.text(format!("确认删除流量配置 \"{target_del}\" 吗？"))
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.text_primary);
                    ui.spacer();
                    if ui.button("取消").outline().small().clicked() {
                        page.confirm_delete = None;
                    }
                    if ui.button("确认删除").danger().small().clicked() {
                        page.pending_delete = Some(state.backend.delete_c2_profile(target_del));
                        page.confirm_delete = None;
                    }
                });
        });
    }

    let avail_w = ui.available_width();
    if avail_w >= 760.0 {
        let left_w = (avail_w * 0.23)
            .clamp(224.0, 276.0)
            .min((avail_w - 380.0).max(180.0));
        let editor_w = (avail_w - left_w - 1.0).max(360.0);
        ui.row().fill().children(|ui| {
            render_left_sidebar(ui, &palette, state, &mut page, left_w, None);
            ui.vertical_separator();
            render_editor_pane(ui, &palette, state, &mut page, None, Some(editor_w));
        });
    } else {
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().gap(0).children(|ui| {
                let w = ui.available_width();
                render_left_sidebar(ui, &palette, state, &mut page, w, Some(280.0));
                components::hline(ui, &palette);
                render_editor_pane(ui, &palette, state, &mut page, Some(360.0), None);
            });
        });
    }

    save_page_state(state, page);
}

fn take_page_state(state: &mut DesktopAppState) -> ProfilesPageState {
    std::mem::take(state.pages_store.get_or_default::<ProfilesPageState>(STATE_KEY))
}

fn save_page_state(state: &mut DesktopAppState, page: ProfilesPageState) {
    *state.pages_store.get_or_default::<ProfilesPageState>(STATE_KEY) = page;
}

fn error_banner(ui: &mut Ui<'_>, palette: &Palette, message: &str) -> bool {
    let mut closed = false;
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .px(12)
        .py(4)
        .children(|ui| {
            ui.text(message).text_sm().text_color(palette.danger);
            ui.spacer();
            if ui.button("关闭").outline().small().clicked() {
                closed = true;
            }
        });
    closed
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
                    page.pending_export = Some((doc.name, doc.body));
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
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut ProfilesPageState,
    width: f32,
    fixed_h: Option<f32>,
) {
    let mut sidebar = ui.column();
    sidebar = match fixed_h {
        Some(h) => sidebar.w(width).h(h),
        None => sidebar.w(width).h_fill(),
    };
    sidebar
        .bg(palette.bg_elevated)
        .gap(0)
        .children(|ui| {
            // Header strip: title + refresh/new.
            ui.column()
                .w_fill()
                .h(30.0)
                .px(8)
                .children(|ui| {
                    ui.row().fill().items_center().gap(6).children(|ui| {
                        ui.text("配置列表")
                            .font_semibold()
                            .text_color(palette.text_primary);
                        ui.spacer();
                        if ui
                            .button("刷新")
                            .outline()
                            .small()
                            .tooltip("重新加载已保存的流量配置")
                            .clicked()
                            && page.pending_list.is_none()
                        {
                            page.pending_list = Some(state.backend.list_c2_profiles());
                        }
                        if ui
                            .button("新建")
                            .primary()
                            .small()
                            .tooltip("新建空白流量配置")
                            .clicked()
                        {
                            page.request_switch(PendingSwitch::NewBlank, state);
                        }
                    });
                });
            components::hline(ui, palette);

            // Filter box.
            ui.column().w_fill().px(8).py(6).children(|ui| {
                let ctrl_f = ui.shortcut_pressed(Shortcut::command('f'));
                let resp = ui
                    .text_input(&mut page.filter_text)
                    .w_fill()
                    .small()
                    .placeholder("过滤配置与预设...")
                    .response();
                if ctrl_f {
                    ui.focus(&resp);
                }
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

            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().gap(0).children(|ui| {
                    profile_sidebar_section_header(ui, palette, "已保存配置", filtered_saved.len());
                    if filtered_saved.is_empty() {
                        let empty_msg = if q.is_empty() {
                            "暂无已保存配置"
                        } else {
                            "无匹配已保存配置"
                        };
                        ui.column().w_fill().px(16).pt(4).pb(6).children(|ui| {
                            ui.text(empty_msg).text_sm().text_color(palette.text_muted);
                        });
                    } else {
                        for name in filtered_saved {
                            let selected = !page.viewing_sample && page.active_name == name;
                            let is_dirty = selected && page.dirty;
                            let label = if is_dirty {
                                format!("{name} ●")
                            } else {
                                name.clone()
                            };
                            let tip = if is_dirty {
                                format!("{name}（未保存修改）")
                            } else {
                                name.clone()
                            };
                            let mut clicked = false;
                            let mut ctx_action: Option<String> = None;
                            let resp = ui
                                .column()
                                .w_fill()
                                .px(6)
                                .py(1)
                                .children(|ui| {
                                    let btn = ui.button(label).small().w_fill().tooltip(tip);
                                    let btn = if selected { btn.primary() } else { btn.ghost() };
                                    let resp = btn.response();
                                    clicked = resp.clicked();
                                    resp
                                });
                            if clicked && !selected {
                                page.request_switch(
                                    PendingSwitch::SavedProfile(name.clone()),
                                    state,
                                );
                            }
                            ui.context_menu(&resp).children(|ui| {
                                if ui.menu_item("载入编辑").clicked() {
                                    if !selected || !page.dirty {
                                        ctx_action = Some("edit".to_string());
                                    }
                                }
                                if ui.menu_item("复制为新配置").clicked() {
                                    ctx_action = Some("duplicate".to_string());
                                }
                                if ui.menu_item("导出 YAML...").clicked() {
                                    ctx_action = Some("export".to_string());
                                }
                                if ui.menu_item("复制名称").clicked() {
                                    ctx_action = Some("copy".to_string());
                                }
                                ui.menu_separator();
                                if ui.menu_item("删除").danger().clicked() {
                                    ctx_action = Some("delete".to_string());
                                }
                            });
                            match ctx_action.as_deref() {
                                Some("edit") => {
                                    page.request_switch(
                                        PendingSwitch::SavedProfile(name.clone()),
                                        state,
                                    );
                                }
                                Some("duplicate") => {
                                    if selected {
                                        let copy_name =
                                            unique_profile_name(&page.profiles, &name);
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
                                }
                                Some("export") => {
                                    if selected {
                                        page.pending_export =
                                            Some((name.clone(), page.yaml_body.clone()));
                                    } else {
                                        page.post_get_action = PostGetAction::Export;
                                        page.pending_get =
                                            Some(state.backend.get_c2_profile(name.clone()));
                                    }
                                }
                                Some("copy") => {
                                    state.emit_event(UiEvent::CopyText(name.clone()));
                                }
                                Some("delete") => {
                                    page.confirm_delete = Some(name.clone());
                                }
                                _ => {}
                            }
                        }
                    }

                    ui.column().h(10).w_fill();
                    ui.column().w_fill().px(16).children(|ui| {
                        components::hline(ui, palette);
                    });
                    ui.column().h(6).w_fill();
                    profile_sidebar_section_header(
                        ui,
                        palette,
                        "内置预设模板",
                        filtered_samples.len(),
                    );
                    if filtered_samples.is_empty() {
                        ui.column().w_fill().px(16).pt(4).pb(6).children(|ui| {
                            ui.text("无匹配预设模板")
                                .text_sm()
                                .text_color(palette.text_muted);
                        });
                    } else {
                        for sample in filtered_samples {
                            let is_active =
                                page.viewing_sample && page.active_name == sample.name;
                            let is_dirty = is_active && page.dirty;
                            let label = if is_dirty {
                                format!("{} ●", sample.name)
                            } else {
                                sample.name.clone()
                            };
                            let tip = if is_dirty {
                                format!("{}（未保存修改）", sample.name)
                            } else {
                                sample.name.clone()
                            };
                            let mut clicked = false;
                            let mut ctx_action: Option<String> = None;
                            let resp = ui
                                .column()
                                .w_fill()
                                .px(6)
                                .py(1)
                                .children(|ui| {
                                    let btn = ui.button(label).small().w_fill().tooltip(tip);
                                    let btn =
                                        if is_active { btn.primary() } else { btn.ghost() };
                                    let resp = btn.response();
                                    clicked = resp.clicked();
                                    resp
                                });
                            if clicked && !is_active {
                                page.request_switch(
                                    PendingSwitch::Preset {
                                        name: sample.name.clone(),
                                        body: sample.body.clone(),
                                    },
                                    state,
                                );
                            }
                            ui.context_menu(&resp).children(|ui| {
                                if ui.menu_item("载入预设").clicked() {
                                    ctx_action = Some("load".to_string());
                                }
                                if ui.menu_item("基于此预设新建").clicked() {
                                    ctx_action = Some("new".to_string());
                                }
                                if ui.menu_item("导出 YAML...").clicked() {
                                    ctx_action = Some("export".to_string());
                                }
                                if ui.menu_item("复制名称").clicked() {
                                    ctx_action = Some("copy".to_string());
                                }
                            });
                            match ctx_action.as_deref() {
                                Some("load") => {
                                    page.request_switch(
                                        PendingSwitch::Preset {
                                            name: sample.name.clone(),
                                            body: sample.body.clone(),
                                        },
                                        state,
                                    );
                                }
                                Some("new") => {
                                    let next_name =
                                        unique_profile_name(&page.profiles, &sample.name);
                                    page.request_switch(
                                        PendingSwitch::NewFromTemplate {
                                            name: next_name,
                                            body: sample.body.clone(),
                                        },
                                        state,
                                    );
                                }
                                Some("export") => {
                                    page.pending_export =
                                        Some((sample.name.clone(), sample.body.clone()));
                                }
                                Some("copy") => {
                                    state.emit_event(UiEvent::CopyText(sample.name.clone()));
                                }
                                _ => {}
                            }
                        }
                    }
                    ui.column().h(8).w_fill();
                });
            });
        });
}

fn profile_sidebar_section_header(ui: &mut Ui<'_>, palette: &Palette, title: &str, count: usize) {
    ui.column().w_fill().px(12).pt(3).pb(3).children(|ui| {
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            ui.text(title)
                .text_sm()
                .font_semibold()
                .text_color(palette.text_muted);
            ui.spacer();
            components::status_badge(ui, count.to_string(), BadgeTone::Neutral);
        });
    });
    ui.column().h(3).w_fill();
}

fn render_editor_pane(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut ProfilesPageState,
    compact_editor_h: Option<f32>,
    fixed_w: Option<f32>,
) {
    let mut pane = ui.column();
    pane = match fixed_w {
        Some(w) => pane.w(w).h_fill(),
        None => pane.fill(),
    };
    pane.bg(palette.bg_surface).gap(0).children(|ui| {
        // Toolbar: profile name + status + actions.
        components::toolbar_strip(ui, palette, |ui| {
            ui.row()
                .fill()
                .items_center()
                .px(10)
                .gap(6)
                .children(|ui| {
                    render_profile_toolbar(ui, palette, state, page);
                });
        });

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
            ui.column().w_fill().px(16).pt(6).pb(2).children(|ui| {
                ui.row()
                    .w_fill()
                    .bg(palette.warning_soft)
                    .border(1.0, palette.warning)
                    .rounded(3.0)
                    .px(8)
                    .py(4)
                    .items_center()
                    .gap(6)
                    .children(|ui| {
                        ui.text(prompt_text.as_str())
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_primary);
                        ui.spacer();
                        if ui.button("取消").outline().small().clicked() {
                            page.pending_switch = None;
                        }
                        if ui
                            .button("放弃未保存修改并切换")
                            .danger()
                            .small()
                            .clicked()
                        {
                            page.apply_switch(target_switch.clone(), state);
                        }
                        let can_save = !page.active_name.trim().is_empty()
                            && !page.yaml_body.trim().is_empty()
                            && page.pending_save.is_none();
                        if ui
                            .button("先保存")
                            .primary()
                            .small()
                            .disabled(!can_save)
                            .clicked()
                        {
                            let name = page.active_name.trim().to_string();
                            page.switch_after_save = page.pending_switch.take();
                            page.pending_save = Some(
                                state
                                    .backend
                                    .save_c2_profile(name, page.yaml_body.clone()),
                            );
                        }
                    });
            });
        }

        // Editor tabs + validation summary.
        ui.column().w_fill().px(6).pt(2).children(|ui| {
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                let tab_opts = [
                    (EditorTab::Form, "表单配置"),
                    (EditorTab::Yaml, "YAML 源码"),
                ];
                let mut tab = page.editor_tab;
                ui.tabs(&mut tab, &tab_opts).line();
                if tab != page.editor_tab {
                    page.editor_tab = tab;
                    if tab == EditorTab::Form {
                        page.sync_form_from_yaml();
                    }
                }
                ui.spacer();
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
                        ui.text(detail.as_str())
                            .text_sm()
                            .text_color(palette.text_muted)
                            .truncate()
                            .w_fill()
                            .tooltip(detail);
                        components::status_badge(ui, "校验通过", BadgeTone::Success);
                    } else {
                        components::status_badge(ui, "校验失败", BadgeTone::Danger);
                    }
                } else if page.pending_validate.is_some() {
                    ui.text("校验中...")
                        .text_sm()
                        .text_color(palette.text_muted);
                }
            });
        });
        components::hline(ui, palette);

        // Compact validation error strip.
        if let Some(err) = page
            .last_summary
            .as_ref()
            .filter(|s| !s.valid)
            .and_then(|s| s.error.as_deref())
        {
            let err = err.to_string();
            ui.column().w_fill().px(16).pt(6).children(|ui| {
                ui.row()
                    .w_fill()
                    .bg(palette.danger_soft)
                    .border(1.0, palette.danger)
                    .rounded(2.0)
                    .px(8)
                    .py(3)
                    .items_center()
                    .gap(6)
                    .children(|ui| {
                        ui.text("校验失败:")
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.danger);
                        ui.text(err.as_str())
                            .text_sm()
                            .text_color(palette.text_primary)
                            .truncate()
                            .w_fill()
                            .tooltip(err.clone());
                    });
            });
        }

        match page.editor_tab {
            EditorTab::Form => render_form_tab(ui, palette, page, compact_editor_h.is_some()),
            EditorTab::Yaml => {
                render_yaml_tab(ui, palette, state, page, compact_editor_h)
            }
        }
    });
}

fn render_profile_toolbar(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut ProfilesPageState,
) {
    ui.text("配置名称")
        .text_sm()
        .text_color(palette.text_muted);
    let prev_name = page.active_name.clone();
    if ui
        .text_input(&mut page.active_name)
        .w(210.0)
        .small()
        .placeholder("profile_name")
        .changed()
        && page.active_name != prev_name
    {
        page.dirty = true;
    }
    if page.dirty {
        status_dot_label(ui, palette.warning, "未保存修改", palette.text_muted);
    } else if page.viewing_sample {
        ui.badge("内置预设")
            .tooltip("内置预设可直接编辑；保存后写入数据库并覆盖内置默认内容");
    } else if !page.active_name.trim().is_empty() {
        status_dot_label(ui, palette.success, "已保存", palette.text_muted);
    }

    ui.spacer();

    let can_delete = !page.active_name.trim().is_empty()
        && page
            .profiles
            .iter()
            .any(|p| p == page.active_name.trim());
    if can_delete
        && ui
            .button("删除")
            .danger()
            .small()
            .tooltip("删除当前已保存的流量配置")
            .clicked()
    {
        page.confirm_delete = Some(page.active_name.trim().to_string());
    }
    if can_delete {
        ui.vertical_separator();
    }
    if ui
        .button("导入")
        .outline()
        .small()
        .tooltip("从 YAML 文件导入配置")
        .clicked()
    {
        ui.show_file_dialog(
            IMPORT_DIALOG_KEY,
            FileDialog::open_file()
                .title("导入 C2Profile YAML")
                .filter("Profile / YAML", &["yaml", "yml", "profile", "txt"]),
        );
    }
    let can_export = !page.yaml_body.is_empty();
    if ui
        .button("导出")
        .outline()
        .small()
        .disabled(!can_export)
        .clicked()
    {
        page.pending_export = Some((page.active_name.clone(), page.yaml_body.clone()));
    }
    let can_revert = !page.original_body.is_empty() && page.yaml_body != page.original_body;
    if ui
        .button("还原")
        .outline()
        .small()
        .disabled(!can_revert)
        .tooltip("还原为上次载入/保存的 YAML 内容")
        .clicked()
    {
        page.yaml_body = page.original_body.clone();
        page.dirty = false;
        page.pending_switch = None;
        page.error_message = None;
        page.last_summary = None;
        page.sync_form_from_yaml();
        if !page.active_name.trim().is_empty() {
            page.pending_validate = Some(state.backend.validate_c2_profile(
                page.active_name.clone(),
                page.yaml_body.clone(),
            ));
        }
    }
    ui.vertical_separator();
    let can_validate = !page.yaml_body.trim().is_empty() && page.pending_validate.is_none();
    if ui
        .button("校验")
        .outline()
        .small()
        .disabled(!can_validate)
        .tooltip("校验当前 YAML 配置")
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
    let can_save = !page.active_name.trim().is_empty()
        && !page.yaml_body.trim().is_empty()
        && page.pending_save.is_none();
    let save_lbl = if page.pending_save.is_some() {
        "保存中..."
    } else {
        "保存"
    };
    if ui
        .button(save_lbl)
        .primary()
        .small()
        .disabled(!can_save)
        .tooltip("校验并保存流量配置 (Ctrl+S)")
        .clicked()
    {
        let name = page.active_name.trim().to_string();
        page.pending_save = Some(state.backend.save_c2_profile(name, page.yaml_body.clone()));
    }
}

fn status_dot_label(ui: &mut Ui<'_>, dot_color: Color, text: &str, text_color: Color) {
    ui.row().items_center().gap(5).children(|ui| {
        ui.row().size(6.0, 6.0).rounded_full().bg(dot_color);
        ui.text(text).text_sm().text_color(text_color);
    });
}

fn profile_card<R>(
    ui: &mut Ui<'_>,
    palette: &Palette,
    add_contents: impl FnOnce(&mut Ui<'_>) -> R,
) -> R {
    ui.column()
        .w_fill()
        .bg(palette.bg_elevated)
        .border(1.0, palette.border)
        .rounded(6.0)
        .px(12)
        .pt(10)
        .pb(12)
        .gap(4)
        .children(add_contents)
}

fn profile_section_header(ui: &mut Ui<'_>, palette: &Palette, title: &str, hint: Option<&str>) {
    ui.column().w_fill().gap(3).children(|ui| {
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text(title)
                .font_semibold()
                .text_color(palette.text_primary);
            if let Some(hint) = hint {
                ui.text(hint)
                    .text_sm()
                    .text_color(palette.text_muted)
                    .truncate()
                    .w_fill();
            }
        });
        components::hline(ui, palette);
    });
}

fn render_form_tab(
    ui: &mut Ui<'_>,
    palette: &Palette,
    page: &mut ProfilesPageState,
    compact: bool,
) {
    let Some(mut form) = page.form.take() else {
        if page.yaml_body.trim().is_empty() && page.form_parse_error.is_none() {
            ui.column().w_fill().px(16).py(14).children(|ui| {
                ui.text("请从左侧选择已有配置、内置预设，或点击「新建」开始编辑。")
                    .text_color(palette.text_muted);
            });
            return;
        }
        let err_detail = page.form_parse_error.clone().unwrap_or_else(|| {
            "YAML 无法解析为结构化表单，请在「YAML 源码」中检查语法。".to_string()
        });
        let mut retry = false;
        let mut goto_yaml = false;
        ui.column().w_fill().px(16).py(10).children(|ui| {
            ui.column()
                .w_fill()
                .bg(palette.danger_soft)
                .border(1.0, palette.danger)
                .rounded(3.0)
                .p(10)
                .gap(4)
                .children(|ui| {
                    ui.text("YAML 解析失败，无法渲染结构化表单")
                        .font_semibold()
                        .text_color(palette.danger);
                    ui.text(err_detail.as_str())
                        .mono()
                        .text_sm()
                        .text_color(palette.text_primary);
                    ui.row().w_fill().gap(6).children(|ui| {
                        if ui.button("重试解析").outline().small().clicked() {
                            retry = true;
                        }
                        if ui
                            .button("切换到 YAML 源码")
                            .outline()
                            .small()
                            .clicked()
                        {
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
    let body = |ui: &mut Ui<'_>, form: &mut ProfileForm, changed: &mut bool, page: &mut ProfilesPageState| {
        ui.column()
            .w_fill()
            .px(14)
            .pt(10)
            .pb(16)
            .gap(0)
            .children(|ui| {
                profile_card(ui, palette, |ui| {
                    *changed |= render_basic_section(ui, palette, form);
                });
                ui.column().h(10).w_fill();
                profile_card(ui, palette, |ui| {
                    *changed |= render_chain_section(ui, palette, form);
                });
                ui.column().h(10).w_fill();
                profile_card(ui, palette, |ui| {
                    *changed |= render_keys_section(ui, palette, form, &mut page.show_all_keys);
                });
                ui.column().h(10).w_fill();
                *changed |= render_channels_pair(ui, palette, form);
                ui.column().h(10).w_fill();
                profile_card(ui, palette, |ui| {
                    *changed |= render_advanced_section(ui, palette, form);
                });
                ui.column().h(6).w_fill();
            });
    };
    if compact {
        body(ui, &mut form, &mut changed, page);
    } else {
        ui.scroll().fill().children(|ui| {
            body(ui, &mut form, &mut changed, page);
        });
    }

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
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut ProfilesPageState,
    fixed_h: Option<f32>,
) {
    let line_cnt = page.yaml_body.split('\n').count().max(1);
    let byte_cnt = page.yaml_body.len();
    let mut format_clicked = false;
    let mut wrap_toggle = page.wrap_lines;
    let mut body_changed = false;
    {
        let mut root = ui.column();
        root = match fixed_h {
            Some(h) => root.w_fill().h(h + 60.0),
            None => root.fill(),
        };
        root.px(14).pt(10).pb(14).gap(0).children(|ui| {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.text("YAML 源码")
                    .font_semibold()
                    .text_color(palette.text_primary);
                ui.spacer();
                if ui.button("格式化").outline().small().clicked() {
                    format_clicked = true;
                }
                ui.checkbox(&mut wrap_toggle, "自动换行");
                ui.text(format!("{line_cnt} 行 · {byte_cnt} B"))
                    .text_sm()
                    .text_color(palette.text_muted);
            });
            ui.column().h(6).w_fill();
            let mut area = ui.column();
            area = match fixed_h {
                Some(h) => area.w_fill().h(h),
                None => area.fill(),
            };
            area.bg(palette.code_bg)
                .border(1.0, palette.border)
                .rounded(4.0)
                .children(|ui| {
                    body_changed = code_editor::render(
                        ui,
                        palette,
                        "profiles_yaml_editor",
                        &mut page.yaml_body,
                        CodeLang::Yaml,
                        true,
                        wrap_toggle,
                        true,
                        "YAML 源码",
                    );
                });
        });
    }
    page.wrap_lines = wrap_toggle;
    if body_changed {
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

fn form_label(ui: &mut Ui<'_>, palette: &Palette, text: &str) {
    ui.text(text)
        .text_sm()
        .text_color(palette.text_muted)
        .truncate()
        .w(FORM_LABEL_W);
}

fn form_text_row(
    ui: &mut Ui<'_>,
    palette: &Palette,
    label: &str,
    hint: &str,
    value: &mut String,
    width: f32,
) -> bool {
    let mut changed = false;
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        form_label(ui, palette, label);
        changed = ui
            .text_input(value)
            .placeholder(hint)
            .w(width)
            .small()
            .changed();
    });
    changed
}

fn render_method_combo(ui: &mut Ui<'_>, form: &mut ProfileForm, width: f32) -> bool {
    let prev = form.request_method.clone();
    let current = form.request_method.trim().to_string();
    let display = if current.is_empty() { "POST" } else { current.as_str() };
    let is_custom =
        !current.is_empty() && !HTTP_METHODS.iter().any(|m| m.eq_ignore_ascii_case(&current));
    let mut options: Vec<(String, String)> = HTTP_METHODS
        .iter()
        .map(|m| ((*m).to_string(), (*m).to_string()))
        .collect();
    if is_custom && !options.iter().any(|(v, _)| v.eq_ignore_ascii_case(&current)) {
        options.push((current.clone(), current.clone()));
    } else if let Some((_, label)) = options.iter_mut().find(|(v, _)| v.eq_ignore_ascii_case(&current))
    {
        // Keep the option label matching the canonical method.
        let _ = label;
    }
    let mut chosen = if options.iter().any(|(v, _)| *v == form.request_method) {
        form.request_method.clone()
    } else if options.iter().any(|(v, _)| v.eq_ignore_ascii_case(&current)) {
        options
            .iter()
            .find(|(v, _)| v.eq_ignore_ascii_case(&current))
            .map(|(v, _)| v.clone())
            .unwrap_or_else(|| "POST".to_string())
    } else {
        form.request_method.clone()
    };
    let _ = display;
    let resp_changed = ui.select(&mut chosen, &options).w(width).small().changed();
    if resp_changed && chosen != prev {
        form.request_method = chosen;
        return true;
    }
    false
}

fn render_basic_section(ui: &mut Ui<'_>, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    profile_section_header(
        ui,
        palette,
        "基础配置",
        Some("载荷类型 · 请求方式 · 响应校验"),
    );
    ui.column().h(7).w_fill();

    let avail_w = ui.available_width();
    if avail_w >= 632.0 {
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            form_label(ui, palette, "支持载荷");
            changed |= ui
                .text_input(&mut form.support_payloads)
                .placeholder("java, JavaDynamicPayload")
                .w(196.0)
                .small()
                .changed();

            form_label(ui, palette, "请求方式");
            changed |= render_method_combo(ui, form, 88.0);

            form_label(ui, palette, "响应码");
            changed |= ui
                .text_input(&mut form.response_code)
                .placeholder("200")
                .w(64.0)
                .small()
                .tooltip("期望 HTTP 响应状态码（0 = 不校验）")
                .changed();
        });
    } else {
        let field_w = (avail_w - FORM_LABEL_W - 12.0).clamp(140.0, 260.0);
        changed |= form_text_row(
            ui,
            palette,
            "支持载荷",
            "java, JavaDynamicPayload",
            &mut form.support_payloads,
            field_w,
        );
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            form_label(ui, palette, "请求方式");
            changed |= render_method_combo(ui, form, 100.0);
        });
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            form_label(ui, palette, "响应码");
            changed |= ui
                .text_input(&mut form.response_code)
                .placeholder("200")
                .w(72.0)
                .small()
                .tooltip("期望 HTTP 响应状态码（0 = 不校验）")
                .changed();
        });
    }
    changed
}

fn render_ascii_warning_bar(
    ui: &mut Ui<'_>,
    palette: &Palette,
    message: &str,
    steps: &mut Vec<String>,
) -> bool {
    let mut fixed = false;
    ui.column().h(4).w_fill();
    ui.column()
        .w_fill()
        .bg(palette.danger_soft)
        .border(1.0, palette.danger)
        .rounded(3.0)
        .px(8)
        .py(3)
        .children(|ui| {
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                ui.text(message)
                    .text_sm()
                    .text_color(palette.danger)
                    .truncate()
                    .w_fill();
                if ui.button("+ 追加 base64").outline().small().clicked() {
                    steps.push("base64".to_string());
                    fixed = true;
                }
            });
        });
    fixed
}

fn render_chain_section(ui: &mut Ui<'_>, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    profile_section_header(
        ui,
        palette,
        "加密链",
        Some("按顺序执行；非 Raw Body 信道链尾需输出 base64 / hex / url"),
    );
    ui.column().h(7).w_fill();

    let avail_w = ui.available_width();
    if avail_w >= 640.0 {
        let col_w = ((avail_w - 16.0) * 0.5).floor().max(260.0);
        ui.row().w_fill().gap(16).children(|ui| {
            ui.column().w(col_w).gap(4).children(|ui| {
                let req_unsafe = !form.request_channel_is_ascii_safe();
                let (c, sync) = render_chain_column(
                    ui,
                    palette,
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
            });
            ui.column().w(col_w).gap(4).children(|ui| {
                let resp_unsafe = !form.response_channel_is_ascii_safe();
                let (c, _) = render_chain_column(
                    ui,
                    palette,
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
            });
        });
    } else {
        let req_unsafe = !form.request_channel_is_ascii_safe();
        let (c, sync) = render_chain_column(
            ui,
            palette,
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

        ui.column().h(10).w_fill();
        let resp_unsafe = !form.response_channel_is_ascii_safe();
        let (c, _) = render_chain_column(
            ui,
            palette,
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
    ui: &mut Ui<'_>,
    palette: &Palette,
    title: &str,
    steps: &mut Vec<String>,
    ascii_unsafe: bool,
    sync_label: Option<&str>,
) -> (bool, bool) {
    let mut changed = false;
    let mut sync_clicked = false;
    let mut add_step: Option<&'static str> = None;
    let mut preset_spec: Option<&'static str> = None;

    // Header row: title + count, quiet controls.
    ui.row().w_fill().items_center().gap(4).children(|ui| {
        ui.text(format!("{title} ({})", steps.len()))
            .text_sm()
            .font_semibold()
            .text_color(palette.text_primary);
        ui.spacer();
        if let Some(lbl) = sync_label {
            if ui
                .button(lbl)
                .ghost()
                .small()
                .tooltip("将请求加密链同步至响应加密链")
                .clicked()
            {
                sync_clicked = true;
            }
        }
        let preset_resp = ui.button("组合 ▼").outline().small().response();
        ui.dropdown_menu(&preset_resp).children(|ui| {
            for (label, spec) in CHAIN_PRESETS {
                if ui.menu_item(*label).clicked() {
                    preset_spec = Some(*spec);
                }
            }
        });
        let add_resp = ui.button("+ 添加").outline().small().response();
        ui.dropdown_menu(&add_resp).children(|ui| {
            for step in CHAIN_STEPS {
                if ui.menu_item(*step).clicked() {
                    add_step = Some(*step);
                }
            }
        });
    });

    ui.column().h(3).w_fill();

    let mut move_up: Option<usize> = None;
    let mut move_down: Option<usize> = None;
    let mut remove: Option<usize> = None;
    let total = steps.len();

    ui.column()
        .w_fill()
        .bg(palette.bg_surface)
        .border(1.0, palette.border)
        .rounded(3.0)
        .p(1)
        .gap(0)
        .children(|ui| {
            if steps.is_empty() {
                ui.column().w_fill().px(10).py(6).children(|ui| {
                    ui.text("无加密步骤（明文直传）")
                        .text_sm()
                        .text_color(palette.text_muted);
                });
            } else {
                for (idx, step) in steps.iter().enumerate() {
                    let is_unsafe_tail = ascii_unsafe && idx + 1 == total;
                    let step_color = if is_unsafe_tail {
                        palette.danger
                    } else {
                        palette.text_primary
                    };
                    ui.row().w_fill().items_center().gap(2).px(8).children(|ui| {
                        ui.text(format!("{}", idx + 1))
                            .mono()
                            .text_sm()
                            .text_color(palette.text_muted)
                            .w(22.0);
                        {
                            let step_el = ui
                                .text(step.as_str())
                                .mono()
                                .text_sm()
                                .text_color(step_color);
                            if is_unsafe_tail {
                                step_el.tooltip(
                                    "当前信道要求链尾步骤输出 ASCII 文本（base64 / hex / url）",
                                );
                            }
                        }
                        ui.spacer();
                        if ui
                            .button("↑")
                            .ghost()
                            .small()
                            .w(22.0)
                            .disabled(idx == 0)
                            .tooltip("上移")
                            .clicked()
                        {
                            move_up = Some(idx);
                        }
                        if ui
                            .button("↓")
                            .ghost()
                            .small()
                            .w(22.0)
                            .disabled(idx + 1 >= total)
                            .tooltip("下移")
                            .clicked()
                        {
                            move_down = Some(idx);
                        }
                        if ui
                            .button("×")
                            .ghost()
                            .small()
                            .w(22.0)
                            .tooltip("移除步骤")
                            .clicked()
                        {
                            remove = Some(idx);
                        }
                    });
                    if idx + 1 < total {
                        components::hline(ui, palette);
                    }
                }
            }
        });

    if let Some(spec) = preset_spec {
        *steps = spec.split("->").map(str::to_string).collect();
        changed = true;
    }
    if let Some(step) = add_step {
        steps.push(step.to_string());
        changed = true;
    }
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

    (changed, sync_clicked)
}

fn render_keys_section(
    ui: &mut Ui<'_>,
    palette: &Palette,
    form: &mut ProfileForm,
    show_all_keys: &mut bool,
) -> bool {
    let mut changed = false;
    let visible_count = form.visible_static_keys(false).len();
    ui.column().w_fill().gap(3).children(|ui| {
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            ui.text("静态变量")
                .font_semibold()
                .text_color(palette.text_primary)
                .tooltip("YAML 字段: staticVars");
            ui.text("按当前加密链显示所需密钥")
                .text_sm()
                .text_color(palette.text_muted)
                .truncate()
                .w_fill();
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
            if ui.button(toggle_lbl).ghost().small().clicked() {
                *show_all_keys = !*show_all_keys;
            }
        });
        components::hline(ui, palette);
    });
    ui.column().h(6).w_fill();

    let visible = form.visible_static_keys(*show_all_keys);
    if visible.is_empty() {
        ui.text("当前加密链无需静态密钥")
            .text_sm()
            .text_color(palette.text_muted);
        return false;
    }

    let input_w = (ui.available_width() - FORM_LABEL_W - 196.0).clamp(150.0, 280.0);
    for key in visible {
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            form_label(ui, palette, key.yaml_name());
            let val = form.key_value_mut(key);
            if ui
                .text_input(val)
                .placeholder(key.hint())
                .mono()
                .small()
                .w(input_w)
                .changed()
            {
                changed = true;
            }
            let byte_len = val.len();
            let (hint_text, hint_color) = key.byte_hint(byte_len, palette);
            ui.text(hint_text)
                .text_sm()
                .text_color(hint_color)
                .truncate()
                .w_fill();
        });
    }
    changed
}

fn render_channels_pair(ui: &mut Ui<'_>, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    let avail_w = ui.available_width();
    if avail_w >= 700.0 {
        let col_w = ((avail_w - 10.0) * 0.5).floor().max(280.0);
        ui.row().w_fill().gap(10).children(|ui| {
            ui.column().w(col_w).children(|ui| {
                profile_card(ui, palette, |ui| {
                    changed |= render_request_section(ui, palette, form);
                });
            });
            ui.column().w(col_w).children(|ui| {
                profile_card(ui, palette, |ui| {
                    changed |= render_response_section(ui, palette, form);
                });
            });
        });
    } else {
        profile_card(ui, palette, |ui| {
            changed |= render_request_section(ui, palette, form);
        });
        ui.column().h(10).w_fill();
        profile_card(ui, palette, |ui| {
            changed |= render_response_section(ui, palette, form);
        });
    }
    changed
}

fn render_template_row(
    ui: &mut Ui<'_>,
    palette: &Palette,
    template: &mut String,
    field_w: f32,
) -> bool {
    let mut changed = false;
    let mut insert_token = false;
    ui.row().w_fill().items_start().gap(8).children(|ui| {
        form_label(ui, palette, "信道模板");
        ui.column().w(field_w).gap(2).children(|ui| {
            if ui
                .text_input(template)
                .placeholder(CHANNEL_TOKEN)
                .small()
                .changed()
            {
                changed = true;
            }
            if !template.contains(CHANNEL_TOKEN) {
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.text("缺少 @@@CHANNEL")
                        .text_sm()
                        .text_color(palette.warning)
                        .truncate()
                        .w_fill();
                    if ui
                        .button("插入 @@@CHANNEL")
                        .outline()
                        .small()
                        .clicked()
                    {
                        insert_token = true;
                    }
                });
            }
        });
    });
    if insert_token {
        if template.is_empty() {
            *template = CHANNEL_TOKEN.to_string();
        } else {
            template.push_str(CHANNEL_TOKEN);
        }
        changed = true;
    }
    changed
}

fn render_request_section(ui: &mut Ui<'_>, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    profile_section_header(
        ui,
        palette,
        "请求信道",
        Some("请求体 / 参数 / 请求头 / Cookie"),
    );
    ui.column().h(7).w_fill();

    let field_w = (ui.available_width() - FORM_LABEL_W - 12.0).clamp(150.0, 320.0);
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        form_label(ui, palette, "信道载体");
        let prev = form.req_kind;
        let opts: Vec<(ReqChannelKind, &'static str)> = ReqChannelKind::ALL
            .iter()
            .map(|k| (*k, k.label()))
            .collect();
        ui.select(&mut form.req_kind, &opts).w(field_w).small();
        if form.req_kind != prev {
            changed = true;
        }
    });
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

    ui.column().h(6).w_fill();
    changed |= kv_collapsing(
        ui,
        palette,
        KvSpec {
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
            title: "表单参数",
            key_hint: "参数名",
            val_hint: "值",
        },
        &mut form.req_form_params,
    );
    changed
}

fn render_response_section(ui: &mut Ui<'_>, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    profile_section_header(ui, palette, "响应信道", Some("响应体 / 响应头 / Cookie"));
    ui.column().h(7).w_fill();

    let field_w = (ui.available_width() - FORM_LABEL_W - 12.0).clamp(150.0, 320.0);
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        form_label(ui, palette, "响应载体");
        let prev = form.resp_kind;
        let opts: Vec<(RespChannelKind, &'static str)> = RespChannelKind::ALL
            .iter()
            .map(|k| (*k, k.label()))
            .collect();
        ui.select(&mut form.resp_kind, &opts).w(field_w).small();
        if form.resp_kind != prev {
            changed = true;
        }
    });
    if form.resp_kind.needs_name() {
        changed |= form_text_row(
            ui,
            palette,
            "载体名称",
            form.resp_kind.default_name(),
            &mut form.resp_name,
            field_w,
        );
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

    ui.column().h(6).w_fill();
    changed |= kv_collapsing(
        ui,
        palette,
        KvSpec {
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

fn render_advanced_section(ui: &mut Ui<'_>, palette: &Palette, form: &mut ProfileForm) -> bool {
    let mut changed = false;
    let summary = advanced_summary(form);
    let heading = format!("高级配置 / 伪装  ·  {summary}");
    let _ = ui
        .collapsible(heading)
        .default_open(false)
        .children(|ui| {
            components::hline(ui, palette);
            ui.column().h(6).w_fill();
            let field_w = (ui.available_width() - FORM_LABEL_W - 24.0).clamp(160.0, 320.0);
            changed |= form_text_row(
                ui,
                palette,
                "请求检查",
                "GetParameter->loginName == admin",
                &mut form.request_check,
                field_w,
            );
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                form_label(ui, palette, "头 / Cookie");
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    changed |= ui
                        .checkbox(&mut form.merge_basic_header, "合并基础请求头")
                        .tooltip("mergeBasicHeader")
                        .changed();
                    changed |= ui
                        .checkbox(&mut form.merge_response_cookie, "合并响应 Cookie")
                        .tooltip("mergeResponseCookie")
                        .changed();
                });
            });

            ui.row().w_fill().items_center().gap(8).children(|ui| {
                form_label(ui, palette, "随机 UA");
                changed |= ui
                    .checkbox(&mut form.random_ua_enabled, "启用随机 User-Agent")
                    .tooltip("enabledRandomUserAgent")
                    .changed();
            });
            if form.random_ua_enabled {
                ui.row().w_fill().items_start().gap(8).children(|ui| {
                    form_label(ui, palette, "UA 列表");
                    changed |= ui
                        .textarea(&mut form.random_ua_list)
                        .placeholder("每行一个 User-Agent")
                        .multiline(2)
                        .mono()
                        .small()
                        .w(field_w)
                        .changed();
                });
            }

            ui.row().w_fill().items_center().gap(8).children(|ui| {
                form_label(ui, palette, "均衡 / 分块");
                ui.row().w_fill().items_center().gap(8).children(|ui| {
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
            });
            if form.balance_uris_enabled {
                ui.row().w_fill().items_start().gap(8).children(|ui| {
                    form_label(ui, palette, "URI 列表");
                    changed |= ui
                        .textarea(&mut form.balance_uris)
                        .placeholder("每行一个，支持 /*")
                        .multiline(2)
                        .mono()
                        .small()
                        .w(field_w)
                        .changed();
                });
            }
            if form.balance_proxys_enabled {
                ui.row().w_fill().items_start().gap(8).children(|ui| {
                    form_label(ui, palette, "代理列表");
                    changed |= ui
                        .textarea(&mut form.balance_proxys)
                        .placeholder("每行一个，http/socks5")
                        .multiline(2)
                        .mono()
                        .small()
                        .w(field_w)
                        .changed();
                });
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

            ui.row().w_fill().items_center().gap(8).children(|ui| {
                form_label(ui, palette, "错误重试");
                changed |= ui
                    .checkbox(&mut form.enabled_err_retry, "启用错误重试")
                    .tooltip("enabledErrRetry")
                    .changed();
            });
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
            changed
        });
    changed
}

struct KvSpec<'a> {
    title: &'a str,
    key_hint: &'a str,
    val_hint: &'a str,
}

fn kv_collapsing(
    ui: &mut Ui<'_>,
    palette: &Palette,
    spec: KvSpec<'_>,
    rows: &mut Vec<(String, String)>,
) -> bool {
    let mut changed = false;
    let heading = format!("{} ({})", spec.title, rows.len());
    let _ = ui
        .collapsible(heading)
        .default_open(!rows.is_empty())
        .children(|ui| {
            changed |= kv_editor(ui, palette, rows, spec.key_hint, spec.val_hint);
        });
    changed
}

fn kv_editor(
    ui: &mut Ui<'_>,
    _palette: &Palette,
    rows: &mut Vec<(String, String)>,
    key_hint: &str,
    val_hint: &str,
) -> bool {
    let mut changed = false;
    let avail = ui.available_width().max(220.0);
    let key_w = (avail * 0.36).clamp(90.0, 150.0);
    let val_w = (avail - key_w - 38.0).clamp(100.0, 240.0);
    let mut remove: Option<usize> = None;
    for (idx, (k, v)) in rows.iter_mut().enumerate() {
        ui.row().w_fill().items_center().gap(4).children(|ui| {
            if ui
                .text_input(k)
                .placeholder(key_hint)
                .w(key_w)
                .small()
                .changed()
            {
                changed = true;
            }
            if ui
                .text_input(v)
                .placeholder(val_hint)
                .w(val_w)
                .small()
                .changed()
            {
                changed = true;
            }
            if ui
                .button("×")
                .ghost()
                .small()
                .w(24.0)
                .tooltip("移除")
                .clicked()
            {
                remove = Some(idx);
            }
        });
    }
    if let Some(i) = remove {
        rows.remove(i);
        changed = true;
    }
    if ui.button("+ 添加").outline().small().clicked() {
        rows.push((String::new(), String::new()));
        changed = true;
    }
    changed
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

    #[test]
    fn required_static_keys_and_dirty_switch_guard() {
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

        // 2. Dirty switch guard records pending_switch without silently discarding edits
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut state = DesktopAppState::new(backend);
        let mut page = ProfilesPageState {
            active_name: "hdr_test".to_string(),
            yaml_body: "edited_unsaved_yaml".to_string(),
            original_body: "edited_unsaved_yaml".to_string(),
            dirty: true,
            ..Default::default()
        };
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

        let mut clean_page = ProfilesPageState::default();
        assert_eq!(
            clean_page.guard_or_take_switch(PendingSwitch::SavedProfile("beta".to_string())),
            Some(PendingSwitch::SavedProfile("beta".to_string()))
        );
        assert!(clean_page.pending_switch.is_none());
    }
}
