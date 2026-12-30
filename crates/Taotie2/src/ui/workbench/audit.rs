//! AuditTab: Target-scoped audit trail with multi-dimensional filtering, sortable table, and a drag-resizable bottom detail panel.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use egui::{CornerRadius, RichText, Ui, Vec2};
use egui_extras::{Column, TableBuilder};

use crate::backend::{AuditEntry, PendingResult};
use crate::ui::components::{
    copy_to_clipboard, error_banner, ghost_button, hline, primary_button, secondary_button,
    set_table_hovered_row, toolbar_strip, CodeLang,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::theme::{self, metrics, Palette};
use crate::ui::workbench::common::{
    format_timestamp_str, numbered_workbench_code_area_with_lang, pretty_json,
    split_vertical_panes_resizable, take_tab_refresh, wb_empty_table_hint, wb_header_cell,
    wb_sortable_header_cell, wb_table_cell_bg_hover, workbench_table_frame, workbench_toolbar,
    SplitPaneSpec,
};

const LIMIT_OPTIONS: &[usize] = &[50, 100, 200, 500];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuditStatusFilter {
    #[default]
    All,
    Ok,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum AuditSortCol {
    #[default]
    Id,
    Time,
}

struct AuditTabState {
    initialized: bool,
    limit: usize,
    auto_refresh: bool,
    filter_text: String,
    actor_filter: String,
    action_filter: String,
    status_filter: AuditStatusFilter,
    sort_col: AuditSortCol,
    sort_asc: bool,
    entries: Vec<AuditEntry>,
    selected_entry: Option<AuditEntry>,
    user_dismissed_detail: bool,
    detail_cache_key: Option<(i64, Option<String>)>,
    detail_cache_body: String,
    detail_cache_lang: CodeLang,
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
            actor_filter: String::new(),
            action_filter: String::new(),
            status_filter: AuditStatusFilter::All,
            sort_col: AuditSortCol::Id,
            sort_asc: false,
            entries: Vec::new(),
            selected_entry: None,
            user_dismissed_detail: false,
            detail_cache_key: None,
            detail_cache_body: String::new(),
            detail_cache_lang: CodeLang::Plain,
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

fn action_category_prefix(action: &str) -> &str {
    let trimmed = action.trim();
    for sep in ['.', ':', '/'] {
        if let Some((head, _)) = trimmed.split_once(sep) {
            let head = head.trim();
            if !head.is_empty() {
                return head;
            }
        }
    }
    trimmed
}

fn action_matches_prefix(action: &str, prefix: &str) -> bool {
    let pfx = prefix.trim().to_ascii_lowercase();
    if pfx.is_empty() {
        return true;
    }
    let act = action.trim().to_ascii_lowercase();
    if act == pfx {
        return true;
    }
    if pfx.ends_with(['.', ':', '/', '_']) {
        return act.starts_with(&pfx);
    }
    act.strip_prefix(&pfx)
        .is_some_and(|rest| rest.starts_with(['.', ':', '/', '_']))
}

fn collect_distinct_actors(entries: &[AuditEntry]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for e in entries {
        let a = e.actor.trim();
        if !a.is_empty() {
            set.insert(a.to_string());
        }
    }
    set.into_iter().collect()
}

fn collect_distinct_action_prefixes(entries: &[AuditEntry]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for e in entries {
        let p = action_category_prefix(&e.action);
        if !p.is_empty() {
            set.insert(p.to_string());
        }
    }
    set.into_iter().collect()
}

fn format_audit_detail_body(detail: Option<&str>) -> (String, CodeLang) {
    let raw = detail.unwrap_or("").trim();
    if raw.is_empty() {
        return ("(无详情)".to_string(), CodeLang::Plain);
    }
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(val) if val.is_object() || val.is_array() => (pretty_json(&val), CodeLang::Json),
        _ => (raw.to_string(), CodeLang::Plain),
    }
}

fn audit_entry_to_pretty_json(entry: &AuditEntry) -> String {
    let detail_val = match entry.detail.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => match serde_json::from_str::<serde_json::Value>(s) {
            Ok(v) if v.is_object() || v.is_array() => v,
            _ => serde_json::Value::String(s.to_string()),
        },
        _ => serde_json::Value::Null,
    };
    let obj = serde_json::json!({
        "id": entry.id,
        "ts": entry.ts,
        "actor": entry.actor,
        "shell_id": entry.shell_id,
        "action": entry.action,
        "params_digest": entry.params_digest,
        "result_status": entry.result_status,
        "detail": detail_val,
    });
    pretty_json(&obj)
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

pub fn filter_audit_multi<'a>(
    entries: &'a [AuditEntry],
    query: &str,
    actor: &str,
    action_prefix: &str,
    status: AuditStatusFilter,
) -> Vec<&'a AuditEntry> {
    let actor_f = actor.trim();
    filter_audit_entries(entries, query)
        .into_iter()
        .filter(|e| {
            if !actor_f.is_empty() && !e.actor.trim().eq_ignore_ascii_case(actor_f) {
                return false;
            }
            if !action_matches_prefix(&e.action, action_prefix) {
                return false;
            }
            match status {
                AuditStatusFilter::All => true,
                AuditStatusFilter::Ok => is_audit_ok(&e.result_status),
                AuditStatusFilter::Failed => !is_audit_ok(&e.result_status),
            }
        })
        .collect()
}

#[derive(Default)]
struct AuditRenderActions {
    next_selected: Option<AuditEntry>,
    close_detail: bool,
    toggle_sort: Option<AuditSortCol>,
    filter_actor: Option<String>,
    filter_action: Option<String>,
    copy_req: Option<String>,
}

struct AuditTableView<'a> {
    shell_id: &'a str,
    entries_empty: bool,
    filtered: &'a [&'a AuditEntry],
    selected_id: Option<i64>,
    sort_col: AuditSortCol,
    sort_asc: bool,
    nav_scroll_row: Option<usize>,
    pane_h: f32,
}

struct AuditSplitCtx<'a> {
    shell_id: &'a str,
    entries_empty: bool,
    filtered: &'a [&'a AuditEntry],
    selected: &'a AuditEntry,
    sort_col: AuditSortCol,
    sort_asc: bool,
    nav_scroll_row: Option<usize>,
    detail_body: String,
    detail_lang: CodeLang,
    actions: &'a mut AuditRenderActions,
}

fn bind_audit_cell(
    resp: egui::Response,
    extra_hover: bool,
    row_idx: usize,
    item: &AuditEntry,
    next_hovered: &mut Option<usize>,
    actions: &mut AuditRenderActions,
) {
    if resp.hovered() || extra_hover {
        *next_hovered = Some(row_idx);
    }
    if resp.clicked() {
        actions.next_selected = Some(item.clone());
    }
    resp.context_menu(|ui| {
        let actor_trimmed = item.actor.trim();
        if ui
            .add_enabled(
                !actor_trimmed.is_empty(),
                egui::Button::new("按此操作人筛选"),
            )
            .clicked()
        {
            actions.filter_actor = Some(actor_trimmed.to_string());
            ui.close_menu();
        }
        let action_trimmed = item.action.trim();
        if ui
            .add_enabled(
                !action_trimmed.is_empty(),
                egui::Button::new("按此动作筛选"),
            )
            .clicked()
        {
            actions.filter_action = Some(action_trimmed.to_string());
            ui.close_menu();
        }
        ui.separator();
        let digest_val = item
            .params_digest
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if ui
            .add_enabled(digest_val.is_some(), egui::Button::new("复制参数摘要"))
            .clicked()
        {
            if let Some(d) = digest_val {
                actions.copy_req = Some(d.to_string());
            }
            ui.close_menu();
        }
        if ui.button("复制详情 JSON").clicked() {
            actions.copy_req = Some(audit_entry_to_pretty_json(item));
            ui.close_menu();
        }
    });
}

fn render_audit_table(
    ui: &mut Ui,
    palette: &Palette,
    view: &AuditTableView<'_>,
    actions: &mut AuditRenderActions,
) {
    let table_hover_id = format!("audit_table_{}", view.shell_id);
    let mut next_hovered: Option<usize> = None;
    let body_h = if view.filtered.is_empty() {
        4.0
    } else {
        (view.pane_h - metrics::TABLE_HEADER_H - 2.0).max(48.0)
    };

    workbench_table_frame(palette).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut table = TableBuilder::new(ui)
            .id_salt(("audit_table", view.shell_id))
            .striped(false)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .min_scrolled_height(if view.filtered.is_empty() {
                0.0
            } else {
                body_h
            })
            .max_scroll_height(body_h)
            .column(Column::initial(64.0).at_least(48.0))
            .column(Column::initial(152.0).at_least(120.0))
            .column(Column::initial(84.0).at_least(60.0))
            .column(Column::initial(148.0).at_least(100.0))
            .column(Column::initial(72.0).at_least(56.0))
            .column(Column::initial(120.0).at_least(80.0))
            .column(Column::remainder().at_least(120.0));
        if let Some(row_idx) = view.nav_scroll_row {
            table = table.scroll_to_row(row_idx, None);
        }

        table
            .header(metrics::TABLE_HEADER_H, |mut header| {
                header.col(|ui| {
                    if wb_sortable_header_cell(
                        ui,
                        palette,
                        "ID",
                        AuditSortCol::Id,
                        view.sort_col,
                        view.sort_asc,
                    ) {
                        actions.toggle_sort = Some(AuditSortCol::Id);
                    }
                });
                header.col(|ui| {
                    if wb_sortable_header_cell(
                        ui,
                        palette,
                        "时间",
                        AuditSortCol::Time,
                        view.sort_col,
                        view.sort_asc,
                    ) {
                        actions.toggle_sort = Some(AuditSortCol::Time);
                    }
                });
                for title in ["操作人", "动作", "状态", "参数摘要", "详情"] {
                    header.col(|ui| {
                        wb_header_cell(ui, palette, title, false, 0.0);
                    });
                }
            })
            .body(|body| {
                body.rows(metrics::TABLE_ROW_H, view.filtered.len(), |mut row| {
                    let row_idx = row.index();
                    let item = view.filtered[row_idx];
                    let is_sel = view.selected_id == Some(item.id);
                    let ts = format_timestamp_str(Some(&item.ts));
                    let dig = item.params_digest.as_deref().unwrap_or("-");
                    let det = item.detail.as_deref().unwrap_or("-");
                    let det_preview: Cow<'_, str> = if det.contains('\n') || det.contains('\r') {
                        Cow::Owned(
                            det.lines()
                                .map(str::trim)
                                .filter(|l| !l.is_empty())
                                .collect::<Vec<_>>()
                                .join(" "),
                        )
                    } else {
                        Cow::Borrowed(det)
                    };

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            palette,
                            egui::Id::new(("aud_id", view.shell_id, row_idx)),
                            &table_hover_id,
                            is_sel,
                            true,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        let lbl = ui.add(
                            egui::Label::new(
                                RichText::new(item.id.to_string())
                                    .monospace()
                                    .size(metrics::FONT_XS)
                                    .color(palette.text_muted),
                            )
                            .selectable(false),
                        );
                        bind_audit_cell(
                            resp,
                            lbl.hovered(),
                            row_idx,
                            item,
                            &mut next_hovered,
                            actions,
                        );
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            palette,
                            egui::Id::new(("aud_ts", view.shell_id, row_idx)),
                            &table_hover_id,
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        let lbl = ui.add(
                            egui::Label::new(
                                RichText::new(&ts)
                                    .monospace()
                                    .size(metrics::FONT_XS)
                                    .color(palette.text_primary),
                            )
                            .truncate()
                            .selectable(false),
                        );
                        bind_audit_cell(
                            resp,
                            lbl.hovered(),
                            row_idx,
                            item,
                            &mut next_hovered,
                            actions,
                        );
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            palette,
                            egui::Id::new(("aud_act", view.shell_id, row_idx)),
                            &table_hover_id,
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        let lbl = ui.add(
                            egui::Label::new(
                                RichText::new(&item.actor)
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_primary),
                            )
                            .truncate()
                            .selectable(false),
                        );
                        bind_audit_cell(
                            resp,
                            lbl.hovered(),
                            row_idx,
                            item,
                            &mut next_hovered,
                            actions,
                        );
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            palette,
                            egui::Id::new(("aud_op", view.shell_id, row_idx)),
                            &table_hover_id,
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        let lbl = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(&item.action)
                                        .monospace()
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_primary),
                                )
                                .truncate()
                                .selectable(false),
                            )
                            .on_hover_text(&item.action);
                        bind_audit_cell(
                            resp,
                            lbl.hovered(),
                            row_idx,
                            item,
                            &mut next_hovered,
                            actions,
                        );
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            palette,
                            egui::Id::new(("aud_st", view.shell_id, row_idx)),
                            &table_hover_id,
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        let ok = is_audit_ok(&item.result_status);
                        let col = if ok { palette.success } else { palette.danger };
                        let txt = if ok { "成功" } else { "失败" };
                        let (dot_rect, dot_resp) =
                            ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_rect.center(), 3.5, col);
                        ui.add_space(4.0);
                        let lbl = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(txt).size(metrics::FONT_SM).color(col),
                                )
                                .selectable(false),
                            )
                            .on_hover_text(&item.result_status);
                        bind_audit_cell(
                            resp,
                            dot_resp.hovered() || lbl.hovered(),
                            row_idx,
                            item,
                            &mut next_hovered,
                            actions,
                        );
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            palette,
                            egui::Id::new(("aud_dig", view.shell_id, row_idx)),
                            &table_hover_id,
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        let dig_col = if dig == "-" {
                            palette.text_muted
                        } else {
                            palette.text_primary
                        };
                        let lbl = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(dig)
                                        .monospace()
                                        .size(metrics::FONT_XS)
                                        .color(dig_col),
                                )
                                .truncate()
                                .selectable(false),
                            )
                            .on_hover_text(dig);
                        bind_audit_cell(
                            resp,
                            lbl.hovered(),
                            row_idx,
                            item,
                            &mut next_hovered,
                            actions,
                        );
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            palette,
                            egui::Id::new(("aud_det", view.shell_id, row_idx)),
                            &table_hover_id,
                            is_sel,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        let det_col = if det == "-" {
                            palette.text_muted
                        } else {
                            palette.text_primary
                        };
                        let det_w = (ui.available_width() - 8.0).max(24.0);
                        let lbl = ui
                            .allocate_ui_with_layout(
                                Vec2::new(det_w, metrics::TABLE_ROW_H),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(det_preview.as_ref())
                                                .size(metrics::FONT_SM)
                                                .color(det_col),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    )
                                },
                            )
                            .inner
                            .on_hover_text(det);
                        bind_audit_cell(
                            resp,
                            lbl.hovered(),
                            row_idx,
                            item,
                            &mut next_hovered,
                            actions,
                        );
                    });
                });
            });

        if view.filtered.is_empty() {
            let msg = if view.entries_empty {
                "当前目标暂无操作审计记录"
            } else {
                "当前筛选条件下无匹配审计记录"
            };
            wb_empty_table_hint(ui, palette, msg);
        }
    });

    set_table_hovered_row(ui, &table_hover_id, next_hovered);
}

fn render_audit_detail_panel(
    ui: &mut Ui,
    palette: &Palette,
    ctx: &mut AuditSplitCtx<'_>,
    bottom_h: f32,
) {
    ui.painter()
        .rect_filled(ui.max_rect(), CornerRadius::ZERO, palette.bg_surface);
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    let sel = ctx.selected;
    let ok = is_audit_ok(&sel.result_status);
    let status_col = if ok { palette.success } else { palette.danger };
    let status_txt = if ok { "成功" } else { "失败" };
    let ts_text = format_timestamp_str(Some(&sel.ts));

    toolbar_strip(ui, palette, metrics::SUB_BAR_H, |ui| {
        ui.horizontal(|ui| {
            let total_w = ui.available_width();
            let actions_w = 128.0_f32.min(total_w * 0.45);
            let meta_w = (total_w - actions_w - 6.0).max(60.0);
            ui.allocate_ui_with_layout(
                Vec2::new(meta_w, metrics::CONTROL_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(format!("#{}", sel.id))
                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(&sel.action)
                                .monospace()
                                .size(metrics::FONT_SM)
                                .color(palette.accent_text),
                        )
                        .truncate()
                        .selectable(false),
                    )
                    .on_hover_text(&sel.action);
                    let (dot_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(dot_rect.center(), 3.5, status_col);
                    ui.label(
                        RichText::new(status_txt)
                            .font(theme::semibold_font_for(ui, metrics::FONT_XS))
                            .color(status_col),
                    )
                    .on_hover_text(&sel.result_status);
                    ui.label(
                        RichText::new("·")
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("操作人: {}", sel.actor))
                                .size(metrics::FONT_XS)
                                .color(palette.text_muted),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    ui.label(
                        RichText::new("·")
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(&ts_text)
                                .monospace()
                                .size(metrics::FONT_XS)
                                .color(palette.text_muted),
                        )
                        .truncate()
                        .selectable(false),
                    );
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ghost_button(ui, palette, "×", false)
                    .on_hover_text("关闭详情 (Esc)")
                    .clicked()
                {
                    ctx.actions.close_detail = true;
                }
                if secondary_button(ui, palette, "复制 JSON")
                    .on_hover_text("复制结构化 JSON")
                    .clicked()
                {
                    ctx.actions.copy_req = Some(audit_entry_to_pretty_json(sel));
                }
            });
        });
    });

    let digest_opt = sel
        .params_digest
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(digest) = digest_opt {
        toolbar_strip(ui, palette, metrics::SUB_BAR_H, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("参数摘要")
                        .font(theme::semibold_font_for(ui, metrics::FONT_XS))
                        .color(palette.text_muted),
                );
                let copy_w = 72.0_f32;
                let field_w = (ui.available_width() - copy_w - 8.0).max(80.0);
                let mut ro_digest = digest;
                ui.add(
                    egui::TextEdit::singleline(&mut ro_digest)
                        .id(egui::Id::new(("audit_params_digest", ctx.shell_id, sel.id)))
                        .font(egui::FontId::monospace(metrics::FONT_XS))
                        .text_color(palette.text_primary)
                        .frame(false)
                        .vertical_align(egui::Align::Center)
                        .desired_width(field_w),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ghost_button(ui, palette, "复制摘要", false)
                        .on_hover_text("复制参数摘要")
                        .clicked()
                    {
                        ctx.actions.copy_req = Some(digest.to_string());
                    }
                });
            });
        });
    }

    let header_rows_h = metrics::SUB_BAR_H
        + if digest_opt.is_some() {
            metrics::SUB_BAR_H
        } else {
            0.0
        }
        + 2.0;
    let code_id = format!("audit_detail_code_{}_{}", ctx.shell_id, sel.id);
    let code_h = (bottom_h - header_rows_h).max(90.0);
    numbered_workbench_code_area_with_lang(
        ui,
        palette,
        &code_id,
        &mut ctx.detail_body,
        ctx.detail_lang,
        false,
        code_h,
    );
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
                    if let Some(updated) = st
                        .selected_entry
                        .as_ref()
                        .and_then(|sel| list.iter().find(|e| e.id == sel.id))
                        .cloned()
                    {
                        st.selected_entry = Some(updated);
                    }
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

    let focus_search = ui.input_mut(|i| {
        i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
            || i.consume_key(egui::Modifiers::CTRL, egui::Key::F)
    });

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id);
        let loading = st.pending.is_some();
        let actors = collect_distinct_actors(&st.entries);
        let action_prefixes = collect_distinct_action_prefixes(&st.entries);
        let compact = ui.available_width() < 860.0;
        let search_w = if compact { 108.0 } else { 156.0 };
        let actor_w = if compact { 82.0 } else { 102.0 };
        let action_w = if compact { 82.0 } else { 100.0 };
        let status_w = if compact { 76.0 } else { 88.0 };
        let limit_w = if compact { 80.0 } else { 92.0 };

        ui.horizontal(|ui| {
            let search_id = egui::Id::new(("audit_search_input", shell_id));
            let search_resp = ui
                .add(
                    egui::TextEdit::singleline(&mut st.filter_text)
                        .id(search_id)
                        .desired_width(search_w)
                        .vertical_align(egui::Align::Center)
                        .hint_text("搜索操作人 / 动作 / 详情"),
                )
                .on_hover_text("搜索操作人 / 动作 / 详情 (Ctrl+F)");
            if focus_search {
                search_resp.request_focus();
            }
            if search_resp.has_focus()
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                if !st.filter_text.is_empty() {
                    st.filter_text.clear();
                } else {
                    search_resp.surrender_focus();
                }
            }

            let actor_lbl = if st.actor_filter.is_empty() {
                "全部操作人".to_string()
            } else {
                format!("操作人: {}", st.actor_filter)
            };
            egui::ComboBox::from_id_salt(("audit_actor_filter", shell_id))
                .selected_text(actor_lbl)
                .width(actor_w)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.actor_filter, String::new(), "全部操作人");
                    if !st.actor_filter.is_empty() && !actors.iter().any(|a| a == &st.actor_filter)
                    {
                        let cur = st.actor_filter.clone();
                        ui.selectable_value(&mut st.actor_filter, cur.clone(), &cur);
                    }
                    for actor in &actors {
                        ui.selectable_value(&mut st.actor_filter, actor.clone(), actor);
                    }
                });

            let action_lbl = if st.action_filter.is_empty() {
                "全部动作".to_string()
            } else {
                format!("动作: {}", st.action_filter)
            };
            egui::ComboBox::from_id_salt(("audit_action_filter", shell_id))
                .selected_text(action_lbl)
                .width(action_w)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.action_filter, String::new(), "全部动作");
                    if !st.action_filter.is_empty()
                        && !action_prefixes.iter().any(|p| p == &st.action_filter)
                    {
                        let cur = st.action_filter.clone();
                        ui.selectable_value(&mut st.action_filter, cur.clone(), &cur);
                    }
                    for pfx in &action_prefixes {
                        ui.selectable_value(&mut st.action_filter, pfx.clone(), pfx);
                    }
                });

            let status_lbl = match st.status_filter {
                AuditStatusFilter::All => "全部状态",
                AuditStatusFilter::Ok => "状态: 成功",
                AuditStatusFilter::Failed => "状态: 失败",
            };
            egui::ComboBox::from_id_salt(("audit_status_filter", shell_id))
                .selected_text(status_lbl)
                .width(status_w)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.status_filter, AuditStatusFilter::All, "全部状态");
                    ui.selectable_value(&mut st.status_filter, AuditStatusFilter::Ok, "成功");
                    ui.selectable_value(&mut st.status_filter, AuditStatusFilter::Failed, "失败");
                });

            let prev_limit = st.limit;
            egui::ComboBox::from_id_salt(("audit_limit", shell_id))
                .selected_text(format!("最近 {} 条", st.limit))
                .width(limit_w)
                .show_ui(ui, |ui| {
                    for &opt in LIMIT_OPTIONS {
                        ui.selectable_value(&mut st.limit, opt, format!("最近 {opt} 条"));
                    }
                });
            if st.limit != prev_limit {
                do_refresh = true;
            }

            let has_filters = !st.filter_text.is_empty()
                || !st.actor_filter.is_empty()
                || !st.action_filter.is_empty()
                || st.status_filter != AuditStatusFilter::All;
            if ui
                .add_enabled_ui(has_filters, |ui| secondary_button(ui, &palette, "重置"))
                .inner
                .on_hover_text("重置所有筛选条件")
                .clicked()
            {
                st.filter_text.clear();
                st.actor_filter.clear();
                st.action_filter.clear();
                st.status_filter = AuditStatusFilter::All;
            }

            let filtered_count = filter_audit_multi(
                &st.entries,
                &st.filter_text,
                &st.actor_filter,
                &st.action_filter,
                st.status_filter,
            )
            .len();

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
                if ui.available_width() >= 74.0 {
                    ui.checkbox(&mut st.auto_refresh, "5s 自动")
                        .on_hover_text("每 5 秒自动刷新");
                }
                if ui.available_width() >= 74.0 {
                    ui.label(
                        RichText::new(format!("共 {filtered_count} / {} 条", st.entries.len()))
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    );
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

    let (
        entries,
        filter_q,
        actor_f,
        action_f,
        status_f,
        sort_col,
        sort_asc,
        mut selected,
        user_dismissed_detail,
    ) = {
        let st = state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id);
        (
            st.entries.clone(),
            st.filter_text.clone(),
            st.actor_filter.clone(),
            st.action_filter.clone(),
            st.status_filter,
            st.sort_col,
            st.sort_asc,
            st.selected_entry.clone(),
            st.user_dismissed_detail,
        )
    };

    let mut filtered = filter_audit_multi(&entries, &filter_q, &actor_f, &action_f, status_f);
    filtered.sort_by(|a, b| {
        let ord = match sort_col {
            AuditSortCol::Id => a.id.cmp(&b.id),
            AuditSortCol::Time => a.ts.cmp(&b.ts).then_with(|| a.id.cmp(&b.id)),
        };
        if sort_asc {
            ord
        } else {
            ord.reverse()
        }
    });

    let mut nav_scroll_row: Option<usize> = None;
    let mut selection_changed = false;
    let mut next_dismissed = user_dismissed_detail;

    if selected.is_none() && !user_dismissed_detail && !filtered.is_empty() {
        selected = Some(filtered[0].clone());
        selection_changed = true;
    }

    let popup_open = ui.memory(|m| m.any_popup_open());
    if !ui.ctx().wants_keyboard_input() && !popup_open {
        if selected.is_some()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            selected = None;
            selection_changed = true;
            next_dismissed = true;
        } else if !filtered.is_empty() {
            let down = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
            let up =
                !down && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
            if up || down {
                let cur_idx = selected
                    .as_ref()
                    .and_then(|sel| filtered.iter().position(|e| e.id == sel.id));
                let next_idx = match (cur_idx, down) {
                    (Some(idx), true) => (idx + 1).min(filtered.len() - 1),
                    (Some(idx), false) => idx.saturating_sub(1),
                    (None, true) => 0,
                    (None, false) => filtered.len().saturating_sub(1),
                };
                selected = Some(filtered[next_idx].clone());
                selection_changed = true;
                next_dismissed = false;
                nav_scroll_row = Some(next_idx);
            }
        }
    }

    let detail_view: Option<(String, CodeLang)> = selected.as_ref().map(|sel| {
        let st = state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id);
        let cache_hit = st
            .detail_cache_key
            .as_ref()
            .is_some_and(|(id, raw)| *id == sel.id && raw == &sel.detail);
        if !cache_hit {
            let (body, lang) = format_audit_detail_body(sel.detail.as_deref());
            st.detail_cache_key = Some((sel.id, sel.detail.clone()));
            st.detail_cache_body = body;
            st.detail_cache_lang = lang;
        }
        (st.detail_cache_body.clone(), st.detail_cache_lang)
    });

    let mut actions = AuditRenderActions::default();

    if let (Some(sel), Some((detail_body, detail_lang))) = (selected.as_ref(), detail_view) {
        let mut split_ctx = AuditSplitCtx {
            shell_id,
            entries_empty: entries.is_empty(),
            filtered: &filtered,
            selected: sel,
            sort_col,
            sort_asc,
            nav_scroll_row,
            detail_body,
            detail_lang,
            actions: &mut actions,
        };
        let spec = SplitPaneSpec::new(
            egui::Id::new(("audit_split_v", shell_id)),
            0.56,
            120.0,
            120.0,
        );
        split_vertical_panes_resizable(
            ui,
            &palette,
            spec,
            &mut split_ctx,
            |ui, ctx, top_h| {
                let view = AuditTableView {
                    shell_id: ctx.shell_id,
                    entries_empty: ctx.entries_empty,
                    filtered: ctx.filtered,
                    selected_id: Some(ctx.selected.id),
                    sort_col: ctx.sort_col,
                    sort_asc: ctx.sort_asc,
                    nav_scroll_row: ctx.nav_scroll_row,
                    pane_h: top_h,
                };
                render_audit_table(ui, &palette, &view, ctx.actions);
            },
            |ui, ctx, bottom_h| {
                render_audit_detail_panel(ui, &palette, ctx, bottom_h);
            },
        );
    } else {
        let full_h = ui.available_height().max(120.0);
        let view = AuditTableView {
            shell_id,
            entries_empty: entries.is_empty(),
            filtered: &filtered,
            selected_id: None,
            sort_col,
            sort_asc,
            nav_scroll_row,
            pane_h: full_h,
        };
        render_audit_table(ui, &palette, &view, &mut actions);
    }

    {
        let st = state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id);
        if let Some(sel_item) = actions.next_selected {
            st.selected_entry = Some(sel_item);
            st.user_dismissed_detail = false;
        } else if actions.close_detail {
            st.selected_entry = None;
            st.user_dismissed_detail = true;
        } else if selection_changed {
            st.selected_entry = selected;
            st.user_dismissed_detail = next_dismissed;
        }
        if let Some(col) = actions.toggle_sort {
            if st.sort_col == col {
                st.sort_asc = !st.sort_asc;
            } else {
                st.sort_col = col;
                st.sort_asc = false;
            }
        }
        if let Some(actor) = actions.filter_actor {
            st.actor_filter = actor;
        }
        if let Some(action) = actions.filter_action {
            st.action_filter = action;
        }
    }

    if let Some(txt) = actions.copy_req {
        copy_to_clipboard(ui.ctx(), &txt);
        state.toast_info("已复制到剪贴板");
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
