//! Application settings page: responsive sidebar / top tabs + aligned forms and the SQLite
//! key-value editor (cpui port of the egui page, layout preserved).

use std::collections::{BTreeMap, BTreeSet};

use cpui::{TableColumn, Ui};

use crate::backend::{BackendHandle, PendingResult};
use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::pages::about::middle_truncate_path;
use crate::ui::next::state::{DesktopAppState, UiEvent};
use crate::ui::next::theme::{metrics, Palette, ThemeMode};

const STATE_KEY: &str = "settings_page_state";
const SIDEBAR_BREAKPOINT: f32 = 820.0;
const LABEL_W: f32 = 116.0;
const PRIMARY_CTRL_W: f32 = 240.0;
const PROXY_SCHEME_W: f32 = 84.0;
const PROXY_ADDR_W: f32 = 150.0;

const KEY_TIMEOUT_MS: &str = "ui.default_timeout_ms";
const KEY_PAGE_SIZE: &str = "ui.default_page_size";
const KEY_EXEC_MODE: &str = "EXEC_COMMAND_MODE";
const KEY_DEFAULT_ENCODING: &str = "ui.default_encoding";
const KEY_CHUNK_KB: &str = "ui.transfer_chunk_kb";
const KEY_GLOBAL_PROXY: &str = "ui.global_proxy";
const KEY_LOG_MAX_LINES: &str = "ui.log_max_lines";
const KEY_GLOBAL_HEADERS: &str = "globallHttpHeader";
const KEY_MCP_READ_ONLY: &str = "mcp.read_only";
const KEY_MCP_TOKEN: &str = "mcp.api_token";

const SETTINGS_TABS: [(SettingsCategory, &str); 5] = [
    (SettingsCategory::Appearance, "外观与界面"),
    (SettingsCategory::Connection, "连接与代理"),
    (SettingsCategory::Security, "服务与安全"),
    (SettingsCategory::Storage, "本地存储与迁移"),
    (SettingsCategory::AdvancedKv, "高级键值配置"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SettingsCategory {
    #[default]
    Appearance,
    Connection,
    Security,
    Storage,
    AdvancedKv,
}

impl SettingsCategory {
    const ALL: &'static [Self] = &[
        Self::Appearance,
        Self::Connection,
        Self::Security,
        Self::Storage,
        Self::AdvancedKv,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "外观与界面",
            Self::Connection => "连接与代理",
            Self::Security => "服务与安全",
            Self::Storage => "本地存储与迁移",
            Self::AdvancedKv => "高级键值配置",
        }
    }

    fn is_form_category(self) -> bool {
        matches!(self, Self::Appearance | Self::Connection | Self::Security)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProxyScheme {
    Direct,
    Http,
    Socks5,
}

impl ProxyScheme {
    fn label(self) -> &'static str {
        match self {
            Self::Direct => "直连",
            Self::Http => "HTTP",
            Self::Socks5 => "SOCKS5",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Direct => "",
            Self::Http => "http://",
            Self::Socks5 => "socks5://",
        }
    }

    fn default_addr(self) -> &'static str {
        match self {
            Self::Direct => "",
            Self::Http => "127.0.0.1:8080",
            Self::Socks5 => "127.0.0.1:1080",
        }
    }
}

#[derive(Default)]
struct SettingsPageState {
    initialized: bool,
    category: SettingsCategory,
    dirty: bool,

    timeout_ms: u64,
    page_size: usize,
    exec_mode: String,
    default_encoding: String,
    chunk_kb: usize,
    global_proxy: String,
    log_max_lines: usize,
    global_headers: String,
    mcp_read_only: bool,
    mcp_api_token: String,
    show_mcp_token: bool,

    kv_key: String,
    kv_value: String,
    kv_editor_revealed: bool,
    kv_filter: String,
    kv_snapshot: BTreeMap<String, String>,
    revealed_kv_keys: BTreeSet<String>,
    kv_selected_row: Option<usize>,

    error_message: Option<String>,

    pending_load_many: Option<PendingResult<BTreeMap<String, String>>>,
    pending_save_batch: Vec<PendingResult<()>>,
    pending_kv_get: Option<PendingResult<Option<String>>>,
    pending_kv_set: Option<PendingResult<()>>,
}

impl SettingsPageState {
    fn ensure_defaults(&mut self) {
        if self.timeout_ms == 0 {
            self.timeout_ms = 15_000;
        }
        if self.page_size == 0 {
            self.page_size = 100;
        }
        if self.exec_mode.is_empty() {
            self.exec_mode = "EASY".to_string();
        }
        if self.default_encoding.is_empty() {
            self.default_encoding = "UTF-8".to_string();
        }
        if self.chunk_kb == 0 {
            self.chunk_kb = 64;
        }
        if self.log_max_lines == 0 {
            self.log_max_lines = 500;
        }
        if self.kv_key.is_empty() {
            self.kv_key = KEY_TIMEOUT_MS.to_string();
        }
    }

    fn reset_form_defaults(&mut self) {
        self.timeout_ms = 15_000;
        self.page_size = 100;
        self.exec_mode = "EASY".to_string();
        self.default_encoding = "UTF-8".to_string();
        self.chunk_kb = 64;
        self.global_proxy.clear();
        self.log_max_lines = 500;
        self.global_headers.clear();
        self.mcp_read_only = true;
        self.mcp_api_token.clear();
        self.show_mcp_token = false;
        self.error_message = None;
        self.dirty = true;
    }
}

/// Read the settings page state out of the store, replacing it with the default until saved back.
fn take_page_state(state: &mut DesktopAppState) -> SettingsPageState {
    std::mem::take(
        state
            .pages_store
            .get_or_default::<SettingsPageState>(STATE_KEY),
    )
}

fn save_page_state(state: &mut DesktopAppState, page: SettingsPageState) {
    *state
        .pages_store
        .get_or_default::<SettingsPageState>(STATE_KEY) = page;
}

fn use_sidebar_layout(avail_w: f32) -> bool {
    avail_w >= SIDEBAR_BREAKPOINT
}

fn split_proxy_url(raw: &str) -> (ProxyScheme, String) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (ProxyScheme::Direct, String::new());
    }
    let prefixes = [
        ("socks5h://", ProxyScheme::Socks5),
        ("socks5://", ProxyScheme::Socks5),
        ("https://", ProxyScheme::Http),
        ("http://", ProxyScheme::Http),
    ];
    for (pfx, scheme) in prefixes {
        if trimmed
            .get(..pfx.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(pfx))
        {
            return (scheme, trimmed[pfx.len()..].trim().to_string());
        }
    }
    (ProxyScheme::Http, trimmed.to_string())
}

fn compose_proxy_url(scheme: ProxyScheme, host_port: &str) -> String {
    match scheme {
        ProxyScheme::Direct => String::new(),
        ProxyScheme::Http | ProxyScheme::Socks5 => {
            let addr = host_port.trim();
            if addr.is_empty() {
                String::new()
            } else {
                format!("{}{addr}", scheme.prefix())
            }
        }
    }
}

fn normalize_proxy_for_save(raw: &str) -> String {
    let (scheme, addr) = split_proxy_url(raw);
    compose_proxy_url(scheme, &addr)
}

fn extract_proxy_host(addr: &str) -> &str {
    let trimmed = addr.trim();
    if trimmed.is_empty() {
        return "127.0.0.1";
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return &trimmed[..=end + 1];
        }
        return trimmed;
    }
    if let Some((host, port_part)) = trimmed.rsplit_once(':') {
        if !host.is_empty()
            && !port_part.is_empty()
            && port_part.chars().all(|c| c.is_ascii_digit())
        {
            return host;
        }
    }
    trimmed
}

fn apply_quick_proxy_port(raw: &str, port: u16) -> String {
    let (scheme, addr) = split_proxy_url(raw);
    let target_scheme = match scheme {
        ProxyScheme::Direct => {
            if port == 1080 {
                ProxyScheme::Socks5
            } else {
                ProxyScheme::Http
            }
        }
        other => other,
    };
    let host = extract_proxy_host(&addr);
    format!("{}{host}:{port}", target_scheme.prefix())
}

fn is_sensitive_kv_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower.contains("token")
        || lower.contains("secret")
        || lower.contains("password")
        || lower.contains("key")
}

fn mask_sensitive_value(value: &str) -> &'static str {
    if value.is_empty() {
        ""
    } else {
        "••••••••"
    }
}

fn generate_random_mcp_token() -> String {
    format!("ws_{}", uuid::Uuid::new_v4().simple())
}

pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let mut page = take_page_state(state);
    page.ensure_defaults();

    if !page.initialized {
        page.initialized = true;
        page.mcp_read_only = true;
        load_initial_settings(&backend, &mut page);
    }

    poll_pending(state, &mut page);

    // Ctrl+S quick save.
    if ui.shortcut_pressed(cpui::Shortcut::command('s'))
        && page.dirty
        && page.pending_save_batch.is_empty()
    {
        save_basic_settings(&backend, &mut page);
    }

    let is_dirty = page.dirty;
    let active_cat = page.category;
    let save_pending = !page.pending_save_batch.is_empty();

    let mut do_reload = false;
    let mut do_reset_defaults = false;
    let mut do_save = false;

    components::toolbar_strip(ui, &palette, |ui| {
        ui.row().fill().items_center().px(14).children(|ui| {
            ui.heading("系统设置");
            if is_dirty {
                components::status_badge(ui, "未保存", BadgeTone::Warning);
            }
            ui.spacer();

            let show_basic_save = active_cat.is_form_category() || is_dirty;
            if show_basic_save {
                let can_save = is_dirty && !save_pending;
                if ui
                    .button("保存设置")
                    .primary()
                    .small()
                    .disabled(!can_save)
                    .clicked()
                {
                    do_save = true;
                }
                if ui.button("重新读取").outline().small().clicked() {
                    do_reload = true;
                }
                if ui.button("恢复默认").outline().small().clicked() {
                    do_reset_defaults = true;
                }
            } else if active_cat == SettingsCategory::Storage {
                if ui.button("刷新状态").outline().small().clicked() {
                    state.emit_event(UiEvent::RefreshHealth);
                }
            } else if ui.button("刷新键值表").outline().small().clicked() {
                do_reload = true;
            }
        });
    });

    if do_save {
        save_basic_settings(&backend, &mut page);
    }
    if do_reload {
        load_initial_settings(&backend, &mut page);
        state.emit_event(UiEvent::RefreshHealth);
    }
    if do_reset_defaults {
        page.reset_form_defaults();
        state.toast_info("已恢复默认配置，请点击保存生效");
    }

    if let Some(err) = page.error_message.clone() {
        ui.row()
            .w_fill()
            .items_center()
            .px(12)
            .gap(8)
            .children(|ui| {
                ui.text(err.as_str()).text_sm().text_color(palette.danger);
                ui.spacer();
                if ui.button("关闭").outline().small().clicked() {
                    page.error_message = None;
                }
            });
    }

    let avail_w = ui.available_width().max(240.0);

    if use_sidebar_layout(avail_w) {
        ui.row().fill().children(|ui| {
            // Left category nav on bg_elevated.
            ui.column()
                .w(metrics::SIDEBAR_NAV_W)
                .h_fill()
                .bg(palette.bg_elevated)
                .px(6)
                .py(8)
                .gap(2)
                .children(|ui| {
                    for &cat in SettingsCategory::ALL {
                        let count = if cat == SettingsCategory::AdvancedKv
                            && !page.kv_snapshot.is_empty()
                        {
                            Some(page.kv_snapshot.len())
                        } else {
                            None
                        };
                        if sidebar_nav_item(ui, &palette, cat.label(), count, page.category == cat)
                            .clicked()
                        {
                            page.category = cat;
                        }
                    }
                });

            components::vline(ui);

            ui.column()
                .fill()
                .h_fill()
                .bg(palette.bg_surface)
                .children(|ui| {
                    render_category_body(ui, &palette, state, &mut page);
                });
        });
    } else {
        // Narrow: top underline tabs.
        ui.column()
            .w_fill()
            .bg(palette.bg_surface)
            .px(12)
            .py(2)
            .children(|ui| {
                ui.tabs(&mut page.category, &SETTINGS_TABS).line();
            });
        components::hline(ui, &palette);
        render_category_body(ui, &palette, state, &mut page);
    }

    save_page_state(state, page);
}

fn load_initial_settings(backend: &BackendHandle, page: &mut SettingsPageState) {
    let keys = vec![
        "ui.theme".to_string(),
        KEY_TIMEOUT_MS.to_string(),
        KEY_PAGE_SIZE.to_string(),
        KEY_EXEC_MODE.to_string(),
        KEY_DEFAULT_ENCODING.to_string(),
        KEY_CHUNK_KB.to_string(),
        KEY_GLOBAL_PROXY.to_string(),
        KEY_LOG_MAX_LINES.to_string(),
        KEY_GLOBAL_HEADERS.to_string(),
        KEY_MCP_READ_ONLY.to_string(),
        KEY_MCP_TOKEN.to_string(),
    ];
    page.pending_load_many = Some(backend.get_settings_many(keys));
}

fn save_basic_settings(backend: &BackendHandle, page: &mut SettingsPageState) {
    if page.timeout_ms < 500 {
        page.error_message = Some("请求超时不能小于 500 ms。".to_string());
        return;
    }
    if page.page_size == 0 {
        page.error_message = Some("默认分页大小必须大于 0。".to_string());
        return;
    }
    if page.chunk_kb < 4 {
        page.error_message = Some("传输分块大小不能小于 4 KB。".to_string());
        return;
    }
    page.error_message = None;
    page.pending_save_batch = vec![
        backend.set_setting(KEY_TIMEOUT_MS, page.timeout_ms.to_string()),
        backend.set_setting(KEY_PAGE_SIZE, page.page_size.to_string()),
        backend.set_setting(KEY_EXEC_MODE, page.exec_mode.clone()),
        backend.set_setting(KEY_DEFAULT_ENCODING, page.default_encoding.clone()),
        backend.set_setting(KEY_CHUNK_KB, page.chunk_kb.to_string()),
        backend.set_setting(
            KEY_GLOBAL_PROXY,
            normalize_proxy_for_save(&page.global_proxy),
        ),
        backend.set_setting(KEY_LOG_MAX_LINES, page.log_max_lines.to_string()),
        backend.set_setting(KEY_GLOBAL_HEADERS, page.global_headers.trim().to_string()),
        backend.set_setting(
            KEY_MCP_READ_ONLY,
            if page.mcp_read_only { "true" } else { "false" },
        ),
        backend.set_setting(KEY_MCP_TOKEN, page.mcp_api_token.trim().to_string()),
    ];
}

fn poll_pending(state: &mut DesktopAppState, page: &mut SettingsPageState) {
    if let Some(Ok(map)) = PendingResult::poll_slot(&mut page.pending_load_many) {
        if let Some(v) = map.get(KEY_TIMEOUT_MS).and_then(|s| s.parse::<u64>().ok()) {
            if v >= 500 {
                page.timeout_ms = v;
            }
        }
        if let Some(v) = map.get(KEY_PAGE_SIZE).and_then(|s| s.parse::<usize>().ok()) {
            if v > 0 {
                page.page_size = v;
            }
        }
        if let Some(v) = map.get(KEY_EXEC_MODE) {
            if !v.trim().is_empty() {
                page.exec_mode = v.trim().to_string();
            }
        }
        if let Some(v) = map.get(KEY_DEFAULT_ENCODING) {
            if !v.trim().is_empty() {
                page.default_encoding = v.trim().to_string();
            }
        }
        if let Some(v) = map.get(KEY_CHUNK_KB).and_then(|s| s.parse::<usize>().ok()) {
            if v >= 4 {
                page.chunk_kb = v;
            }
        }
        if let Some(v) = map.get(KEY_GLOBAL_PROXY) {
            page.global_proxy = v.trim().to_string();
        }
        if let Some(v) = map
            .get(KEY_LOG_MAX_LINES)
            .and_then(|s| s.parse::<usize>().ok())
        {
            if v >= 50 {
                page.log_max_lines = v;
            }
        }
        if let Some(v) = map.get(KEY_GLOBAL_HEADERS) {
            page.global_headers = v.clone();
        }
        page.mcp_read_only = map.get(KEY_MCP_READ_ONLY).map(String::as_str) != Some("false");
        if let Some(tok) = map.get(KEY_MCP_TOKEN) {
            page.mcp_api_token = tok.clone();
        }
        page.kv_snapshot = map;
        page.dirty = false;
    }

    if !page.pending_save_batch.is_empty() {
        let mut remaining = Vec::new();
        let mut any_finished = false;
        let mut had_err = false;
        for mut slot in std::mem::take(&mut page.pending_save_batch) {
            match slot.try_recv() {
                Some(Ok(())) => any_finished = true,
                Some(Err(e)) => {
                    had_err = true;
                    page.error_message = Some(e.to_string());
                }
                None => remaining.push(slot),
            }
        }
        page.pending_save_batch = remaining;
        if page.pending_save_batch.is_empty() && any_finished && !had_err {
            page.error_message = None;
            page.dirty = false;
            state.toast_success("系统设置已保存");
            load_initial_settings(&state.backend, page);
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_kv_get) {
        match res {
            Ok(val) => {
                page.kv_value = val.unwrap_or_default();
                state.toast_info("已读取配置值");
            }
            Err(e) => page.error_message = Some(e.to_string()),
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_kv_set) {
        match res {
            Ok(()) => {
                page.error_message = None;
                state.toast_success(format!("配置 {} 已写入", page.kv_key.trim()));
                load_initial_settings(&state.backend, page);
            }
            Err(e) => page.error_message = Some(e.to_string()),
        }
    }
}

fn render_category_body(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut SettingsPageState,
) {
    if page.category == SettingsCategory::AdvancedKv {
        render_advanced_kv_category(ui, palette, state, page);
        return;
    }

    ui.column().fill().px(16).py(12).children(|ui| {
        ui.scroll().fill().children(|ui| {
            ui.column()
                .fill()
                .gap(2)
                .children(|ui| match page.category {
                    SettingsCategory::Appearance => {
                        render_appearance_category(ui, state, page);
                    }
                    SettingsCategory::Connection => {
                        render_connection_category(ui, page);
                    }
                    SettingsCategory::Security => {
                        render_security_category(ui, state, page);
                    }
                    SettingsCategory::Storage => {
                        render_storage_category(ui, palette, state);
                    }
                    SettingsCategory::AdvancedKv => {}
                });
        });
    });
}

fn render_appearance_category(
    ui: &mut Ui<'_>,
    state: &mut DesktopAppState,
    page: &mut SettingsPageState,
) {
    flat_section_header(ui, "外观与界面");
    ui.text("主题切换即时生效，无需保存或重启。")
        .text_sm()
        .muted();
    ui.column().h(8).w_fill();

    ui.form().children(|ui| {
        ui.field("界面主题").children(|ui| {
            let mut theme = state.theme;
            ui.segmented(&mut theme).small().children(|group| {
                group.item(ThemeMode::Dark, "暗色主题");
                group.item(ThemeMode::Light, "亮色主题");
            });
            if theme != state.theme {
                state.emit_event(UiEvent::SetTheme(theme));
            }
        });

        ui.field("默认字符编码").children(|ui| {
            let encodings: Vec<(String, &str)> = ["UTF-8", "GBK", "GB2312", "ISO-8859-1"]
                .iter()
                .map(|e| (e.to_string(), *e))
                .collect();
            if ui
                .combobox(&mut page.default_encoding, &encodings)
                .w(PRIMARY_CTRL_W)
                .changed()
            {
                page.dirty = true;
            }
        });

        ui.field("默认分页大小").children(|ui| {
            ui.row().fill().items_center().gap(6).children(|ui| {
                if ui
                    .number_input(&mut page.page_size, 10..=2000)
                    .step(10)
                    .w(90.0)
                    .changed()
                {
                    page.dirty = true;
                }
                ui.text("行 / 页").text_sm().muted();
            });
        });

        ui.field("日志保留上限").children(|ui| {
            ui.row().fill().items_center().gap(6).children(|ui| {
                if ui
                    .number_input(&mut page.log_max_lines, 50..=10_000)
                    .step(50)
                    .w(90.0)
                    .changed()
                {
                    page.dirty = true;
                }
                ui.text("条").text_sm().muted();
            });
        });
    });
}

fn render_connection_category(ui: &mut Ui<'_>, page: &mut SettingsPageState) {
    flat_section_header(ui, "连接与传输参数");
    ui.column().h(8).w_fill();

    ui.form().children(|ui| {
        ui.field("命令执行模式").children(|ui| {
            let exec_modes: Vec<(String, &str)> = vec![
                ("EASY".into(), "自动追踪路径"),
                ("NO_MODE".into(), "直连命令"),
            ];
            if ui
                .combobox(&mut page.exec_mode, &exec_modes)
                .w(PRIMARY_CTRL_W)
                .changed()
            {
                page.dirty = true;
            }
        });

        ui.field("默认请求超时").children(|ui| {
            ui.row().fill().items_center().gap(6).children(|ui| {
                if ui
                    .number_input(&mut page.timeout_ms, 500..=300_000)
                    .step(250)
                    .w(110.0)
                    .changed()
                {
                    page.dirty = true;
                }
                ui.text("ms").text_sm().muted();
            });
        });

        ui.field("传输分块大小").children(|ui| {
            ui.row().fill().items_center().gap(6).children(|ui| {
                if ui
                    .number_input(&mut page.chunk_kb, 4..=4096)
                    .step(8)
                    .w(90.0)
                    .changed()
                {
                    page.dirty = true;
                }
                ui.text("KB").text_sm().muted();
            });
        });
    });

    ui.column().h(14).w_fill();
    flat_section_header(ui, "全局代理与请求头");
    ui.column().h(8).w_fill();

    ui.form().children(|ui| {
        ui.field("默认全局代理").children(|ui| {
            render_proxy_control(ui, page);
        });

        ui.field("全局请求头").children(|ui| {
            if ui
                .textarea(&mut page.global_headers)
                .multiline(3)
                .mono()
                .w_fill()
                .response()
                .changed()
            {
                page.dirty = true;
            }
        });
    });
}

/// The proxy row: scheme combobox + address input + quick port chips, editing
/// `page.global_proxy` in place.
fn render_proxy_control(ui: &mut Ui<'_>, page: &mut SettingsPageState) {
    let (mut scheme, mut addr) = split_proxy_url(&page.global_proxy);
    let prev_scheme = scheme;
    let mut addr_edited = false;

    ui.column().fill().gap(4).children(|ui| {
        ui.row().fill().items_center().gap(6).children(|ui| {
            let schemes: [(ProxyScheme, &str); 3] = [
                (ProxyScheme::Direct, ProxyScheme::Direct.label()),
                (ProxyScheme::Http, ProxyScheme::Http.label()),
                (ProxyScheme::Socks5, ProxyScheme::Socks5.label()),
            ];
            let prev = scheme;
            if ui
                .combobox(&mut scheme, &schemes)
                .w(PROXY_SCHEME_W)
                .changed()
            {
                page.dirty = true;
                match scheme {
                    ProxyScheme::Direct => {
                        page.global_proxy.clear();
                        addr.clear();
                    }
                    ProxyScheme::Http | ProxyScheme::Socks5 => {
                        let target_addr = if addr.is_empty() {
                            scheme.default_addr().to_string()
                        } else {
                            addr.clone()
                        };
                        addr = target_addr.clone();
                        page.global_proxy = compose_proxy_url(scheme, &target_addr);
                    }
                }
            }
            let _ = prev;

            let mut display_addr = if scheme == ProxyScheme::Direct {
                String::new()
            } else {
                addr.clone()
            };
            let placeholder = if scheme == ProxyScheme::Direct {
                "未启用代理"
            } else {
                scheme.default_addr()
            };
            if ui
                .text_input(&mut display_addr)
                .w(PROXY_ADDR_W)
                .placeholder(placeholder)
                .disabled(scheme == ProxyScheme::Direct)
                .response()
                .changed()
                && scheme != ProxyScheme::Direct
            {
                addr_edited = true;
                addr = display_addr;
            }
        });

        // Quick port chips.
        ui.row().fill().items_center().gap(4).children(|ui| {
            ui.text("快捷端口").text_sm().muted();
            for port in [7890_u16, 8080_u16, 1080_u16] {
                let suffix = format!(":{port}");
                let active = scheme != ProxyScheme::Direct && addr.trim().ends_with(&suffix);
                let btn = ui.button(port).ghost().small();
                let btn = if active { btn.primary() } else { btn };
                if btn.clicked() {
                    page.global_proxy = apply_quick_proxy_port(&page.global_proxy, port);
                    page.dirty = true;
                }
            }
        });
    });

    if scheme == prev_scheme && addr_edited && scheme != ProxyScheme::Direct {
        page.dirty = true;
        page.global_proxy = format!("{}{}", scheme.prefix(), addr.trim());
    }
}

fn render_security_category(
    ui: &mut Ui<'_>,
    state: &mut DesktopAppState,
    page: &mut SettingsPageState,
) {
    let mut do_copy_token = false;
    let mut do_random_token = false;

    ui.form().children(|ui| {
        ui.field("MCP 策略").children(|ui| {
            if ui
                .checkbox(&mut page.mcp_read_only, "启用只读保护")
                .changed()
            {
                page.dirty = true;
            }
        });

        ui.field("MCP 访问令牌").children(|ui| {
            ui.row().fill().items_center().gap(6).children(|ui| {
                let input = ui.text_input(&mut page.mcp_api_token).w(PRIMARY_CTRL_W);
                let input = if page.show_mcp_token {
                    input
                } else {
                    input.password()
                };
                if input.response().changed() {
                    page.dirty = true;
                }

                let label = if page.show_mcp_token {
                    "隐藏"
                } else {
                    "显示"
                };
                if ui.button(label).outline().small().clicked() {
                    page.show_mcp_token = !page.show_mcp_token;
                }

                let has_token = !page.mcp_api_token.trim().is_empty();
                if ui
                    .button("复制")
                    .outline()
                    .small()
                    .disabled(!has_token)
                    .clicked()
                {
                    do_copy_token = true;
                }
                if ui.button("随机生成").outline().small().clicked() {
                    do_random_token = true;
                }
            });
        });
    });

    if do_copy_token {
        state.emit_event(UiEvent::CopyText(page.mcp_api_token.trim().to_string()));
    }
    if do_random_token {
        page.mcp_api_token = generate_random_mcp_token();
        page.show_mcp_token = true;
        page.dirty = true;
        state.toast_info("已生成随机访问令牌，请点击保存生效");
    }
}

fn render_storage_category(ui: &mut Ui<'_>, palette: &Palette, state: &mut DesktopAppState) {
    flat_section_header(ui, "本地存储与状态");
    ui.column().h(6).w_fill();

    let data_dir = state.backend.data_dir().display().to_string();
    let db_path = state.backend.db_path().display().to_string();
    let row_w = ui.available_width().max(280.0);
    let path_w = (row_w - LABEL_W - 76.0).max(120.0);
    let max_chars = ((path_w / 6.5) as usize).max(28);
    let data_dir_short = middle_truncate_path(&data_dir, max_chars);
    let db_path_short = middle_truncate_path(&db_path, max_chars);

    let mut copy_data_dir = false;
    let mut copy_db_path = false;

    ui.form().children(|ui| {
        ui.field("数据目录").children(|ui| {
            ui.row().fill().items_center().gap(6).children(|ui| {
                ui.text(data_dir_short.as_str())
                    .text_sm()
                    .mono()
                    .truncate()
                    .w_fill();
                if ui.button("复制").outline().small().clicked() {
                    copy_data_dir = true;
                }
            });
        });
        storage_row_divider(ui, palette);

        ui.field("数据库路径").children(|ui| {
            ui.row().fill().items_center().gap(6).children(|ui| {
                ui.text(db_path_short.as_str())
                    .text_sm()
                    .mono()
                    .truncate()
                    .w_fill();
                if ui.button("复制").outline().small().clicked() {
                    copy_db_path = true;
                }
            });
        });
        storage_row_divider(ui, palette);

        if let Some(h) = state.health.clone() {
            let status_tone = if h.status.eq_ignore_ascii_case("ok") {
                BadgeTone::Success
            } else {
                BadgeTone::Warning
            };
            let schema_label = format!(
                "v{} · {}",
                h.schema.version,
                if h.schema.ready {
                    "就绪"
                } else {
                    "待迁移"
                }
            );

            ui.field("服务健康").children(|ui| {
                ui.row().fill().items_center().gap(6).children(|ui| {
                    components::status_badge(ui, h.status.as_str(), status_tone);
                    ui.text(format!("v{}", h.version)).text_sm().mono().muted();
                });
            });
            storage_row_divider(ui, palette);

            ui.field("数据库结构").children(|ui| {
                ui.text(schema_label.as_str()).text_sm().mono();
            });
            storage_row_divider(ui, palette);

            ui.field("目标数量").children(|ui| {
                ui.text(h.shells_count).text_sm().mono();
            });
            storage_row_divider(ui, palette);

            ui.field("活跃会话").children(|ui| {
                ui.text(h.active_sessions).text_sm().mono();
            });
            storage_row_divider(ui, palette);

            ui.field("活跃隧道").children(|ui| {
                ui.text(h.active_tunnels).text_sm().mono();
            });
            storage_row_divider(ui, palette);

            ui.field("运行中任务").children(|ui| {
                ui.text(h.running_tasks).text_sm().mono();
            });
            storage_row_divider(ui, palette);
        } else {
            ui.field("服务健康").children(|ui| {
                ui.text("尚未获取健康快照，可点击右上角「刷新状态」读取。")
                    .text_sm()
                    .muted();
            });
            storage_row_divider(ui, palette);
        }
    });

    if copy_data_dir {
        state.emit_event(UiEvent::CopyText(data_dir));
    }
    if copy_db_path {
        state.emit_event(UiEvent::CopyText(db_path));
    }

    ui.column().h(16).w_fill();
    flat_section_header(ui, "配置迁移");
    ui.column().h(8).w_fill();
    ui.row().fill().items_center().gap(8).children(|ui| {
        if ui
            .button("导出目标配置 JSON...")
            .outline()
            .small()
            .clicked()
        {
            state.emit_event(UiEvent::ExportShellsJson);
        }
        if ui
            .button("导入目标配置 JSON...")
            .outline()
            .small()
            .clicked()
        {
            state.emit_event(UiEvent::ImportShellsJson);
        }
    });
}

/// Hairline between storage rows (the egui `storage_kv_row` trailing separator).
fn storage_row_divider(ui: &mut Ui<'_>, palette: &Palette) {
    ui.column().h(6).w_fill();
    components::hline(ui, palette);
    ui.column().h(6).w_fill();
}

fn render_advanced_kv_category(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut SettingsPageState,
) {
    let backend = state.backend.clone();

    ui.column().fill().px(16).py(12).gap(6).children(|ui| {
        flat_section_header(ui, "SQLite 键值配置");

        // Preset keys: click loads the key into the editor and reads it.
        let mut preset_read: Option<String> = None;
        ui.flow().gap(4).children(|ui| {
            for preset in [
                "ui.theme",
                KEY_TIMEOUT_MS,
                KEY_PAGE_SIZE,
                KEY_EXEC_MODE,
                KEY_DEFAULT_ENCODING,
                KEY_CHUNK_KB,
                KEY_GLOBAL_PROXY,
                KEY_MCP_READ_ONLY,
                KEY_MCP_TOKEN,
                KEY_GLOBAL_HEADERS,
            ] {
                if ui.button(preset).outline().small().clicked() {
                    preset_read = Some(preset.to_string());
                }
            }
        });
        if let Some(key) = preset_read {
            page.kv_key = key.clone();
            page.kv_editor_revealed = false;
            page.pending_kv_get = Some(backend.get_setting(key));
        }

        let kv_w = (ui.available_width() - LABEL_W - 24.0).clamp(PRIMARY_CTRL_W, 400.0);
        let editor_is_sensitive = is_sensitive_kv_key(&page.kv_key);
        let has_key = !page.kv_key.trim().is_empty();
        let mut trigger_write = false;
        let mut do_read = false;
        let mut toggle_editor_reveal = false;

        ui.column().h(8).w_fill();
        ui.form().children(|ui| {
            ui.field("配置键").children(|ui| {
                let resp = ui
                    .text_input(&mut page.kv_key)
                    .mono()
                    .w(kv_w)
                    .placeholder("输入 SQLite settings key")
                    .response();
                if resp.submitted() {
                    trigger_write = true;
                }
            });

            ui.field("配置值").children(|ui| {
                ui.row().fill().items_center().gap(6).children(|ui| {
                    let val_w = if editor_is_sensitive {
                        (kv_w - 58.0).max(160.0)
                    } else {
                        kv_w
                    };
                    let input = ui
                        .text_input(&mut page.kv_value)
                        .mono()
                        .w(val_w)
                        .placeholder("按 Enter 写入配置");
                    let input = if editor_is_sensitive && !page.kv_editor_revealed {
                        input.password()
                    } else {
                        input
                    };
                    if input.response().submitted() {
                        trigger_write = true;
                    }
                    if editor_is_sensitive {
                        let label = if page.kv_editor_revealed {
                            "隐藏"
                        } else {
                            "显示"
                        };
                        if ui.button(label).outline().small().clicked() {
                            toggle_editor_reveal = true;
                        }
                    }
                });
            });

            ui.field("操作").children(|ui| {
                ui.row().fill().items_center().gap(6).children(|ui| {
                    if ui
                        .button("读取")
                        .outline()
                        .small()
                        .disabled(!has_key)
                        .clicked()
                    {
                        do_read = true;
                    }
                    if ui
                        .button("写入")
                        .primary()
                        .small()
                        .disabled(!has_key)
                        .clicked()
                    {
                        trigger_write = true;
                    }
                });
            });
        });

        if toggle_editor_reveal {
            page.kv_editor_revealed = !page.kv_editor_revealed;
        }
        if do_read {
            page.pending_kv_get = Some(backend.get_setting(page.kv_key.trim()));
        }
        if trigger_write && page.pending_kv_set.is_none() && has_key {
            page.pending_kv_set =
                Some(backend.set_setting(page.kv_key.trim(), page.kv_value.clone()));
        }

        ui.column().h(10).w_fill();

        // Filter + count.
        let q = page.kv_filter.trim().to_ascii_lowercase();
        let entries: Vec<(String, String)> = page
            .kv_snapshot
            .iter()
            .filter(|(k, v)| {
                let searchable_val =
                    !is_sensitive_kv_key(k) || page.revealed_kv_keys.contains(k.as_str());
                q.is_empty()
                    || k.to_ascii_lowercase().contains(&q)
                    || (searchable_val && v.to_ascii_lowercase().contains(&q))
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        ui.row().fill().items_center().gap(6).children(|ui| {
            ui.text_input(&mut page.kv_filter)
                .w(PRIMARY_CTRL_W)
                .placeholder("过滤配置键或值...");
            ui.spacer();
            ui.text(format!("共 {} 项", entries.len()))
                .text_sm()
                .muted();
        });

        ui.column().h(6).w_fill();

        // Table of entries; selecting a row loads it into the editor.
        let columns = [
            TableColumn::new("配置键").w(200.0).resizable(),
            TableColumn::new("当前值").w_fill(),
            TableColumn::new("操作").w(118.0),
        ];
        let mut selected_row = entries
            .iter()
            .position(|(k, _)| *k == page.kv_key)
            .or(page.kv_selected_row.filter(|_| !entries.is_empty()));
        let prev_selected = selected_row;

        let mut reveal_toggle: Option<String> = None;
        let mut copy_value: Option<String> = None;

        let table = ui
            .table(&columns, entries.len())
            .row_height(metrics::TABLE_ROW_H)
            .h_fill()
            .selected(&mut selected_row)
            .show(|row, idx| {
                let (k, v) = &entries[idx];
                let sensitive = is_sensitive_kv_key(k);
                let revealed = page.revealed_kv_keys.contains(k);

                row.text(k.as_str()).mono().text_sm();
                let display_val = if sensitive && !revealed {
                    mask_sensitive_value(v)
                } else {
                    v.as_str()
                };
                row.text(display_val).mono().text_sm();
                row.cell(|ui| {
                    ui.row().fill().items_center().gap(4).children(|ui| {
                        if sensitive {
                            let label = if revealed { "隐藏" } else { "显示" };
                            if ui.button(label).outline().small().clicked() {
                                reveal_toggle = Some(k.clone());
                            }
                        }
                        if ui.button("复制").outline().small().clicked() {
                            copy_value = Some(v.clone());
                        }
                    });
                });
            });

        if selected_row != prev_selected {
            if let Some(i) = selected_row {
                if let Some((k, v)) = entries.get(i).cloned() {
                    let revealed = page.revealed_kv_keys.contains(&k);
                    page.kv_key = k;
                    page.kv_value = v;
                    page.kv_editor_revealed = revealed;
                }
            }
        }
        if let Some(i) = table.activated() {
            if let Some((k, v)) = entries.get(i).cloned() {
                let revealed = page.revealed_kv_keys.contains(&k);
                page.kv_key = k;
                page.kv_value = v;
                page.kv_editor_revealed = revealed;
            }
        }
        page.kv_selected_row = selected_row;

        if let Some(k) = reveal_toggle {
            if page.revealed_kv_keys.contains(&k) {
                page.revealed_kv_keys.remove(&k);
            } else {
                page.revealed_kv_keys.insert(k);
            }
        }
        if let Some(v) = copy_value {
            state.emit_event(UiEvent::CopyText(v));
        }

        if entries.is_empty() {
            ui.text("暂无匹配的键值配置，可点击上方预设键名读取。")
                .text_sm()
                .muted();
        }
        let _ = palette;
    });
}

fn flat_section_header(ui: &mut Ui<'_>, title: &str) {
    ui.text(title).text_sm().font_semibold();
}

/// Sidebar nav item matching the home page filter items (label + count on one row).
fn sidebar_nav_item(
    ui: &mut Ui<'_>,
    palette: &Palette,
    label: &str,
    count: Option<usize>,
    active: bool,
) -> cpui::Response {
    let count_color = if active {
        palette.text_primary
    } else {
        palette.text_muted
    };
    let label_color = palette.text_primary;
    let row = ui
        .row()
        .w_fill()
        .h(metrics::CONTROL_H)
        .px(6)
        .items_center()
        .rounded_sm()
        .when(active, |c| c.bg(palette.accent_soft))
        .hover(|s| s.bg(palette.bg_hover));
    let (_, resp) = row.children_with_response(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.text(label)
                    .text_sm()
                    .text_color(label_color)
                    .when(active, |t| t.font_semibold());
                if let Some(n) = count {
                    ui.text(n).text_sm().text_color(count_color);
                }
            });
    });
    resp
}
