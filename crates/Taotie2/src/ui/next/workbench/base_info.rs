//! BaseInfoTab: full-width dense property inspector that merges channel info,
//! host info, system properties and environment variables into one key-value grid,
//! with automatic fetching on open/refresh (cpui port).

use std::time::Instant;

use cpui::{Key, Shortcut, TableColumn, Ui};
use serde_json::{json, Value};

use crate::backend::{BasicInfo, PendingResult};
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::next::theme::{metrics, Palette};
use crate::ui::next::workbench::common::{
    build_module_params, format_encoding_label, format_proxy_label, parse_kv_entries, pretty_json,
    take_tab_refresh, wb_empty_table_hint, workbench_toolbar,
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

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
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

    let focus_filter = ui.shortcut_pressed(Shortcut::command('f'));

    // 1. Single Slim 30px toolbar: category pills + filter + actions.
    workbench_toolbar(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<BaseInfoState>(shell_id);
                let loading_info = st.pending_info.is_some();
                let loading_props = st.pending_props.is_some();
                let loading_env = st.pending_env.is_some();
                let loading = loading_info || loading_props || loading_env;

                for cat in BaseInfoCategory::ALL {
                    let active = st.category == cat;
                    let btn = ui.button(cat.label()).small();
                    let btn = if active { btn.primary() } else { btn.ghost() };
                    if btn.clicked() {
                        st.category = cat;
                    }
                }

                ui.vertical_separator();
                let filter_resp = ui
                    .text_input(&mut st.filter_text)
                    .w(160.0)
                    .small()
                    .placeholder("过滤类别/键/值 (Ctrl+F)...")
                    .response();
                if focus_filter {
                    ui.focus(&filter_resp);
                }
                if filter_resp.focused()
                    && !st.filter_text.is_empty()
                    && ui.key_pressed(Key::Escape)
                {
                    st.filter_text.clear();
                }

                ui.spacer();
                if loading {
                    if ui.button("取消").outline().small().clicked() {
                        cancel_pending = true;
                    }
                } else if ui.button("刷新信息").primary().small().clicked() {
                    action_refresh = true;
                }
                if ui.button("复制全部").outline().small().clicked() {
                    let summary_export = merged_rows
                        .iter()
                        .map(|(g, k, v)| format!("[{g}] {k}: {v}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    copy_payload = Some((summary_export, "已复制到剪贴板"));
                }
                if ui.button("复制 JSON").outline().small().clicked() {
                    copy_payload = Some((build_structured_json(&merged_rows), "已复制 JSON 到剪贴板"));
                }
                ui.vertical_separator();
                if loading {
                    ui.spinner();
                    ui.text("探测中...")
                        .text_sm()
                        .text_color(palette.warning);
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
                    {
                        let dot = ui.row().size(6.0, 6.0).rounded_full();
                        if filled {
                            let _ = dot.bg(color);
                        } else {
                            let _ = dot.border(1.2, color);
                        }
                    }
                    ui.text(label).text_sm().text_color(color);
                }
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
        let mut closed = false;
        ui.row()
            .w_fill()
            .bg(palette.bg_surface)
            .items_center()
            .gap(8)
            .px(10)
            .py(6)
            .children(|ui| {
                ui.text(err.as_str()).text_sm().text_color(palette.danger);
                ui.spacer();
                if ui.button("关闭").outline().small().clicked() {
                    closed = true;
                }
            });
        if closed {
            state
                .workbench_store
                .get_or_default::<BaseInfoState>(shell_id)
                .error = None;
        }
        components::hline(ui, &palette);
    }

    // 2. High-value context strip: OS · Arch · User@Host · WebRoot/currentDir.
    let has_ctx_strip = has_info && (!host_ctx_parts.is_empty() || webroot_or_cwd.is_some());
    if has_ctx_strip {
        ui.column()
            .w_fill()
            .h(metrics::SUB_BAR_H)
            .bg(palette.bg_elevated)
            .px(10)
            .children(|ui| {
                ui.row().fill().items_center().gap(6).children(|ui| {
                    if !host_ctx_parts.is_empty() {
                        ui.text(host_ctx_parts.join(" · "))
                            .text_sm()
                            .text_color(palette.text_muted);
                    }
                    if let Some(dir_path) = &webroot_or_cwd {
                        if !host_ctx_parts.is_empty() {
                            ui.text("·").text_sm().text_color(palette.text_disabled);
                        }
                        if ui
                            .button(dir_path.as_str())
                            .link()
                            .small()
                            .tooltip("点击在文件管理中打开此目录")
                            .clicked()
                        {
                            navigate_dir = Some(dir_path.clone());
                        }
                    }
                });
            });
        components::hline(ui, &palette);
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

    let selected_idx_before = prev_selected_key.as_deref().and_then(|sel| {
        filtered
            .iter()
            .position(|(g, k, _)| matches_row_selection_id(sel, g, k))
    });
    let mut selected_row: Option<usize> = selected_idx_before;

    let empty_hint = if loading_any && !props_loaded && !env_loaded {
        "正在拉取系统属性与环境变量..."
    } else {
        "无匹配的属性项"
    };

    // 3. Dense merged property table + bottom value inspector.
    let (_, win_h) = ui.window_size();
    let has_selection = selected_idx_before.is_some();
    let chrome_h = 62.0
        + metrics::TOOLBAR_H
        + if has_ctx_strip {
            metrics::SUB_BAR_H + 1.0
        } else {
            0.0
        }
        + if has_selection {
            INSPECTOR_H + 1.0
        } else {
            0.0
        };
    let table_h = (win_h - chrome_h - 14.0).max(160.0);

    ui.column().fill().children(|ui| {
        if filtered.is_empty() {
            wb_empty_table_hint(ui, &palette, empty_hint);
        } else {
            let columns = [
                TableColumn::new("类别").w(84.0),
                TableColumn::new("属性名").w(196.0),
                TableColumn::new("属性值").w_fill(),
            ];
            let _table = ui
                .table(&columns, filtered.len())
                .row_height(metrics::TABLE_ROW_H)
                .h(table_h)
                .selected(&mut selected_row)
                .show(|row, row_idx| {
                    let (group, key, val) = filtered[row_idx];
                    let can_open_dir = looks_like_dir_path(val);
                    let row_resp = row.response();
                    if row_resp.double_clicked() {
                        copy_payload = Some((val.clone(), "已复制到剪贴板"));
                    }

                    row.cell(|ui| {
                        ui.context_menu(&row_resp).children(|ui| {
                            if ui.menu_item("复制属性值").clicked() {
                                copy_payload = Some((val.clone(), "已复制到剪贴板"));
                            }
                            if ui.menu_item("复制 键=值").clicked() {
                                copy_payload = Some((format!("{key}={val}"), "已复制到剪贴板"));
                            }
                            if can_open_dir && ui.menu_item("在文件管理中打开").clicked() {
                                navigate_dir = Some(val.trim().to_string());
                            }
                        });
                        ui.text(group.as_str())
                            .text_sm()
                            .text_color(palette.text_muted)
                            .truncate();
                    });
                    row.cell(|ui| {
                        ui.context_menu(&row_resp).children(|ui| {
                            if ui.menu_item("复制属性值").clicked() {
                                copy_payload = Some((val.clone(), "已复制到剪贴板"));
                            }
                            if ui.menu_item("复制 键=值").clicked() {
                                copy_payload = Some((format!("{key}={val}"), "已复制到剪贴板"));
                            }
                            if can_open_dir && ui.menu_item("在文件管理中打开").clicked() {
                                navigate_dir = Some(val.trim().to_string());
                            }
                        });
                        ui.text(key.as_str())
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_primary)
                            .truncate()
                            .tooltip(key.clone());
                    });
                    row.cell(|ui| {
                        ui.context_menu(&row_resp).children(|ui| {
                            if ui.menu_item("复制属性值").clicked() {
                                copy_payload = Some((val.clone(), "已复制到剪贴板"));
                            }
                            if ui.menu_item("复制 键=值").clicked() {
                                copy_payload = Some((format!("{key}={val}"), "已复制到剪贴板"));
                            }
                            if can_open_dir && ui.menu_item("在文件管理中打开").clicked() {
                                navigate_dir = Some(val.trim().to_string());
                            }
                        });
                        let val_color = if val == "-" {
                            palette.text_muted
                        } else {
                            palette.text_primary
                        };
                        ui.row().fill().items_center().gap(6).children(|ui| {
                            ui.text(val.as_str())
                                .mono()
                                .text_sm()
                                .text_color(val_color)
                                .truncate()
                                .w_fill()
                                .tooltip(val.clone());
                            let can_copy_val = !val.trim().is_empty() && val.trim() != "-";
                            if can_copy_val && ui.button("复制").ghost().small().clicked() {
                                copy_payload = Some((val.clone(), "已复制到剪贴板"));
                            }
                        });
                    });
                    row.tooltip(format!("{group} / {key}"));
                });
        }

        if selected_row != selected_idx_before || selected_row.is_some() {
            if let Some(sel_idx) = selected_row {
                let (sel_group, sel_key, sel_val) = filtered[sel_idx];
                let mut clear_selection = false;
                render_value_inspector(
                    ui,
                    &palette,
                    sel_group,
                    sel_key,
                    sel_val,
                    &mut copy_payload,
                    &mut navigate_dir,
                    &mut clear_selection,
                );
                if clear_selection {
                    selected_row = None;
                }
            }
        }
    });

    // Persist selection.
    let new_key = selected_row.and_then(|i| {
        filtered
            .get(i)
            .map(|(g, k, _)| format!("{g}:{k}"))
    });
    state
        .workbench_store
        .get_or_default::<BaseInfoState>(shell_id)
        .selected_row_key = new_key;

    // Ctrl+C copies the selected value.
    if ui.shortcut_pressed(Shortcut::command('c')) {
        if let Some(sel_idx) = selected_row {
            if let Some((_, _, val)) = filtered.get(sel_idx) {
                copy_payload = Some(((*val).clone(), "已复制到剪贴板"));
            }
        }
    }

    if let Some((txt, toast_msg)) = copy_payload {
        ui.copy_text(txt);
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
fn render_value_inspector(
    ui: &mut Ui<'_>,
    palette: &Palette,
    group: &str,
    key: &str,
    val: &str,
    copy_payload: &mut Option<(String, &'static str)>,
    navigate_dir: &mut Option<String>,
    clear_selection: &mut bool,
) {
    components::hline(ui, palette);
    let can_open_dir = looks_like_dir_path(val);
    ui.column()
        .w_fill()
        .h(INSPECTOR_H)
        .bg(palette.bg_elevated)
        .px(10)
        .py(4)
        .gap(3)
        .children(|ui| {
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                ui.text(group)
                    .text_sm()
                    .text_color(palette.text_muted);
                ui.text("·").text_sm().text_color(palette.text_disabled);
                ui.text(key)
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.text_primary)
                    .truncate()
                    .w_fill()
                    .tooltip(key.to_string());
                if ui.button("复制值").outline().small().clicked() {
                    *copy_payload = Some((val.to_string(), "已复制到剪贴板"));
                }
                if can_open_dir
                    && ui
                        .button("在文件管理中打开")
                        .outline()
                        .small()
                        .clicked()
                {
                    *navigate_dir = Some(val.trim().to_string());
                }
                if ui
                    .button("×")
                    .ghost()
                    .small()
                    .w(22.0)
                    .tooltip("关闭详情")
                    .clicked()
                {
                    *clear_selection = true;
                }
            });
            ui.column()
                .w_fill()
                .fill()
                .bg(palette.bg_surface)
                .border(1.0, palette.border)
                .rounded(2.0)
                .px(6)
                .py(2)
                .children(|ui| {
                    ui.scroll().fill().children(|ui| {
                        ui.text(val)
                            .mono()
                            .text_sm()
                            .text_color(palette.text_primary)
                            .selectable();
                    });
                });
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
