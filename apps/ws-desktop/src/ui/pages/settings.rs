//! Application settings page (top horizontal category tabs + full-width grid form & SQLite KV editor).

use std::collections::BTreeMap;

use egui::{Align, CornerRadius, Layout, RichText, Sense, Stroke, Ui};
use egui_extras::{Column, TableBuilder};

use crate::backend::PendingResult;
use crate::ui::components::{
    error_banner, paint_table_header_bg, primary_button, secondary_button, status_badge,
    underline_tab, BadgeTone,
};
use crate::ui::pages::{
    bordered_table_frame, compact_toolbar, copy_with_toast, get_table_hovered_row, hline,
    middle_truncate_path, paint_table_cell_bg, responsive_bar, save_page_state,
    search_input_with_clear, set_table_hovered_row, take_page_state, thin_panel, truncated_text,
};
use crate::ui::state::{DesktopAppState, UiEvent};
use crate::ui::theme::{Palette, ThemeMode};

const STATE_KEY: &str = "page:settings";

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
    General,
    Storage,
    AdvancedKv,
}

impl SettingsCategory {
    fn label(self) -> &'static str {
        match self {
            SettingsCategory::General => "常规与连接",
            SettingsCategory::Storage => "存储与导入导出",
            SettingsCategory::AdvancedKv => "高级键值配置",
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
    kv_filter: String,
    kv_snapshot: BTreeMap<String, String>,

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
        load_initial_settings(state, &mut page);
    }

    poll_pending(state, &mut page);

    // Ctrl+S quick save
    if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S))
        && page.pending_save_batch.is_empty()
    {
        save_basic_settings(state, &mut page);
    }

    let palette = state.palette();
    let is_dirty = page.dirty;
    let active_cat = page.category;
    let cat_label = active_cat.label();

    compact_toolbar(ui, &palette, |ui| {
        responsive_bar(
            ui,
            580.0,
            |ui| {
                ui.label(
                    RichText::new("系统设置")
                        .size(14.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.label(
                    RichText::new(format!("· {cat_label}"))
                        .size(12.5)
                        .color(palette.text_muted),
                );
                if is_dirty {
                    status_badge(ui, &palette, "未保存", BadgeTone::Warning);
                }
            },
            |ui| {
                let show_basic_save = active_cat == SettingsCategory::General || is_dirty;
                if show_basic_save {
                    let can_save = page.pending_save_batch.is_empty();
                    if ui
                        .add_enabled_ui(can_save, |ui| primary_button(ui, &palette, "保存基础设置"))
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

    ui.add_space(6.0);

    if let Some(err) = page.error_message.clone() {
        if error_banner(ui, &palette, &err) {
            page.error_message = None;
        }
        ui.add_space(6.0);
    }

    let avail_h = ui.available_height().max(320.0);

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for cat in [
                SettingsCategory::General,
                SettingsCategory::Storage,
                SettingsCategory::AdvancedKv,
            ] {
                let selected = page.category == cat;
                if underline_tab(ui, &palette, cat.label(), selected).clicked() {
                    page.category = cat;
                }
            }
        },
    );
    hline(ui, &palette);
    ui.add_space(6.0);
    render_category_body(ui, &palette, state, &mut page, (avail_h - 38.0).max(260.0));

    save_page_state(state, STATE_KEY, page);
}

fn symmetric_choice_button(ui: &mut Ui, palette: &Palette, label: &str, selected: bool) -> bool {
    let fill = if selected {
        palette.bg_selected
    } else {
        palette.bg_elevated
    };
    let stroke = if selected {
        Stroke::new(1.0_f32, palette.accent)
    } else {
        Stroke::new(1.0_f32, palette.border)
    };
    let txt_color = if selected {
        palette.text_primary
    } else {
        palette.text_muted
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(12.5).strong().color(txt_color))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(3))
            .min_size(egui::vec2(86.0, 25.0)),
    )
    .clicked()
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
        state
            .backend
            .set_setting(KEY_GLOBAL_PROXY, page.global_proxy.trim().to_string()),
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
    thin_panel(ui, palette, |ui| {
        ui.set_min_height((avail_h - 18.0).max(200.0));
        egui::ScrollArea::vertical()
            .id_salt("settings_detail_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| match page.category {
                SettingsCategory::General => {
                    ui.label(
                        RichText::new("界面与运行偏好")
                            .size(13.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.separator();
                    egui::Grid::new("settings_appearance_grid")
                        .num_columns(2)
                        .striped(false)
                        .spacing([14.0, 8.0])
                        .show(ui, |ui| {
                            form_label(ui, palette, "界面主题");
                            ui.horizontal(|ui| {
                                if symmetric_choice_button(
                                    ui,
                                    palette,
                                    "暗色主题",
                                    state.theme == ThemeMode::Dark,
                                ) {
                                    state.emit_event(UiEvent::SetTheme(ThemeMode::Dark));
                                }
                                if symmetric_choice_button(
                                    ui,
                                    palette,
                                    "亮色主题",
                                    state.theme == ThemeMode::Light,
                                ) {
                                    state.emit_event(UiEvent::SetTheme(ThemeMode::Light));
                                }
                            });
                            ui.end_row();

                            form_label(ui, palette, "默认字符编码");
                            let prev_enc = page.default_encoding.clone();
                            egui::ComboBox::from_id_salt("settings_default_encoding")
                                .selected_text(&page.default_encoding)
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    for enc in ["UTF-8", "GBK", "GB2312", "ISO-8859-1"] {
                                        ui.selectable_value(
                                            &mut page.default_encoding,
                                            enc.to_string(),
                                            enc,
                                        );
                                    }
                                });
                            if page.default_encoding != prev_enc {
                                page.dirty = true;
                            }
                            ui.end_row();

                            form_label(ui, palette, "日志保留上限");
                            ui.horizontal(|ui| {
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
                                ui.label(RichText::new("条").size(12.0).color(palette.text_muted));
                            });
                            ui.end_row();
                        });

                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("连接与传输默认参数")
                            .size(13.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.separator();
                    egui::Grid::new("settings_network_grid")
                        .num_columns(2)
                        .striped(false)
                        .spacing([14.0, 8.0])
                        .show(ui, |ui| {
                            form_label(ui, palette, "命令执行模式");
                            let prev_mode = page.exec_mode.clone();
                            egui::ComboBox::from_id_salt("settings_exec_mode")
                                .selected_text(exec_mode_label(&page.exec_mode))
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut page.exec_mode,
                                        "EASY".to_string(),
                                        "自动追踪路径",
                                    );
                                    ui.selectable_value(
                                        &mut page.exec_mode,
                                        "NO_MODE".to_string(),
                                        "直连命令",
                                    );
                                });
                            if page.exec_mode != prev_mode {
                                page.dirty = true;
                            }
                            ui.end_row();

                            form_label(ui, palette, "默认请求超时");
                            ui.horizontal(|ui| {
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
                                ui.label(RichText::new("ms").size(12.0).color(palette.text_muted));
                            });
                            ui.end_row();

                            form_label(ui, palette, "传输分块大小");
                            ui.horizontal(|ui| {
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
                                ui.label(RichText::new("KB").size(12.0).color(palette.text_muted));
                            });
                            ui.end_row();

                            form_label(ui, palette, "默认分页大小");
                            ui.horizontal(|ui| {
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
                                        .size(12.0)
                                        .color(palette.text_muted),
                                );
                            });
                            ui.end_row();

                            form_label(ui, palette, "默认全局代理");
                            ui.horizontal(|ui| {
                                let lower = page.global_proxy.trim().to_ascii_lowercase();
                                let mut kind = if lower.starts_with("socks5://") {
                                    "SOCKS5"
                                } else if !lower.is_empty() {
                                    "HTTP"
                                } else {
                                    "直连"
                                };
                                let prev_kind = kind;
                                let combo_w = if kind == "直连" { 220.0 } else { 86.0 };
                                egui::ComboBox::from_id_salt("settings_proxy_kind")
                                    .selected_text(kind)
                                    .width(combo_w)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut kind, "直连", "直连");
                                        ui.selectable_value(&mut kind, "HTTP", "HTTP");
                                        ui.selectable_value(&mut kind, "SOCKS5", "SOCKS5");
                                    });
                                let mut addr = page
                                    .global_proxy
                                    .trim()
                                    .strip_prefix("http://")
                                    .or_else(|| page.global_proxy.trim().strip_prefix("socks5://"))
                                    .unwrap_or(page.global_proxy.trim())
                                    .to_string();
                                if kind != prev_kind {
                                    page.dirty = true;
                                    match kind {
                                        "直连" => page.global_proxy.clear(),
                                        "HTTP" => {
                                            let host = if addr.is_empty() {
                                                "127.0.0.1:8080"
                                            } else {
                                                addr.as_str()
                                            };
                                            page.global_proxy = format!("http://{host}");
                                        }
                                        "SOCKS5" => {
                                            let host = if addr.is_empty() {
                                                "127.0.0.1:1080"
                                            } else {
                                                addr.as_str()
                                            };
                                            page.global_proxy = format!("socks5://{host}");
                                        }
                                        _ => {}
                                    }
                                } else if kind != "直连" {
                                    let edited = ui
                                        .add_sized(
                                            [128.0, 24.0],
                                            egui::TextEdit::singleline(&mut addr)
                                                .hint_text("127.0.0.1:8080"),
                                        )
                                        .changed();
                                    if edited {
                                        page.dirty = true;
                                        let prefix = if kind == "SOCKS5" {
                                            "socks5://"
                                        } else {
                                            "http://"
                                        };
                                        page.global_proxy = if addr.trim().is_empty() {
                                            String::new()
                                        } else {
                                            format!("{prefix}{}", addr.trim())
                                        };
                                    }
                                }
                            });
                            ui.end_row();

                            form_label(ui, palette, "全局请求头");
                            let headers_w = (ui.available_width() - 134.0).clamp(200.0, 420.0);
                            if ui
                                .add_sized(
                                    [headers_w, 62.0],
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

                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("服务访问控制")
                            .size(13.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.separator();
                    egui::Grid::new("settings_mcp_grid")
                        .num_columns(2)
                        .striped(false)
                        .spacing([14.0, 8.0])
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
                            ui.horizontal(|ui| {
                                if ui
                                    .add_sized(
                                        [240.0, 24.0],
                                        egui::TextEdit::singleline(&mut page.mcp_api_token)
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
                            });
                            ui.end_row();
                        });
                }
                SettingsCategory::Storage => {
                    ui.label(
                        RichText::new("本地存储与配置导入导出")
                            .size(13.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.separator();

                    let data_dir = state.backend.data_dir().display().to_string();
                    let db_path = state.backend.db_path().display().to_string();
                    let content_w = ui.available_width().max(320.0);
                    let path_w = (content_w - 104.0 - 72.0 - 34.0).max(150.0);
                    let max_chars = ((path_w / 5.8) as usize).max(36);
                    let data_dir_short = middle_truncate_path(&data_dir, max_chars);
                    let db_path_short = middle_truncate_path(&db_path, max_chars);

                    egui::Grid::new("settings_storage_grid")
                        .num_columns(3)
                        .striped(false)
                        .spacing([10.0, 8.0])
                        .show(ui, |ui| {
                            form_label(ui, palette, "数据目录");
                            ui.allocate_ui_with_layout(
                                egui::vec2(path_w, 24.0),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&data_dir_short)
                                                .monospace()
                                                .size(12.0)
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
                            ui.end_row();

                            form_label(ui, palette, "数据库路径");
                            ui.allocate_ui_with_layout(
                                egui::vec2(path_w, 24.0),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&db_path_short)
                                                .monospace()
                                                .size(12.0)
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
                            ui.end_row();

                            if let Some(ref h) = state.health {
                                let status_summary = format!(
                                    "v{} · 结构 v{} · 目标数 {} · 活跃会话 {} · 隧道 {}",
                                    h.version,
                                    h.schema.version,
                                    h.shells_count,
                                    h.active_sessions,
                                    h.active_tunnels
                                );
                                form_label(ui, palette, "数据库状态");
                                ui.allocate_ui_with_layout(
                                    egui::vec2(path_w, 24.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&status_summary)
                                                    .size(12.0)
                                                    .color(palette.text_primary),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&status_summary);
                                    },
                                );
                                ui.label("");
                                ui.end_row();
                            }
                        });

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if secondary_button(ui, palette, "导出目标配置 JSON...").clicked() {
                            state.emit_event(UiEvent::ExportShellsJson);
                        }
                        if secondary_button(ui, palette, "导入目标配置 JSON...").clicked() {
                            state.emit_event(UiEvent::ImportShellsJson);
                        }
                    });
                }
                SettingsCategory::AdvancedKv => {
                    ui.label(
                        RichText::new("SQLite 键值配置")
                            .size(13.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.separator();

                    ui.horizontal_wrapped(|ui| {
                        for preset in [
                            "ui.theme",
                            KEY_TIMEOUT_MS,
                            KEY_PAGE_SIZE,
                            KEY_EXEC_MODE,
                            KEY_DEFAULT_ENCODING,
                            KEY_CHUNK_KB,
                            KEY_GLOBAL_PROXY,
                            KEY_MCP_READ_ONLY,
                            KEY_GLOBAL_HEADERS,
                        ] {
                            if ui.small_button(preset).clicked() {
                                page.kv_key = preset.to_string();
                                page.pending_kv_get = Some(state.backend.get_setting(preset));
                            }
                        }
                    });

                    let kv_w = (ui.available_width() - 134.0).clamp(190.0, 360.0);
                    ui.add_space(8.0);
                    egui::Grid::new("settings_kv_grid")
                        .num_columns(2)
                        .striped(false)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            form_label(ui, palette, "配置键");
                            ui.add_sized(
                                [kv_w, 24.0],
                                egui::TextEdit::singleline(&mut page.kv_key),
                            );
                            ui.end_row();

                            form_label(ui, palette, "配置值");
                            ui.add_sized(
                                [kv_w, 24.0],
                                egui::TextEdit::singleline(&mut page.kv_value),
                            );
                            ui.end_row();

                            form_label(ui, palette, "操作");
                            ui.horizontal(|ui| {
                                if secondary_button(ui, palette, "读取").clicked()
                                    && !page.kv_key.trim().is_empty()
                                {
                                    page.pending_kv_get =
                                        Some(state.backend.get_setting(page.kv_key.trim()));
                                }
                                if ui
                                    .add_enabled_ui(!page.kv_key.trim().is_empty(), |ui| {
                                        primary_button(ui, palette, "写入")
                                    })
                                    .inner
                                    .clicked()
                                {
                                    page.pending_kv_set = Some(
                                        state
                                            .backend
                                            .set_setting(page.kv_key.trim(), page.kv_value.clone()),
                                    );
                                }
                            });
                            ui.end_row();
                        });

                    ui.add_space(10.0);
                    search_input_with_clear(ui, &mut page.kv_filter, 240.0, "过滤配置键或值...");
                    ui.add_space(6.0);
                    let q = page.kv_filter.trim().to_ascii_lowercase();
                    let entries: Vec<_> = page
                        .kv_snapshot
                        .iter()
                        .filter(|(k, v)| {
                            q.is_empty()
                                || k.to_ascii_lowercase().contains(&q)
                                || v.to_ascii_lowercase().contains(&q)
                        })
                        .collect();
                    let prev_hover = get_table_hovered_row(ui, "settings_kv_table");
                    let mut next_hover: Option<usize> = None;
                    bordered_table_frame(palette).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        TableBuilder::new(ui)
                            .id_salt("settings_kv_table")
                            .striped(false)
                            .resizable(true)
                            .max_scroll_height(220.0)
                            .column(Column::initial(210.0).at_least(140.0))
                            .column(Column::remainder().at_least(180.0))
                            .header(30.0, |mut header| {
                                header.col(|ui| {
                                    paint_table_header_bg(ui, palette);
                                    ui.add_space(4.0);
                                    ui.strong("配置键");
                                });
                                header.col(|ui| {
                                    paint_table_header_bg(ui, palette);
                                    ui.add_space(4.0);
                                    ui.strong("当前值");
                                });
                            })
                            .body(|body| {
                                body.rows(28.0, entries.len(), |mut row| {
                                    let row_idx = row.index();
                                    let (k, v) = entries[row_idx];
                                    let is_sel = page.kv_key == *k;
                                    let is_hov = prev_hover == Some(row_idx);
                                    let mut clicked_row = false;
                                    row.col(|ui| {
                                        paint_table_cell_bg(
                                            ui, palette, row_idx, is_sel, is_hov, true, false,
                                        );
                                        let resp = ui.interact(
                                            ui.max_rect(),
                                            ui.id().with(("kv_c0", k)),
                                            Sense::click(),
                                        );
                                        ui.add_space(4.0);
                                        truncated_text(ui, palette, k, true, is_sel);
                                        if resp.hovered() {
                                            next_hover = Some(row_idx);
                                        }
                                        if resp.clicked() {
                                            clicked_row = true;
                                        }
                                    });
                                    row.col(|ui| {
                                        paint_table_cell_bg(
                                            ui, palette, row_idx, is_sel, is_hov, false, true,
                                        );
                                        let resp = ui.interact(
                                            ui.max_rect(),
                                            ui.id().with(("kv_c1", k)),
                                            Sense::click(),
                                        );
                                        truncated_text(ui, palette, v, true, is_sel)
                                            .on_hover_text(v);
                                        if resp.hovered() {
                                            next_hover = Some(row_idx);
                                        }
                                        if resp.clicked() {
                                            clicked_row = true;
                                        }
                                    });
                                    if clicked_row {
                                        page.kv_key = k.clone();
                                        page.kv_value = v.clone();
                                    }
                                });
                            });
                    });
                    set_table_hovered_row(ui, "settings_kv_table", next_hover);
                    if entries.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("暂无匹配的键值配置，可点击上方预设键名读取。")
                                .size(12.0)
                                .color(palette.text_muted),
                        );
                    }
                }
            });
    });
}

fn form_label(ui: &mut Ui, palette: &Palette, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(104.0, 24.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(RichText::new(text).size(12.5).color(palette.text_muted));
        },
    );
}
