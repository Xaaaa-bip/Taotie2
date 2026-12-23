//! BaseInfoTab: Full-width dense property inspector that merges channel info,
//! host info, system properties and environment variables into one key-value grid,
//! with automatic fetching on open/refresh.
//! ZERO KPI banner, ZERO right-hand shortcut card — 100% edge-to-edge structured key-value grid.

use std::time::Instant;

use egui::{Frame, Margin, RichText, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use serde_json::{json, Value};

use crate::backend::{BasicInfo, PendingResult};
use crate::ui::components::{
    copy_to_clipboard, error_banner, hline, paint_icon, primary_button, secondary_button,
    status_badge, BadgeTone, IconKind,
};
use crate::ui::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::workbench::common::{
    build_module_params, format_encoding_label, format_proxy_label, parse_kv_entries, pretty_json,
    take_tab_refresh, wb_empty_table_hint, wb_header_cell, wb_table_cell_bg, workbench_table_frame,
    workbench_toolbar,
};

#[derive(Default)]
struct BaseInfoState {
    initialized: bool,
    filter_text: String,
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

    let summary_export = merged_rows
        .iter()
        .map(|(g, k, v)| format!("[{g}] {k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n");

    let mut copy_payload: Option<String> = None;

    ui.spacing_mut().item_spacing = Vec2::ZERO;

    // 1. Single Slim 32px Bar: Status + Filter + Right Actions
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

            if loading {
                status_badge(ui, &palette, "探测中...", BadgeTone::Warning);
                ui.spinner();
            } else if has_info {
                status_badge(ui, &palette, "已获取", BadgeTone::Success);
            } else if matches!(conn_state, TargetConnState::Offline { .. }) {
                status_badge(ui, &palette, "目标离线", BadgeTone::Danger);
            } else {
                status_badge(ui, &palette, "待探测", BadgeTone::Neutral);
            }

            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(&mut st.filter_text)
                    .hint_text("过滤类别/键/值...")
                    .desired_width(170.0),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        cancel_pending = true;
                    }
                } else if primary_button(ui, &palette, "刷新信息").clicked() {
                    action_refresh = true;
                }
                if secondary_button(ui, &palette, "复制全部").clicked() {
                    copy_payload = Some(summary_export.clone());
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

    let (filter_q, loading_any, props_loaded, env_loaded) = {
        let st = state
            .workbench_store
            .get_or_default::<BaseInfoState>(shell_id);
        (
            st.filter_text.trim().to_ascii_lowercase(),
            st.pending_info.is_some() || st.pending_props.is_some() || st.pending_env.is_some(),
            !st.props_raw.is_empty(),
            !st.env_raw.is_empty(),
        )
    };

    // 2. 100% Full-Width Dense Merged Property Table (通道 + 主机 + 系统属性 + 环境变量)
    workbench_table_frame(&palette).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height(ui.available_height().max(220.0));
        if !has_info {
            Frame::NONE
                .fill(palette.bg_elevated)
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        paint_icon(ui, IconKind::Info, 13.0, palette.accent);
                        ui.add_space(6.0);
                        let msg = if loading_any {
                            "正在拉取远端操作系统、系统属性及环境变量..."
                        } else {
                            "尚未探测远端主机环境，下方显示当前通道配置。"
                        };
                        ui.label(RichText::new(msg).size(12.0).color(palette.text_muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !loading_any
                                && secondary_button(ui, &palette, "拉取主机信息").clicked()
                            {
                                action_refresh = true;
                            }
                        });
                    });
                });
            hline(ui, &palette);
        }
        let empty_hint = if loading_any && !props_loaded && !env_loaded {
            "正在拉取系统属性与环境变量..."
        } else {
            "无匹配的属性项"
        };
        render_kv_table(
            ui,
            &palette,
            ("bi_merged_tbl", shell_id),
            &merged_rows,
            &filter_q,
            empty_hint,
            state,
            shell_id,
            &mut copy_payload,
        );
    });

    if let Some(txt) = copy_payload {
        copy_to_clipboard(ui.ctx(), &txt);
        state.toast_info("已复制到剪贴板");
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
    palette: &crate::ui::theme::Palette,
    id_salt: (&str, &str),
    rows: &[(String, String, String)],
    filter_q: &str,
    empty_hint: &str,
    state: &mut DesktopAppState,
    shell_id: &str,
    copy_payload: &mut Option<String>,
) {
    let filtered: Vec<&(String, String, String)> = rows
        .iter()
        .filter(|(g, k, v)| {
            filter_q.is_empty()
                || g.to_ascii_lowercase().contains(filter_q)
                || k.to_ascii_lowercase().contains(filter_q)
                || v.to_ascii_lowercase().contains(filter_q)
        })
        .collect();

    let mut selected_key = state
        .workbench_store
        .get_or_default::<BaseInfoState>(shell_id)
        .selected_row_key
        .clone();

    let table_h = if filtered.is_empty() {
        32.0
    } else {
        ui.available_height().max(180.0)
    };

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
            .header(30.0, |mut header| {
                header.col(|ui| wb_header_cell(ui, palette, "类别", false, 0.0));
                header.col(|ui| wb_header_cell(ui, palette, "属性名", false, 0.0));
                header.col(|ui| wb_header_cell(ui, palette, "属性值", false, 0.0));
            })
            .body(|body| {
                body.rows(28.0, filtered.len(), |mut row| {
                    let row_idx = row.index();
                    let (group, key, val) = filtered[row_idx];
                    let row_id_str = format!("{group}:{key}");
                    let is_selected = selected_key.as_deref() == Some(row_id_str.as_str());

                    row.col(|ui| {
                        let resp = wb_table_cell_bg(
                            ui,
                            palette,
                            ui.make_persistent_id(("bi_c0", row_idx)),
                            is_selected,
                            true,
                            row_idx,
                        );
                        if resp.clicked() {
                            selected_key = Some(row_id_str.clone());
                        }
                        resp.context_menu(|ui| {
                            if ui.button("复制属性值").clicked() {
                                *copy_payload = Some(val.clone());
                                ui.close_menu();
                            }
                            if ui.button("复制 键=值").clicked() {
                                *copy_payload = Some(format!("{key}={val}"));
                                ui.close_menu();
                            }
                        });
                        ui.add_space(8.0);
                        ui.label(RichText::new(group).size(12.0).color(palette.text_muted));
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg(
                            ui,
                            palette,
                            ui.make_persistent_id(("bi_c1", row_idx)),
                            is_selected,
                            false,
                            row_idx,
                        );
                        if resp.clicked() {
                            selected_key = Some(row_id_str.clone());
                        }
                        resp.context_menu(|ui| {
                            if ui.button("复制属性值").clicked() {
                                *copy_payload = Some(val.clone());
                                ui.close_menu();
                            }
                            if ui.button("复制 键=值").clicked() {
                                *copy_payload = Some(format!("{key}={val}"));
                                ui.close_menu();
                            }
                        });
                        ui.add_space(8.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(key)
                                    .size(12.5)
                                    .strong()
                                    .color(palette.text_primary),
                            )
                            .truncate(),
                        )
                        .on_hover_text(key);
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg(
                            ui,
                            palette,
                            ui.make_persistent_id(("bi_c2", row_idx)),
                            is_selected,
                            false,
                            row_idx,
                        );
                        if resp.clicked() {
                            selected_key = Some(row_id_str.clone());
                        }
                        if resp.double_clicked() {
                            *copy_payload = Some(val.clone());
                        }
                        resp.context_menu(|ui| {
                            if ui.button("复制属性值").clicked() {
                                *copy_payload = Some(val.clone());
                                ui.close_menu();
                            }
                            if ui.button("复制 键=值").clicked() {
                                *copy_payload = Some(format!("{key}={val}"));
                                ui.close_menu();
                            }
                        });
                        ui.add_space(8.0);
                        let val_color = if val == "-" {
                            palette.text_muted
                        } else {
                            palette.text_primary
                        };
                        let avail_w = (ui.available_width() - 56.0).max(80.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(avail_w, 26.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(val).monospace().size(12.0).color(val_color),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(val);
                            },
                        );
                        if is_selected || resp.hovered() {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_space(6.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("复制")
                                                    .size(11.0)
                                                    .color(palette.text_muted),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        *copy_payload = Some(val.clone());
                                    }
                                },
                            );
                        }
                    });
                });
            });
    });

    if filtered.is_empty() {
        wb_empty_table_hint(ui, palette, empty_hint);
    }

    state
        .workbench_store
        .get_or_default::<BaseInfoState>(shell_id)
        .selected_row_key = selected_key;
}
