//! Application settings page (responsive sidebar / top tabs + aligned forms & SQLite KV editor).

use std::collections::{BTreeMap, BTreeSet};

use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui};
use egui_extras::{Column, TableBuilder};

use crate::backend::PendingResult;
use crate::ui::components::{
    error_banner, flat_section_header, ghost_button, paint_table_header_bg, primary_button,
    secondary_button, sidebar_nav_item, status_badge, underline_tab, BadgeTone,
};
use crate::ui::pages::{
    bordered_table_frame, compact_toolbar, copy_with_toast, get_table_hovered_row, hline,
    middle_truncate_path, paint_table_cell_bg, responsive_bar, save_page_state,
    search_input_with_clear, set_table_hovered_row, take_page_state, truncated_text, vline,
};
use crate::ui::state::{DesktopAppState, UiEvent};
use crate::ui::theme::{self, metrics, Palette, ThemeMode};

const STATE_KEY: &str = "page:settings";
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

fn exec_mode_label(mode: &str) -> &'static str {
    match mode {
        "NO_MODE" => "直连命令",
        _ => "自动追踪路径",
    }
}

pub fn render(ui: &mut Ui, state: &mut DesktopAppState) {
    let mut page = take_page_state::<SettingsPageState>(state, STATE_KEY);
    page.ensure_defaults();

    if !page.initialized {
        page.initialized = true;
        page.mcp_read_only = true;
        load_initial_settings(state, &mut page);
    }

    poll_pending(state, &mut page);

    // Ctrl+S quick save
    if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S))
        && page.dirty
        && page.pending_save_batch.is_empty()
    {
        save_basic_settings(state, &mut page);
    }

    let palette = state.palette();
    let is_dirty = page.dirty;
    let active_cat = page.category;

    compact_toolbar(ui, &palette, |ui| {
        responsive_bar(
            ui,
            620.0,
            |ui| {
                ui.label(
                    RichText::new("系统设置")
                        .font(theme::semibold_font_for(ui, metrics::FONT_LG))
                        .color(palette.text_primary),
                );
                if is_dirty {
                    status_badge(ui, &palette, "未保存", BadgeTone::Warning);
                }
            },
            |ui| {
                let show_basic_save = active_cat.is_form_category() || is_dirty;
                if show_basic_save {
                    let can_save = page.dirty && page.pending_save_batch.is_empty();
                    if ui
                        .add_enabled_ui(can_save, |ui| primary_button(ui, &palette, "保存设置"))
                        .inner
                        .on_hover_text("保存全部常规与连接配置 (Ctrl+S)")
                        .clicked()
                    {
                        save_basic_settings(state, &mut page);
                    }
                    if secondary_button(ui, &palette, "重新读取").clicked() {
                        load_initial_settings(state, &mut page);
                        state.emit_event(UiEvent::RefreshHealth);
                    }
                    if secondary_button(ui, &palette, "恢复默认")
                        .on_hover_text("将基础配置表单重置为默认值，需保存后生效")
                        .clicked()
                    {
                        page.reset_form_defaults();
                        state.toast_info("已恢复默认配置，请点击保存生效");
                    }
                } else if active_cat == SettingsCategory::Storage {
                    if secondary_button(ui, &palette, "刷新状态").clicked() {
                        state.emit_event(UiEvent::RefreshHealth);
                    }
                } else if secondary_button(ui, &palette, "刷新键值表").clicked() {
                    load_initial_settings(state, &mut page);
                }
            },
        );
    });

    if let Some(err) = page.error_message.clone() {
        Frame::NONE
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                if error_banner(ui, &palette, &err) {
                    page.error_message = None;
                }
            });
    }

    let avail_w = ui.available_width().max(240.0);
    let avail_h = ui.available_height().max(260.0);

    if use_sidebar_layout(avail_w) {
        ui.allocate_ui_with_layout(
            egui::vec2(avail_w, avail_h),
            Layout::left_to_right(Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                ui.allocate_ui_with_layout(
                    egui::vec2(metrics::SIDEBAR_NAV_W, avail_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        Frame::NONE
                            .fill(palette.bg_elevated)
                            .inner_margin(Margin::symmetric(6, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(metrics::SIDEBAR_NAV_W - 12.0);
                                ui.set_min_height((avail_h - 16.0).max(120.0));
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for &cat in SettingsCategory::ALL {
                                    let count = if cat == SettingsCategory::AdvancedKv
                                        && !page.kv_snapshot.is_empty()
                                    {
                                        Some(page.kv_snapshot.len())
                                    } else {
                                        None
                                    };
                                    if sidebar_nav_item(
                                        ui,
                                        &palette,
                                        cat.label(),
                                        count,
                                        page.category == cat,
                                    )
                                    .clicked()
                                    {
                                        page.category = cat;
                                    }
                                }
                            });
                    },
                );

                vline(ui, &palette);

                let content_w = (avail_w - metrics::SIDEBAR_NAV_W - 1.0).max(200.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(content_w, avail_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        Frame::NONE
                            .fill(palette.bg_surface)
                            .inner_margin(Margin::same(0))
                            .show(ui, |ui| {
                                ui.set_min_size(egui::vec2(content_w, avail_h));
                                render_category_body(ui, &palette, state, &mut page, avail_h);
                            });
                    },
                );
            },
        );
    } else {
        Frame::NONE
            .fill(palette.bg_surface)
            .inner_margin(Margin::symmetric(12, 2))
            .show(ui, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("settings_top_tabs_scroll")
                    .auto_shrink([false, true])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), metrics::TAB_H_SUB),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for &cat in SettingsCategory::ALL {
                                    if underline_tab(
                                        ui,
                                        &palette,
                                        cat.label(),
                                        page.category == cat,
                                    )
                                    .clicked()
                                    {
                                        page.category = cat;
                                    }
                                }
                            },
                        );
                    });
            });
        hline(ui, &palette);
        let body_h = ui.available_height().max(220.0);
        render_category_body(ui, &palette, state, &mut page, body_h);
    }

    save_page_state(state, STATE_KEY, page);
}

fn load_initial_settings(state: &mut DesktopAppState, page: &mut SettingsPageState) {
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
    page.pending_load_many = Some(state.backend.get_settings_many(keys));
}

fn save_basic_settings(state: &mut DesktopAppState, page: &mut SettingsPageState) {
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
        state
            .backend
            .set_setting(KEY_TIMEOUT_MS, page.timeout_ms.to_string()),
        state
            .backend
            .set_setting(KEY_PAGE_SIZE, page.page_size.to_string()),
        state
            .backend
            .set_setting(KEY_EXEC_MODE, page.exec_mode.clone()),
        state
            .backend
            .set_setting(KEY_DEFAULT_ENCODING, page.default_encoding.clone()),
        state
            .backend
            .set_setting(KEY_CHUNK_KB, page.chunk_kb.to_string()),
        state.backend.set_setting(
            KEY_GLOBAL_PROXY,
            normalize_proxy_for_save(&page.global_proxy),
        ),
        state
            .backend
            .set_setting(KEY_LOG_MAX_LINES, page.log_max_lines.to_string()),
        state
            .backend
            .set_setting(KEY_GLOBAL_HEADERS, page.global_headers.trim().to_string()),
        state.backend.set_setting(
            KEY_MCP_READ_ONLY,
            if page.mcp_read_only { "true" } else { "false" },
        ),
        state
            .backend
            .set_setting(KEY_MCP_TOKEN, page.mcp_api_token.trim().to_string()),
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
            load_initial_settings(state, page);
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
                load_initial_settings(state, page);
            }
            Err(e) => page.error_message = Some(e.to_string()),
        }
    }
}

fn render_category_body(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut SettingsPageState,
    avail_h: f32,
) {
    Frame::NONE
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height((avail_h - 24.0).max(200.0));

            if page.category == SettingsCategory::AdvancedKv {
                render_advanced_kv_category(ui, palette, state, page);
                return;
            }

            egui::ScrollArea::vertical()
                .id_salt(("settings_detail_scroll", page.category as u8))
                .auto_shrink([false, false])
                .show(ui, |ui| match page.category {
                    SettingsCategory::Appearance => {
                        render_appearance_category(ui, palette, state, page);
                    }
                    SettingsCategory::Connection => {
                        render_connection_category(ui, palette, page);
                    }
                    SettingsCategory::Security => {
                        render_security_category(ui, palette, state, page);
                    }
                    SettingsCategory::Storage => {
                        render_storage_category(ui, palette, state);
                    }
                    SettingsCategory::AdvancedKv => {}
                });
        });
}

fn render_appearance_category(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut SettingsPageState,
) {
    flat_section_header(ui, palette, "外观与界面");
    ui.add_space(4.0);
    ui.label(
        RichText::new("主题切换即时生效，无需保存或重启。")
            .size(metrics::FONT_SM)
            .color(palette.text_muted),
    );
    ui.add_space(8.0);

    egui::Grid::new("settings_appearance_grid")
        .num_columns(2)
        .striped(false)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            form_label(ui, palette, "界面主题");
            Frame::NONE
                .fill(palette.bg_base)
                .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
                .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                .inner_margin(Margin::same(2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if theme_segment_button(
                            ui,
                            palette,
                            "暗色主题",
                            state.theme == ThemeMode::Dark,
                        )
                        .clicked()
                        {
                            state.emit_event(UiEvent::SetTheme(ThemeMode::Dark));
                        }
                        if theme_segment_button(
                            ui,
                            palette,
                            "亮色主题",
                            state.theme == ThemeMode::Light,
                        )
                        .clicked()
                        {
                            state.emit_event(UiEvent::SetTheme(ThemeMode::Light));
                        }
                    });
                });
            ui.end_row();

            form_label(ui, palette, "默认字符编码");
            let prev_enc = page.default_encoding.clone();
            egui::ComboBox::from_id_salt("settings_default_encoding")
                .selected_text(&page.default_encoding)
                .width(PRIMARY_CTRL_W)
                .show_ui(ui, |ui| {
                    for enc in ["UTF-8", "GBK", "GB2312", "ISO-8859-1"] {
                        ui.selectable_value(&mut page.default_encoding, enc.to_string(), enc);
                    }
                });
            if page.default_encoding != prev_enc {
                page.dirty = true;
            }
            ui.end_row();

            form_label(ui, palette, "默认分页大小");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui
                    .add(
                        egui::DragValue::new(&mut page.page_size)
                            .range(10..=2000)
                            .speed(10),
                    )
                    .changed()
                {
                    page.dirty = true;
                }
                ui.label(
                    RichText::new("行 / 页")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            });
            ui.end_row();

            form_label(ui, palette, "日志保留上限");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui
                    .add(
                        egui::DragValue::new(&mut page.log_max_lines)
                            .range(50..=10_000)
                            .speed(50),
                    )
                    .changed()
                {
                    page.dirty = true;
                }
                ui.label(
                    RichText::new("条")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            });
            ui.end_row();
        });
}

fn render_connection_category(ui: &mut Ui, palette: &Palette, page: &mut SettingsPageState) {
    let section_w = ui.available_width();
    flat_section_header(ui, palette, "连接与传输参数");
    ui.add_space(8.0);

    egui::Grid::new("settings_connection_grid")
        .num_columns(2)
        .striped(false)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            form_label(ui, palette, "命令执行模式");
            let prev_mode = page.exec_mode.clone();
            egui::ComboBox::from_id_salt("settings_exec_mode")
                .selected_text(exec_mode_label(&page.exec_mode))
                .width(PRIMARY_CTRL_W)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut page.exec_mode, "EASY".to_string(), "自动追踪路径");
                    ui.selectable_value(&mut page.exec_mode, "NO_MODE".to_string(), "直连命令");
                });
            if page.exec_mode != prev_mode {
                page.dirty = true;
            }
            ui.end_row();

            form_label(ui, palette, "默认请求超时");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui
                    .add(
                        egui::DragValue::new(&mut page.timeout_ms)
                            .range(500..=300_000)
                            .speed(250),
                    )
                    .changed()
                {
                    page.dirty = true;
                }
                ui.label(
                    RichText::new("ms")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            });
            ui.end_row();

            form_label(ui, palette, "传输分块大小");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui
                    .add(
                        egui::DragValue::new(&mut page.chunk_kb)
                            .range(4..=4096)
                            .speed(8),
                    )
                    .changed()
                {
                    page.dirty = true;
                }
                ui.label(
                    RichText::new("KB")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            });
            ui.end_row();
        });

    ui.add_space(14.0);
    flat_section_header(ui, palette, "全局代理与请求头");
    ui.add_space(8.0);

    let headers_w = (section_w - LABEL_W - 24.0).clamp(PRIMARY_CTRL_W, 460.0);

    egui::Grid::new("settings_proxy_grid")
        .num_columns(2)
        .striped(false)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            form_label(ui, palette, "默认全局代理");
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let (mut scheme, mut addr) = split_proxy_url(&page.global_proxy);
                let prev_scheme = scheme;

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    egui::ComboBox::from_id_salt("settings_proxy_kind")
                        .selected_text(scheme.label())
                        .width(PROXY_SCHEME_W)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut scheme,
                                ProxyScheme::Direct,
                                ProxyScheme::Direct.label(),
                            );
                            ui.selectable_value(
                                &mut scheme,
                                ProxyScheme::Http,
                                ProxyScheme::Http.label(),
                            );
                            ui.selectable_value(
                                &mut scheme,
                                ProxyScheme::Socks5,
                                ProxyScheme::Socks5.label(),
                            );
                        });

                    if scheme != prev_scheme {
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

                    let mut display_addr = if scheme == ProxyScheme::Direct {
                        String::new()
                    } else {
                        addr.clone()
                    };
                    let addr_edit = ui
                        .add_enabled_ui(scheme != ProxyScheme::Direct, |ui| {
                            ui.add_sized(
                                [PROXY_ADDR_W, metrics::CONTROL_H],
                                egui::TextEdit::singleline(&mut display_addr)
                                    .vertical_align(Align::Center)
                                    .hint_text(if scheme == ProxyScheme::Direct {
                                        "未启用代理"
                                    } else {
                                        scheme.default_addr()
                                    }),
                            )
                        })
                        .inner;
                    if addr_edit.changed() && scheme != ProxyScheme::Direct {
                        page.dirty = true;
                        let trimmed = display_addr.trim();
                        page.global_proxy = format!("{}{trimmed}", scheme.prefix());
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(
                        RichText::new("快捷端口")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    for port in [7890_u16, 8080_u16, 1080_u16] {
                        let suffix = format!(":{port}");
                        let active =
                            scheme != ProxyScheme::Direct && addr.trim().ends_with(&suffix);
                        if ghost_button(ui, palette, &port.to_string(), active).clicked() {
                            page.global_proxy = apply_quick_proxy_port(&page.global_proxy, port);
                            page.dirty = true;
                        }
                    }
                });
            });
            ui.end_row();

            form_label(ui, palette, "全局请求头");
            if ui
                .add_sized(
                    [headers_w, 68.0],
                    egui::TextEdit::multiline(&mut page.global_headers)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("每行一条，例如 User-Agent: Mozilla/5.0"),
                )
                .changed()
            {
                page.dirty = true;
            }
            ui.end_row();
        });
}

fn render_security_category(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut SettingsPageState,
) {
    egui::Grid::new("settings_security_grid")
        .num_columns(2)
        .striped(false)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            form_label(ui, palette, "MCP 策略");
            if ui
                .checkbox(&mut page.mcp_read_only, "启用只读保护")
                .changed()
            {
                page.dirty = true;
            }
            ui.end_row();

            form_label(ui, palette, "MCP 访问令牌");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui
                    .add_sized(
                        [PRIMARY_CTRL_W, metrics::CONTROL_H],
                        egui::TextEdit::singleline(&mut page.mcp_api_token)
                            .vertical_align(Align::Center)
                            .password(!page.show_mcp_token)
                            .hint_text("可选：设置外部访问验证令牌"),
                    )
                    .changed()
                {
                    page.dirty = true;
                }
                if secondary_button(
                    ui,
                    palette,
                    if page.show_mcp_token {
                        "隐藏"
                    } else {
                        "显示"
                    },
                )
                .clicked()
                {
                    page.show_mcp_token = !page.show_mcp_token;
                }
                let has_token = !page.mcp_api_token.trim().is_empty();
                if ui
                    .add_enabled_ui(has_token, |ui| secondary_button(ui, palette, "复制"))
                    .inner
                    .clicked()
                {
                    copy_with_toast(state, page.mcp_api_token.trim().to_string());
                }
                if secondary_button(ui, palette, "随机生成").clicked() {
                    page.mcp_api_token = generate_random_mcp_token();
                    page.show_mcp_token = true;
                    page.dirty = true;
                    state.toast_info("已生成随机访问令牌，请点击保存生效");
                }
            });
            ui.end_row();
        });
}

fn render_storage_category(ui: &mut Ui, palette: &Palette, state: &mut DesktopAppState) {
    flat_section_header(ui, palette, "本地存储与状态");
    ui.add_space(6.0);

    let data_dir = state.backend.data_dir().display().to_string();
    let db_path = state.backend.db_path().display().to_string();
    let row_w = ui.available_width().max(280.0);
    let path_w = (row_w - LABEL_W - 76.0).max(120.0);
    let max_chars = ((path_w / 6.5) as usize).max(28);
    let data_dir_short = middle_truncate_path(&data_dir, max_chars);
    let db_path_short = middle_truncate_path(&db_path, max_chars);

    storage_kv_row(ui, palette, "数据目录", |ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(path_w, metrics::CONTROL_H),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(&data_dir_short)
                            .font(egui::FontId::monospace(metrics::FONT_SM))
                            .color(palette.text_primary),
                    )
                    .truncate(),
                )
                .on_hover_text(&data_dir);
            },
        );
        if secondary_button(ui, palette, "复制").clicked() {
            copy_with_toast(state, data_dir.clone());
        }
    });

    storage_kv_row(ui, palette, "数据库路径", |ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(path_w, metrics::CONTROL_H),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(&db_path_short)
                            .font(egui::FontId::monospace(metrics::FONT_SM))
                            .color(palette.text_primary),
                    )
                    .truncate(),
                )
                .on_hover_text(&db_path);
            },
        );
        if secondary_button(ui, palette, "复制").clicked() {
            copy_with_toast(state, db_path.clone());
        }
    });

    if let Some(ref h) = state.health {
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
        storage_kv_row(ui, palette, "服务健康", |ui| {
            status_badge(ui, palette, &h.status, status_tone);
            ui.label(
                RichText::new(format!("v{}", h.version))
                    .font(egui::FontId::monospace(metrics::FONT_SM))
                    .color(palette.text_muted),
            );
        });
        storage_kv_row(ui, palette, "数据库结构", |ui| {
            ui.label(
                RichText::new(schema_label)
                    .font(egui::FontId::monospace(metrics::FONT_SM))
                    .color(palette.text_primary),
            );
        });
        storage_kv_row(ui, palette, "目标数量", |ui| {
            ui.label(
                RichText::new(h.shells_count.to_string())
                    .font(egui::FontId::monospace(metrics::FONT_SM))
                    .color(palette.text_primary),
            );
        });
        storage_kv_row(ui, palette, "活跃会话", |ui| {
            ui.label(
                RichText::new(h.active_sessions.to_string())
                    .font(egui::FontId::monospace(metrics::FONT_SM))
                    .color(palette.text_primary),
            );
        });
        storage_kv_row(ui, palette, "活跃隧道", |ui| {
            ui.label(
                RichText::new(h.active_tunnels.to_string())
                    .font(egui::FontId::monospace(metrics::FONT_SM))
                    .color(palette.text_primary),
            );
        });
        storage_kv_row(ui, palette, "运行中任务", |ui| {
            ui.label(
                RichText::new(h.running_tasks.to_string())
                    .font(egui::FontId::monospace(metrics::FONT_SM))
                    .color(palette.text_primary),
            );
        });
    } else {
        storage_kv_row(ui, palette, "服务健康", |ui| {
            ui.label(
                RichText::new("尚未获取健康快照，可点击右上角「刷新状态」读取。")
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
        });
    }

    ui.add_space(16.0);
    flat_section_header(ui, palette, "配置迁移");
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        if secondary_button(ui, palette, "导出目标配置 JSON...").clicked() {
            state.emit_event(UiEvent::ExportShellsJson);
        }
        if secondary_button(ui, palette, "导入目标配置 JSON...").clicked() {
            state.emit_event(UiEvent::ImportShellsJson);
        }
    });
}

fn render_advanced_kv_category(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut SettingsPageState,
) {
    flat_section_header(ui, palette, "SQLite 键值配置");
    ui.add_space(6.0);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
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
            if ui.small_button(preset).clicked() {
                page.kv_key = preset.to_string();
                page.kv_editor_revealed = false;
                page.pending_kv_get = Some(state.backend.get_setting(preset));
            }
        }
    });

    let kv_w = (ui.available_width() - LABEL_W - 24.0).clamp(PRIMARY_CTRL_W, 400.0);
    let editor_is_sensitive = is_sensitive_kv_key(&page.kv_key);
    let mut trigger_write = false;

    ui.add_space(8.0);
    egui::Grid::new("settings_kv_grid")
        .num_columns(2)
        .striped(false)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            form_label(ui, palette, "配置键");
            let key_resp = ui.add_sized(
                [kv_w, metrics::CONTROL_H],
                egui::TextEdit::singleline(&mut page.kv_key)
                    .vertical_align(Align::Center)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("输入 SQLite settings key"),
            );
            if (key_resp.lost_focus() || key_resp.has_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                trigger_write = true;
            }
            ui.end_row();

            form_label(ui, palette, "配置值");
            ui.horizontal(|ui| {
                let val_w = if editor_is_sensitive {
                    (kv_w - 58.0).max(160.0)
                } else {
                    kv_w
                };
                let val_resp = ui.add_sized(
                    [val_w, metrics::CONTROL_H],
                    egui::TextEdit::singleline(&mut page.kv_value)
                        .vertical_align(Align::Center)
                        .font(egui::TextStyle::Monospace)
                        .password(editor_is_sensitive && !page.kv_editor_revealed)
                        .hint_text("按 Enter 写入配置"),
                );
                if (val_resp.lost_focus() || val_resp.has_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    trigger_write = true;
                }
                if editor_is_sensitive
                    && secondary_button(
                        ui,
                        palette,
                        if page.kv_editor_revealed {
                            "隐藏"
                        } else {
                            "显示"
                        },
                    )
                    .clicked()
                {
                    page.kv_editor_revealed = !page.kv_editor_revealed;
                }
            });
            ui.end_row();

            form_label(ui, palette, "操作");
            ui.horizontal(|ui| {
                let has_key = !page.kv_key.trim().is_empty();
                if ui
                    .add_enabled_ui(has_key, |ui| secondary_button(ui, palette, "读取"))
                    .inner
                    .clicked()
                {
                    page.pending_kv_get = Some(state.backend.get_setting(page.kv_key.trim()));
                }
                if ui
                    .add_enabled_ui(has_key, |ui| primary_button(ui, palette, "写入"))
                    .inner
                    .on_hover_text("新增或更新键值配置 (Enter)")
                    .clicked()
                {
                    trigger_write = true;
                }
            });
            ui.end_row();
        });

    if trigger_write && page.pending_kv_set.is_none() && !page.kv_key.trim().is_empty() {
        page.pending_kv_set = Some(
            state
                .backend
                .set_setting(page.kv_key.trim(), page.kv_value.clone()),
        );
    }

    ui.add_space(10.0);

    let q = page.kv_filter.trim().to_ascii_lowercase();
    let entries: Vec<(String, String)> = page
        .kv_snapshot
        .iter()
        .filter(|(k, v)| {
            let searchable_val = !is_sensitive_kv_key(k) || page.revealed_kv_keys.contains(*k);
            q.is_empty()
                || k.to_ascii_lowercase().contains(&q)
                || (searchable_val && v.to_ascii_lowercase().contains(&q))
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    ui.horizontal(|ui| {
        search_input_with_clear(ui, &mut page.kv_filter, PRIMARY_CTRL_W, "过滤配置键或值...");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("共 {} 项", entries.len()))
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
        });
    });

    ui.add_space(6.0);

    let table_avail_h = ui.available_height().max(150.0);
    let scroll_max = (table_avail_h - metrics::TABLE_HEADER_H - 10.0).max(110.0);
    let prev_hover = get_table_hovered_row(ui, "settings_kv_table");
    let mut next_hover: Option<usize> = None;

    bordered_table_frame(palette).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height((table_avail_h - 4.0).max(140.0));
        ui.spacing_mut().item_spacing.x = 0.0;

        TableBuilder::new(ui)
            .id_salt("settings_kv_table")
            .striped(false)
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .max_scroll_height(scroll_max)
            .column(Column::initial(200.0).at_least(130.0))
            .column(Column::remainder().at_least(140.0))
            .column(Column::exact(108.0))
            .header(metrics::TABLE_HEADER_H, |mut header| {
                for heading in ["配置键", "当前值", "操作"] {
                    header.col(|ui| {
                        paint_table_header_bg(ui, palette);
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(heading)
                                .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.text_primary),
                        );
                    });
                }
            })
            .body(|body| {
                body.rows(metrics::TABLE_ROW_H, entries.len(), |mut row| {
                    let row_idx = row.index();
                    let (k, v) = &entries[row_idx];
                    let is_sel = page.kv_key == *k;
                    let is_hov = prev_hover == Some(row_idx);
                    let sensitive = is_sensitive_kv_key(k);
                    let revealed = page.revealed_kv_keys.contains(k);
                    let mut clicked_row = false;

                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, true, false);
                        let resp =
                            ui.interact(ui.max_rect(), ui.id().with(("kv_c0", k)), Sense::click());
                        ui.add_space(6.0);
                        truncated_text(ui, palette, k, true, is_sel);
                        if resp.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if resp.clicked() {
                            clicked_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let resp =
                            ui.interact(ui.max_rect(), ui.id().with(("kv_c1", k)), Sense::click());
                        ui.add_space(6.0);
                        let display_val = if sensitive && !revealed {
                            mask_sensitive_value(v)
                        } else {
                            v.as_str()
                        };
                        let lbl = truncated_text(ui, palette, display_val, true, is_sel);
                        if sensitive && !revealed {
                            lbl.on_hover_text("敏感值已脱敏，点击右侧「显示」查看");
                        } else {
                            lbl.on_hover_text(v);
                        }
                        if resp.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if resp.clicked() {
                            clicked_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, true);
                        if ui.rect_contains_pointer(ui.max_rect()) {
                            next_hover = Some(row_idx);
                        }
                        ui.add_space(6.0);
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if sensitive {
                            let toggle_lbl = if revealed { "隐藏" } else { "显示" };
                            if ui.small_button(toggle_lbl).clicked() {
                                if revealed {
                                    page.revealed_kv_keys.remove(k);
                                } else {
                                    page.revealed_kv_keys.insert(k.clone());
                                }
                            }
                        }
                        if ui.small_button("复制").clicked() {
                            copy_with_toast(state, v.clone());
                        }
                    });

                    if clicked_row {
                        page.kv_key = k.clone();
                        page.kv_value = v.clone();
                        page.kv_editor_revealed = revealed;
                    }
                });
            });
    });
    set_table_hovered_row(ui, "settings_kv_table", next_hover);

    if entries.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("暂无匹配的键值配置，可点击上方预设键名读取。")
                .size(metrics::FONT_SM)
                .color(palette.text_muted),
        );
    }
}

fn storage_kv_row(ui: &mut Ui, palette: &Palette, label: &str, add_value: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .inner_margin(Margin::symmetric(0, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                form_label(ui, palette, label);
                add_value(ui);
            });
        });
    hline(ui, palette);
}

fn form_label(ui: &mut Ui, palette: &Palette, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(LABEL_W, metrics::CONTROL_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(
                RichText::new(text)
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
        },
    );
}

fn theme_segment_button(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    active: bool,
) -> egui::Response {
    let measure_font = theme::semibold_font_for(ui, metrics::FONT_SM);
    let text_w = ui
        .fonts(|f| f.layout_no_wrap(label.to_string(), measure_font, palette.text_primary))
        .size()
        .x;
    let size = egui::vec2(text_w + 20.0, (metrics::CONTROL_H - 4.0).max(20.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let fill = if active {
            palette.bg_selected
        } else if resp.hovered() {
            palette.bg_hover
        } else {
            egui::Color32::TRANSPARENT
        };
        if fill != egui::Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(metrics::RADIUS_INSET), fill);
        }

        let font = if active {
            theme::semibold_font_for(ui, metrics::FONT_SM)
        } else {
            egui::FontId::proportional(metrics::FONT_SM)
        };
        let text_color = if active {
            palette.accent_text
        } else if resp.hovered() {
            palette.text_primary
        } else {
            palette.text_muted
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            font,
            text_color,
        );
    }

    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::BackendHandle;

    #[test]
    fn proxy_scheme_parsing_is_case_insensitive_and_supports_quick_ports() {
        assert_eq!(split_proxy_url(""), (ProxyScheme::Direct, String::new()));
        assert_eq!(
            split_proxy_url("HTTP://127.0.0.1:8080"),
            (ProxyScheme::Http, "127.0.0.1:8080".to_string())
        );
        assert_eq!(
            split_proxy_url("SOCKS5://127.0.0.1:1080"),
            (ProxyScheme::Socks5, "127.0.0.1:1080".to_string())
        );
        assert_eq!(
            apply_quick_proxy_port("", 7890),
            "http://127.0.0.1:7890".to_string()
        );
        assert_eq!(
            apply_quick_proxy_port("", 1080),
            "socks5://127.0.0.1:1080".to_string()
        );
        assert_eq!(
            apply_quick_proxy_port("SOCKS5://10.0.0.2:9999", 8080),
            "socks5://10.0.0.2:8080".to_string()
        );
        assert_eq!(normalize_proxy_for_save("http://"), "");
        assert_eq!(
            normalize_proxy_for_save("HTTP://127.0.0.1:7890"),
            "http://127.0.0.1:7890"
        );
    }

    #[test]
    fn sensitive_kv_detection_and_defaults_reset_work() {
        assert!(is_sensitive_kv_key("mcp.api_token"));
        assert!(is_sensitive_kv_key("auth.SECRET"));
        assert!(is_sensitive_kv_key("db_password"));
        assert!(is_sensitive_kv_key("api_key"));
        assert!(!is_sensitive_kv_key("ui.theme"));
        assert!(!is_sensitive_kv_key("ui.default_timeout_ms"));

        let mut page = SettingsPageState {
            timeout_ms: 99_000,
            global_proxy: "http://127.0.0.1:7890".to_string(),
            mcp_read_only: false,
            mcp_api_token: "secret".to_string(),
            ..Default::default()
        };
        page.reset_form_defaults();
        assert_eq!(page.timeout_ms, 15_000);
        assert_eq!(page.page_size, 100);
        assert_eq!(page.chunk_kb, 64);
        assert!(page.global_proxy.is_empty());
        assert!(page.mcp_read_only);
        assert!(page.mcp_api_token.is_empty());
        assert!(page.dirty);
    }

    #[test]
    fn headless_settings_renders_narrow_top_tabs_and_wide_sidebar_dark_and_light() {
        assert!(!use_sidebar_layout(760.0));
        assert!(use_sidebar_layout(1024.0));

        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut state = DesktopAppState::new(backend);
        state.health = Some(state.backend.health().wait_blocking().expect("health"));

        {
            let page = state
                .pages_store
                .get_or_default::<SettingsPageState>(STATE_KEY);
            page.initialized = true;
            page.ensure_defaults();
            page.mcp_api_token = "ws_test_token_12345".to_string();
            page.kv_snapshot
                .insert("ui.theme".to_string(), "dark".to_string());
            page.kv_snapshot
                .insert(KEY_MCP_TOKEN.to_string(), "ws_test_token_12345".to_string());
            page.kv_snapshot
                .insert(KEY_TIMEOUT_MS.to_string(), "15000".to_string());
        }

        let ctx = egui::Context::default();
        let viewports = [egui::vec2(760.0, 640.0), egui::vec2(1024.0, 720.0)];

        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            state.theme = theme;
            crate::ui::theme::apply_theme(&ctx, theme);
            for size in viewports {
                let raw_input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                for &cat in SettingsCategory::ALL {
                    state
                        .pages_store
                        .get_or_default::<SettingsPageState>(STATE_KEY)
                        .category = cat;
                    for _ in 0..2 {
                        let _ = ctx.run(raw_input.clone(), |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                render(ui, &mut state);
                            });
                        });
                    }
                }
            }
        }
    }
}
