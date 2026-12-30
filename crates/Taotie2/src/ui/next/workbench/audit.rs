//! AuditTab: target-scoped audit trail with multi-dimensional filtering, sortable
//! table, and a resizable bottom detail panel (cpui port).

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use cpui::{Key, Shortcut, Sort, SortDirection, TableColumn, Ui};

use crate::backend::{AuditEntry, PendingResult};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::next::theme::{metrics, Palette};
use crate::ui::next::workbench::common::{
    format_timestamp_str, pretty_json, take_tab_refresh, wb_empty_table_hint, workbench_toolbar,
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
    split_h: f32,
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
            split_h: 0.0,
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

fn format_audit_detail_body(detail: Option<&str>) -> String {
    let raw = detail.unwrap_or("").trim();
    if raw.is_empty() {
        return "(无详情)".to_string();
    }
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(val) if val.is_object() || val.is_array() => pretty_json(&val),
        _ => raw.to_string(),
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
    sort_update: Option<(AuditSortCol, bool)>,
    close_detail: bool,
    filter_actor: Option<String>,
    filter_action: Option<String>,
    copy_req: Option<String>,
}

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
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

    let focus_search = ui.shortcut_pressed(Shortcut::command('f'));

    workbench_toolbar(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<AuditTabState>(shell_id);
                let loading = st.pending.is_some();
                let actors = collect_distinct_actors(&st.entries);
                let action_prefixes = collect_distinct_action_prefixes(&st.entries);

                let search_resp = ui
                    .text_input(&mut st.filter_text)
                    .w(156.0)
                    .small()
                    .placeholder("搜索操作人 / 动作 / 详情")
                    .tooltip("搜索操作人 / 动作 / 详情 (Ctrl+F)")
                    .response();
                if focus_search {
                    ui.focus(&search_resp);
                }
                if search_resp.focused()
                    && !st.filter_text.is_empty()
                    && ui.key_pressed(Key::Escape)
                {
                    st.filter_text.clear();
                }

                let mut actor_opts: Vec<(String, String)> =
                    vec![(String::new(), "全部操作人".to_string())];
                if !st.actor_filter.is_empty() && !actors.contains(&st.actor_filter) {
                    let cur = st.actor_filter.clone();
                    actor_opts.push((cur.clone(), format!("操作人: {cur}")));
                }
                for actor in &actors {
                    actor_opts.push((actor.clone(), format!("操作人: {actor}")));
                }
                ui.combobox(&mut st.actor_filter, &actor_opts)
                    .w(102.0)
                    .small();

                let mut action_opts: Vec<(String, String)> =
                    vec![(String::new(), "全部动作".to_string())];
                if !st.action_filter.is_empty()
                    && !action_prefixes.contains(&st.action_filter)
                {
                    let cur = st.action_filter.clone();
                    action_opts.push((cur.clone(), format!("动作: {cur}")));
                }
                for pfx in &action_prefixes {
                    action_opts.push((pfx.clone(), format!("动作: {pfx}")));
                }
                ui.combobox(&mut st.action_filter, &action_opts)
                    .w(100.0)
                    .small();

                let status_opts = [
                    (AuditStatusFilter::All, "全部状态"),
                    (AuditStatusFilter::Ok, "状态: 成功"),
                    (AuditStatusFilter::Failed, "状态: 失败"),
                ];
                ui.select(&mut st.status_filter, &status_opts)
                    .w(88.0)
                    .small();

                let prev_limit = st.limit;
                let limit_opts: Vec<(usize, String)> = LIMIT_OPTIONS
                    .iter()
                    .map(|&n| (n, format!("最近 {n} 条")))
                    .collect();
                ui.select(&mut st.limit, &limit_opts).w(92.0).small();
                if st.limit != prev_limit {
                    do_refresh = true;
                }

                let has_filters = !st.filter_text.is_empty()
                    || !st.actor_filter.is_empty()
                    || !st.action_filter.is_empty()
                    || st.status_filter != AuditStatusFilter::All;
                if ui
                    .button("重置")
                    .outline()
                    .small()
                    .disabled(!has_filters)
                    .tooltip("重置所有筛选条件")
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

                ui.spacer();
                if loading {
                    ui.spinner();
                }
                if ui
                    .button("刷新")
                    .primary()
                    .small()
                    .disabled(loading)
                    .clicked()
                {
                    do_refresh = true;
                }
                ui.checkbox(&mut st.auto_refresh, "5s 自动")
                    .tooltip("每 5 秒自动刷新");
                ui.text(format!("共 {filtered_count} / {} 条", st.entries.len()))
                    .text_sm()
                    .text_color(palette.text_muted);
            });
    });

    let err_copy = state
        .workbench_store
        .get::<AuditTabState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        let mut closed = false;
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .px(12)
            .py(4)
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
                .get_or_default::<AuditTabState>(shell_id)
                .error = None;
        }
        components::hline(ui, &palette);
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

    let mut selection_changed = false;
    let mut next_dismissed = user_dismissed_detail;
    if selected.is_none() && !user_dismissed_detail && !filtered.is_empty() {
        selected = Some(filtered[0].clone());
        selection_changed = true;
    }

    if selected.is_some() && ui.key_pressed(Key::Escape) {
        selected = None;
        selection_changed = true;
        next_dismissed = true;
    }

    let detail_body = selected
        .as_ref()
        .map(|sel| {
            let st = state
                .workbench_store
                .get_or_default::<AuditTabState>(shell_id);
            let cache_hit = st
                .detail_cache_key
                .as_ref()
                .is_some_and(|(id, raw)| *id == sel.id && raw == &sel.detail);
            if !cache_hit {
                let body = format_audit_detail_body(sel.detail.as_deref());
                st.detail_cache_key = Some((sel.id, sel.detail.clone()));
                st.detail_cache_body = body;
            }
            st.detail_cache_body.clone()
        })
        .unwrap_or_default();

    let entries_empty = entries.is_empty();
    let mut actions = AuditRenderActions::default();
    let selected_id = selected.as_ref().map(|e| e.id);
    let mut selected_row: Option<usize> = selected_id
        .and_then(|id| filtered.iter().position(|e| e.id == id));

    if let Some(sel) = selected.clone() {
        let (_, win_h) = ui.window_size();
        let default_split = ((win_h - 62.0 - metrics::TOOLBAR_H) * 0.56).max(140.0);
        let mut split_h = {
            let st = state
                .workbench_store
                .get_or_default::<AuditTabState>(shell_id);
            if st.split_h <= 0.0 {
                st.split_h = default_split;
            }
            st.split_h
        };
        let mut detail_buf = detail_body;
        let mut close_detail = false;
        let mut copy_req: Option<String> = None;
        {
            ui.resizable(&mut split_h)
                .vertical()
                .min(120.0)
                .min_rest(120.0)
                .first(|ui| {
                    ui.column().fill().children(|ui| {
                        render_audit_table(
                            ui,
                            &palette,
                            shell_id,
                            &filtered,
                            entries_empty,
                            &mut selected_row,
                            selected_id,
                            sort_col,
                            sort_asc,
                            &mut actions,
                        );
                    });
                })
                .second(|ui| {
                    render_audit_detail(
                        ui,
                        &palette,
                        &sel,
                        &mut detail_buf,
                        &mut close_detail,
                        &mut copy_req,
                    );
                });
        }
        if close_detail {
            actions.close_detail = true;
        }
        if let Some(req) = copy_req {
            actions.copy_req = Some(req);
        }
        state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id)
            .split_h = split_h;
    } else {
        ui.column().fill().children(|ui| {
            render_audit_table(
                ui,
                &palette,
                shell_id,
                &filtered,
                entries_empty,
                &mut selected_row,
                selected_id,
                sort_col,
                sort_asc,
                &mut actions,
            );
        });
    }

    // Apply table selection.
    if selected_row != selected_id.and_then(|id| filtered.iter().position(|e| e.id == id)) {
        if let Some(i) = selected_row {
            if let Some(entry) = filtered.get(i) {
                actions_close_select(&mut selected, (*entry).clone());
                selection_changed = false;
                next_dismissed = false;
            }
        }
    }

    {
        let st = state
            .workbench_store
            .get_or_default::<AuditTabState>(shell_id);
        if let Some((col, asc)) = actions.sort_update {
            st.sort_col = col;
            st.sort_asc = asc;
        }
        if actions.close_detail {
            st.selected_entry = None;
            st.user_dismissed_detail = true;
        } else if selection_changed {
            st.selected_entry = selected;
            st.user_dismissed_detail = next_dismissed;
        } else if selected.is_some() {
            st.selected_entry = selected;
            st.user_dismissed_detail = false;
        }
        if let Some(actor) = actions.filter_actor {
            st.actor_filter = actor;
        }
        if let Some(action) = actions.filter_action {
            st.action_filter = action;
        }
    }

    if let Some(txt) = actions.copy_req {
        ui.copy_text(txt);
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
        ui.request_repaint_after(Duration::from_secs(5));
    }
}

fn actions_close_select(selected: &mut Option<AuditEntry>, entry: AuditEntry) {
    *selected = Some(entry);
}

#[allow(clippy::too_many_arguments)]
fn render_audit_table(
    ui: &mut Ui<'_>,
    palette: &Palette,
    shell_id: &str,
    filtered: &[&AuditEntry],
    entries_empty: bool,
    selected_row: &mut Option<usize>,
    _selected_id: Option<i64>,
    sort_col: AuditSortCol,
    sort_asc: bool,
    actions: &mut AuditRenderActions,
) {
    if filtered.is_empty() {
        let msg = if entries_empty {
            "当前目标暂无操作审计记录"
        } else {
            "当前筛选条件下无匹配审计记录"
        };
        wb_empty_table_hint(ui, palette, msg);
        return;
    }

    let columns = [
        TableColumn::new("ID").w(64.0).sortable(),
        TableColumn::new("时间").w(152.0).sortable(),
        TableColumn::new("操作人").w(84.0),
        TableColumn::new("动作").w(148.0),
        TableColumn::new("状态").w(72.0),
        TableColumn::new("参数摘要").w(120.0),
        TableColumn::new("详情").w_fill(),
    ];

    let sort_index = match sort_col {
        AuditSortCol::Id => 0,
        AuditSortCol::Time => 1,
    };
    let mut sort: Option<Sort> = Some(if sort_asc {
        Sort::ascending(sort_index)
    } else {
        Sort::descending(sort_index)
    });

    let table = ui
        .table(&columns, filtered.len())
        .row_height(metrics::TABLE_ROW_H)
        .h_fill()
        .selected(selected_row)
        .sort(&mut sort)
        .show(|row, i| {
            let item = filtered[i];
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
            let row_resp = row.response();

            row.cell(|ui| {
                ui.context_menu(&row_resp).children(|ui| {
                    if ui.menu_item("复制 JSON").clicked() {
                        actions.copy_req = Some(audit_entry_to_pretty_json(item));
                    }
                    if ui.menu_item("复制详情").clicked() {
                        actions.copy_req = Some(item.detail.clone().unwrap_or_default());
                    }
                    ui.menu_separator();
                    if ui.menu_item("按操作人筛选").clicked() {
                        actions.filter_actor = Some(item.actor.clone());
                    }
                    if ui.menu_item("按动作筛选").clicked() {
                        actions.filter_action = Some(action_category_prefix(&item.action).to_string());
                    }
                });
                ui.text(item.id.to_string())
                    .mono()
                    .text_sm()
                    .text_color(palette.text_muted);
            });

            row.text(ts.as_str()).mono().text_sm().truncate();
            row.text(item.actor.as_str()).text_sm().truncate();
            row.text(item.action.as_str())
                .mono()
                .text_sm()
                .text_color(palette.accent_text)
                .truncate();

            let ok = is_audit_ok(&item.result_status);
            let (status_txt, status_color) = if ok {
                ("成功", palette.success)
            } else {
                ("失败", palette.danger)
            };
            row.cell(|ui| {
                ui.row().gap(5).items_center().children(|ui| {
                    ui.row().size(6.0, 6.0).rounded_full().bg(status_color);
                    ui.text(status_txt)
                        .text_sm()
                        .font_semibold()
                        .text_color(status_color);
                });
            });
            row.text(dig).mono().text_sm().muted().truncate();
            row.text(det_preview.as_ref()).text_sm().muted().truncate();
            row.tooltip(format!("{}\n{}", item.action, det));
        });

    if table.sort_changed() {
        if let Some(s) = sort {
            let col = if s.column == 0 {
                AuditSortCol::Id
            } else {
                AuditSortCol::Time
            };
            actions.sort_update = Some((col, s.direction == SortDirection::Ascending));
        }
    }
    let _ = shell_id;
}

fn render_audit_detail(
    ui: &mut Ui<'_>,
    palette: &Palette,
    sel: &AuditEntry,
    detail_body: &mut String,
    close_detail: &mut bool,
    copy_req: &mut Option<String>,
) {
    let ok = is_audit_ok(&sel.result_status);
    let (status_txt, status_color) = if ok {
        ("成功", palette.success)
    } else {
        ("失败", palette.danger)
    };
    let ts_text = format_timestamp_str(Some(&sel.ts));

    ui.column()
        .fill()
        .bg(palette.bg_surface)
        .gap(0)
        .children(|ui| {
            ui.column()
                .w_fill()
                .h(metrics::SUB_BAR_H)
                .px(8)
                .children(|ui| {
                    ui.row().fill().items_center().gap(6).children(|ui| {
                        ui.text(format!("#{}", sel.id))
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_primary);
                        ui.text(sel.action.as_str())
                            .mono()
                            .text_sm()
                            .text_color(palette.accent_text)
                            .truncate()
                            .w(220.0)
                            .tooltip(sel.action.clone());
                        ui.row().size(7.0, 7.0).rounded_full().bg(status_color);
                        ui.text(status_txt)
                            .text_sm()
                            .font_semibold()
                            .text_color(status_color)
                            .tooltip(sel.result_status.clone());
                        ui.text("·").text_sm().muted();
                        ui.text(format!("操作人: {}", sel.actor))
                            .text_sm()
                            .text_color(palette.text_muted)
                            .truncate();
                        ui.text("·").text_sm().muted();
                        ui.text(ts_text.as_str())
                            .mono()
                            .text_sm()
                            .text_color(palette.text_muted);
                        ui.spacer();
                        if ui
                            .button("×")
                            .ghost()
                            .small()
                            .w(22.0)
                            .tooltip("关闭详情 (Esc)")
                            .clicked()
                        {
                            *close_detail = true;
                        }
                        if ui
                            .button("复制 JSON")
                            .outline()
                            .small()
                            .tooltip("复制结构化 JSON")
                            .clicked()
                        {
                            *copy_req = Some(audit_entry_to_pretty_json(sel));
                        }
                    });
                });
            components::hline(ui, palette);
            let digest_opt = sel
                .params_digest
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(digest) = digest_opt {
                let mut digest_buf = digest.to_string();
                let mut copy_digest = false;
                ui.column()
                    .w_fill()
                    .h(metrics::SUB_BAR_H)
                    .px(8)
                    .children(|ui| {
                        ui.row().fill().items_center().gap(6).children(|ui| {
                            ui.text("参数摘要")
                                .text_sm()
                                .font_semibold()
                                .text_color(palette.text_muted);
                            ui.text_input(&mut digest_buf)
                                .mono()
                                .small()
                                .unframed()
                                .read_only()
                                .w_fill();
                            if ui.button("复制摘要").ghost().small().clicked() {
                                copy_digest = true;
                            }
                        });
                    });
                if copy_digest {
                    *copy_req = Some(digest.to_string());
                }
                components::hline(ui, palette);
            }
            ui.column()
                .fill()
                .bg(palette.code_bg)
                .children(|ui| {
                    code_editor::render(
                        ui,
                        palette,
                        "audit_detail_editor",
                        detail_body,
                        CodeLang::Auto,
                        false,
                        false,
                        true,
                        "",
                    );
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: i64, actor: &str, action: &str, status: &str, detail: Option<&str>) -> AuditEntry {
        AuditEntry {
            id,
            ts: "2026-01-01T00:00:00Z".into(),
            actor: actor.into(),
            shell_id: Some("shell-1".into()),
            action: action.into(),
            params_digest: None,
            result_status: status.into(),
            detail: detail.map(str::to_string),
        }
    }

    #[test]
    fn multi_filter_matches_actor_action_prefix_and_status() {
        let entries = vec![
            entry(1, "admin", "shell.cmd", "ok", Some("{\"cmd\":\"whoami\"}")),
            entry(2, "guest", "file.list", "error", None),
            entry(3, "admin", "file.read", "ok", None),
        ];
        assert_eq!(
            filter_audit_multi(&entries, "", "", "", AuditStatusFilter::All).len(),
            3
        );
        assert_eq!(
            filter_audit_multi(&entries, "", "admin", "", AuditStatusFilter::All).len(),
            2
        );
        assert_eq!(
            filter_audit_multi(&entries, "", "", "file", AuditStatusFilter::All).len(),
            2
        );
        assert_eq!(
            filter_audit_multi(&entries, "", "", "", AuditStatusFilter::Failed).len(),
            1
        );
        assert_eq!(
            filter_audit_multi(&entries, "whoami", "", "", AuditStatusFilter::All).len(),
            1
        );
    }

    #[test]
    fn detail_body_formats_json_and_plain_text() {
        assert_eq!(format_audit_detail_body(None), "(无详情)");
        let json = format_audit_detail_body(Some("{\"a\":1}"));
        assert!(json.contains("\"a\": 1"));
        assert_eq!(
            format_audit_detail_body(Some("  plain text  ")),
            "plain text"
        );
    }
}
