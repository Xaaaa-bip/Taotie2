use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{Result, WsError};

/// Target runtime / payload language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeKind {
    Java,
    NetFramework,
    NetCore,
    NodeJs,
    Php,
    Asp,
    Aspx,
}

impl RuntimeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            RuntimeKind::Java => "java",
            RuntimeKind::NetFramework => "net_framework",
            RuntimeKind::NetCore => "net_core",
            RuntimeKind::NodeJs => "nodejs",
            RuntimeKind::Php => "php",
            RuntimeKind::Asp => "asp",
            RuntimeKind::Aspx => "aspx",
        }
    }
}

impl fmt::Display for RuntimeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RuntimeKind {
    type Err = WsError;

    fn from_str(s: &str) -> Result<Self> {
        let n = s.trim().to_ascii_lowercase().replace('-', "_");
        match n.as_str() {
            "java" | "jsp" | "jspx" => Ok(RuntimeKind::Java),
            "net_framework" | "netframework" | "dotnet" | "aspx" | "ashx" | "asmx" | "csharp" => {
                Ok(RuntimeKind::NetFramework)
            }
            "net_core" | "netcore" | "core" | "cshtml" => Ok(RuntimeKind::NetCore),
            "nodejs" | "node" | "js" => Ok(RuntimeKind::NodeJs),
            "php" => Ok(RuntimeKind::Php),
            "asp" => Ok(RuntimeKind::Asp),
            _ => Err(WsError::Validation(format!("unknown runtime: {s}"))),
        }
    }
}

/// Server payload mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ServerMode {
    #[default]
    Mini,
    CompatibleMini,
    Integra,
}

impl ServerMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ServerMode::Mini => "mini",
            ServerMode::CompatibleMini => "compatible_mini",
            ServerMode::Integra => "integra",
        }
    }
}

impl FromStr for ServerMode {
    type Err = WsError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "mini" => Ok(ServerMode::Mini),
            "compatible_mini" | "compatiblemini" => Ok(ServerMode::CompatibleMini),
            "integra" => Ok(ServerMode::Integra),
            _ => Err(WsError::Validation(format!("unknown server mode: {s}"))),
        }
    }
}

/// Text encoding used to talk to a target runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TextEncoding {
    #[default]
    Auto,
    Utf8,
    Gbk,
    Gb2312,
}

impl TextEncoding {
    pub fn as_str(&self) -> &'static str {
        match self {
            TextEncoding::Auto => "auto",
            TextEncoding::Utf8 => "utf-8",
            TextEncoding::Gbk => "gbk",
            TextEncoding::Gb2312 => "gb2312",
        }
    }
}

impl FromStr for TextEncoding {
    type Err = WsError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "auto" | "" => Ok(TextEncoding::Auto),
            "utf-8" | "utf8" => Ok(TextEncoding::Utf8),
            "gbk" => Ok(TextEncoding::Gbk),
            "gb2312" | "gb18030" => Ok(TextEncoding::Gb2312),
            _ => Err(WsError::Validation(format!("unknown text encoding: {s}"))),
        }
    }
}

/// Credentials used to derive the runtime key / bind key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellAuth {
    /// Request bind password.
    #[serde(default)]
    pub password: String,
    /// Traffic crypto key.
    #[serde(default)]
    pub secret_key: String,
    /// Optional extra runtime key (e.g. java runtimeKey / bind key).
    #[serde(default)]
    pub runtime_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyConfig {
    /// "off" | "http" | "socks5"
    #[serde(default = "default_proxy_kind")]
    pub kind: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

fn default_proxy_kind() -> String {
    "off".to_string()
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            kind: default_proxy_kind(),
            host: String::new(),
            port: 0,
            username: String::new(),
            password: String::new(),
        }
    }
}

impl ProxyConfig {
    /// Resolve a proxy config into `(scheme, host, port, username, password)`.
    ///
    /// Tolerates users pasting a full URL like `http://127.0.0.1:8081` into the
    /// host field (as well as `host:port` without a separate port value).
    pub fn resolved(&self) -> Option<(String, String, u16, String, String)> {
        let mut kind = self.kind.trim().to_ascii_lowercase();
        if kind.is_empty() || kind == "off" || kind == "none" {
            return None;
        }
        let mut raw = self.host.trim().to_string();
        if raw.is_empty() {
            return None;
        }
        if let Some((scheme, rest)) = raw.split_once("://") {
            let s = scheme.trim().to_ascii_lowercase();
            if s.starts_with("socks") {
                kind = "socks5".to_string();
            } else if s == "http" || s == "https" {
                kind = "http".to_string();
            }
            raw = rest.to_string();
        }
        // Strip path/query fragments if a full URL was pasted.
        if let Some(idx) = raw.find(['/', '?', '#']) {
            raw.truncate(idx);
        }
        // Optional userinfo (`user:pass@host:port`).
        let mut url_user = String::new();
        let mut url_pass = String::new();
        if let Some((userinfo, rest)) = raw.rsplit_once('@') {
            if let Some((u, p)) = userinfo.split_once(':') {
                url_user = u.to_string();
                url_pass = p.to_string();
            } else {
                url_user = userinfo.to_string();
            }
            raw = rest.to_string();
        }
        let mut host = raw;
        let mut parsed_port: Option<u16> = None;
        if host.starts_with('[') {
            if let Some(end) = host.find(']') {
                let rest = &host[end + 1..];
                if let Some(p) = rest.strip_prefix(':') {
                    parsed_port = p.parse::<u16>().ok();
                }
                host = host[..end + 1].to_string();
            }
        } else if let Some((h, p)) = host.rsplit_once(':') {
            if let Ok(port) = p.parse::<u16>() {
                host = h.to_string();
                parsed_port = Some(port);
            }
        }
        let port = parsed_port.or(if self.port > 0 { Some(self.port) } else { None })?;
        if host.is_empty() || port == 0 {
            return None;
        }
        let scheme = if kind == "socks5" || kind == "socks" {
            "socks5"
        } else {
            "http"
        };
        let username = if self.username.is_empty() {
            url_user
        } else {
            self.username.clone()
        };
        let password = if self.password.is_empty() && self.username.is_empty() {
            url_pass
        } else {
            self.password.clone()
        };
        Some((scheme.to_string(), host, port, username, password))
    }

    pub fn is_enabled(&self) -> bool {
        self.resolved().is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timeouts {
    #[serde(default = "default_timeout_ms")]
    pub connect_ms: u64,
    #[serde(default = "default_timeout_ms")]
    pub read_ms: u64,
}

fn default_timeout_ms() -> u64 {
    60_000
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect_ms: default_timeout_ms(),
            read_ms: default_timeout_ms(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkConfig {
    #[serde(default = "default_chunk_bytes")]
    pub upload_bytes: usize,
    #[serde(default = "default_chunk_bytes")]
    pub download_bytes: usize,
}

fn default_chunk_bytes() -> usize {
    512 * 1024
}

impl Default for ChunkConfig {
    fn default() -> Self {
        Self {
            upload_bytes: default_chunk_bytes(),
            download_bytes: default_chunk_bytes(),
        }
    }
}

/// Complete description of one managed target shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellProfile {
    pub id: String,
    pub url: String,
    pub runtime: RuntimeKind,
    #[serde(default)]
    pub server_mode: ServerMode,
    #[serde(default)]
    pub payload: String,
    #[serde(default)]
    pub cryption: String,
    #[serde(default)]
    pub encoding: TextEncoding,
    #[serde(default)]
    pub auth: ShellAuth,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    /// Prefix bytes placed before the encoded payload.
    #[serde(default)]
    pub req_left: String,
    /// Suffix bytes placed after the encoded payload.
    #[serde(default)]
    pub req_right: String,
    #[serde(default)]
    pub c2_profile: String,
    #[serde(default)]
    pub proxy: ProxyConfig,
    #[serde(default)]
    pub timeouts: Timeouts,
    #[serde(default)]
    pub chunk: ChunkConfig,
    /// Shell-level load-balancer retry attempts: 0 = follow selected C2 profile
    /// `coreConfig` (Godzilla default 5), 1 = no retry, >1 = total attempts override.
    #[serde(default)]
    pub err_retry_num: u32,
    #[serde(default)]
    pub remark: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub extras: serde_json::Value,
}

impl Default for ShellProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            url: String::new(),
            runtime: RuntimeKind::Java,
            server_mode: ServerMode::Mini,
            payload: "java".to_string(),
            cryption: "xor".to_string(),
            encoding: TextEncoding::Auto,
            auth: ShellAuth::default(),
            headers: Vec::new(),
            req_left: String::new(),
            req_right: String::new(),
            c2_profile: String::new(),
            proxy: ProxyConfig::default(),
            timeouts: Timeouts::default(),
            chunk: ChunkConfig::default(),
            err_retry_num: 0,
            remark: String::new(),
            note: String::new(),
            env: BTreeMap::new(),
            extras: serde_json::Value::Null,
        }
    }
}

/// Whether the shell URL selects a database-shell transport (`jdbc:...`) rather
/// than an HTTP WebShell endpoint.
pub fn is_database_shell_url(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with("jdbc:")
}

pub fn is_sqlserver_database_url(url: &str) -> bool {
    url.trim()
        .to_ascii_lowercase()
        .starts_with("jdbc:sqlserver:")
}

pub fn is_oracle_database_url(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with("jdbc:oracle:")
}

impl ShellProfile {
    pub fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() {
            return Err(WsError::Validation("shell id is empty".into()));
        }
        if self.url.trim().is_empty() {
            return Err(WsError::Validation("shell url is empty".into()));
        }
        if is_database_shell_url(&self.url) {
            if !is_sqlserver_database_url(&self.url) && !is_oracle_database_url(&self.url) {
                return Err(WsError::Validation(format!(
                    "unsupported database shell url (supported: jdbc:sqlserver / jdbc:oracle): {}",
                    self.url
                )));
            }
        } else {
            if !self.url.starts_with("http://") && !self.url.starts_with("https://") {
                return Err(WsError::Validation(format!(
                    "shell url must be http(s): {}",
                    self.url
                )));
            }
            if self.cryption.trim().is_empty() {
                return Err(WsError::Validation("cryption is empty".into()));
            }
        }
        if self.chunk.upload_bytes == 0 || self.chunk.download_bytes == 0 {
            return Err(WsError::Validation("chunk size must be > 0".into()));
        }
        Ok(())
    }

    /// Sensible default headers for plain HTTP channels.
    pub fn default_request_headers(&self) -> Vec<(String, String)> {
        if !self.headers.is_empty() {
            return self.headers.clone();
        }
        default_browser_headers()
    }
}

/// Realistic Chrome-style default request headers for shell connections.
/// Cookie is intentionally not included here: it is merged/appended last by the
/// transport layer after `Accept-Language`.
pub fn default_browser_headers() -> Vec<(String, String)> {
    vec![
        (
            "sec-ch-ua".to_string(),
            "\"Chromium\";v=\"132\", \"Not A(Brand\";v=\"24\", \"Google Chrome\";v=\"132\""
                .to_string(),
        ),
        ("sec-ch-ua-mobile".to_string(), "?0".to_string()),
        (
            "User-Agent".to_string(),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/132.0.6834.84 Safari/537.36".to_string(),
        ),
        ("sec-ch-ua-platform".to_string(), "\"Windows\"".to_string()),
        ("Accept".to_string(), "*/*".to_string()),
        (
            "Accept-Encoding".to_string(),
            "gzip, deflate".to_string(),
        ),
        (
            "Accept-Language".to_string(),
            "zh-CN,zh;q=0.9,en;q=0.8".to_string(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_roundtrip() {
        for (s, k) in [
            ("java", RuntimeKind::Java),
            ("net-framework", RuntimeKind::NetFramework),
            ("net_core", RuntimeKind::NetCore),
            ("nodejs", RuntimeKind::NodeJs),
            ("php", RuntimeKind::Php),
        ] {
            assert_eq!(RuntimeKind::from_str(s).unwrap(), k);
        }
        assert!(RuntimeKind::from_str("cobol").is_err());
    }

    #[test]
    fn profile_validation() {
        let mut p = ShellProfile::default();
        assert!(p.validate().is_err());
        p.id = "s1".into();
        p.url = "https://example.test/x".into();
        assert!(p.validate().is_ok());
        p.chunk.upload_bytes = 0;
        assert!(p.validate().is_err());
    }
}
