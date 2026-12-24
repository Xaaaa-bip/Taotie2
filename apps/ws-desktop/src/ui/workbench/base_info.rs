//! BaseInfoTab: Full-width dense property inspector that merges channel info,
//! host info, system properties and environment variables into one key-value grid,
//! with automatic fetching on open/refresh.
//! ZERO KPI banner, ZERO right-hand shortcut card — 100% edge-to-edge structured key-value grid.

use std::time::Instant;

use egui::{Color32, CornerRadius, CursorIcon, Frame, Margin, RichText, Stroke, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use serde_json::{json, Value};

use crate::backend::{BasicInfo, PendingResult};
use crate::ui::components::{
    copy_to_clipboard, error_banner, hline, primary_button, secondary_button,
    set_table_hovered_row, table_hovered_row, vline,
};
use crate::ui::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::theme::{metrics, semibold_font_for, Palette};
use crate::ui::workbench::common::{
    build_module_params, format_encoding_label, format_proxy_label, parse_kv_entries, pretty_json,
    take_tab_refresh, wb_empty_table_hint, wb_header_cell, wb_table_cell_bg_hover,
    workbench_table_frame, workbench_toolbar,
};

const INSPECTOR_H: f32 = 68.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BaseInfoCategory {
    #[default]
    All,
    Channel,
    Host,
    Props,
    Env,
}

impl BaseInfoCategory {
    const ALL: [Self; 5] = [Self::All, Self::Channel, Self::Host, Self::Props, Self::Env];

    fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Channel => "通道",
            Self::Host => "主机",
            Self::Props => "属性",
            Self::Env => "环境",
        }
    }

    fn matches_group(self, group: &str) -> bool {
        match self {
            Self::All => true,
            Self::Channel => group == "通道",
            Self::Host => group == "主机",
            Self::Props => group == "系统属性",
            Self::Env => group == "环境变量",
        }
    }
}

#[derive(Default)]
struct BaseInfoState {
    initialized: bool,
    filter_text: String,
    category: BaseInfoCategory,
    selected_row_key: Option<String>,
    info: Option<BasicInfo>,
    props_raw: String,
    env_raw: String,
    error: Option<String>,
    pending_info: Option<PendingResult<BasicInfo>>,
    info_started_at: Option<Instant>,
    pending_props: Option<PendingResult<Value>>,
    pending_env: Option<PendingResult<Value>>,
    auto_fetch_armed: bool,
}

fn row_matches_filter(
    group: &str,
    key: &str,
    val: &str,
    category: BaseInfoCategory,
    filter_q_lower: &str,
) -> bool {
    if !category.matches_group(group) {
        return false;
    }
    if filter_q_lower.is_empty() {
        return true;
    }
    group.to_ascii_lowercase().contains(filter_q_lower)
        || key.to_ascii_lowercase().contains(filter_q_lower)
        || val.to_ascii_lowercase().contains(filter_q_lower)
}

fn matches_row_selection_id(sel: &str, group: &str, key: &str) -> bool {
    sel.strip_prefix(group)
        .and_then(|rest| rest.strip_prefix(':'))
        .is_some_and(|rest| rest == key)
}

fn is_valid_dir_value(val: &str) -> bool {
    let v = val.trim();
    !v.is_empty() && v != "-"
}

/// Extract `webRoot` (preferred) or `currentDir` / working directory from merged property rows.
fn extract_webroot_or_cwd(rows: &[(String, String, String)]) -> Option<String> {
    const WEBROOT_KEYS: &[&str] = &[
        "webroot",
        "web_root",
        "web.root",
        "document_root",
        "documentroot",
        "contextrealpath",
        "servletcontextrealpath",
        "approot",
        "siteroot",
    ];
    const CWD_KEYS: &[&str] = &[
        "currentdir",
        "current_dir",
        "current.dir",
        "user.dir",
        "cwd",
        "pwd",
    ];

    for target in WEBROOT_KEYS {
        if let Some((_, _, v)) = rows
            .iter()
            .find(|(_, k, v)| k.trim().eq_ignore_ascii_case(target) && is_valid_dir_value(v))
        {
            return Some(v.trim().to_string());
        }
    }
    for target in CWD_KEYS {
        if let Some((_, _, v)) = rows
            .iter()
            .find(|(_, k, v)| k.trim().eq_ignore_ascii_case(target) && is_valid_dir_value(v))
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

fn format_user_at_host(user: &str, host: &str) -> Option<String> {
    let u = user.trim();
    let h = host.trim();
    let u_ok = !u.is_empty() && u != "-";
    let h_ok = !h.is_empty() && h != "-";
    match (u_ok, h_ok) {
        (true, true) => Some(format!("{u}@{h}")),
        (true, false) => Some(u.to_string()),
        (false, true) => Some(h.to_string()),
        (false, false) => None,
    }
}

fn format_host_context_parts(os: &str, arch: &str, user: &str, host: &str) -> Vec<String> {
    let mut parts = Vec::with_capacity(3);
    let os_t = os.trim();
    if !os_t.is_empty() && os_t != "-" {
        parts.push(os_t.to_string());
    }
    let arch_t = arch.trim();
    if !arch_t.is_empty() && arch_t != "-" {
        parts.push(arch_t.to_string());
    }
    if let Some(uh) = format_user_at_host(user, host) {
        parts.push(uh);
    }
    parts
}

fn looks_like_dir_path(val: &str) -> bool {
    let v = val.trim();
    if v.is_empty() || v == "-" || v.contains('\n') || v.contains('\r') || v.contains(';') {
        return false;
    }
    if v.contains("://") {
        return false;
    }
    let is_unix = v.starts_with('/') && !v.contains(':');
    let bytes = v.as_bytes();
    let is_win = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
        && !v[2..].contains(':');
    if !is_unix && !is_win {
        return false;
    }
    let last_seg = v
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("");
    if let Some((_, ext)) = last_seg.rsplit_once('.') {
        let ext_l = ext.to_ascii_lowercase();
        if matches!(
            ext_l.as_str(),
            "jar"
                | "war"
                | "ear"
                | "zip"
                | "tar"
                | "gz"
                | "exe"
                | "dll"
                | "so"
                | "dylib"
                | "sh"
                | "bat"
                | "cmd"
                | "ps1"
                | "php"
                | "jsp"
                | "jspx"
                | "asp"
                | "aspx"
                | "py"
                | "rb"
                | "js"
                | "conf"
                | "cfg"
                | "ini"
                | "xml"
                | "json"
                | "yml"
                | "yaml"
                | "properties"
                | "log"
                | "txt"
                | "pem"
                | "key"
                | "crt"
                | "jks"
                | "class"
                | "bin"
        ) {
            return false;
        }
    }
    true
}

fn build_structured_json(rows: &[(String, String, String)]) -> String {
    let mut channel = serde_json::Map::new();
    let mut host = serde_json::Map::new();
    let mut properties = serde_json::Map::new();
    let mut env = serde_json::Map::new();
    for (group, key, val) in rows {
        let target = match group.as_str() {
            "通道" => &mut channel,
            "主机" => &mut host,
            "系统属性" => &mut properties,
            "环境变量" => &mut env,
            _ => &mut properties,
        };
        target.insert(key.clone(), Value::String(val.clone()));
    }
    let obj = json!({
        "channel": channel,
        "host": host,
        "properties": properties,
        "env": env,
    });
    pretty_json(&obj)
}

fn category_pill_button(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    active: bool,
) -> egui::Response {
    let fg = if active {
        palette.accent_text
    } else {
        palette.text_muted
    };
    let text = if active {
        RichText::new(label)
            .font(semibold_font_for(ui, metrics::FONT_SM))
            .color(fg)
    } else {
        RichText::new(label).size(metrics::FONT_SM).color(fg)
    };
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = Vec2::new(6.0, 2.0);
        let w = &mut ui.visuals_mut().widgets;
        if active {
            w.inactive.weak_bg_fill = palette.bg_selected;
            w.inactive.bg_fill = palette.bg_selected;
            w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
        } else {
            w.inactive.weak_bg_fill = Color32::TRANSPARENT;
            w.inactive.bg_fill = Color32::TRANSPARENT;
            w.inactive.bg_stroke = Stroke::NONE;
        }
        w.hovered.weak_bg_fill = palette.bg_hover;
        w.hovered.bg_fill = palette.bg_hover;
        w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
        w.hovered.fg_stroke = Stroke::new(metrics::STROKE_UI, palette.text_primary);
        w.active.weak_bg_fill = palette.bg_selected;
        w.active.bg_fill = palette.bg_selected;
        w.active.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);

        ui.add(
            egui::Button::new(text)
                .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                .min_size(Vec2::new(0.0, metrics::CONTROL_H)),
        )
    })
    .inner
}

/// Flatten a probe response (`{"success":true,"properties":{...}}` or
/// `{"success":true,"env":{...}}`) into display rows, dropping the `success`
/// flag and the single wrapper object prefix.
fn normalized_probe_entries(raw: &str, wrapper: &str) -> Vec<(String, String)> {
    parse_kv_entries(raw)
        .into_iter()
        .filter_map(|(k, v)| {
            if k == "success" {
                return None;
            }
            let key = k
                .strip_prefix(wrapper)
                .filter(|rest| !rest.is_empty())
                .unwrap_or(&k)
                .to_string();
            Some((key, v))
        })
        .collect()
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let shell_opt = state.find_shell(shell_id).cloned();
    let conn_state = state
        .shell_states
        .get(shell_id)
        .cloned()
        .unwrap_or_default();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::BaseInfo);
    let backend = state.backend.clone();

    let mut action_refresh = force_refresh;
    let mut cancel_pending = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<BaseInfoState>(shell_id);
        if st.info.is_none() {
            if let TargetConnState::Online { info: known, .. } = &conn_state {
                if !known.os.is_empty()
                    || !known.user.is_empty()
                    || !known.hostname.is_empty()
                    || !known.arch.is_empty()
                {
                    st.info = Some(known.clone());
                }
            }
        }
        let online = matches!(conn_state, TargetConnState::Online { .. });
        if online
            && !st.auto_fetch_armed
            && st.pending_info.is_none()
            && st.pending_props.is_none()
            && st.pending_env.is_none()
        {
            if st.info.is_none() || st.props_raw.is_empty() || st.env_raw.is_empty() {
                st.auto_fetch_armed = true;
                action_refresh = true;
            } else {
                st.auto_fetch_armed = true;
            }
        } else if !online {
            st.auto_fetch_armed = false;
        }
        st.initialized = true;
    }

    let mut toast_err: Option<String> = None;
    let mut synced_info: Option<(Option<BasicInfo>, Option<u64>)> = None;
    {
        let st = state
            .workbench_store
            .get_or_default::<BaseInfoState>(shell_id);

        if let Some(res) = PendingResult::poll_slot(&mut st.pending_info) {
            let ms = st
                .info_started_at
                .take()
                .map(|t| t.elapsed().as_millis() as u64);
            match res {
                Ok(info) => {
                    synced_info = Some((Some(info.clone()), ms));
                    st.info = Some(info);
                    st.error = None;
                }
                Err(e) => {
                    let msg = format!("获取基础信息失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_props) {
            match res {
                Ok(v) => {
                    st.props_raw = pretty_json(&v);
                    st.error = None;
                    if synced_info.is_none() {
                        synced_info = Some((None, None));
                    }
                }
                Err(e) => {
                    let msg = format!("获取系统属性失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_env) {
            match res {
                Ok(v) => {
                    st.env_raw = pretty_json(&v);
                    st.error = None;
                    if synced_info.is_none() {
                        synced_info = Some((None, None));
                    }
                }
                Err(e) => {
                    let msg = format!("获取环境变量失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }

    if let Some((info_opt, ms_opt)) = synced_info {
        state.mark_shell_online(shell_id, info_opt, ms_opt);
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let (os, user, arch, host, has_info) = {
        let st = state
            .workbench_store
            .get_or_default::<BaseInfoState>(shell_id);
        let pick = |val: Option<&String>| -> String {
            val.map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "-".to_string())
        };
        (
            pick(st.info.as_ref().map(|i| &i.os)),
            pick(st.info.as_ref().map(|i| &i.user)),
            pick(st.info.as_ref().map(|i| &i.arch)),
            pick(st.info.as_ref().map(|i| &i.hostname)),
            st.info.is_some(),
        )
    };

    let host_ctx_parts = format_host_context_parts(&os, &arch, &user, &host);

    let conn_status_text = match &conn_state {
        TargetConnState::Online {
            latency_ms: Some(ms),
            ..
        } if *ms > 0 => format!("在线 ({ms} ms)"),
        TargetConnState::Online { .. } => "在线".to_string(),
        TargetConnState::Testing => "检测中...".to_string(),
        TargetConnState::Offline { error, .. } => format!("离线 ({error})"),
        TargetConnState::Unknown => "未检测".to_string(),
    };

    let mut merged_rows: Vec<(String, String, String)> = if let Some(shell) = &shell_opt {
        let proxy_txt = format_proxy_label(&shell.proxy);
        let c2 = if shell.c2_profile.is_empty() {
            "默认".to_string()
        } else {
            shell.c2_profile.clone()
        };
        vec![
            ("通道".into(), "目标标识".into(), shell_id.to_string()),
            ("通道".into(), "连接状态".into(), conn_status_text.clone()),
            ("通道".into(), "接口地址".into(), shell.url.clone()),
            (
                "通道".into(),
                "运行时".into(),
                shell.runtime.as_str().to_string(),
            ),
            (
                "通道".into(),
                "字符编码".into(),
                format_encoding_label(shell.encoding).to_string(),
            ),
            ("通道".into(), "流量配置".into(), c2),
            ("通道".into(), "代理设置".into(), proxy_txt),
            ("主机".into(), "操作系统".into(), os),
            ("主机".into(), "当前用户".into(), user),
            ("主机".into(), "主机名称".into(), host),
            ("主机".into(), "系统架构".into(), arch),
        ]
    } else {
        vec![
            ("通道".into(), "目标标识".into(), shell_id.to_string()),
            ("通道".into(), "连接状态".into(), conn_status_text),
        ]
    };

    {
        let st = state
            .workbench_store
            .get_or_default::<BaseInfoState>(shell_id);
        let mut props = normalized_probe_entries(&st.props_raw, "properties.");
        props.sort_by_key(|a| a.0.to_ascii_lowercase());
        for (k, v) in props {
            merged_rows.push(("系统属性".into(), k, v));
        }
        let mut envs = normalized_probe_entries(&st.env_raw, "env.");
        envs.sort_by_key(|a| a.0.to_ascii_lowercase());
        for (k, v) in envs {
            merged_rows.push(("环境变量".into(), k, v));
        }
    }

    let webroot_or_cwd = extract_webroot_or_cwd(&merged_rows);
    let mut copy_payload: Option<(String, &'static str)> = None;
    let mut navigate_dir: Option<String> = None;

    let filter_id = ui.make_persistent_id(("bi_filter_input", shell_id));
    let focus_filter = ui.ctx().input_mut(|i| {
        i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
            || i.consume_key(egui::Modifiers::CTRL, egui::Key::F)
    });

    ui.spacing_mut().item_spacing = Vec2::ZERO;

    // 1. Single Slim 30px Bar (TOOLBAR_H): Status + Category Pills + Filter + Right Actions
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let (loading_info, loading_props, loading_env) = {
            let st = state
                .workbench_store
                .get_or_default::<BaseInfoState>(shell_id);
            (
                st.pending_info.is_some(),
                st.pending_props.is_some(),
                st.pending_env.is_some(),
            )
        };
        let loading = loading_info || loading_props || loading_env;

        ui.horizontal(|ui| {
            let st = state
                .workbench_store
                .get_or_default::<BaseInfoState>(shell_id);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                for cat in BaseInfoCategory::ALL {
                    if category_pill_button(ui, &palette, cat.label(), st.category == cat).clicked()
                    {
                        st.category = cat;
                    }
                }
            });

            ui.add_space(4.0);
            let filter_resp = ui.add(
                egui::TextEdit::singleline(&mut st.filter_text)
                    .id(filter_id)
                    .vertical_align(egui::Align::Center)
                    .hint_text("过滤类别/键/值 (Ctrl+F)...")
                    .desired_width(160.0),
            );
            if focus_filter {
                filter_resp.request_focus();
            }
            if filter_resp.has_focus()
                && !st.filter_text.is_empty()
                && ui
                    .ctx()
                    .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                st.filter_text.clear();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        cancel_pending = true;
                    }
                } else if primary_button(ui, &palette, "刷新信息").clicked() {
                    action_refresh = true;
                }
                if secondary_button(ui, &palette, "复制全部").clicked() {
                    let summary_export = merged_rows
                        .iter()
                        .map(|(g, k, v)| format!("[{g}] {k}: {v}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    copy_payload = Some((summary_export, "已复制到剪贴板"));
                }
                if secondary_button(ui, &palette, "复制 JSON").clicked() {
                    copy_payload =
                        Some((build_structured_json(&merged_rows), "已复制 JSON 到剪贴板"));
                }
                vline(ui, &palette);
                if loading {
                    ui.label(
                        RichText::new("探测中...")
                            .size(metrics::FONT_SM)
                            .color(palette.warning),
                    );
                    ui.spinner();
                } else {
                    let (label, color, filled) = if has_info {
                        ("已获取", palette.success, true)
                    } else if matches!(conn_state, TargetConnState::Online { .. }) {
                        ("已在线", palette.success, true)
                    } else if matches!(conn_state, TargetConnState::Offline { .. }) {
                        ("目标离线", palette.danger, true)
                    } else {
                        ("待探测", palette.text_muted, false)
                    };
                    ui.label(RichText::new(label).size(metrics::FONT_SM).color(color));
                    let (dot_rect, _) = ui.allocate_exact_size(
                        Vec2::new(6.0, metrics::FONT_SM),
                        egui::Sense::hover(),
                    );
                    if filled {
                        ui.painter().circle_filled(dot_rect.center(), 3.0, color);
                    } else {
                        ui.painter().circle_stroke(
                            dot_rect.center(),
                            2.5,
                            Stroke::new(1.2_f32, color),
                        );
                    }
                }
            });
        });
    });

    if cancel_pending {
        let st = state
            .workbench_store
            .get_or_default::<BaseInfoState>(shell_id);
        st.pending_info = None;
        st.info_started_at = None;
        st.pending_props = None;
        st.pending_env = None;
    }

    let err_opt = state
        .workbench_store
        .get_or_default::<BaseInfoState>(shell_id)
        .error
        .clone();
    if let Some(err) = err_opt {
        Frame::NONE
            .fill(palette.bg_surface)
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                error_banner(ui, &palette, &err);
            });
        hline(ui, &palette);
    }

    // 2. High-Value Combat Context Strip (SUB_BAR_H = 26px): OS · Arch · User@Host · WebRoot/currentDir
    if has_info && (!host_ctx_parts.is_empty() || webroot_or_cwd.is_some()) {
        let bar_resp = Frame::NONE
            .fill(palette.bg_elevated)
            .inner_margin(Margin::symmetric(10, 0))
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                let w = if avail_w.is_finite() {
                    avail_w.max(1.0)
                } else {
                    200.0
                };
                ui.allocate_ui_with_layout(
                    Vec2::new(w, metrics::SUB_BAR_H),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        if !host_ctx_parts.is_empty() {
                            ui.label(
                                RichText::new(host_ctx_parts.join(" · "))
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        }
                        if let Some(dir_path) = &webroot_or_cwd {
                            if !host_ctx_parts.is_empty() {
                                ui.label(
                                    RichText::new("·")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_disabled),
                                );
                            }
                            let link_resp = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(dir_path)
                                            .monospace()
                                            .size(metrics::FONT_SM)
                                            .color(palette.accent_text),
                                    )
                                    .truncate()
                                    .sense(egui::Sense::click()),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text("点击在文件管理中打开此目录");
                            if link_resp.hovered() {
                                let rect = link_resp.rect;
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(rect.left(), rect.bottom()),
                                        egui::pos2(rect.right(), rect.bottom()),
                                    ],
                                    Stroke::new(metrics::STROKE_UI, palette.accent_text),
                                );
                            }
                            if link_resp.clicked() {
                                navigate_dir = Some(dir_path.clone());
                            }
                        }
                    },
                );
            });
        let r = bar_resp.response.rect;
        ui.painter().line_segment(
            [
                egui::pos2(r.left(), r.bottom()),
                egui::pos2(r.right(), r.bottom()),
            ],
            Stroke::new(metrics::STROKE_UI, palette.divider),
        );
    }

    let (filter_q, active_category, loading_any, props_loaded, env_loaded, prev_selected_key) = {
        let st = state
            .workbench_store
            .get_or_default::<BaseInfoState>(shell_id);
        (
            st.filter_text.trim().to_ascii_lowercase(),
            st.category,
            st.pending_info.is_some() || st.pending_props.is_some() || st.pending_env.is_some(),
            !st.props_raw.is_empty(),
            !st.env_raw.is_empty(),
            st.selected_row_key.clone(),
        )
    };

    let filtered: Vec<&(String, String, String)> = merged_rows
        .iter()
        .filter(|(g, k, v)| row_matches_filter(g, k, v, active_category, &filter_q))
        .collect();

    let had_visible_selection = prev_selected_key.as_deref().is_some_and(|sel| {
        filtered
            .iter()
            .any(|(g, k, _)| matches_row_selection_id(sel, g, k))
    });

    // 3. 100% Full-Width Dense Merged Property Table + On-Demand 68px Value Inspector
    workbench_table_frame(&palette).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height(ui.available_height().max(220.0));
        let empty_hint = if loading_any && !props_loaded && !env_loaded {
            "正在拉取系统属性与环境变量..."
        } else {
            "无匹配的属性项"
        };
        let inspector_reserve = if had_visible_selection {
            INSPECTOR_H + metrics::STROKE_UI
        } else {
            0.0
        };
        render_kv_table(
            ui,
            &palette,
            ("bi_merged_tbl", shell_id),
            &filtered,
            inspector_reserve,
            empty_hint,
            state,
            shell_id,
            &mut copy_payload,
            &mut navigate_dir,
        );

        let selected_key_now = state
            .workbench_store
            .get_or_default::<BaseInfoState>(shell_id)
            .selected_row_key
            .clone();
        let selected_row = selected_key_now.as_deref().and_then(|sel| {
            filtered
                .iter()
                .copied()
                .find(|(g, k, _)| matches_row_selection_id(sel, g, k))
        });

        if !ui.ctx().wants_keyboard_input() {
            let ctrl_c = ui.ctx().input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::C)
                    || i.consume_key(egui::Modifiers::CTRL, egui::Key::C)
            });
            if ctrl_c {
                if let Some((_, _, val)) = selected_row {
                    copy_payload = Some((val.clone(), "已复制到剪贴板"));
                }
            }
        }

        if had_visible_selection {
            if let Some((sel_group, sel_key, sel_val)) = selected_row {
                let mut clear_selection = false;
                render_value_inspector(
                    ui,
                    &palette,
                    shell_id,
                    sel_group,
                    sel_key,
                    sel_val,
                    &mut copy_payload,
                    &mut navigate_dir,
                    &mut clear_selection,
                );
                if clear_selection {
                    state
                        .workbench_store
                        .get_or_default::<BaseInfoState>(shell_id)
                        .selected_row_key = None;
                    ui.ctx().request_repaint();
                }
            }
        } else if selected_row.is_some() {
            ui.ctx().request_repaint();
        }
    });

    if let Some((txt, toast_msg)) = copy_payload {
        copy_to_clipboard(ui.ctx(), &txt);
        state.toast_info(toast_msg);
    }

    if let Some(dir) = navigate_dir {
        super::file_manager::navigate_to_path(state, shell_id, &dir);
    }

    if action_refresh {
        let st = state
            .workbench_store
            .get_or_default::<BaseInfoState>(shell_id);
        if st.pending_info.is_none() && st.pending_props.is_none() && st.pending_env.is_none() {
            st.info_started_at = Some(Instant::now());
            st.pending_info = Some(backend.shell_info(shell_id));
            st.pending_props = Some(backend.invoke_module(
                shell_id,
                "info",
                build_module_params("props", json!({})),
            ));
            st.pending_env = Some(backend.invoke_module(
                shell_id,
                "info",
                build_module_params("env", json!({})),
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_kv_table(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: (&str, &str),
    filtered: &[&(String, String, String)],
    inspector_reserve: f32,
    empty_hint: &str,
    state: &mut DesktopAppState,
    shell_id: &str,
    copy_payload: &mut Option<(String, &'static str)>,
    navigate_dir: &mut Option<String>,
) {
    let mut selected_key = state
        .workbench_store
        .get_or_default::<BaseInfoState>(shell_id)
        .selected_row_key
        .clone();

    let table_h = if filtered.is_empty() {
        32.0
    } else {
        (ui.available_height() - inspector_reserve).max(140.0)
    };

    let table_id = format!("bi_merged_tbl_{shell_id}");
    let mut next_hovered: Option<usize> = None;

    ui.push_id(id_salt, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        TableBuilder::new(ui)
            .striped(false)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .min_scrolled_height(table_h)
            .max_scroll_height(table_h)
            .column(Column::initial(84.0).at_least(68.0))
            .column(Column::initial(196.0).at_least(130.0))
            .column(Column::remainder().at_least(260.0))
            .header(metrics::TABLE_HEADER_H, |mut header| {
                header.col(|ui| wb_header_cell(ui, palette, "类别", false, 0.0));
                header.col(|ui| wb_header_cell(ui, palette, "属性名", false, 0.0));
                header.col(|ui| wb_header_cell(ui, palette, "属性值", false, 0.0));
            })
            .body(|body| {
                body.rows(metrics::TABLE_ROW_H, filtered.len(), |mut row| {
                    let row_idx = row.index();
                    let (group, key, val) = filtered[row_idx];
                    let is_selected = selected_key
                        .as_deref()
                        .is_some_and(|sel| matches_row_selection_id(sel, group, key));
                    let can_open_dir = looks_like_dir_path(val);

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            palette,
                            ui.make_persistent_id(("bi_c0", row_idx)),
                            &table_id,
                            is_selected,
                            true,
                            row_idx,
                        );
                        if resp.hovered() || ui.rect_contains_pointer(resp.rect) {
                            next_hovered = Some(row_idx);
                        }
                        if resp.clicked() {
                            selected_key = Some(format!("{group}:{key}"));
                        }
                        resp.context_menu(|ui| {
                            if ui.button("复制属性值").clicked() {
                                *copy_payload = Some((val.clone(), "已复制到剪贴板"));
                                ui.close_menu();
                            }
                            if ui.button("复制 键=值").clicked() {
                                *copy_payload = Some((format!("{key}={val}"), "已复制到剪贴板"));
                                ui.close_menu();
                            }
                            if can_open_dir && ui.button("在文件管理中打开").clicked() {
                                *navigate_dir = Some(val.trim().to_string());
                                ui.close_menu();
                            }
                        });
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(group)
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            palette,
                            ui.make_persistent_id(("bi_c1", row_idx)),
                            &table_id,
                            is_selected,
                            false,
                            row_idx,
                        );
                        if resp.hovered() || ui.rect_contains_pointer(resp.rect) {
                            next_hovered = Some(row_idx);
                        }
                        if resp.clicked() {
                            selected_key = Some(format!("{group}:{key}"));
                        }
                        resp.context_menu(|ui| {
                            if ui.button("复制属性值").clicked() {
                                *copy_payload = Some((val.clone(), "已复制到剪贴板"));
                                ui.close_menu();
                            }
                            if ui.button("复制 键=值").clicked() {
                                *copy_payload = Some((format!("{key}={val}"), "已复制到剪贴板"));
                                ui.close_menu();
                            }
                            if can_open_dir && ui.button("在文件管理中打开").clicked() {
                                *navigate_dir = Some(val.trim().to_string());
                                ui.close_menu();
                            }
                        });
                        ui.add_space(8.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(key)
                                    .font(semibold_font_for(ui, metrics::FONT_SM))
                                    .color(palette.text_primary),
                            )
                            .truncate(),
                        )
                        .on_hover_text(key);
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            palette,
                            ui.make_persistent_id(("bi_c2", row_idx)),
                            &table_id,
                            is_selected,
                            false,
                            row_idx,
                        );
                        let cell_rect = resp.rect;
                        let cell_hovered = resp.hovered() || ui.rect_contains_pointer(cell_rect);
                        if cell_hovered {
                            next_hovered = Some(row_idx);
                        }
                        if resp.clicked() {
                            selected_key = Some(format!("{group}:{key}"));
                        }
                        if resp.double_clicked() {
                            *copy_payload = Some((val.clone(), "已复制到剪贴板"));
                        }
                        resp.context_menu(|ui| {
                            if ui.button("复制属性值").clicked() {
                                *copy_payload = Some((val.clone(), "已复制到剪贴板"));
                                ui.close_menu();
                            }
                            if ui.button("复制 键=值").clicked() {
                                *copy_payload = Some((format!("{key}={val}"), "已复制到剪贴板"));
                                ui.close_menu();
                            }
                            if can_open_dir && ui.button("在文件管理中打开").clicked() {
                                *navigate_dir = Some(val.trim().to_string());
                                ui.close_menu();
                            }
                        });
                        ui.add_space(8.0);
                        let val_color = if val == "-" {
                            palette.text_muted
                        } else {
                            palette.text_primary
                        };
                        let avail_w = (ui.available_width() - 52.0).max(60.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(avail_w, metrics::TABLE_ROW_H),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(val)
                                            .monospace()
                                            .size(metrics::FONT_SM)
                                            .color(val_color),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(val);
                            },
                        );
                        let can_copy_val = !val.trim().is_empty() && val.trim() != "-";
                        let row_hovered = next_hovered == Some(row_idx)
                            || table_hovered_row(ui, &table_id) == Some(row_idx)
                            || cell_hovered;
                        if can_copy_val && (is_selected || row_hovered) {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_space(6.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("复制")
                                                    .size(metrics::FONT_XS)
                                                    .color(palette.text_muted),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        *copy_payload = Some((val.clone(), "已复制到剪贴板"));
                                    }
                                },
                            );
                        }
                    });
                });
            });
        set_table_hovered_row(ui, &table_id, next_hovered);
    });

    if filtered.is_empty() {
        wb_empty_table_hint(ui, palette, empty_hint);
    }

    state
        .workbench_store
        .get_or_default::<BaseInfoState>(shell_id)
        .selected_row_key = selected_key;
}

#[allow(clippy::too_many_arguments)]
fn render_value_inspector(
    ui: &mut Ui,
    palette: &Palette,
    shell_id: &str,
    group: &str,
    key: &str,
    val: &str,
    copy_payload: &mut Option<(String, &'static str)>,
    navigate_dir: &mut Option<String>,
    clear_selection: &mut bool,
) {
    hline(ui, palette);
    Frame::NONE
        .fill(palette.bg_elevated)
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            let inner_w = if avail_w.is_finite() {
                avail_w.max(1.0)
            } else {
                200.0
            };
            let inner_h = (INSPECTOR_H - 8.0).max(40.0);
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, inner_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, metrics::CONTROL_H),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            ui.label(
                                RichText::new(group)
                                    .size(metrics::FONT_XS)
                                    .color(palette.text_muted),
                            );
                            ui.label(
                                RichText::new("·")
                                    .size(metrics::FONT_XS)
                                    .color(palette.text_disabled),
                            );
                            let can_open_dir = looks_like_dir_path(val);
                            let right_reserve = if can_open_dir { 210.0 } else { 96.0 };
                            let key_w = (ui.available_width() - right_reserve).max(80.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(key_w, metrics::CONTROL_H),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(key)
                                                .font(semibold_font_for(ui, metrics::FONT_SM))
                                                .color(palette.text_primary),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(key);
                                },
                            );

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("×")
                                                    .size(metrics::FONT_MD)
                                                    .color(palette.text_muted),
                                            )
                                            .frame(false)
                                            .min_size(Vec2::new(20.0, metrics::CONTROL_H)),
                                        )
                                        .on_hover_text("关闭详情")
                                        .clicked()
                                    {
                                        *clear_selection = true;
                                    }
                                    if secondary_button(ui, palette, "复制值").clicked() {
                                        *copy_payload = Some((val.to_string(), "已复制到剪贴板"));
                                    }
                                    if can_open_dir
                                        && secondary_button(ui, palette, "在文件管理中打开")
                                            .clicked()
                                    {
                                        *navigate_dir = Some(val.trim().to_string());
                                    }
                                },
                            );
                        },
                    );

                    let scroll_h = (inner_h - metrics::CONTROL_H - 7.0).max(20.0);
                    Frame::NONE
                        .fill(palette.bg_surface)
                        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
                        .corner_radius(CornerRadius::same(metrics::RADIUS_INSET))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt(("bi_inspector_scroll", shell_id, group, key))
                                .max_height(scroll_h)
                                .show(ui, |ui| {
                                    let mut ro = val;
                                    ui.add(
                                        egui::TextEdit::multiline(&mut ro)
                                            .id(ui.make_persistent_id((
                                                "bi_inspector_val",
                                                shell_id,
                                                group,
                                                key,
                                            )))
                                            .font(egui::FontId::monospace(metrics::FONT_SM))
                                            .text_color(palette.text_primary)
                                            .frame(false)
                                            .desired_width(f32::INFINITY)
                                            .desired_rows(2),
                                    );
                                });
                        });
                },
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_filter_classifies_all_groups_cleanly() {
        let rows = [
            (
                "通道".to_string(),
                "接口地址".to_string(),
                "http://127.0.0.1/shell.jsp".to_string(),
            ),
            (
                "主机".to_string(),
                "操作系统".to_string(),
                "Linux 6.1".to_string(),
            ),
            (
                "系统属性".to_string(),
                "java.class.path".to_string(),
                "/opt/tomcat/bin/bootstrap.jar".to_string(),
            ),
            (
                "环境变量".to_string(),
                "PATH".to_string(),
                "/usr/local/sbin:/usr/local/bin:/usr/bin".to_string(),
            ),
        ];

        let count_for = |cat: BaseInfoCategory, q: &str| {
            rows.iter()
                .filter(|(g, k, v)| row_matches_filter(g, k, v, cat, q))
                .count()
        };

        assert_eq!(count_for(BaseInfoCategory::All, ""), 4);
        assert_eq!(count_for(BaseInfoCategory::Channel, ""), 1);
        assert_eq!(count_for(BaseInfoCategory::Host, ""), 1);
        assert_eq!(count_for(BaseInfoCategory::Props, ""), 1);
        assert_eq!(count_for(BaseInfoCategory::Env, ""), 1);

        assert!(row_matches_filter(
            "通道",
            "接口地址",
            "http://127.0.0.1/shell.jsp",
            BaseInfoCategory::Channel,
            "shell.jsp"
        ));
        assert!(!row_matches_filter(
            "通道",
            "接口地址",
            "http://127.0.0.1/shell.jsp",
            BaseInfoCategory::Host,
            "shell.jsp"
        ));
        assert!(row_matches_filter(
            "环境变量",
            "PATH",
            "/usr/local/bin:/usr/bin",
            BaseInfoCategory::Env,
            "path"
        ));
        assert!(!row_matches_filter(
            "系统属性",
            "java.class.path",
            "/opt/app.jar",
            BaseInfoCategory::Env,
            "path"
        ));
    }

    #[test]
    fn extract_webroot_or_cwd_prioritizes_webroot_and_falls_back_to_cwd() {
        let with_both = vec![
            (
                "系统属性".to_string(),
                "currentDir".to_string(),
                "/opt/tomcat/bin".to_string(),
            ),
            (
                "系统属性".to_string(),
                "webRoot".to_string(),
                "/var/www/html".to_string(),
            ),
        ];
        assert_eq!(
            extract_webroot_or_cwd(&with_both).as_deref(),
            Some("/var/www/html")
        );

        let with_cwd_only = vec![
            (
                "系统属性".to_string(),
                "webRoot".to_string(),
                "-".to_string(),
            ),
            (
                "系统属性".to_string(),
                "currentDir".to_string(),
                "C:\\inetpub\\wwwroot".to_string(),
            ),
        ];
        assert_eq!(
            extract_webroot_or_cwd(&with_cwd_only).as_deref(),
            Some("C:\\inetpub\\wwwroot")
        );

        let with_doc_root = vec![(
            "环境变量".to_string(),
            "DOCUMENT_ROOT".to_string(),
            "/srv/app/public".to_string(),
        )];
        assert_eq!(
            extract_webroot_or_cwd(&with_doc_root).as_deref(),
            Some("/srv/app/public")
        );

        let with_user_dir = vec![(
            "系统属性".to_string(),
            "user.dir".to_string(),
            "/home/deploy".to_string(),
        )];
        assert_eq!(
            extract_webroot_or_cwd(&with_user_dir).as_deref(),
            Some("/home/deploy")
        );

        let empty = vec![(
            "主机".to_string(),
            "操作系统".to_string(),
            "Linux".to_string(),
        )];
        assert_eq!(extract_webroot_or_cwd(&empty), None);
    }

    #[test]
    fn looks_like_dir_path_and_structured_json_export() {
        assert!(looks_like_dir_path("/var/www/html"));
        assert!(looks_like_dir_path("C:\\inetpub\\wwwroot"));
        assert!(looks_like_dir_path("/opt/tomcat-9.0.80"));
        assert!(!looks_like_dir_path("/usr/bin:/bin"));
        assert!(!looks_like_dir_path("C:\\Windows;C:\\Windows\\System32"));
        assert!(!looks_like_dir_path("http://127.0.0.1:8080/portal.jsp"));
        assert!(!looks_like_dir_path("/opt/tomcat/lib/servlet-api.jar"));
        assert!(!looks_like_dir_path("-"));

        let parts = format_host_context_parts("Linux", "amd64", "www-data", "web01");
        assert_eq!(parts, vec!["Linux", "amd64", "www-data@web01"]);
        let partial = format_host_context_parts("Linux", "-", "root", "-");
        assert_eq!(partial, vec!["Linux", "root"]);

        let rows = vec![
            (
                "通道".to_string(),
                "接口地址".to_string(),
                "http://x/a.jsp".to_string(),
            ),
            (
                "主机".to_string(),
                "操作系统".to_string(),
                "Linux".to_string(),
            ),
            (
                "系统属性".to_string(),
                "webRoot".to_string(),
                "/var/www".to_string(),
            ),
            (
                "环境变量".to_string(),
                "HOME".to_string(),
                "/root".to_string(),
            ),
        ];
        let exported = build_structured_json(&rows);
        let parsed: Value = serde_json::from_str(&exported).expect("valid JSON");
        assert_eq!(parsed["channel"]["接口地址"], "http://x/a.jsp");
        assert_eq!(parsed["host"]["操作系统"], "Linux");
        assert_eq!(parsed["properties"]["webRoot"], "/var/www");
        assert_eq!(parsed["env"]["HOME"], "/root");
    }
}
