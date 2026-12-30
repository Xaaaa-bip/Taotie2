//! Target shell form window (新建 / 编辑 / 克隆 / 数据库 Shell), cpui port of the
//! egui `render_shell_form_viewport` layout, 1:1.
//!
//! Window: 580x620 (min 520x440). Body = `bg_surface` with 14/10 padding + vertical
//! scroll; footer = `bg_elevated` with 14/8 padding above a top hairline. Tabs
//! ("基础配置" / "请求与附加") use underline-style `ui.tabs`.
//!
//! Submit actions are queued as events (`ShellFormSave/Test/Close`) and handled by
//! `app.rs` in `App::update`, which owns the backend handle and the save future.

use std::time::Instant;

use cpui::{Key, Shortcut, Ui};
use serde_json::Value;
use ws_core::model::{
    ChunkConfig, ProxyConfig, RuntimeKind, ServerMode, ShellAuth, ShellProfile, TextEncoding,
    Timeouts,
};

use crate::backend::PendingResult;
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, ToolWindowKind, UiEvent};
use crate::ui::next::theme::Palette;

/// Tab of the shell form (基础配置 / 请求与附加).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellFormTab {
    Core,
    Extra,
}

/// Editor state for the target shell form window. 1:1 with the egui `ShellFormModal`.
pub struct ShellFormModal {
    pub tab: ShellFormTab,
    pub is_edit: bool,
    pub id: String,
    pub url: String,
    pub url_error: Option<String>,
    pub c2_error: Option<String>,
    pub db_mode: bool,
    pub db_host: String,
    pub db_port: String,
    pub db_kind: String,
    pub db_group: String,
    pub db_service_name: String,
    pub db_service_type: String,
    pub runtime: RuntimeKind,
    pub runtime_touched: bool,
    pub encoding: TextEncoding,
    pub c2_profile: String,
    pub password: String,
    pub secret_key: String,
    pub proxy_kind: String,
    pub proxy_host: String,
    pub proxy_port: String,
    pub proxy_username: String,
    pub proxy_password: String,
    pub proxy_error: Option<String>,
    pub headers_text: String,
    pub connect_ms: u64,
    pub read_ms: u64,
    pub err_retry_num: u32,
    pub upload_bytes: usize,
    pub download_bytes: usize,
    pub remark: String,
    pub note: String,
    pub env_text: String,
    pub extras: Value,
    pub saving: bool,
    pub cancelled: bool,
    pub error: Option<String>,
    pub test_started: Option<Instant>,
    pub test_pending: Option<PendingResult<crate::backend::ShellTestResult>>,
    pub test_status: Option<String>,
    pub test_error: Option<String>,
}

impl ShellFormModal {
    pub fn is_database_shell_url(&self) -> bool {
        ws_core::model::is_database_shell_url(&self.url)
    }

    pub fn new_database_shell() -> Self {
        let mut modal = Self::new_create();
        modal.db_mode = true;
        modal.db_host = "127.0.0.1".to_string();
        modal.db_port = "1433".to_string();
        modal.db_kind = "SQL Server".to_string();
        modal.db_service_name = "ORCL".to_string();
        modal.db_service_type = "SID".to_string();
        modal.db_group = "/".to_string();
        modal.url = "jdbc:sqlserver://127.0.0.1:1433".to_string();
        modal.runtime = RuntimeKind::NetFramework;
        modal.runtime_touched = true;
        modal.encoding = TextEncoding::Auto;
        modal.proxy_kind = "off".to_string();
        modal.proxy_host = "127.0.0.1".to_string();
        modal.proxy_port = "1080".to_string();
        modal.c2_profile.clear();
        modal.password = "sa".to_string();
        modal.secret_key = String::new();
        modal.remark = "备注".to_string();
        modal
    }

    pub fn compose_database_shell_url(&self) -> String {
        let host = self.db_host.trim();
        if host.to_ascii_lowercase().starts_with("jdbc:") {
            return host.to_string();
        }
        let port = self.db_port.trim().parse::<u16>().unwrap_or(1433);
        if self.db_kind == "Oracle" {
            let service = self.db_service_name.trim();
            if self.db_service_type == "SID" {
                return format!("jdbc:oracle:thin:@{}:{}:{}", host, port, service);
            }
            return format!("jdbc:oracle:thin:@//{}:{}/{}", host, port, service);
        }
        if host.contains('\\') {
            return format!("jdbc:sqlserver://{host}");
        }
        format!("jdbc:sqlserver://{host}:{}", port)
    }

    pub fn new_create() -> Self {
        let def = ShellProfile::default();
        Self {
            tab: ShellFormTab::Core,
            is_edit: false,
            id: String::new(),
            url: String::new(),
            url_error: None,
            c2_error: None,
            db_mode: false,
            db_host: "127.0.0.1".to_string(),
            db_port: "1433".to_string(),
            db_kind: "SQL Server".to_string(),
            db_group: "/".to_string(),
            db_service_name: "ORCL".to_string(),
            db_service_type: "SID".to_string(),
            runtime: def.runtime,
            runtime_touched: false,
            encoding: TextEncoding::Utf8,
            c2_profile: def.c2_profile,
            password: String::new(),
            secret_key: String::new(),
            proxy_kind: def.proxy.kind,
            proxy_host: def.proxy.host,
            proxy_port: def.proxy.port.to_string(),
            proxy_username: def.proxy.username,
            proxy_password: String::new(),
            proxy_error: None,
            headers_text: default_browser_headers_text(),
            connect_ms: 10_000,
            read_ms: 60_000,
            err_retry_num: 5,
            upload_bytes: def.chunk.upload_bytes,
            download_bytes: def.chunk.download_bytes,
            remark: String::new(),
            note: String::new(),
            env_text: String::new(),
            extras: Value::Null,
            saving: false,
            cancelled: false,
            error: None,
            test_started: None,
            test_pending: None,
            test_status: None,
            test_error: None,
        }
    }

    pub fn from_existing(p: &ShellProfile) -> Self {
        let headers_text = if p.headers.is_empty() {
            default_browser_headers_text()
        } else {
            p.headers
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let env_text = p
            .env
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            tab: ShellFormTab::Core,
            is_edit: true,
            id: p.id.clone(),
            url: p.url.clone(),
            url_error: None,
            c2_error: None,
            db_mode: ws_core::model::is_sqlserver_database_url(&p.url),
            db_host: parse_jdbc_sqlserver_host(&p.url).unwrap_or_else(|| p.url.clone()),
            db_port: parse_jdbc_sqlserver_port(&p.url)
                .map(|p| p.to_string())
                .unwrap_or_else(|| "1433".to_string()),
            db_kind: "SQL Server".to_string(),
            db_group: "/".to_string(),
            db_service_name: "ORCL".to_string(),
            db_service_type: "SID".to_string(),
            runtime: p.runtime,
            runtime_touched: true,
            encoding: p.encoding,
            c2_profile: p.c2_profile.clone(),
            password: p.auth.password.clone(),
            secret_key: p.auth.secret_key.clone(),
            proxy_kind: p.proxy.kind.clone(),
            proxy_host: p.proxy.host.clone(),
            proxy_port: p.proxy.port.to_string(),
            proxy_username: p.proxy.username.clone(),
            proxy_password: p.proxy.password.clone(),
            proxy_error: None,
            headers_text,
            connect_ms: p.timeouts.connect_ms,
            read_ms: p.timeouts.read_ms,
            err_retry_num: p.err_retry_num,
            upload_bytes: p.chunk.upload_bytes,
            download_bytes: p.chunk.download_bytes,
            remark: p.remark.clone(),
            note: p.note.clone(),
            env_text,
            extras: p.extras.clone(),
            saving: false,
            cancelled: false,
            error: None,
            test_started: None,
            test_pending: None,
            test_status: None,
            test_error: None,
        }
    }

    pub fn from_clone(p: &ShellProfile) -> Self {
        let mut modal = Self::from_existing(p);
        modal.is_edit = false;
        modal.id.clear();
        let base = if !p.remark.trim().is_empty() {
            p.remark.trim()
        } else {
            p.url.trim()
        };
        modal.remark = if base.is_empty() {
            "副本".to_string()
        } else {
            format!("{base} (副本)")
        };
        modal
    }

    pub fn new_prefilled(pass: String, key: String, c2_profile: String, filename: String) -> Self {
        let mut modal = Self::new_create();
        modal.password = pass;
        modal.secret_key = key;
        if !c2_profile.trim().is_empty() {
            modal.c2_profile = c2_profile;
        }
        let trimmed = filename.trim();
        if !trimmed.is_empty() {
            if let Some(rt) = infer_runtime_from_url(trimmed) {
                modal.runtime = rt;
            }
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                modal.url = trimmed.to_string();
            } else {
                modal.remark = trimmed.to_string();
            }
        }
        modal
    }

    fn tab_has_error(&self, tab: ShellFormTab) -> bool {
        match tab {
            ShellFormTab::Core => {
                self.url_error.is_some() || self.c2_error.is_some() || self.proxy_error.is_some()
            }
            ShellFormTab::Extra => false,
        }
    }

    pub fn validate(&mut self) -> bool {
        self.url_error = None;
        self.c2_error = None;
        self.proxy_error = None;

        if self.db_mode {
            self.url = self.compose_database_shell_url();
        }
        let u = self.url.trim();
        let is_db_shell = ws_core::model::is_database_shell_url(u);
        if u.is_empty() {
            self.url_error = Some("目标地址不能为空".to_string());
        } else if is_db_shell {
            if !ws_core::model::is_sqlserver_database_url(u) {
                self.url_error =
                    Some("Oracle 数据库 Shell 暂未实现，当前仅支持 SQL Server".to_string());
            } else if self.password.trim().is_empty() || self.secret_key.trim().is_empty() {
                self.url_error = Some("请填写数据库用户名与数据库密码".to_string());
            } else if self
                .db_port
                .trim()
                .parse::<u16>()
                .map(|p| p == 0)
                .unwrap_or(true)
            {
                self.url_error = Some("端口必须是 1-65535".to_string());
            }
        } else if !(u.starts_with("http://") || u.starts_with("https://")) {
            self.url_error = Some("目标地址必须以 http:// 或 https:// 开头".to_string());
        }

        if !is_db_shell && self.c2_profile.trim().is_empty() {
            self.c2_error = Some("请选择流量配置 (C2 Profile)".to_string());
        }

        let proxy_port_num = self.proxy_port.trim().parse::<u16>().unwrap_or(0);
        if self.proxy_kind != "off" && (self.proxy_host.trim().is_empty() || proxy_port_num == 0) {
            self.proxy_error = Some("启用代理时主机与端口均不能为空".to_string());
        }

        self.url_error.is_none() && self.c2_error.is_none() && self.proxy_error.is_none()
    }

    pub fn first_invalid_tab(&self) -> ShellFormTab {
        if self.url_error.is_some() || self.c2_error.is_some() || self.proxy_error.is_some() {
            ShellFormTab::Core
        } else {
            self.tab
        }
    }

    pub fn to_shell_profile(&self) -> ShellProfile {
        let headers = self
            .headers_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|line| match line.split_once(':') {
                Some((k, v)) => (k.trim().to_string(), v.trim().to_string()),
                None => (line.to_string(), String::new()),
            })
            .collect();

        let mut env = std::collections::BTreeMap::new();
        for line in self
            .env_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            if let Some((k, v)) = line.split_once('=') {
                env.insert(k.trim().to_string(), v.trim().to_string());
            }
        }

        let url = if self.db_mode {
            self.compose_database_shell_url()
        } else {
            self.url.trim().to_string()
        };
        let is_sqlserver_db = ws_core::model::is_sqlserver_database_url(&url);
        ShellProfile {
            id: self.id.clone(),
            url,
            runtime: if is_sqlserver_db {
                RuntimeKind::NetFramework
            } else {
                self.runtime
            },
            // 载荷、服务端模式与加密链全部由流量配置(C2Profile) 决定；这两个字段仅保留历史兼容默认值。
            server_mode: ServerMode::Mini,
            payload: if is_sqlserver_db {
                "dbshell".to_string()
            } else {
                "wsnext".to_string()
            },
            cryption: if is_sqlserver_db {
                "db".to_string()
            } else {
                "xor".to_string()
            },
            encoding: self.encoding,
            auth: ShellAuth {
                password: self.password.clone(),
                secret_key: self.secret_key.clone(),
                runtime_key: String::new(),
            },
            headers,
            req_left: String::new(),
            req_right: String::new(),
            c2_profile: if is_sqlserver_db {
                String::new()
            } else {
                self.c2_profile.trim().to_string()
            },
            proxy: ProxyConfig {
                kind: self.proxy_kind.clone(),
                host: self.proxy_host.trim().to_string(),
                port: self.proxy_port.trim().parse::<u16>().unwrap_or(0),
                username: self.proxy_username.trim().to_string(),
                password: self.proxy_password.clone(),
            },
            timeouts: Timeouts {
                connect_ms: self.connect_ms.max(1000),
                read_ms: self.read_ms.max(1000),
            },
            chunk: ChunkConfig {
                upload_bytes: self.upload_bytes.max(4096),
                download_bytes: self.download_bytes.max(4096),
            },
            err_retry_num: self.err_retry_num.min(3000),
            remark: self.remark.trim().to_string(),
            note: self.note.clone(),
            env,
            extras: self.extras.clone(),
        }
    }
}

// ---- helpers (1:1 from the egui build) -----------------------------------------

pub fn parse_jdbc_sqlserver_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let prefix = "jdbc:sqlserver://";
    if !trimmed.to_ascii_lowercase().starts_with(prefix) {
        return None;
    }
    let rest = &trimmed[prefix.len()..];
    if rest.contains(';') || rest.contains('\\') {
        return None;
    }
    let host = rest.rsplit_once(':').map(|(h, _)| h).unwrap_or(rest).trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

pub fn parse_jdbc_sqlserver_port(url: &str) -> Option<u16> {
    let trimmed = url.trim();
    let prefix = "jdbc:sqlserver://";
    if !trimmed.to_ascii_lowercase().starts_with(prefix) {
        return None;
    }
    let rest = &trimmed[prefix.len()..];
    if rest.contains(';') || rest.contains('\\') {
        return None;
    }
    rest.rsplit_once(':')
        .and_then(|(_, p)| p.trim().parse::<u16>().ok())
}

pub fn infer_runtime_from_url(url: &str) -> Option<RuntimeKind> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("jdbc:sqlserver:") {
        return Some(RuntimeKind::NetFramework);
    }
    if lower.starts_with("jdbc:oracle:") {
        return Some(RuntimeKind::Java);
    }
    let without_frag = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    let path_part = if let Some(idx) = without_query.find("://") {
        let rest = &without_query[idx + 3..];
        let slash = rest.find('/')?;
        &rest[slash + 1..]
    } else {
        without_query
    };
    let file_name = path_part.rsplit(['/', '\\']).next().unwrap_or("");
    let (_, ext) = file_name.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "jsp" | "jspx" | "do" | "action" => Some(RuntimeKind::Java),
        "php" | "phtml" | "php5" | "php7" => Some(RuntimeKind::Php),
        "aspx" | "ashx" | "asmx" | "cs" => Some(RuntimeKind::Aspx),
        "asp" => Some(RuntimeKind::Asp),
        "js" | "mjs" | "cjs" | "node" => Some(RuntimeKind::NodeJs),
        _ => None,
    }
}

pub fn shell_runtime_label(rt: RuntimeKind) -> &'static str {
    match rt {
        RuntimeKind::Java => "Java",
        RuntimeKind::NetFramework => ".NET Framework",
        RuntimeKind::NetCore => ".NET Core",
        RuntimeKind::NodeJs => "Node.js",
        RuntimeKind::Php => "PHP",
        RuntimeKind::Asp => "ASP",
        RuntimeKind::Aspx => "ASPX",
    }
}

fn first_missing_colon_header_line(headers_text: &str) -> Option<usize> {
    headers_text
        .lines()
        .enumerate()
        .find(|(_, line)| {
            let trimmed = line.trim();
            !trimmed.is_empty() && !trimmed.contains(':')
        })
        .map(|(idx, _)| idx + 1)
}

fn default_browser_headers_text() -> String {
    ws_core::model::default_browser_headers()
        .into_iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn apply_default_browser_headers(headers_text: &mut String) {
    let defaults = ws_core::model::default_browser_headers();
    let default_keys: Vec<String> = defaults
        .iter()
        .map(|(k, _)| k.to_ascii_lowercase())
        .collect();
    let mut custom: Vec<String> = headers_text
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return false;
            }
            match trimmed.split_once(':') {
                Some((k, _)) => !default_keys
                    .iter()
                    .any(|d| k.trim().eq_ignore_ascii_case(d)),
                None => true,
            }
        })
        .map(str::to_string)
        .collect();
    let mut out: Vec<String> = defaults
        .into_iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect();
    out.append(&mut custom);
    *headers_text = out.join("\n");
}

fn random_token(len: usize) -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    raw.chars().take(len).collect()
}

// ---- rendering -----------------------------------------------------------------

/// Render the shell form window contents. Called from `DesktopApp::ui` for the
/// `shell_form` window; the theme is already applied by the caller.
pub fn render_window(ui: &mut Ui<'_>, state: &mut DesktopAppState, modal: &mut ShellFormModal) {
    let palette = state.palette();

    // Keyboard: Escape closes (popups claim it first, so an open dropdown only
    // closes itself); Ctrl+T tests; Ctrl+Enter saves; Alt+0 focuses the main window.
    if !modal.saving && ui.key_pressed(Key::Escape) {
        state.emit_event(UiEvent::ShellFormClose);
    }
    if ui.shortcut_pressed(Shortcut::new('0').alt()) {
        state.emit_event(UiEvent::FocusMainWindow);
    }
    if !modal.saving && modal.test_pending.is_none() && ui.shortcut_pressed(Shortcut::command('t'))
    {
        state.emit_event(UiEvent::ShellFormTest);
    }
    if !modal.saving && ui.shortcut_pressed(Shortcut::command(Key::Enter)) {
        state.emit_event(UiEvent::ShellFormSave);
    }

    // Auto-select the first C2 profile for a fresh non-db form (egui parity).
    if !modal.is_edit && !modal.db_mode && modal.c2_profile.is_empty() {
        if let Some(first) = state.c2_profiles.first() {
            modal.c2_profile = first.clone();
        }
    }

    ui.column().fill().children(|ui| {
        // Tab strip sits flush at the top (no top padding), full width — egui used
        // TAB_H_SUB = 26 here; cpui's tabs are 32 (control_height), so the strip must
        // not also sit inside the body's py(10) padding or it looks far too tall.
        render_tabs(ui, &palette, modal);
        // Body: bg_surface, 14px horizontal / 10px vertical padding (tabs excluded),
        // scrollable.
        ui.column()
            .fill()
            .bg(palette.bg_surface)
            .px(14)
            .pt(2)
            .pb(10)
            .children(|ui| {
                ui.scroll().fill().children(|ui| {
                    if modal.db_mode {
                        render_db_form(ui, &palette, state, modal);
                    } else {
                        render_body(ui, &palette, state, modal);
                    }
                });
            });
        // Footer: top hairline + bg_elevated, 14px horizontal / 8px vertical padding.
        components::hline(ui, &palette);
        ui.column()
            .w_fill()
            .bg(palette.bg_elevated)
            .px(14)
            .py(8)
            .children(|ui| {
                render_footer(ui, &palette, state, modal);
            });
    });
}

/// Tab strip: db mode shows a single tab; the normal form shows 基础配置/请求与附加
fn render_tabs(ui: &mut Ui<'_>, palette: &Palette, modal: &mut ShellFormModal) {
    let core_err = modal.tab_has_error(ShellFormTab::Core);
    // Keep the tab strip a fixed height (cpui line tabs use the 32px control height);
    // using `.fill()` here would make the row share the remaining window height and
    // consume most of the dialog.
    const TAB_STRIP_H: f32 = 32.0;
    ui.column()
        .w_fill()
        .h(TAB_STRIP_H)
        .bg(palette.bg_surface)
        .px(10)
        .children(|ui| {
            ui.row().w_fill().h_fill().items_center().children(|ui| {
                if modal.db_mode {
                    let opts = [(ShellFormTab::Core, "基础配置")];
                    ui.tabs(&mut modal.tab, &opts).line();
                    if modal.url_error.is_some() {
                        ui.row().size(4.0, 4.0).rounded_full().bg(palette.danger);
                    }
                } else {
                    let opts = [
                        (ShellFormTab::Core, "基础配置"),
                        (ShellFormTab::Extra, "请求与附加"),
                    ];
                    ui.tabs(&mut modal.tab, &opts).line();
                    if core_err {
                        ui.row().size(4.0, 4.0).rounded_full().bg(palette.danger);
                    }
                }
            });
        });
    // The line tabs already draw their underline; a full hairline right under the
    // strip matches the egui layout (hline immediately below the tab bar).
    components::hline(ui, palette);
}

/// Database Shell form (single 基础配置 grid).
fn render_db_form(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    modal: &mut ShellFormModal,
) {
    if modal.error.is_some() {
        let err = modal.error.clone().unwrap_or_default();
        render_error_banner(ui, palette, &err, modal);
    }
    ui.form().children(|ui| {
        // 数据库主机(可填完整JDBC URL)
        ui.field("数据库主机(可填完整JDBC URL):")
            .when_some(modal.url_error.clone(), |f, e| f.error(e))
            .children(|ui| {
                let resp = ui
                    .text_input(&mut modal.db_host)
                    .placeholder("127.0.0.1 或完整 jdbc:sqlserver://...")
                    .response();
                if resp.submitted() {
                    state.emit_event(UiEvent::ShellFormSave);
                }
            });

        // 端口
        ui.field("端口:").children(|ui| {
            let resp = ui
                .text_input(&mut modal.db_port)
                .w(160)
                .placeholder("1433")
                .response();
            if resp.submitted() {
                state.emit_event(UiEvent::ShellFormSave);
            }
        });

        // 数据库类型
        let db_kinds = [
            ("SQL Server".to_string(), "SQL Server"),
            ("Oracle".to_string(), "Oracle"),
        ];
        ui.field("数据库类型").children(|ui| {
            ui.combobox(&mut modal.db_kind, &db_kinds).w(160);
        });

        let is_oracle = modal.db_kind == "Oracle";
        // 服务名(Oracle only)
        ui.field("服务名").children(|ui| {
            let resp = ui
                .text_input(&mut modal.db_service_name)
                .w_fill()
                .disabled(!is_oracle)
                .response();
            let _ = resp;
        });
        // 服务名类型(Oracle only)
        let svc_types = [
            ("SID".to_string(), "SID"),
            ("Service Name".to_string(), "Service Name"),
        ];
        ui.field("服务名类型").children(|ui| {
            ui.combobox(&mut modal.db_service_type, &svc_types)
                .w(160)
                .disabled(!is_oracle);
        });

        // 用户名(db) → profile password field
        ui.field("用户名").children(|ui| {
            let resp = ui
                .text_input(&mut modal.password)
                .placeholder("sa")
                .response();
            if resp.submitted() {
                state.emit_event(UiEvent::ShellFormSave);
            }
        });

        // 密码 (db) → profile secret_key field
        ui.field("密码:").children(|ui| {
            let resp = ui
                .text_input(&mut modal.secret_key)
                .placeholder("数据库登录密码")
                .response();
            if resp.submitted() {
                state.emit_event(UiEvent::ShellFormSave);
            }
        });

        // GROUP
        ui.field("GROUP:").children(|ui| {
            let resp = ui.text_input(&mut modal.db_group).w_fill().response();
            let _ = resp;
        });

        // 代理主机
        ui.field("代理主机:").children(|ui| {
            let resp = ui.text_input(&mut modal.proxy_host).w_fill().response();
            let _ = resp;
        });

        // 代理端口
        ui.field("代理端口:").children(|ui| {
            let resp = ui
                .text_input(&mut modal.proxy_port)
                .w(160)
                .placeholder("1080")
                .response();
            let _ = resp;
        });

        // 备注
        ui.field("备注:").children(|ui| {
            let resp = ui.text_input(&mut modal.remark).w_fill().response();
            if resp.submitted() {
                state.emit_event(UiEvent::ShellFormSave);
            }
        });

        // 代理类型
        let proxy_opts = [
            ("off".to_string(), "NO_PROXY"),
            ("http".to_string(), "HTTP"),
            ("socks5".to_string(), "SOCKS"),
        ];
        let proxy_kind = modal.proxy_kind.clone();
        ui.field("代理类型:").children(|ui| {
            ui.combobox(&mut modal.proxy_kind, &proxy_opts).w(160);
        });
        if proxy_kind == "off" {
            ui.text("直连目标，不经过代理").text_sm().muted();
        }

        // 编码
        let enc_opts = [
            (TextEncoding::Auto, TextEncoding::Auto.as_str()),
            (TextEncoding::Utf8, TextEncoding::Utf8.as_str()),
            (TextEncoding::Gbk, TextEncoding::Gbk.as_str()),
            (TextEncoding::Gb2312, TextEncoding::Gb2312.as_str()),
        ];
        ui.field("编码:").children(|ui| {
            ui.combobox(&mut modal.encoding, &enc_opts).w(160);
        });
    });
}

/// Normal form body: Core tab grid + network section + chunk collapsible, or the
/// Extra tab (headers / env / note).
fn render_body(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    modal: &mut ShellFormModal,
) {
    if modal.error.is_some() {
        let err = modal.error.clone().unwrap_or_default();
        render_error_banner(ui, palette, &err, modal);
    }
    match modal.tab {
        ShellFormTab::Core => render_core_form(ui, palette, state, modal),
        ShellFormTab::Extra => render_extra_form(ui, palette, modal),
    }
}

/// Error banner with copy / dismiss (egui `error_banner` equivalent).
fn render_error_banner(
    ui: &mut Ui<'_>,
    palette: &Palette,
    message: &str,
    modal: &mut ShellFormModal,
) {
    let mut dismissed = false;
    ui.row()
        .w_fill()
        .gap(8)
        .items_center()
        .bg(palette.bg_elevated)
        .bordered()
        .px(11)
        .py(5)
        .children(|ui| {
            ui.row().size(3.0, 14.0).bg(palette.danger);
            ui.text(message).text_sm().truncate().w_fill();
            if ui.button("复制").ghost().small().clicked() {
                ui.copy_text(message.to_string());
            }
            if ui.button("✕").ghost().small().clicked() {
                dismissed = true;
            }
        });
    if dismissed {
        modal.error = None;
    }
}

/// Core tab: 目标地址 / 流量配置 / 载荷 / 密钥 / 备注 / 重试 + 网络与传输 + 分块.
fn render_core_form(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    modal: &mut ShellFormModal,
) {
    ui.form().children(|ui| {
        // 目标地址*
        ui.field("目标地址")
            .required()
            .when_some(modal.url_error.clone(), |f, e| f.error(e))
            .children(|ui| {
                let resp = ui
                    .text_input(&mut modal.url)
                    .placeholder("http://host:port/shell.jsp")
                    .response();
                if resp.changed() && !modal.runtime_touched {
                    if let Some(inferred) = infer_runtime_from_url(&modal.url) {
                        modal.runtime = inferred;
                    }
                }
                if resp.submitted() {
                    state.emit_event(UiEvent::ShellFormSave);
                }
            });

        if !modal.is_database_shell_url() {
            // 流量配置*: [combobox] [刷新] [去配置]
            ui.field("流量配置")
                .required()
                .when_some(modal.c2_error.clone(), |f, e| f.error(e))
                .children(|ui| {
                    ui.row().fill().gap(6).items_center().children(|ui| {
                        let opts: Vec<(String, String)> = state
                            .c2_profiles
                            .iter()
                            .map(|p| (p.clone(), p.clone()))
                            .collect();
                        let placeholder = if opts.is_empty() {
                            "暂无已保存配置 — 点击右侧「去配置」"
                        } else {
                            "请选择流量配置"
                        };
                        ui.combobox(&mut modal.c2_profile, &opts)
                            .w_fill()
                            .placeholder(placeholder);
                        if ui.button("↻").outline().small().clicked() {
                            state.pending_c2_profiles =
                                Some(state.backend.list_available_c2_profiles());
                        }
                        if ui.button("去配置").outline().small().clicked() {
                            state.emit_event(UiEvent::OpenTool(ToolWindowKind::Profiles));
                        }
                    });
                });
        }

        // 载荷: 运行时 + 编码
        ui.field("载荷").children(|ui| {
            ui.row().fill().gap(8).items_center().children(|ui| {
                let rt_opts = [
                    (RuntimeKind::Java, shell_runtime_label(RuntimeKind::Java)),
                    (
                        RuntimeKind::NetFramework,
                        shell_runtime_label(RuntimeKind::NetFramework),
                    ),
                    (
                        RuntimeKind::NetCore,
                        shell_runtime_label(RuntimeKind::NetCore),
                    ),
                    (
                        RuntimeKind::NodeJs,
                        shell_runtime_label(RuntimeKind::NodeJs),
                    ),
                ];
                let prev_rt = modal.runtime;
                ui.combobox(&mut modal.runtime, &rt_opts).w(150);
                if modal.runtime != prev_rt {
                    modal.runtime_touched = true;
                }
                ui.text("编码").text_sm().muted();
                let enc_opts = [
                    (TextEncoding::Utf8, TextEncoding::Utf8.as_str()),
                    (TextEncoding::Auto, TextEncoding::Auto.as_str()),
                    (TextEncoding::Gbk, TextEncoding::Gbk.as_str()),
                    (TextEncoding::Gb2312, TextEncoding::Gb2312.as_str()),
                ];
                ui.combobox(&mut modal.encoding, &enc_opts).w_fill();
            });
        });

        // 连接密码 / 数据库用户名
        let pw_label = if modal.is_database_shell_url() {
            "数据库用户名"
        } else {
            "连接密码"
        };
        let pw_hint = if modal.is_database_shell_url() {
            "数据库用户名，例如 sa"
        } else {
            "连接鉴权密码"
        };
        ui.field(pw_label).children(|ui| {
            ui.row().fill().gap(4).items_center().children(|ui| {
                let resp = ui
                    .text_input(&mut modal.password)
                    .placeholder(pw_hint)
                    .w_fill()
                    .response();
                if resp.submitted() {
                    state.emit_event(UiEvent::ShellFormSave);
                }
                if ui.button("随机").outline().small().w(46).clicked() {
                    modal.password = random_token(12);
                }
            });
        });

        // 通信密钥 / 数据库密码
        let sk_label = if modal.is_database_shell_url() {
            "数据库密码"
        } else {
            "通信密钥"
        };
        let sk_hint = if modal.is_database_shell_url() {
            "数据库登录密码"
        } else {
            "16 字符密钥"
        };
        ui.field(sk_label).children(|ui| {
            ui.row().fill().gap(4).items_center().children(|ui| {
                let resp = ui
                    .text_input(&mut modal.secret_key)
                    .placeholder(sk_hint)
                    .w_fill()
                    .response();
                if resp.submitted() {
                    state.emit_event(UiEvent::ShellFormSave);
                }
                if ui.button("随机").outline().small().w(46).clicked() {
                    modal.secret_key = random_token(16);
                }
            });
        });

        // 备注名称
        ui.field("备注名称").children(|ui| {
            let resp = ui
                .text_input(&mut modal.remark)
                .placeholder("输入目标备注（如 prod-tomcat-01）")
                .response();
            if resp.submitted() {
                state.emit_event(UiEvent::ShellFormSave);
            }
        });

        // 错误重试
        ui.field("错误重试")
            .description("0=跟随流量配置 (默认 5)")
            .children(|ui| {
                ui.number_input(&mut modal.err_retry_num, 0..=3000).w(110);
            });
    });

    // ---- 网络与传输 section ----------------------------------------------------
    ui.column().h(8).w_fill();
    components::hline(ui, palette);
    ui.column().h(4).w_fill();
    ui.text("网络与传输").text_sm().muted();

    ui.form().children(|ui| {
        // 代理类型
        let proxy_opts = [
            ("off".to_string(), "NO_PROXY"),
            ("http".to_string(), "HTTP"),
            ("socks5".to_string(), "SOCKS"),
        ];
        let proxy_kind = modal.proxy_kind.clone();
        ui.field("代理类型").children(|ui| {
            ui.row().fill().gap(8).items_center().children(|ui| {
                ui.combobox(&mut modal.proxy_kind, &proxy_opts).w(110);
                if proxy_kind == "off" {
                    ui.text("直连目标，不经过代理").text_sm().muted();
                }
            });
        });

        if modal.proxy_kind != "off" {
            // 代理地址: host + 端口 port
            ui.field("代理地址")
                .when_some(modal.proxy_error.clone(), |f, e| f.error(e))
                .children(|ui| {
                    ui.row().fill().gap(6).items_center().children(|ui| {
                        ui.text_input(&mut modal.proxy_host)
                            .placeholder("127.0.0.1")
                            .w_fill();
                        ui.text("端口").text_sm().muted();
                        ui.text_input(&mut modal.proxy_port)
                            .w(72)
                            .placeholder("1080");
                    });
                });

            // 代理凭据: username + password
            ui.field("代理凭据").children(|ui| {
                ui.row().fill().gap(6).items_center().children(|ui| {
                    ui.text_input(&mut modal.proxy_username)
                        .placeholder("用户名（可选）")
                        .w_fill();
                    ui.text_input(&mut modal.proxy_password)
                        .placeholder("密码（可选）")
                        .w_fill();
                });
            });
        }

        // 连接超时
        ui.field("连接超时")
            .description("默认 10000 ms")
            .children(|ui| {
                ui.number_input(&mut modal.connect_ms, 1000..=600_000)
                    .step(500)
                    .w(110);
            });

        // 读取超时
        ui.field("读取超时")
            .description("默认 60000 ms")
            .children(|ui| {
                ui.number_input(&mut modal.read_ms, 1000..=600_000)
                    .step(500)
                    .w(110);
            });
    });

    // ---- 分块传输设置 (collapsed by default) ----------------------------------
    ui.collapsible("分块传输设置").children(|ui| {
        ui.form().children(|ui| {
            ui.field("上传分块").children(|ui| {
                ui.number_input(&mut modal.upload_bytes, 4096..=16_777_216)
                    .step(4096)
                    .w(130);
            });
            ui.field("下载分块").children(|ui| {
                ui.number_input(&mut modal.download_bytes, 4096..=16_777_216)
                    .step(4096)
                    .w(130);
            });
        });
    });
}

/// Extra tab: 自定义请求头 / 环境变量 / 工作区笔记
fn render_extra_form(ui: &mut Ui<'_>, palette: &Palette, modal: &mut ShellFormModal) {
    // 自定义请求头 + right-aligned 清空 / 默认请求头 buttons.
    ui.row().w_fill().items_center().children(|ui| {
        ui.text("自定义请求头").text_sm().muted();
        ui.spacer();
        let has_headers = !modal.headers_text.trim().is_empty();
        if has_headers && ui.button("清空").ghost().small().clicked() {
            modal.headers_text.clear();
        }
        if ui.button("默认请求头").ghost().small().clicked() {
            apply_default_browser_headers(&mut modal.headers_text);
        }
    });
    ui.textarea(&mut modal.headers_text)
        .multiline(5)
        .mono()
        .placeholder("Header-Name: value（每行一条）");
    if let Some(line_no) = first_missing_colon_header_line(&modal.headers_text) {
        ui.text(format!(
            "第 {line_no} 行缺少冒号分隔符，建议格式: Header-Name: value"
        ))
        .text_sm()
        .text_color(palette.warning);
    }

    ui.column().h(6).w_fill();
    ui.text("环境变量").text_sm().muted();
    ui.textarea(&mut modal.env_text)
        .multiline(3)
        .mono()
        .placeholder("KEY=VALUE（每行一条）");

    ui.column().h(6).w_fill();
    ui.text("工作区笔记").text_sm().muted();
    ui.textarea(&mut modal.note)
        .multiline(3)
        .placeholder("记录目标背景、权限或注意事项...");
}

/// Footer: test feedback strip + action buttons.
fn render_footer(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    modal: &mut ShellFormModal,
) {
    let has_test_feedback =
        modal.test_pending.is_some() || modal.test_status.is_some() || modal.test_error.is_some();
    if has_test_feedback {
        ui.row().fill().h(26).gap(6).items_center().children(|ui| {
            if modal.test_pending.is_some() {
                ui.spinner();
                ui.text("正在测试连接（仅试连，不写入数据库）...")
                    .text_sm()
                    .muted();
            } else if let Some(ok_msg) = &modal.test_status {
                ui.row().size(6.0, 6.0).rounded_full().bg(palette.success);
                ui.text(ok_msg.as_str())
                    .text_sm()
                    .text_color(palette.success)
                    .truncate()
                    .w_fill();
            } else if let Some(err_msg) = modal.test_error.clone() {
                ui.row().size(6.0, 6.0).rounded_full().bg(palette.danger);
                ui.text("测试失败:")
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.danger);
                ui.text(err_msg.as_str())
                    .text_sm()
                    .text_color(palette.danger)
                    .truncate()
                    .w_fill();
                if ui.button("复制").ghost().small().clicked() {
                    ui.copy_text(err_msg);
                }
            }
        });
        ui.column().h(4).w_fill();
    }

    let busy = modal.saving || modal.test_pending.is_some();
    if modal.db_mode {
        // db mode: [修改/添加] [测试连接] + saving spinner
        ui.row().fill().h(28).gap(8).items_center().children(|ui| {
            let action_label = if modal.is_edit { "修改" } else { "添加" };
            if ui.button(action_label).primary().disabled(busy).clicked() {
                state.emit_event(UiEvent::ShellFormSave);
            }
            if ui.button("测试连接").outline().disabled(busy).clicked() {
                state.emit_event(UiEvent::ShellFormTest);
            }
            if modal.saving {
                ui.spinner();
                ui.text("保存中...").text_sm().muted();
            }
        });
        return;
    }

    ui.row().fill().h(28).gap(8).items_center().children(|ui| {
        if ui.button("测试连接").outline().disabled(busy).clicked() {
            state.emit_event(UiEvent::ShellFormTest);
        }
        if modal.saving {
            ui.spinner();
            ui.text("保存中...").text_sm().muted();
        } else if !has_test_feedback {
            ui.text("按 Ctrl+T 试连草稿配置，Ctrl+Enter 保存")
                .text_sm()
                .muted()
                .truncate()
                .w_fill();
        }
        ui.spacer();
        if ui.button("取消").outline().disabled(modal.saving).clicked() {
            state.emit_event(UiEvent::ShellFormClose);
        }
        if ui.button("保存").primary().disabled(modal.saving).clicked() {
            state.emit_event(UiEvent::ShellFormSave);
        }
    });
}
