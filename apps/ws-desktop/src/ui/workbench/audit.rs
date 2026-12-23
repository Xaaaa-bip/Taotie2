//! AuditTab: Target-scoped audit trail with status filter, Chinese result labels, and a drag-resizable detail panel.

use std::time::{Duration, Instant};

use egui::{Frame, Margin, RichText, Stroke, Ui, Vec2};
use egui_extras::{Column, TableBuilder};

use crate::backend::{AuditEntry, PendingResult};
use crate::ui::components::{copy_to_clipboard, error_banner, ghost_button, hline, primary_button};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::workbench::common::{
    format_timestamp_str, take_tab_refresh, wb_empty_table_hint, wb_header_cell, wb_table_cell_bg,
    workbench_table_frame, workbench_toolbar,
};

const LIMIT_OPTIONS: &[usize] = &[50, 100, 200, 500];

struct AuditTabState {
    initialized: bool,
    limit: usize,
    auto_refresh: bool,
    filter_text: String,
    status_filter: String,
    entries: Vec<AuditEntry>,
    selected_entry: Option<AuditEntry>,
    last_refresh: Instant,
    error: Option<String>,
    pending: Option<PendingResult<Vec<AuditEntry>>>,
}

impl Default for AuditTabState {
    fn default() -> Self {
        Self {
            initialized: false,
            limit: 200,
            auto_refresh: false,
            filter_text: String::new(),
            status_filter: String::new(),
            entries: Vec::new(),
            selected_entry: None,
            last_refresh: Instant::now(),
            error: None,
            pending: None,
        }
    }
}

fn is_audit_ok(raw: &str) -> bool {
    let s = raw.trim().to_ascii_lowercase();
    matches!(s.as_str(), "ok" | "success" | "succeeded" | "done" | "200")
}

pub fn filter_audit_entries<'a>(entries: &'a [AuditEntry], query: &str) -> Vec<&'a AuditEntry> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return entries.iter().collect();
    }
    entries
        .iter()
        .filter(|e| {
            e.action.to_ascii_lowercase().contains(&q)
                || e.actor.to_ascii_lowercase().contains(&q)
                || e.result_status.to_ascii_lowercase().contains(&q)
                || e.detail
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&q)
        })
        .collect()
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Audit);

    let mut do_refresh = force_refresh;

    {
        let st = state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            do_refresh = true;
        }
    }

    let mut toast_err: Option<String> = None;
    {
        let st = state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            match res {
                Ok(list) => {
                    st.entries = list;
                    st.error = None;
                }
                Err(e) => {
                    let msg = format!("刷新目标审计日志失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id);
        let loading = st.pending.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.filter_text)
                    .desired_width(210.0)
                    .hint_text("过滤动作 / 操作人 / 详情..."),
            );
            if !st.filter_text.is_empty()
                && ghost_button(ui, &palette, "×", false)
                    .on_hover_text("清除过滤")
                    .clicked()
            {
                st.filter_text.clear();
            }

            let status_lbl = match st.status_filter.as_str() {
                "ok" => "状态: 成功",
                "fail" => "状态: 失败",
                _ => "状态: 全部",
            };
            egui::ComboBox::from_id_salt(("audit_status_filter", shell_id))
                .selected_text(status_lbl)
                .width(104.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.status_filter, String::new(), "全部");
                    ui.selectable_value(&mut st.status_filter, "ok".to_string(), "成功");
                    ui.selectable_value(&mut st.status_filter, "fail".to_string(), "失败");
                });

            let prev_limit = st.limit;
            egui::ComboBox::from_id_salt(("audit_limit", shell_id))
                .selected_text(format!("最近 {} 条", st.limit))
                .width(110.0)
                .show_ui(ui, |ui| {
                    for &opt in LIMIT_OPTIONS {
                        ui.selectable_value(&mut st.limit, opt, format!("最近 {opt} 条"));
                    }
                });
            if st.limit != prev_limit {
                do_refresh = true;
            }
            let filtered_count = filter_audit_entries(&st.entries, &st.filter_text)
                .into_iter()
                .filter(|e| match st.status_filter.as_str() {
                    "ok" => is_audit_ok(&e.result_status),
                    "fail" => !is_audit_ok(&e.result_status),
                    _ => true,
                })
                .count();
            ui.label(
                RichText::new(format!("共 {filtered_count} / {} 条", st.entries.len()))
                    .size(11.5)
                    .color(palette.text_muted),
            );
            ui.checkbox(&mut st.auto_refresh, "5 秒自动刷新");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, "刷新"))
                    .inner
                    .clicked()
                {
                    do_refresh = true;
                }
                if loading {
                    ui.spinner();
                }
            });
        });
    });

    let err_copy = state
        .workbench_store
        .get::<AuditTabState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<AuditTabState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    let (entries, filter_q, status_f, selected) = {
        let st = state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id);
        (
            st.entries.clone(),
            st.filter_text.clone(),
            st.status_filter.clone(),
            st.selected_entry.clone(),
        )
    };
    let filtered: Vec<&AuditEntry> = filter_audit_entries(&entries, &filter_q)
        .into_iter()
        .filter(|e| match status_f.as_str() {
            "ok" => is_audit_ok(&e.result_status),
            "fail" => !is_audit_ok(&e.result_status),
            _ => true,
        })
        .collect();

    let mut next_selected: Option<AuditEntry> = None;
    let mut copy_req: Option<String> = None;
    let mut close_detail = false;

    // Detail panel: docked at the bottom, visible whenever an entry is selected, and
    // vertically drag-resizable via its top border (persisted by egui panel state).
    if let Some(sel) = selected.as_ref() {
        let panel_id = egui::Id::new(("audit_detail_panel", shell_id));
        let avail_h = ui.available_height();
        let max_h = (avail_h - 140.0).max(120.0);
        let min_h = 96.0_f32.min(max_h);
        let default_h = 220.0_f32.min(max_h);
        let ok_lbl = if is_audit_ok(&sel.result_status) {
            "成功"
        } else {
            "失败"
        };
        let detail_text = format!(
            "编号: {}\n时间: {}\n操作人: {}\n动作: {}\n结果: {ok_lbl} ({})\n参数摘要: {}\n详情: {}",
            sel.id,
            format_timestamp_str(Some(&sel.ts)),
            sel.actor,
            sel.action,
            sel.result_status,
            sel.params_digest.as_deref().unwrap_or("-"),
            sel.detail.as_deref().unwrap_or("-")
        );
        egui::TopBottomPanel::bottom(panel_id)
            .resizable(true)
            .show_separator_line(false)
            .default_height(default_h)
            .min_height(min_h)
            .max_height(max_h)
            .frame(
                Frame::NONE
                    .fill(palette.bg_elevated)
                    .stroke(Stroke::new(1.0_f32, palette.border))
                    .inner_margin(Margin::symmetric(10, 6)),
            )
            .show_inside(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("选中审计详情")
                            .size(12.0)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.label(
                        RichText::new(format!("#{} · {}", sel.id, sel.action))
                            .size(11.5)
                            .monospace()
                            .color(palette.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("关闭").on_hover_text("取消选中").clicked() {
                            close_detail = true;
                        }
                        if ui.small_button("复制详情").clicked() {
                            copy_req = Some(detail_text.clone());
                        }
                    });
                });
                hline(ui, &palette);
                let content_h = ui.available_height().max(40.0);
                egui::ScrollArea::both()
                    .id_salt(("audit_detail_scroll", shell_id))
                    .max_height(content_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut body = detail_text.as_str();
                        ui.add(
                            egui::TextEdit::multiline(&mut body)
                                .id(egui::Id::new(("audit_detail_text", shell_id)))
                                .font(egui::TextStyle::Monospace)
                                .text_color(palette.text_primary)
                                .frame(false)
                                .desired_width(f32::INFINITY),
                        );
                    });
            });
    }

    let table_h = if filtered.is_empty() {
        32.0
    } else {
        ui.available_height().max(160.0)
    };

    workbench_table_frame(&palette).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        TableBuilder::new(ui)
            .id_salt(("audit_table", shell_id))
            .striped(false)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .min_scrolled_height(table_h)
            .max_scroll_height(table_h)
            .column(Column::initial(58.0))
            .column(Column::initial(148.0))
            .column(Column::initial(84.0))
            .column(Column::initial(148.0))
            .column(Column::initial(72.0))
            .column(Column::initial(120.0))
            .column(Column::remainder().at_least(150.0))
            .header(30.0, |mut header| {
                for h in ["ID", "时间", "操作人", "动作", "结果", "参数摘要", "详情"]
                {
                    header.col(|ui| {
                        wb_header_cell(
                            ui,
                            &palette,
                            h,
                            h == "ID",
                            if h == "ID" { 10.0 } else { 0.0 },
                        );
                    });
                }
            })
            .body(|body| {
                body.rows(28.0, filtered.len(), |mut row| {
                    let row_idx = row.index();
                    let item = filtered[row_idx];
                    let is_sel = selected.as_ref().map(|s| s.id) == Some(item.id);
                    let ts = format_timestamp_str(Some(&item.ts));
                    let dig = item.params_digest.as_deref().unwrap_or("-");
                    let det = item.detail.as_deref().unwrap_or("-");

                    let mut bind_row = |resp: egui::Response| {
                        if resp.clicked() {
                            next_selected = Some(item.clone());
                        }
                        resp.context_menu(|ui| {
                            if ui.button("复制动作").clicked() {
                                copy_req = Some(item.action.clone());
                                ui.close_menu();
                            }
                            if ui.button("复制详情").clicked() {
                                copy_req = Some(det.to_string());
                                ui.close_menu();
                            }
                        });
                    };

                    row.col(|ui| {
                        let resp = wb_table_cell_bg(
                            ui,
                            &palette,
                            egui::Id::new(("aud_id", shell_id, row_idx)),
                            is_sel,
                            true,
                            row_idx,
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(10.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(item.id.to_string())
                                        .monospace()
                                        .size(11.0)
                                        .color(palette.text_muted),
                                )
                                .selectable(false),
                            );
                        });
                        bind_row(resp);
                    });
                    row.col(|ui| {
                        let resp = wb_table_cell_bg(
                            ui,
                            &palette,
                            egui::Id::new(("aud_ts", shell_id, row_idx)),
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        ui.add(
                            egui::Label::new(RichText::new(&ts).monospace().size(11.0))
                                .selectable(false),
                        );
                        bind_row(resp);
                    });
                    row.col(|ui| {
                        let resp = wb_table_cell_bg(
                            ui,
                            &palette,
                            egui::Id::new(("aud_act", shell_id, row_idx)),
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        ui.add(egui::Label::new(&item.actor).truncate().selectable(false));
                        bind_row(resp);
                    });
                    row.col(|ui| {
                        let resp = wb_table_cell_bg(
                            ui,
                            &palette,
                            egui::Id::new(("aud_op", shell_id, row_idx)),
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        ui.add(
                            egui::Label::new(RichText::new(&item.action).monospace().size(11.5))
                                .truncate()
                                .selectable(false),
                        )
                        .on_hover_text(&item.action);
                        bind_row(resp);
                    });
                    row.col(|ui| {
                        let resp = wb_table_cell_bg(
                            ui,
                            &palette,
                            egui::Id::new(("aud_st", shell_id, row_idx)),
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        let ok = is_audit_ok(&item.result_status);
                        let col = if ok { palette.success } else { palette.danger };
                        let txt = if ok { "成功" } else { "失败" };
                        let (dot_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_rect.center(), 3.5, col);
                        ui.add(
                            egui::Label::new(RichText::new(txt).size(11.5).color(col))
                                .selectable(false),
                        )
                        .on_hover_text(&item.result_status);
                        bind_row(resp);
                    });
                    row.col(|ui| {
                        let resp = wb_table_cell_bg(
                            ui,
                            &palette,
                            egui::Id::new(("aud_dig", shell_id, row_idx)),
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        ui.add(
                            egui::Label::new(RichText::new(dig).monospace().size(11.0))
                                .truncate()
                                .selectable(false),
                        )
                        .on_hover_text(dig);
                        bind_row(resp);
                    });
                    row.col(|ui| {
                        let resp = wb_table_cell_bg(
                            ui,
                            &palette,
                            egui::Id::new(("aud_det", shell_id, row_idx)),
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        ui.add(egui::Label::new(det).truncate().selectable(false))
                            .on_hover_text(det);
                        bind_row(resp);
                    });
                });
            });
        if filtered.is_empty() {
            let msg = if entries.is_empty() {
                "当前目标暂无操作审计记录"
            } else {
                "当前筛选条件下无匹配审计记录"
            };
            wb_empty_table_hint(ui, &palette, msg);
        }
    });

    if let Some(sel_item) = next_selected {
        state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id)
            .selected_entry = Some(sel_item);
    }
    if let Some(txt) = copy_req {
        copy_to_clipboard(ui.ctx(), &txt);
        state.toast_info("已复制到剪贴板");
    }

    if close_detail {
        state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id)
            .selected_entry = None;
    }

    let st = state
        .workbench_store
        .get_or_default::<AuditTabState>(shell_id);
    if st.auto_refresh && st.last_refresh.elapsed() >= Duration::from_secs(5) {
        do_refresh = true;
    }
    if do_refresh && st.pending.is_none() {
        st.last_refresh = Instant::now();
        st.pending = Some(backend.list_audit_for_shell(shell_id, st.limit));
    }
    if st.auto_refresh {
        ui.ctx().request_repaint_after(Duration::from_secs(5));
    }
}
