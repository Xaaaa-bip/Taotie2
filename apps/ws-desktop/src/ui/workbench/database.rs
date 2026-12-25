//! DatabaseTab: resizable `220px` left connection/schema tree (`split_two_panes_resizable`),
//! right workspace with single-row `TOOLBAR_H` connection bar and `split_vertical_panes_resizable`
//! (TOP `148px` SQL editor `96..=320px` + BOTTOM full-height sortable result grid / JSON code view).

use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::time::Instant;

use base64::Engine as _;

use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Key, Layout, Margin, Modifiers, Order, RichText,
    Stroke, Ui, Vec2,
};
use egui_extras::{Column, TableBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::backend::{PendingResult, PluginExecuteResponse};
use crate::ui::components::{
    copy_to_clipboard, error_banner, ghost_button, highlight_code_layout_job, hline, icon_button,
    paint_icon, paint_icon_in_rect, primary_button, secondary_button, set_table_hovered_row,
    toolbar_strip, underline_tab, vline, CodeLang, IconKind,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::theme::{self, metrics, Palette};
use crate::ui::workbench::common::{
    build_module_params, numbered_workbench_code_area_with_lang, pretty_json,
    split_two_panes_resizable, split_vertical_panes_resizable, take_tab_refresh,
    wb_empty_table_hint, wb_header_cell, wb_sortable_header_cell, wb_table_cell_bg_hover,
    workbench_table_frame, SplitPaneSpec,
};

const SQL_HISTORY_MAX: usize = 20;
const ROW_NUM_COL_W: f32 = 38.0;

const SQL_EXAMPLES: &[(&str, &str)] = &[
    ("SELECT 1", "SELECT 1;"),
    ("查看版本", "SELECT version();"),
    ("MySQL 列出数据库", "SHOW DATABASES;"),
    ("MySQL 列出数据表", "SHOW TABLES;"),
    ("PostgreSQL 库列表", "SELECT datname FROM pg_database;"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DbConnConfig {
    #[serde(default)]
    name: String,
    driver: String,
    host: String,
    port: u16,
    database: String,
    username: String,
    password: String,
    charset: String,
    #[serde(default)]
    driver_dll_path: String,
}

impl Default for DbConnConfig {
    fn default() -> Self {
        Self {
            name: "默认 MySQL".to_string(),
            driver: "mysql".to_string(),
            host: "127.0.0.1".to_string(),
            port: 3306,
            database: String::new(),
            username: "root".to_string(),
            password: String::new(),
            charset: "utf8mb4".to_string(),
            driver_dll_path: String::new(),
        }
    }
}

impl DbConnConfig {
    fn display_name(&self) -> String {
        if !self.name.trim().is_empty() {
            self.name.trim().to_string()
        } else {
            format!("{} ({}:{})", self.driver, self.host, self.port)
        }
    }
}

fn conn_value(cfg: &DbConnConfig) -> Value {
    let mut v = serde_json::to_value(cfg).unwrap_or(Value::Null);
    let path = cfg.driver_dll_path.trim();
    if !path.is_empty() {
        if let Ok(bytes) = std::fs::read(path) {
            if let Some(obj) = v.as_object_mut() {
                obj.insert(
                    "driverDllBase64".to_string(),
                    Value::String(base64::engine::general_purpose::STANDARD.encode(&bytes)),
                );
                obj.insert(
                    "driverDllName".to_string(),
                    Value::String(
                        std::path::Path::new(path)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("provider.dll")
                            .to_string(),
                    ),
                );
            }
        }
    }
    v
}

enum TreeLoadKind {
    Databases(usize),
    Tables(usize, String),
}

struct DatabaseTabState {
    initialized: bool,
    configs: Vec<DbConnConfig>,
    active_idx: usize,
    expanded_cfgs: BTreeSet<usize>,
    expanded_dbs: BTreeSet<String>,
    dbs_by_cfg: BTreeMap<usize, Vec<String>>,
    tables_by_db: BTreeMap<String, Vec<String>>,
    tree_filter: String,
    selected_db: String,
    selected_table: Option<String>,
    selected_row_idx: Option<usize>,

    exec_mode: String,
    sql_query: String,
    sql_history: Vec<String>,
    result_filter: String,
    focus_result_filter: bool,
    raw_mode: bool,
    sort_col: Option<usize>,
    sort_asc: bool,
    result_value: Option<Value>,
    result_text: String,
    last_elapsed_ms: Option<u64>,
    error: Option<String>,

    cfg_modal_idx: Option<usize>,
    cfg_draft: DbConnConfig,
    cfg_show_password: bool,
    modal_test_status: Option<(bool, String)>,
    pending_modal_test: Option<PendingResult<Value>>,
    modal_test_started_at: Option<Instant>,

    pending_load_cfgs: Option<PendingResult<Option<String>>>,
    pending_load_legacy: Option<PendingResult<Option<String>>>,
    pending_save_cfgs: Option<PendingResult<()>>,
    pending_plugin_query: Option<PendingResult<PluginExecuteResponse>>,
    pending_module: Option<PendingResult<Value>>,
    pending_tree: Option<(TreeLoadKind, PendingResult<Value>)>,
    query_started_at: Option<Instant>,
}

impl DatabaseTabState {
    fn push_history(&mut self, sql: &str) {
        let trimmed = sql.trim();
        if trimmed.is_empty() {
            return;
        }
        self.sql_history.retain(|item| item != trimmed);
        self.sql_history.insert(0, trimmed.to_string());
        if self.sql_history.len() > SQL_HISTORY_MAX {
            self.sql_history.truncate(SQL_HISTORY_MAX);
        }
    }

    fn open_cfg_modal(&mut self, target_idx: usize, draft: DbConnConfig) {
        self.cfg_modal_idx = Some(target_idx);
        self.cfg_draft = draft;
        self.cfg_show_password = false;
        self.modal_test_status = None;
        self.pending_modal_test = None;
        self.modal_test_started_at = None;
    }

    fn close_cfg_modal(&mut self) {
        self.cfg_modal_idx = None;
        self.cfg_show_password = false;
        self.modal_test_status = None;
        self.pending_modal_test = None;
        self.modal_test_started_at = None;
    }
}

impl Default for DatabaseTabState {
    fn default() -> Self {
        let mut expanded_cfgs = BTreeSet::new();
        expanded_cfgs.insert(0);
        Self {
            initialized: false,
            configs: vec![DbConnConfig::default()],
            active_idx: 0,
            expanded_cfgs,
            expanded_dbs: BTreeSet::new(),
            dbs_by_cfg: BTreeMap::new(),
            tables_by_db: BTreeMap::new(),
            tree_filter: String::new(),
            selected_db: String::new(),
            selected_table: None,
            selected_row_idx: None,
            exec_mode: "select".to_string(),
            sql_query: "SELECT 1;".to_string(),
            sql_history: Vec::new(),
            result_filter: String::new(),
            focus_result_filter: false,
            raw_mode: false,
            sort_col: None,
            sort_asc: true,
            result_value: None,
            result_text: String::new(),
            last_elapsed_ms: None,
            error: None,
            cfg_modal_idx: None,
            cfg_draft: DbConnConfig::default(),
            cfg_show_password: false,
            modal_test_status: None,
            pending_modal_test: None,
            modal_test_started_at: None,
            pending_load_cfgs: None,
            pending_load_legacy: None,
            pending_save_cfgs: None,
            pending_plugin_query: None,
            pending_module: None,
            pending_tree: None,
            query_started_at: None,
        }
    }
}

pub fn extract_table(val: &Value) -> Option<(Vec<String>, Vec<Vec<String>>)> {
    let rows_val = val
        .get("rows")
        .or_else(|| val.get("data"))
        .or_else(|| val.get("records"))
        .and_then(Value::as_array)
        .or_else(|| val.as_array())?;

    if rows_val.is_empty() {
        return None;
    }

    if let Some(cols_arr) = val.get("columns").and_then(Value::as_array) {
        let cols: Vec<String> = cols_arr
            .iter()
            .filter_map(|c| c.as_str().map(ToString::to_string))
            .collect();
        let rows: Vec<Vec<String>> = rows_val
            .iter()
            .map(|r| {
                if let Some(arr) = r.as_array() {
                    arr.iter()
                        .map(|v| v.to_string().trim_matches('"').to_string())
                        .collect()
                } else if let Some(obj) = r.as_object() {
                    cols.iter()
                        .map(|c| {
                            obj.get(c)
                                .map(|v| v.to_string().trim_matches('"').to_string())
                                .unwrap_or_default()
                        })
                        .collect()
                } else {
                    vec![r.to_string()]
                }
            })
            .collect();
        if !cols.is_empty() {
            return Some((cols, rows));
        }
    }

    if let Some(first_obj) = rows_val.first().and_then(Value::as_object) {
        let cols: Vec<String> = first_obj.keys().cloned().collect();
        let rows: Vec<Vec<String>> = rows_val
            .iter()
            .filter_map(Value::as_object)
            .map(|obj| {
                cols.iter()
                    .map(|c| {
                        obj.get(c)
                            .map(|v| v.to_string().trim_matches('"').to_string())
                            .unwrap_or_default()
                    })
                    .collect()
            })
            .collect();
        if !cols.is_empty() {
            return Some((cols, rows));
        }
    }
    None
}

fn parse_string_list(val: &Value) -> Vec<String> {
    if let Some((_cols, rows)) = extract_table(val) {
        return rows
            .into_iter()
            .filter_map(|r| r.into_iter().next())
            .filter(|s| !s.trim().is_empty())
            .collect();
    }
    for key in ["databases", "tables", "items", "list", "data"] {
        if let Some(arr) = val.get(key).and_then(Value::as_array) {
            return arr
                .iter()
                .filter_map(|v| {
                    v.as_str().map(ToString::to_string).or_else(|| {
                        v.as_object()
                            .and_then(|o| o.values().next())
                            .and_then(Value::as_str)
                            .map(ToString::to_string)
                    })
                })
                .filter(|s| !s.trim().is_empty())
                .collect();
        }
    }
    if let Some(arr) = val.as_array() {
        return arr
            .iter()
            .filter_map(Value::as_str)
            .map(ToString::to_string)
            .collect();
    }
    Vec::new()
}

fn escape_csv_cell(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

struct DbRenderCtx<'a> {
    shell_id: &'a str,
    palette: Palette,
    state: &'a mut DesktopAppState,
    do_save_cfgs: bool,
    do_run_query: bool,
    do_run_module: Option<&'static str>,
    do_fetch_dbs: Option<usize>,
    do_fetch_tables: Option<(usize, String)>,
    export_csv_data: Option<(Vec<String>, Vec<Vec<String>>)>,
    copy_toast: Option<&'static str>,
}

fn build_preview_sql(driver: &str, table: &str) -> String {
    match driver.to_ascii_lowercase().as_str() {
        "mssql" => format!("SELECT TOP 100 * FROM {table};"),
        "oracle" | "dm" => format!("SELECT * FROM {table} WHERE ROWNUM <= 100;"),
        _ => format!("SELECT * FROM {table} LIMIT 100;"),
    }
}

fn build_count_sql(table: &str) -> String {
    format!("SELECT COUNT(*) AS total_rows FROM {table};")
}

fn build_ddl_sql(driver: &str, table: &str) -> String {
    let escaped = table.replace('\'', "''");
    match driver.to_ascii_lowercase().as_str() {
        "sqlite" => {
            format!("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = '{escaped}';")
        }
        "postgresql" | "kingbase" => format!(
            "SELECT column_name, data_type, is_nullable, column_default FROM information_schema.columns WHERE table_name = '{escaped}' ORDER BY ordinal_position;"
        ),
        "mssql" => format!(
            "SELECT COLUMN_NAME, DATA_TYPE, CHARACTER_MAXIMUM_LENGTH, IS_NULLABLE FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_NAME = '{escaped}' ORDER BY ORDINAL_POSITION;"
        ),
        "oracle" | "dm" => {
            format!("SELECT DBMS_METADATA.GET_DDL('TABLE', UPPER('{escaped}')) FROM DUAL;")
        }
        _ => format!("SHOW CREATE TABLE {table};"),
    }
}

fn is_null_cell(cell: &str) -> bool {
    cell.eq_ignore_ascii_case("null")
}

fn compare_db_cells(a: &str, b: &str) -> Ordering {
    let a_null = is_null_cell(a);
    let b_null = is_null_cell(b);
    if a_null && b_null {
        return Ordering::Equal;
    }
    if a_null {
        return Ordering::Greater;
    }
    if b_null {
        return Ordering::Less;
    }
    if let (Ok(fa), Ok(fb)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        if fa.is_finite() && fb.is_finite() {
            return fa.total_cmp(&fb);
        }
    }
    a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
}

fn display_text_units(s: &str) -> f32 {
    let mut units = 0.0_f32;
    for ch in s.chars().take(64) {
        units += if ch.is_ascii() { 1.0 } else { 1.85 };
    }
    units
}

fn compute_col_widths(
    cols: &[String],
    rows: &[Vec<String>],
    visible_indices: &[usize],
    avail_w: f32,
) -> Vec<f32> {
    let mut widths = Vec::with_capacity(cols.len());
    for (col_idx, col_name) in cols.iter().enumerate() {
        let header_w = display_text_units(col_name) * 7.8 + 34.0;
        let mut sample_w = 0.0_f32;
        for &row_i in visible_indices.iter().take(64) {
            if let Some(cell) = rows.get(row_i).and_then(|r| r.get(col_idx)) {
                let w = display_text_units(cell) * 7.4 + 22.0;
                if w > sample_w {
                    sample_w = w;
                }
            }
        }
        widths.push(header_w.max(sample_w).clamp(72.0, 280.0));
    }

    let total_w = ROW_NUM_COL_W + widths.iter().sum::<f32>();
    if avail_w.is_finite() && avail_w > total_w + 2.0 && !widths.is_empty() {
        let extra = (avail_w - total_w - 2.0) / (widths.len() as f32);
        for w in &mut widths {
            *w += extra;
        }
    }
    widths
}

fn schema_signature(cols: &[String]) -> u64 {
    let mut hasher = DefaultHasher::new();
    cols.len().hash(&mut hasher);
    for c in cols {
        c.hash(&mut hasher);
    }
    hasher.finish()
}

fn truncate_sql_preview(sql: &str, max_chars: usize) -> String {
    let single_line: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn format_modal_test_ok(val: &Value, ms: Option<u64>) -> (bool, String) {
    let explicit_fail = val.get("ok").and_then(Value::as_bool) == Some(false)
        || val.get("success").and_then(Value::as_bool) == Some(false);
    if explicit_fail {
        let reason = val
            .get("error")
            .or_else(|| val.get("message"))
            .or_else(|| val.get("msg"))
            .and_then(Value::as_str)
            .unwrap_or("连接测试未通过");
        return (false, format!("测试失败: {reason}"));
    }
    let msg = match ms {
        Some(elapsed) => format!("连接测试成功 ({elapsed} ms)"),
        None => "连接测试成功".to_string(),
    };
    (true, msg)
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let cfgs_key = format!("db.configs.{shell_id}");
    let legacy_key = format!("db.config.{shell_id}");
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Database);

    {
        let st = state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id);
        if !st.initialized || force_refresh {
            st.initialized = true;
            st.pending_load_cfgs = Some(backend.get_setting(&cfgs_key));
        }
    }

    let mut toast_ok: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut mark_online_ms: Option<Option<u64>> = None;
    {
        let st = state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_load_cfgs) {
            match res {
                Ok(Some(raw)) => {
                    if let Ok(list) = serde_json::from_str::<Vec<DbConnConfig>>(&raw) {
                        if !list.is_empty() {
                            st.configs = list;
                            st.active_idx = st.active_idx.min(st.configs.len() - 1);
                            st.selected_db = st.configs[st.active_idx].database.clone();
                        }
                    }
                }
                Ok(None) => {
                    st.pending_load_legacy = Some(backend.get_setting(&legacy_key));
                }
                Err(_) => {}
            }
        }
        if let Some(Ok(Some(raw))) = PendingResult::poll_slot(&mut st.pending_load_legacy) {
            if let Ok(cfg) = serde_json::from_str::<DbConnConfig>(&raw) {
                st.configs = vec![cfg];
                st.active_idx = 0;
                st.selected_db = st.configs[0].database.clone();
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_save_cfgs) {
            match res {
                Ok(()) => toast_ok = Some("数据库连接配置已保存".to_string()),
                Err(e) => toast_err = Some(format!("保存配置失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_plugin_query) {
            let ms = st
                .query_started_at
                .take()
                .map(|t| t.elapsed().as_millis() as u64);
            match res {
                Ok(resp) => {
                    mark_online_ms = Some(ms);
                    st.last_elapsed_ms = ms;
                    st.error = None;
                    st.selected_row_idx = None;
                    st.sort_col = None;
                    st.sort_asc = true;
                    st.result_text = pretty_json(&resp.result);
                    st.result_value = Some(resp.result);
                }
                Err(e) => {
                    let msg = format!("执行 SQL 失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_module) {
            let ms = st
                .query_started_at
                .take()
                .map(|t| t.elapsed().as_millis() as u64);
            match res {
                Ok(val) => {
                    mark_online_ms = Some(ms);
                    st.last_elapsed_ms = ms;
                    st.error = None;
                    st.selected_row_idx = None;
                    st.sort_col = None;
                    st.sort_asc = true;
                    st.result_text = pretty_json(&val);
                    st.result_value = Some(val);
                }
                Err(e) => {
                    let msg = format!("数据库模块调用失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_modal_test) {
            let ms = st
                .modal_test_started_at
                .take()
                .map(|t| t.elapsed().as_millis() as u64);
            match res {
                Ok(val) => {
                    mark_online_ms = Some(ms);
                    st.modal_test_status = Some(format_modal_test_ok(&val, ms));
                }
                Err(e) => {
                    st.modal_test_status = Some((false, format!("测试失败: {e}")));
                }
            }
        }
        if let Some((kind, mut pend)) = st.pending_tree.take() {
            if let Some(res) = pend.try_recv() {
                match (kind, res) {
                    (TreeLoadKind::Databases(idx), Ok(val)) => {
                        mark_online_ms = Some(None);
                        let list = parse_string_list(&val);
                        st.dbs_by_cfg.insert(idx, list);
                        st.expanded_cfgs.insert(idx);
                    }
                    (TreeLoadKind::Tables(idx, db), Ok(val)) => {
                        mark_online_ms = Some(None);
                        let list = parse_string_list(&val);
                        let key = format!("{idx}::{db}");
                        st.tables_by_db.insert(key.clone(), list);
                        st.expanded_dbs.insert(key);
                    }
                    (_, Err(e)) => {
                        toast_err = Some(format!("拉取数据库结构失败: {e}"));
                    }
                }
            } else {
                st.pending_tree = Some((kind, pend));
            }
        }
    }

    if let Some(ms_opt) = mark_online_ms {
        state.mark_shell_online(shell_id, None, ms_opt);
    }
    if let Some(ok) = toast_ok {
        state.toast_success(ok.clone());
        state.push_log(LogLevel::Info, format!("[{shell_id}] {ok}"));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let modal_open = state
        .workbench_store
        .get::<DatabaseTabState>(shell_id)
        .is_some_and(|s| s.cfg_modal_idx.is_some());
    if !modal_open
        && !ui.ctx().memory(|m| m.any_popup_open())
        && ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::F) || i.consume_key(Modifiers::CTRL, Key::F)
        })
    {
        state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id)
            .focus_result_filter = true;
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;

    let mut ctx = DbRenderCtx {
        shell_id,
        palette,
        state,
        do_save_cfgs: false,
        do_run_query: false,
        do_run_module: None,
        do_fetch_dbs: None,
        do_fetch_tables: None,
        export_csv_data: None,
        copy_toast: None,
    };

    let avail_w = ui.available_width();
    let safe_w = if avail_w.is_finite() {
        avail_w.max(16.0)
    } else {
        800.0
    };
    let usable_w = (safe_w - 4.0).max(2.0);
    let min_first = 160.0_f32.min(usable_w * 0.4);
    let max_first = 320.0_f32.min((usable_w - 260.0).max(min_first));
    let min_second = (usable_w - max_first).max(260.0_f32.min(usable_w * 0.6));
    let default_ratio = (220.0 / usable_w).clamp(0.05, 0.95);
    let tree_split_spec = SplitPaneSpec::new(
        egui::Id::new(("db_left_tree_split", shell_id)),
        default_ratio,
        min_first,
        min_second,
    );

    split_two_panes_resizable(
        ui,
        &palette,
        tree_split_spec,
        &mut ctx,
        render_left_tree,
        render_right_workspace,
    );

    let mut do_save_cfgs = ctx.do_save_cfgs;
    let do_run_query = ctx.do_run_query;
    let do_run_module = ctx.do_run_module;
    let do_fetch_dbs = ctx.do_fetch_dbs;
    let do_fetch_tables = ctx.do_fetch_tables;
    let export_csv_data = ctx.export_csv_data;
    let copy_toast = ctx.copy_toast;
    let state = ctx.state;

    if let Some(msg) = copy_toast {
        state.toast_info(msg);
    }

    if let Some((cols, rows)) = export_csv_data {
        if let Some(save_to) = rfd::FileDialog::new()
            .set_file_name("query_result.csv")
            .save_file()
        {
            let mut csv_buf = String::new();
            csv_buf.push_str(
                &cols
                    .iter()
                    .map(|c| escape_csv_cell(c))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            csv_buf.push('\n');
            for r in rows {
                csv_buf.push_str(
                    &r.iter()
                        .map(|c| escape_csv_cell(c))
                        .collect::<Vec<_>>()
                        .join(","),
                );
                csv_buf.push('\n');
            }
            if let Err(e) = std::fs::write(&save_to, csv_buf.as_bytes()) {
                state.toast_error(format!("导出 CSV 失败: {e}"));
            } else {
                state.toast_success(format!("已导出 CSV: {}", save_to.display()));
            }
        }
    }

    // Connection Config Modal (Order::Middle + per-frame move_to_top so driver ComboBox works)
    let mut do_test_modal_draft = false;
    render_cfg_modal(
        ui,
        shell_id,
        &palette,
        state,
        &mut do_save_cfgs,
        &mut do_test_modal_draft,
    );

    // Dispatch backend requests
    let st = state
        .workbench_store
        .get_or_default::<DatabaseTabState>(shell_id);
    let active_cfg = st.configs.get(st.active_idx).cloned().unwrap_or_default();

    if do_save_cfgs {
        if let Ok(json_str) = serde_json::to_string(&st.configs) {
            st.pending_save_cfgs = Some(backend.set_setting(cfgs_key, json_str));
        }
    }
    if do_test_modal_draft {
        let draft_val = conn_value(&st.cfg_draft);
        st.modal_test_status = None;
        st.modal_test_started_at = Some(Instant::now());
        st.pending_modal_test = Some(backend.invoke_module(
            shell_id,
            "database",
            build_module_params("test", json!({ "connection": draft_val })),
        ));
    }
    if do_run_query {
        let sql_trimmed = st.sql_query.trim().to_string();
        st.push_history(&sql_trimmed);
        let conn_val = conn_value(&active_cfg);
        st.query_started_at = Some(Instant::now());
        st.pending_plugin_query = Some(backend.execute_plugin(
            shell_id,
            "db.query",
            json!({ "connection": conn_val, "sql": sql_trimmed }),
        ));
    }
    if let Some(action) = do_run_module {
        let sql_trimmed = st.sql_query.trim().to_string();
        if action == "execute" {
            st.push_history(&sql_trimmed);
        }
        let conn_val = conn_value(&active_cfg);
        st.query_started_at = Some(Instant::now());
        st.pending_module = Some(backend.invoke_module(
            shell_id,
            "database",
            build_module_params(
                action,
                json!({ "connection": conn_val, "sql": sql_trimmed }),
            ),
        ));
    }
    if let Some(idx) = do_fetch_dbs {
        if let Some(cfg) = st.configs.get(idx).cloned() {
            let conn_val = conn_value(&cfg);
            st.pending_tree = Some((
                TreeLoadKind::Databases(idx),
                backend.invoke_module(
                    shell_id,
                    "database",
                    build_module_params("databases", json!({ "connection": conn_val })),
                ),
            ));
        }
    } else if let Some((idx, db)) = do_fetch_tables {
        if let Some(mut cfg) = st.configs.get(idx).cloned() {
            cfg.database = db.clone();
            let conn_val = conn_value(&cfg);
            st.pending_tree = Some((
                TreeLoadKind::Tables(idx, db.clone()),
                backend.invoke_module(
                    shell_id,
                    "database",
                    build_module_params(
                        "tables",
                        json!({ "connection": conn_val, "database": db }),
                    ),
                ),
            ));
        }
    }
}

fn render_left_tree(ui: &mut Ui, ctx: &mut DbRenderCtx<'_>, _pane_h: f32) {
    let DbRenderCtx {
        shell_id,
        palette,
        state,
        do_save_cfgs,
        do_run_query,
        do_run_module,
        do_fetch_dbs,
        do_fetch_tables,
        copy_toast,
        ..
    } = ctx;
    let shell_id = *shell_id;
    let palette = *palette;
    let pane_rect = ui.max_rect();
    let tree_bg = if palette.mode.is_dark() {
        palette.bg_surface
    } else {
        palette.bg_elevated
    };
    ui.painter()
        .rect_filled(pane_rect, CornerRadius::ZERO, tree_bg);
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    let st = state
        .workbench_store
        .get_or_default::<DatabaseTabState>(shell_id);
    let tree_loading = st.pending_tree.is_some();

    toolbar_strip(ui, &palette, metrics::TOOLBAR_H, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        ui.horizontal(|ui| {
            paint_icon(ui, IconKind::Database, 13.0, palette.accent);
            ui.add_space(2.0);
            ui.label(
                RichText::new(format!("数据库 ({})", st.configs.len()))
                    .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                    .color(palette.text_primary),
            );
            if tree_loading {
                ui.add_space(2.0);
                ui.spinner();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(
                    ui,
                    &palette,
                    IconKind::Refresh,
                    13.0,
                    "列出当前配置下的数据库",
                )
                .clicked()
                {
                    *do_fetch_dbs = Some(st.active_idx);
                }
                if icon_button(ui, &palette, IconKind::Plus, 13.0, "新建数据库连接配置").clicked()
                {
                    let draft = DbConnConfig {
                        name: format!("连接 {}", st.configs.len() + 1),
                        ..DbConnConfig::default()
                    };
                    st.open_cfg_modal(usize::MAX, draft);
                }
            });
        });
    });

    toolbar_strip(ui, &palette, metrics::SUB_BAR_H, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        ui.horizontal(|ui| {
            paint_icon(ui, IconKind::Search, 12.0, palette.text_muted);
            let clear_reserve = if st.tree_filter.is_empty() { 4.0 } else { 26.0 };
            let input_w = (ui.available_width() - clear_reserve).max(40.0);
            ui.add(
                egui::TextEdit::singleline(&mut st.tree_filter)
                    .vertical_align(Align::Center)
                    .desired_width(input_w)
                    .hint_text("过滤库 / 表..."),
            );
            if !st.tree_filter.is_empty()
                && ghost_button(ui, &palette, "×", false)
                    .on_hover_text("清除过滤")
                    .clicked()
            {
                st.tree_filter.clear();
            }
        });
    });

    let loading_dbs_idx = match &st.pending_tree {
        Some((TreeLoadKind::Databases(idx), _)) => Some(*idx),
        _ => None,
    };
    let loading_tables_key = match &st.pending_tree {
        Some((TreeLoadKind::Tables(idx, db), _)) => Some((*idx, db.clone())),
        _ => None,
    };

    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("db_tree_scroll", shell_id))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                    let tq = st.tree_filter.trim().to_ascii_lowercase();
                    let cfg_count = st.configs.len();
                    let mut rendered_any = false;
                    let mut delete_cfg_idx: Option<usize> = None;

                    for idx in 0..cfg_count {
                        let cfg = st.configs[idx].clone();
                        let dbs = st.dbs_by_cfg.get(&idx).cloned().unwrap_or_default();
                        let cfg_matches = tq.is_empty()
                            || cfg.display_name().to_ascii_lowercase().contains(&tq)
                            || cfg.driver.to_ascii_lowercase().contains(&tq)
                            || cfg.host.to_ascii_lowercase().contains(&tq);

                        let mut matched_db_entries: Vec<(String, Vec<String>, bool)> = Vec::new();
                        for db in &dbs {
                            let db_key = format!("{idx}::{db}");
                            let tbls = st.tables_by_db.get(&db_key).cloned().unwrap_or_default();
                            if tq.is_empty() {
                                matched_db_entries.push((db.clone(), tbls, false));
                            } else {
                                let db_matches = db.to_ascii_lowercase().contains(&tq);
                                let matched_tbls: Vec<String> = tbls
                                    .iter()
                                    .filter(|t| t.to_ascii_lowercase().contains(&tq))
                                    .cloned()
                                    .collect();
                                if cfg_matches || db_matches || !matched_tbls.is_empty() {
                                    let visible_tbls = if cfg_matches || db_matches {
                                        tbls
                                    } else {
                                        matched_tbls
                                    };
                                    let auto_expand_db = !db_matches && !visible_tbls.is_empty();
                                    matched_db_entries.push((
                                        db.clone(),
                                        visible_tbls,
                                        auto_expand_db,
                                    ));
                                }
                            }
                        }

                        if !tq.is_empty() && !cfg_matches && matched_db_entries.is_empty() {
                            continue;
                        }
                        rendered_any = true;

                        let expanded = st.expanded_cfgs.contains(&idx)
                            || (!tq.is_empty() && !matched_db_entries.is_empty());
                        let is_active = st.active_idx == idx
                            && st.selected_table.is_none()
                            && st.selected_db.is_empty();

                        let label = format!("{} [{}]", cfg.display_name(), cfg.driver);
                        let cfg_tip = format!("{}:{}", cfg.host, cfg.port);
                        let cfg_row = db_tree_row(
                            ui,
                            &palette,
                            ("db_tree_cfg", shell_id, idx),
                            0.0,
                            true,
                            expanded,
                            IconKind::Database,
                            13.0,
                            palette.accent,
                            &label,
                            false,
                            is_active,
                            Some(cfg_tip.as_str()),
                        );
                        if cfg_row.chevron_clicked {
                            if st.expanded_cfgs.contains(&idx) {
                                st.expanded_cfgs.remove(&idx);
                            } else {
                                st.expanded_cfgs.insert(idx);
                                if !st.dbs_by_cfg.contains_key(&idx) {
                                    *do_fetch_dbs = Some(idx);
                                }
                            }
                        }
                        if cfg_row.row_resp.clicked() {
                            st.active_idx = idx;
                            st.selected_db = cfg.database.clone();
                            st.selected_table = None;
                        }
                        if cfg_row.row_resp.double_clicked() {
                            st.active_idx = idx;
                            *do_fetch_dbs = Some(idx);
                        }
                        cfg_row.row_resp.context_menu(|ui| {
                            if ui.button("列出数据库").clicked() {
                                st.active_idx = idx;
                                *do_fetch_dbs = Some(idx);
                                ui.close_menu();
                            }
                            if ui.button("测试连接").clicked() {
                                st.active_idx = idx;
                                *do_run_module = Some("test");
                                ui.close_menu();
                            }
                            if ui.button("编辑配置").clicked() {
                                st.active_idx = idx;
                                st.open_cfg_modal(idx, cfg.clone());
                                ui.close_menu();
                            }
                            if cfg_count > 1 && ui.button("删除配置").clicked() {
                                delete_cfg_idx = Some(idx);
                                ui.close_menu();
                            }
                        });

                        if loading_dbs_idx == Some(idx) {
                            ui.horizontal(|ui| {
                                ui.add_space(18.0);
                                ui.spinner();
                                ui.label(
                                    RichText::new("正在加载数据库...")
                                        .size(metrics::FONT_XS)
                                        .color(palette.text_muted),
                                );
                            });
                        }

                        if expanded {
                            if !st.dbs_by_cfg.contains_key(&idx) && loading_dbs_idx != Some(idx) {
                                let hint_w = ui.available_width().max(80.0);
                                let (hint_rect, hint_resp) = ui.allocate_exact_size(
                                    Vec2::new(hint_w, metrics::CONTROL_H),
                                    egui::Sense::click(),
                                );
                                if ui.is_rect_visible(hint_rect) {
                                    if hint_resp.hovered() {
                                        ui.painter().rect_filled(
                                            hint_rect,
                                            CornerRadius::same(metrics::RADIUS_CTRL),
                                            palette.bg_hover,
                                        );
                                    }
                                    let fg = palette.accent_text;
                                    let galley = ui.fonts(|f| {
                                        f.layout_no_wrap(
                                            "↻ 点击加载数据库列表...".to_string(),
                                            egui::FontId::proportional(metrics::FONT_XS),
                                            fg,
                                        )
                                    });
                                    let pos = egui::pos2(
                                        hint_rect.left() + 22.0,
                                        hint_rect.center().y - galley.size().y * 0.5,
                                    );
                                    ui.painter()
                                        .with_clip_rect(hint_rect.intersect(ui.clip_rect()))
                                        .galley(pos, galley, fg);
                                }
                                if hint_resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("连接并列出当前配置的数据库")
                                    .clicked()
                                {
                                    st.active_idx = idx;
                                    *do_fetch_dbs = Some(idx);
                                }
                            }
                            for (db, tbls, auto_expand_db) in matched_db_entries {
                                let db_key = format!("{idx}::{db}");
                                let db_exp = st.expanded_dbs.contains(&db_key) || auto_expand_db;
                                let db_sel = st.active_idx == idx
                                    && st.selected_db == db
                                    && st.selected_table.is_none();

                                let db_row = db_tree_row(
                                    ui,
                                    &palette,
                                    ("db_tree_db", shell_id, idx, db.as_str()),
                                    13.0,
                                    true,
                                    db_exp,
                                    IconKind::Folder,
                                    12.0,
                                    palette.folder_accent,
                                    &db,
                                    true,
                                    db_sel,
                                    None,
                                );
                                if db_row.chevron_clicked {
                                    if st.expanded_dbs.contains(&db_key) {
                                        st.expanded_dbs.remove(&db_key);
                                    } else {
                                        st.expanded_dbs.insert(db_key.clone());
                                        if !st.tables_by_db.contains_key(&db_key) {
                                            *do_fetch_tables = Some((idx, db.clone()));
                                        }
                                    }
                                }
                                if db_row.row_resp.clicked() {
                                    st.active_idx = idx;
                                    st.selected_db = db.clone();
                                    st.configs[idx].database = db.clone();
                                    st.selected_table = None;
                                }
                                if db_row.row_resp.double_clicked() {
                                    st.active_idx = idx;
                                    st.selected_db = db.clone();
                                    st.configs[idx].database = db.clone();
                                    *do_fetch_tables = Some((idx, db.clone()));
                                }
                                db_row.row_resp.context_menu(|ui| {
                                    if ui.button("列出数据表").clicked() {
                                        st.active_idx = idx;
                                        st.selected_db = db.clone();
                                        st.configs[idx].database = db.clone();
                                        *do_fetch_tables = Some((idx, db.clone()));
                                        ui.close_menu();
                                    }
                                    if ui.button("复制库名").clicked() {
                                        copy_to_clipboard(ui.ctx(), &db);
                                        *copy_toast = Some("已复制库名到剪贴板");
                                        ui.close_menu();
                                    }
                                });

                                if loading_tables_key
                                    .as_ref()
                                    .is_some_and(|(li, ldb)| *li == idx && ldb == &db)
                                {
                                    ui.horizontal(|ui| {
                                        ui.add_space(30.0);
                                        ui.spinner();
                                        ui.label(
                                            RichText::new("正在加载数据表...")
                                                .size(metrics::FONT_XS)
                                                .color(palette.text_muted),
                                        );
                                    });
                                }

                                if db_exp {
                                    for tbl in tbls {
                                        let tbl_sel = st.active_idx == idx
                                            && st.selected_db == db
                                            && st.selected_table.as_deref() == Some(tbl.as_str());
                                        let tbl_row = db_tree_row(
                                            ui,
                                            &palette,
                                            (
                                                "db_tree_tbl",
                                                shell_id,
                                                idx,
                                                db.as_str(),
                                                tbl.as_str(),
                                            ),
                                            28.0,
                                            false,
                                            false,
                                            IconKind::File,
                                            12.0,
                                            palette.text_muted,
                                            &tbl,
                                            true,
                                            tbl_sel,
                                            None,
                                        );
                                        if tbl_row.row_resp.clicked() {
                                            st.active_idx = idx;
                                            st.selected_db = db.clone();
                                            st.configs[idx].database = db.clone();
                                            st.selected_table = Some(tbl.clone());
                                        }
                                        if tbl_row.row_resp.double_clicked() {
                                            st.active_idx = idx;
                                            st.selected_db = db.clone();
                                            st.configs[idx].database = db.clone();
                                            st.selected_table = Some(tbl.clone());
                                            st.exec_mode = "select".to_string();
                                            st.sql_query = build_preview_sql(&cfg.driver, &tbl);
                                            *do_run_query = true;
                                        }
                                        tbl_row.row_resp.context_menu(|ui| {
                                            if ui.button("预览前 100 行").clicked() {
                                                st.active_idx = idx;
                                                st.selected_db = db.clone();
                                                st.configs[idx].database = db.clone();
                                                st.selected_table = Some(tbl.clone());
                                                st.exec_mode = "select".to_string();
                                                st.sql_query = build_preview_sql(&cfg.driver, &tbl);
                                                *do_run_query = true;
                                                ui.close_menu();
                                            }
                                            if ui.button("统计行数 (COUNT)").clicked() {
                                                st.active_idx = idx;
                                                st.selected_db = db.clone();
                                                st.configs[idx].database = db.clone();
                                                st.selected_table = Some(tbl.clone());
                                                st.exec_mode = "select".to_string();
                                                st.sql_query = build_count_sql(&tbl);
                                                *do_run_query = true;
                                                ui.close_menu();
                                            }
                                            if ui.button("查看建表语句").clicked() {
                                                st.active_idx = idx;
                                                st.selected_db = db.clone();
                                                st.configs[idx].database = db.clone();
                                                st.selected_table = Some(tbl.clone());
                                                st.exec_mode = "select".to_string();
                                                st.sql_query = build_ddl_sql(&cfg.driver, &tbl);
                                                *do_run_query = true;
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            if ui.button("复制表名").clicked() {
                                                copy_to_clipboard(ui.ctx(), &tbl);
                                                *copy_toast = Some("已复制表名到剪贴板");
                                                ui.close_menu();
                                            }
                                        });
                                    }
                                }
                            }
                        }
                    }

                    if let Some(rm_idx) = delete_cfg_idx {
                        if st.configs.len() > 1 && rm_idx < st.configs.len() {
                            st.configs.remove(rm_idx);
                            if st.active_idx >= st.configs.len() {
                                st.active_idx = st.configs.len().saturating_sub(1);
                            }
                            st.dbs_by_cfg.clear();
                            st.tables_by_db.clear();
                            st.expanded_cfgs.clear();
                            st.expanded_cfgs.insert(st.active_idx);
                            st.expanded_dbs.clear();
                            st.selected_db = st.configs[st.active_idx].database.clone();
                            st.selected_table = None;
                            *do_save_cfgs = true;
                        }
                    }

                    if !rendered_any && !tq.is_empty() {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("无匹配的连接、库或表")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    }
                });
        });
}

struct DbTreeRowResult {
    chevron_clicked: bool,
    row_resp: egui::Response,
}

#[allow(clippy::too_many_arguments)]
fn db_tree_row(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: impl Hash,
    indent: f32,
    has_chevron: bool,
    expanded: bool,
    icon: IconKind,
    icon_size: f32,
    icon_color: Color32,
    label: &str,
    mono: bool,
    selected: bool,
    hover_tip: Option<&str>,
) -> DbTreeRowResult {
    let row_w = ui.available_width().max(80.0);
    let (row_rect, _) =
        ui.allocate_exact_size(Vec2::new(row_w, metrics::CONTROL_H), egui::Sense::hover());

    let chev_rect = egui::Rect::from_min_size(
        egui::pos2(row_rect.left() + indent + 2.0, row_rect.top()),
        Vec2::new(16.0, metrics::CONTROL_H),
    );
    let click_left = if has_chevron {
        chev_rect.right()
    } else {
        row_rect.left()
    };
    let click_rect = egui::Rect::from_min_max(egui::pos2(click_left, row_rect.top()), row_rect.max);

    let base_id = ui.make_persistent_id(id_salt);
    let chev_resp = if has_chevron {
        Some(ui.interact(chev_rect, base_id.with("chev"), egui::Sense::click()))
    } else {
        None
    };
    let mut row_resp = ui.interact(click_rect, base_id.with("row"), egui::Sense::click());
    if let Some(tip) = hover_tip {
        row_resp = row_resp.on_hover_text(tip);
    }

    let hovered = row_resp.hovered() || chev_resp.as_ref().is_some_and(|r| r.hovered());
    if ui.is_rect_visible(row_rect) {
        let p = ui.painter();
        if selected {
            p.rect_filled(
                row_rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_selected,
            );
            let accent_bar = egui::Rect::from_min_max(
                egui::pos2(row_rect.left(), row_rect.top() + 3.0),
                egui::pos2(row_rect.left() + 2.0, row_rect.bottom() - 3.0),
            );
            p.rect_filled(accent_bar, CornerRadius::ZERO, palette.accent);
        } else if hovered {
            p.rect_filled(
                row_rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_hover,
            );
        }

        if has_chevron {
            let chev_kind = if expanded {
                IconKind::ChevronDown
            } else {
                IconKind::ChevronRight
            };
            let chev_col = if chev_resp.as_ref().is_some_and(|r| r.hovered()) {
                palette.text_primary
            } else {
                palette.text_muted
            };
            let icon_box = egui::Rect::from_center_size(chev_rect.center(), Vec2::splat(11.0));
            paint_icon_in_rect(p, icon_box, chev_kind, chev_col);
        }

        let icon_left = if has_chevron {
            row_rect.left() + indent + 19.0
        } else {
            row_rect.left() + indent + 14.0
        };
        let icon_box = egui::Rect::from_center_size(
            egui::pos2(icon_left + icon_size * 0.5, row_rect.center().y),
            Vec2::splat(icon_size),
        );
        paint_icon_in_rect(p, icon_box, icon, icon_color);

        let text_left = icon_left + icon_size + 5.0;
        let text_right = (row_rect.right() - 6.0).max(text_left + 8.0);
        let text_clip = egui::Rect::from_min_max(
            egui::pos2(text_left, row_rect.top()),
            egui::pos2(text_right, row_rect.bottom()),
        );
        let label_col = if selected && !palette.mode.is_dark() {
            palette.accent_text
        } else {
            palette.text_primary
        };
        let font = if mono {
            egui::FontId::monospace(metrics::FONT_SM)
        } else if selected {
            theme::semibold_font_for(ui, metrics::FONT_SM)
        } else {
            egui::FontId::proportional(metrics::FONT_SM)
        };
        let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font, label_col));
        let text_pos = egui::pos2(text_left, row_rect.center().y - galley.size().y * 0.5);
        p.with_clip_rect(text_clip.intersect(ui.clip_rect()))
            .galley(text_pos, galley, label_col);
    }

    DbTreeRowResult {
        chevron_clicked: chev_resp.is_some_and(|r| r.clicked()),
        row_resp,
    }
}

fn render_right_workspace(ui: &mut Ui, ctx: &mut DbRenderCtx<'_>, _pane_h: f32) {
    let shell_id = ctx.shell_id;
    let palette = ctx.palette;
    let pane_rect = ui.max_rect();
    ui.painter()
        .rect_filled(pane_rect, CornerRadius::ZERO, palette.bg_base);
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    // 1. Top single-row TOOLBAR_H(30) connection bar
    {
        let DbRenderCtx {
            state,
            do_run_module,
            ..
        } = ctx;
        toolbar_strip(ui, &palette, metrics::TOOLBAR_H, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let st = state
                .workbench_store
                .get_or_default::<DatabaseTabState>(shell_id);
            let running = st.pending_plugin_query.is_some() || st.pending_module.is_some();
            let idx = st.active_idx.min(st.configs.len().saturating_sub(1));
            let active_cfg = st.configs.get(idx).cloned().unwrap_or_default();
            let show_summary = ui.available_width() > 460.0;

            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("db_active_cfg", shell_id))
                    .selected_text(active_cfg.display_name())
                    .width(136.0)
                    .show_ui(ui, |ui| {
                        for i in 0..st.configs.len() {
                            let name = st.configs[i].display_name();
                            if ui.selectable_label(st.active_idx == i, name).clicked() {
                                st.active_idx = i;
                                st.selected_db = st.configs[i].database.clone();
                                st.selected_table = None;
                            }
                        }
                    });

                if show_summary {
                    let summary = format!(
                        "{} · {}:{}",
                        active_cfg.driver, active_cfg.host, active_cfg.port
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(summary)
                                .monospace()
                                .size(metrics::FONT_XS)
                                .color(palette.text_muted),
                        )
                        .truncate()
                        .selectable(false),
                    );
                }

                vline(ui, &palette);

                ui.label(
                    RichText::new("库:")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
                let mut db_buf = st.selected_db.clone();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut db_buf)
                            .vertical_align(Align::Center)
                            .desired_width(104.0)
                            .hint_text("默认库名"),
                    )
                    .changed()
                {
                    st.selected_db = db_buf.clone();
                    if let Some(c) = st.configs.get_mut(idx) {
                        c.database = db_buf;
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!running, |ui| secondary_button(ui, &palette, "驱动"))
                        .inner
                        .on_hover_text("检测目标可用数据库驱动")
                        .clicked()
                    {
                        *do_run_module = Some("drivers");
                    }
                    if ui
                        .add_enabled_ui(!running, |ui| secondary_button(ui, &palette, "测试"))
                        .inner
                        .on_hover_text("测试当前数据库连接")
                        .clicked()
                    {
                        *do_run_module = Some("test");
                    }
                    if secondary_button(ui, &palette, "编辑")
                        .on_hover_text("编辑当前数据库连接配置")
                        .clicked()
                    {
                        st.open_cfg_modal(idx, active_cfg.clone());
                    }
                });
            });
        });
    }

    // Optional dismissible error banner
    let err_copy = ctx
        .state
        .workbench_store
        .get::<DatabaseTabState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            ctx.state
                .workbench_store
                .get_or_default::<DatabaseTabState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    // 4px vertical breathing space between top connection bar and SQL toolbar
    ui.add_space(4.0);
    hline(ui, &palette);

    // 2. Vertical resizable split: TOP SQL editor (default ~220px, 30%..=42%) + BOTTOM full-height result panel
    let avail_h = ui.available_height();
    let safe_h = if avail_h.is_finite() {
        avail_h.max(16.0)
    } else {
        360.0
    };
    let usable_h = (safe_h - 4.0).max(2.0);
    let min_first = 96.0_f32.min(usable_h * 0.45);
    let max_first = (usable_h * 0.65)
        .max(240.0)
        .min((usable_h - 120.0).max(min_first));
    let min_second = (usable_h - max_first).max(120.0_f32.min(usable_h * 0.55));
    let default_ratio = (220.0 / usable_h).clamp(0.30, 0.42);
    let v_spec = SplitPaneSpec::new(
        egui::Id::new(("db_sql_result_split", shell_id)),
        default_ratio,
        min_first,
        min_second,
    );

    split_vertical_panes_resizable(
        ui,
        &palette,
        v_spec,
        ctx,
        render_sql_editor,
        render_result_panel,
    );
}

fn render_sql_editor(ui: &mut Ui, ctx: &mut DbRenderCtx<'_>, _top_h: f32) {
    let DbRenderCtx {
        shell_id,
        palette,
        state,
        do_run_query,
        do_run_module,
        ..
    } = ctx;
    let shell_id = *shell_id;
    let palette = *palette;
    let pane_rect = ui.max_rect();
    ui.painter()
        .rect_filled(pane_rect, CornerRadius::ZERO, palette.code_bg);
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    let st = state
        .workbench_store
        .get_or_default::<DatabaseTabState>(shell_id);

    // SQL top bar (SUB_BAR_H = 26px)
    toolbar_strip(ui, &palette, metrics::SUB_BAR_H, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let running = st.pending_plugin_query.is_some() || st.pending_module.is_some();

        ui.horizontal(|ui| {
            if ui
                .add_enabled_ui(!running, |ui| {
                    primary_button(ui, &palette, "执行 (Ctrl+Enter)")
                })
                .inner
                .on_hover_text("执行当前 SQL (Ctrl+Enter)")
                .clicked()
            {
                if st.exec_mode == "execute" {
                    *do_run_module = Some("execute");
                } else {
                    *do_run_query = true;
                }
            }
            if running {
                ui.spinner();
            }

            let mode_label = if st.exec_mode == "execute" {
                "更新 (DML)"
            } else {
                "查询 (SELECT)"
            };
            egui::ComboBox::from_id_salt(("db_exec_mode", shell_id))
                .selected_text(mode_label)
                .width(108.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.exec_mode, "select".to_string(), "查询 (SELECT)");
                    ui.selectable_value(&mut st.exec_mode, "execute".to_string(), "更新 (DML)");
                });

            egui::ComboBox::from_id_salt(("db_sql_examples", shell_id))
                .selected_text("常用 SQL")
                .width(96.0)
                .show_ui(ui, |ui| {
                    for (lbl, sql) in SQL_EXAMPLES {
                        if ui.selectable_label(false, *lbl).clicked() {
                            st.sql_query = (*sql).to_string();
                        }
                    }
                });

            let hist_label = format!("历史 ({}/{SQL_HISTORY_MAX})", st.sql_history.len());
            egui::ComboBox::from_id_salt(("db_sql_history", shell_id))
                .selected_text(hist_label)
                .width(98.0)
                .show_ui(ui, |ui| {
                    if st.sql_history.is_empty() {
                        ui.label(
                            RichText::new("暂无执行历史")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    } else {
                        let history_snapshot = st.sql_history.clone();
                        for sql in history_snapshot {
                            let preview = truncate_sql_preview(&sql, 56);
                            if ui
                                .selectable_label(
                                    false,
                                    RichText::new(preview).monospace().size(metrics::FONT_SM),
                                )
                                .on_hover_text(&sql)
                                .clicked()
                            {
                                st.sql_query = sql;
                            }
                        }
                        ui.separator();
                        if ui.button("清空历史").clicked() {
                            st.sql_history.clear();
                        }
                    }
                });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if secondary_button(ui, &palette, "清空").clicked() {
                    st.sql_query.clear();
                }
            });
        });
    });

    // Crisp 1px divider separating SQL toolbar from SQL editor
    hline(ui, &palette);

    // SQL Editor body with synchronized line-number gutter (matching CodeRunner / Audit / MCP)
    let ed_h = ui.available_height().max(40.0);
    let running = st.pending_plugin_query.is_some() || st.pending_module.is_some();
    let line_count = st.sql_query.bytes().filter(|&b| b == b'\n').count() + 1;
    let max_chars = st
        .sql_query
        .split('\n')
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0);
    let mono_font = egui::FontId::monospace(metrics::FONT_SM);
    let mono_size = mono_font.size;
    let gutter_digits = line_count.to_string().len().max(2);
    let gutter_w = (gutter_digits as f32 * (mono_size * 0.65) + 14.0).max(34.0);
    let mut line_nums = String::with_capacity(line_count * (gutter_digits + 1));
    for idx in 1..=line_count {
        if idx > 1 {
            line_nums.push('\n');
        }
        line_nums.push_str(&format!("{idx:>gutter_digits$}"));
    }

    Frame::NONE
        .fill(palette.code_bg)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt(("db_sql_scroll", shell_id))
                .min_scrolled_height(ed_h)
                .max_height(ed_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        let gutter_bg = palette.bg_surface;
                        let gutter_fg = palette.text_muted;
                        let gutter_font = mono_font.clone();
                        Frame::NONE
                            .fill(gutter_bg)
                            .inner_margin(Margin::same(6))
                            .show(ui, |ui| {
                                ui.set_min_width(gutter_w);
                                ui.set_min_height((ed_h - 12.0).max(28.0));
                                let mut ro_nums = line_nums.as_str();
                                ui.add(
                                    egui::TextEdit::multiline(&mut ro_nums)
                                        .font(gutter_font)
                                        .text_color(gutter_fg)
                                        .frame(false)
                                        .interactive(false)
                                        .desired_width((gutter_w - 12.0).max(16.0))
                                        .desired_rows(line_count),
                                );
                            });

                        let div_rect = ui.available_rect_before_wrap();
                        ui.painter().line_segment(
                            [
                                egui::pos2(div_rect.left(), div_rect.top()),
                                egui::pos2(
                                    div_rect.left(),
                                    div_rect.bottom().max(div_rect.top() + ed_h),
                                ),
                            ],
                            Stroke::new(metrics::STROKE_UI, palette.divider),
                        );

                        let avail_code_w = (ui.available_width() - 12.0).max(80.0);
                        let content_w =
                            (max_chars as f32 * (mono_size * 0.65) + 48.0).max(avail_code_w);
                        let inner_h = (ed_h - 12.0).max(28.0);
                        let mut layouter = |ui: &egui::Ui, s: &str, _wrap_w: f32| {
                            let job = highlight_code_layout_job(
                                &palette,
                                s,
                                "sql",
                                f32::INFINITY,
                                metrics::FONT_SM,
                            );
                            ui.fonts(|f| f.layout_job(job))
                        };
                        Frame::NONE.inner_margin(Margin::same(6)).show(ui, |ui| {
                            let resp = ui.add_sized(
                                Vec2::new(content_w, inner_h),
                                egui::TextEdit::multiline(&mut st.sql_query)
                                    .font(mono_font)
                                    .text_color(palette.code_fg)
                                    .frame(false)
                                    .desired_rows(line_count.max(4))
                                    .hint_text("输入 SQL 语句，按 Ctrl+Enter 执行...")
                                    .layouter(&mut layouter),
                            );
                            if (resp.has_focus() || resp.lost_focus())
                                && ui.input(|i| {
                                    (i.modifiers.ctrl || i.modifiers.command)
                                        && i.key_pressed(Key::Enter)
                                })
                                && !running
                            {
                                if st.exec_mode == "execute" {
                                    *do_run_module = Some("execute");
                                } else {
                                    *do_run_query = true;
                                }
                            }
                        });
                    });
                });
        });
}

fn render_result_panel(ui: &mut Ui, ctx: &mut DbRenderCtx<'_>, _bottom_h: f32) {
    let shell_id = ctx.shell_id;
    let palette = ctx.palette;
    let pane_rect = ui.max_rect();
    ui.painter()
        .rect_filled(pane_rect, CornerRadius::ZERO, palette.bg_surface);
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    let (parsed_table, elapsed_ms, has_result_text, raw_result_text, sort_col, sort_asc) = {
        let st = ctx
            .state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id);
        let tbl = st.result_value.as_ref().and_then(extract_table);
        if let Some((cols, _)) = &tbl {
            if let Some(sc) = st.sort_col {
                if sc >= cols.len() {
                    st.sort_col = None;
                }
            }
        } else {
            st.sort_col = None;
        }
        (
            tbl,
            st.last_elapsed_ms,
            !st.result_text.is_empty(),
            st.result_text.clone(),
            st.sort_col,
            st.sort_asc,
        )
    };

    // Build filtered + sorted row indices once so summary, CSV export, and table stay consistent
    let filter_q = ctx
        .state
        .workbench_store
        .get_or_default::<DatabaseTabState>(shell_id)
        .result_filter
        .trim()
        .to_ascii_lowercase();

    let visible_indices: Vec<usize> = if let Some((_cols, rows)) = &parsed_table {
        let mut indices: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                filter_q.is_empty() || r.iter().any(|c| c.to_ascii_lowercase().contains(&filter_q))
            })
            .map(|(i, _)| i)
            .collect();
        if let Some(sc) = sort_col {
            indices.sort_by(|&ia, &ib| {
                let a = rows[ia].get(sc).map(String::as_str).unwrap_or("");
                let b = rows[ib].get(sc).map(String::as_str).unwrap_or("");
                let ord = compare_db_cells(a, b);
                if sort_asc {
                    ord
                } else {
                    ord.reverse()
                }
            });
        }
        indices
    } else {
        Vec::new()
    };

    // Result top bar (SUB_BAR_H = 26px)
    {
        let DbRenderCtx {
            state,
            export_csv_data,
            copy_toast,
            ..
        } = ctx;
        toolbar_strip(ui, &palette, metrics::SUB_BAR_H, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let st = state
                .workbench_store
                .get_or_default::<DatabaseTabState>(shell_id);

            ui.horizontal(|ui| {
                if underline_tab(ui, &palette, "表格", !st.raw_mode).clicked() {
                    st.raw_mode = false;
                }
                if underline_tab(ui, &palette, "JSON", st.raw_mode).clicked() {
                    st.raw_mode = true;
                }

                vline(ui, &palette);

                let stats_txt = if let Some((cols, rows)) = &parsed_table {
                    if filter_q.is_empty() {
                        Some(format!("{} 行 × {} 列", rows.len(), cols.len()))
                    } else {
                        Some(format!(
                            "{}/{} 行 × {} 列",
                            visible_indices.len(),
                            rows.len(),
                            cols.len()
                        ))
                    }
                } else if has_result_text {
                    Some("原始响应".to_string())
                } else {
                    None
                };
                if let Some(stats_txt) = stats_txt {
                    ui.label(
                        RichText::new(stats_txt)
                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                            .color(if parsed_table.is_some() {
                                palette.text_primary
                            } else {
                                palette.text_muted
                            }),
                    );
                }
                if let Some(ms) = elapsed_ms {
                    ui.label(
                        RichText::new(format!("{ms} ms"))
                            .monospace()
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    );
                }

                let filter_id = egui::Id::new(("db_result_filter", shell_id));
                let filter_resp = ui.add(
                    egui::TextEdit::singleline(&mut st.result_filter)
                        .id(filter_id)
                        .vertical_align(Align::Center)
                        .desired_width(140.0)
                        .hint_text("过滤结果 (Ctrl+F)..."),
                );
                if st.focus_result_filter {
                    filter_resp.request_focus();
                    st.focus_result_filter = false;
                }
                if filter_resp.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                    if !st.result_filter.is_empty() {
                        st.result_filter.clear();
                    } else {
                        filter_resp.surrender_focus();
                    }
                }
                if !st.result_filter.is_empty()
                    && ghost_button(ui, &palette, "×", false)
                        .on_hover_text("清除过滤")
                        .clicked()
                {
                    st.result_filter.clear();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some((cols, rows)) = &parsed_table {
                        if secondary_button(ui, &palette, "导出 CSV").clicked() {
                            let export_rows = visible_indices
                                .iter()
                                .map(|&i| rows[i].clone())
                                .collect::<Vec<_>>();
                            *export_csv_data = Some((cols.clone(), export_rows));
                        }
                    }
                    if has_result_text && secondary_button(ui, &palette, "复制").clicked() {
                        copy_to_clipboard(ui.ctx(), &raw_result_text);
                        *copy_toast = Some("结果已复制到剪贴板");
                    }
                });
            });
        });
    }

    // Result body (flush below top bar — zero 4px gap!)
    let content_h = ui.available_height().max(48.0);
    let raw_mode = ctx
        .state
        .workbench_store
        .get_or_default::<DatabaseTabState>(shell_id)
        .raw_mode;

    if !raw_mode {
        if let Some((cols, rows)) = parsed_table {
            if visible_indices.is_empty() {
                workbench_table_frame(&palette).show(ui, |ui| {
                    wb_empty_table_hint(
                        ui,
                        &palette,
                        "无匹配过滤条件的数据行 — 请调整或清除过滤关键字",
                    );
                });
                return;
            }

            let selected_row_idx = ctx
                .state
                .workbench_store
                .get::<DatabaseTabState>(shell_id)
                .and_then(|s| s.selected_row_idx);
            let mut next_selected_row: Option<usize> = None;
            let mut copy_cell_text: Option<String> = None;
            let mut clicked_sort_col: Option<Option<usize>> = None;
            let table_hover_id = format!("db_res_tbl_{shell_id}");
            let mut next_hovered: Option<usize> = None;

            let avail_w = ui.available_width();
            let col_widths = compute_col_widths(&cols, &rows, &visible_indices, avail_w);
            let cols_sig = schema_signature(&cols);
            let table_scroll_h = (content_h - 2.0).max(40.0);

            workbench_table_frame(&palette).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.x = 0.0;
                egui::ScrollArea::horizontal()
                    .id_salt(("db_tbl_h", shell_id))
                    .show(ui, |ui| {
                        let mut builder = TableBuilder::new(ui)
                            .id_salt(("db_tbl", shell_id, cols_sig))
                            .striped(false)
                            .resizable(true)
                            .min_scrolled_height(table_scroll_h)
                            .max_scroll_height(table_scroll_h)
                            .column(Column::exact(ROW_NUM_COL_W));
                        let col_count = col_widths.len();
                        for (col_idx, &w) in col_widths.iter().enumerate() {
                            if col_idx + 1 == col_count {
                                builder = builder.column(Column::remainder().at_least(w));
                            } else {
                                builder = builder.column(Column::initial(w).at_least(56.0));
                            }
                        }
                        builder
                            .header(metrics::TABLE_HEADER_H, |mut header| {
                                header.col(|ui| {
                                    wb_header_cell(ui, &palette, "#", true, 8.0);
                                    if sort_col.is_some() {
                                        let h_resp = ui
                                            .interact(
                                                ui.max_rect(),
                                                egui::Id::new(("db_rn_hdr", shell_id)),
                                                egui::Sense::click(),
                                            )
                                            .on_hover_text("点击重置排序");
                                        if h_resp.clicked() {
                                            clicked_sort_col = Some(None);
                                        }
                                    }
                                });
                                for (col_idx, c) in cols.iter().enumerate() {
                                    header.col(|ui| {
                                        if wb_sortable_header_cell(
                                            ui,
                                            &palette,
                                            c,
                                            Some(col_idx),
                                            sort_col,
                                            sort_asc,
                                        ) {
                                            clicked_sort_col = Some(Some(col_idx));
                                        }
                                    });
                                }
                            })
                            .body(|body| {
                                body.rows(
                                    metrics::TABLE_ROW_H,
                                    visible_indices.len(),
                                    |mut row| {
                                        let row_idx = row.index();
                                        let orig_idx = visible_indices[row_idx];
                                        let r = &rows[orig_idx];
                                        let is_sel = selected_row_idx == Some(orig_idx);

                                        // # row-number column (38px muted monospace)
                                        row.col(|ui| {
                                            let resp = wb_table_cell_bg_hover(
                                                ui,
                                                &palette,
                                                egui::Id::new(("db_rn", shell_id, row_idx)),
                                                &table_hover_id,
                                                is_sel,
                                                true,
                                                row_idx,
                                            );
                                            if resp.hovered() {
                                                next_hovered = Some(row_idx);
                                            }
                                            if resp.clicked() {
                                                next_selected_row = Some(orig_idx);
                                            }
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.add_space(6.0);
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(
                                                                (row_idx + 1).to_string(),
                                                            )
                                                            .monospace()
                                                            .size(metrics::FONT_XS)
                                                            .color(palette.text_muted),
                                                        )
                                                        .selectable(false),
                                                    );
                                                },
                                            );
                                            resp.context_menu(|ui| {
                                                if ui.button("复制整行 (TSV)").clicked() {
                                                    copy_cell_text = Some(r.join("\t"));
                                                    ui.close_menu();
                                                }
                                            });
                                        });

                                        for col_idx in 0..cols.len() {
                                            let cell =
                                                r.get(col_idx).map(String::as_str).unwrap_or("");
                                            let null_cell = is_null_cell(cell);
                                            row.col(|ui| {
                                                let resp = wb_table_cell_bg_hover(
                                                    ui,
                                                    &palette,
                                                    egui::Id::new((
                                                        "db_cell", shell_id, row_idx, col_idx,
                                                    )),
                                                    &table_hover_id,
                                                    is_sel,
                                                    false,
                                                    row_idx,
                                                )
                                                .on_hover_text(if null_cell {
                                                    "NULL"
                                                } else {
                                                    cell
                                                });
                                                if resp.hovered() {
                                                    next_hovered = Some(row_idx);
                                                }
                                                if resp.clicked() {
                                                    next_selected_row = Some(orig_idx);
                                                }
                                                ui.add_space(8.0);
                                                let rich = if null_cell {
                                                    RichText::new("NULL")
                                                        .monospace()
                                                        .italics()
                                                        .size(metrics::FONT_SM)
                                                        .color(palette.text_muted)
                                                } else {
                                                    let fg = if is_sel && !palette.mode.is_dark() {
                                                        palette.accent_text
                                                    } else {
                                                        palette.text_primary
                                                    };
                                                    RichText::new(cell)
                                                        .monospace()
                                                        .size(metrics::FONT_SM)
                                                        .color(fg)
                                                };
                                                ui.add(
                                                    egui::Label::new(rich)
                                                        .truncate()
                                                        .selectable(false),
                                                );
                                                resp.context_menu(|ui| {
                                                    if ui.button("复制单元格").clicked() {
                                                        copy_cell_text = Some(cell.to_string());
                                                        ui.close_menu();
                                                    }
                                                    if ui.button("复制整行 (TSV)").clicked() {
                                                        copy_cell_text = Some(r.join("\t"));
                                                        ui.close_menu();
                                                    }
                                                });
                                            });
                                        }
                                    },
                                );
                            });
                    });
            });

            set_table_hovered_row(ui, &table_hover_id, next_hovered);

            let st = ctx
                .state
                .workbench_store
                .get_or_default::<DatabaseTabState>(shell_id);
            if let Some(sel_idx) = next_selected_row {
                st.selected_row_idx = Some(sel_idx);
            }
            if let Some(target_sort) = clicked_sort_col {
                match target_sort {
                    None => {
                        st.sort_col = None;
                        st.sort_asc = true;
                    }
                    Some(c) => {
                        if st.sort_col == Some(c) {
                            st.sort_asc = !st.sort_asc;
                        } else {
                            st.sort_col = Some(c);
                            st.sort_asc = true;
                        }
                    }
                }
            }
            if let Some(txt) = copy_cell_text {
                copy_to_clipboard(ui.ctx(), &txt);
                ctx.copy_toast = Some("已复制到剪贴板");
            }
            return;
        }
    }

    // JSON view or fallback / empty state (NO fake 2-column empty-state header!)
    let st = ctx
        .state
        .workbench_store
        .get_or_default::<DatabaseTabState>(shell_id);
    if st.result_text.is_empty() {
        workbench_table_frame(&palette).show(ui, |ui| {
            wb_empty_table_hint(
                ui,
                &palette,
                "暂无查询结果 — 在上方输入 SQL 后点击「执行 (Ctrl+Enter)」查看结果集",
            );
        });
    } else {
        let code_h = (content_h - 2.0).max(60.0);
        let _ = numbered_workbench_code_area_with_lang(
            ui,
            &palette,
            &format!("db_json_{shell_id}"),
            &mut st.result_text,
            CodeLang::Json,
            false,
            code_h,
        );
    }
}

fn render_cfg_modal(
    ui: &mut Ui,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    do_save_cfgs: &mut bool,
    do_test_modal_draft: &mut bool,
) {
    let modal_idx = state
        .workbench_store
        .get::<DatabaseTabState>(shell_id)
        .and_then(|s| s.cfg_modal_idx);
    let Some(target_idx) = modal_idx else {
        return;
    };
    let runtime_lower = state
        .find_shell(shell_id)
        .map(|s| format!("{:?}", s.runtime).to_ascii_lowercase())
        .unwrap_or_default();
    let is_dotnet_target = runtime_lower.contains("dotnet")
        || runtime_lower.contains("net_framework")
        || runtime_lower.contains("netframework")
        || runtime_lower.contains("csharp")
        || runtime_lower.contains("aspx");

    let ctx = ui.ctx().clone();
    let screen = ctx.screen_rect();
    let shade = Color32::from_black_alpha(if palette.mode.is_dark() { 108 } else { 56 });
    egui::Area::new(egui::Id::new(("db_cfg_modal_backdrop", shell_id)))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(&ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click());
            ui.painter().rect_filled(screen, 0.0, shade);
        });

    let mut keep_open = true;
    let mut close_modal = false;
    let title = if target_idx == usize::MAX {
        "新建数据库连接"
    } else {
        "编辑数据库连接"
    };

    let modal_testing = state
        .workbench_store
        .get::<DatabaseTabState>(shell_id)
        .is_some_and(|s| s.pending_modal_test.is_some());

    let win_resp = egui::Window::new(title)
        .id(egui::Id::new(("db_cfg_modal", shell_id)))
        .order(Order::Middle)
        .open(&mut keep_open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(&ctx, |ui| {
            let st = state
                .workbench_store
                .get_or_default::<DatabaseTabState>(shell_id);
            let testing = st.pending_modal_test.is_some();

            egui::Grid::new(("db_cfg_modal_grid", shell_id))
                .num_columns(2)
                .striped(false)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("配置名称:");
                    ui.add(
                        egui::TextEdit::singleline(&mut st.cfg_draft.name)
                            .vertical_align(Align::Center)
                            .desired_width(240.0),
                    );
                    ui.end_row();

                    ui.label("数据库驱动:");
                    egui::ComboBox::from_id_salt(("db_modal_drv", shell_id))
                        .selected_text(&st.cfg_draft.driver)
                        .width(240.0)
                        .show_ui(ui, |ui| {
                            for (drv, def_port) in [
                                ("mysql", 3306u16),
                                ("postgresql", 5432),
                                ("mssql", 1433),
                                ("oracle", 1521),
                                ("sqlite", 0),
                                ("h2", 0),
                                ("dm", 5236),
                                ("kingbase", 54321),
                            ] {
                                if is_dotnet_target && drv == "h2" {
                                    continue;
                                }
                                if ui
                                    .selectable_label(st.cfg_draft.driver == drv, drv)
                                    .clicked()
                                {
                                    st.cfg_draft.driver = drv.to_string();
                                    if def_port > 0 {
                                        st.cfg_draft.port = def_port;
                                    }
                                }
                            }
                        });
                    ui.end_row();

                    ui.label("主机地址:");
                    ui.add(
                        egui::TextEdit::singleline(&mut st.cfg_draft.host)
                            .vertical_align(Align::Center)
                            .desired_width(240.0),
                    );
                    ui.end_row();

                    ui.label("端口:");
                    ui.add(egui::DragValue::new(&mut st.cfg_draft.port).range(0..=65535));
                    ui.end_row();

                    ui.label("默认数据库:");
                    ui.add(
                        egui::TextEdit::singleline(&mut st.cfg_draft.database)
                            .vertical_align(Align::Center)
                            .desired_width(240.0),
                    );
                    ui.end_row();

                    ui.label("用户名:");
                    ui.add(
                        egui::TextEdit::singleline(&mut st.cfg_draft.username)
                            .vertical_align(Align::Center)
                            .desired_width(240.0),
                    );
                    ui.end_row();

                    ui.label("密码:");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.add(
                            egui::TextEdit::singleline(&mut st.cfg_draft.password)
                                .vertical_align(Align::Center)
                                .password(!st.cfg_show_password)
                                .desired_width(192.0),
                        );
                        let toggle_lbl = if st.cfg_show_password {
                            "隐藏"
                        } else {
                            "显示"
                        };
                        if ghost_button(ui, palette, toggle_lbl, st.cfg_show_password)
                            .on_hover_text(if st.cfg_show_password {
                                "隐藏密码"
                            } else {
                                "显示密码"
                            })
                            .clicked()
                        {
                            st.cfg_show_password = !st.cfg_show_password;
                        }
                    });
                    ui.end_row();

                    ui.label("字符编码:");
                    ui.add(
                        egui::TextEdit::singleline(&mut st.cfg_draft.charset)
                            .vertical_align(Align::Center)
                            .desired_width(240.0),
                    );
                    ui.end_row();

                    ui.label("驱动 DLL (C#，可选):");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.add(
                            egui::TextEdit::singleline(&mut st.cfg_draft.driver_dll_path)
                                .vertical_align(Align::Center)
                                .desired_width(180.0)
                                .hint_text("MySql.Data.dll / Npgsql.dll / DmProvider.dll ..."),
                        );
                        if secondary_button(ui, palette, "选择 DLL").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .add_filter(".NET Assembly", &["dll", "exe"])
                                .pick_file()
                            {
                                st.cfg_draft.driver_dll_path = p.display().to_string();
                            }
                        }
                    });
                    ui.end_row();
                });

            if testing || st.modal_test_status.is_some() {
                ui.add_space(6.0);
                if testing {
                    Frame::NONE
                        .fill(palette.bg_elevated)
                        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
                        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    RichText::new("正在测试连接...")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                            });
                        });
                } else if let Some((ok, msg)) = &st.modal_test_status {
                    let (fill, fg, icon) = if *ok {
                        (palette.success_soft, palette.success, IconKind::Check)
                    } else {
                        (palette.danger_soft, palette.danger, IconKind::Alert)
                    };
                    Frame::NONE
                        .fill(fill)
                        .stroke(Stroke::new(metrics::STROKE_UI, fg))
                        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                paint_icon(ui, icon, 13.0, fg);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(msg).size(metrics::FONT_SM).color(fg),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                }
            }

            ui.add_space(8.0);
            hline(ui, palette);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled_ui(!testing, |ui| secondary_button(ui, palette, "测试连接"))
                    .inner
                    .on_hover_text("使用当前表单参数测试数据库连接")
                    .clicked()
                {
                    *do_test_modal_draft = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary_button(ui, palette, "保存配置").clicked() {
                        let draft = st.cfg_draft.clone();
                        if target_idx == usize::MAX {
                            st.configs.push(draft);
                            st.active_idx = st.configs.len() - 1;
                            st.expanded_cfgs.insert(st.active_idx);
                        } else if let Some(slot) = st.configs.get_mut(target_idx) {
                            *slot = draft;
                            st.active_idx = target_idx;
                        }
                        st.selected_db = st.configs[st.active_idx].database.clone();
                        close_modal = true;
                        *do_save_cfgs = true;
                    }
                    if secondary_button(ui, palette, "取消").clicked() {
                        close_modal = true;
                    }
                });
            });
        });

    if let Some(inner) = win_resp {
        ctx.move_to_top(inner.response.layer_id);
    }

    if !modal_testing
        && !ctx.memory(|m| m.any_popup_open())
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
    {
        close_modal = true;
    }

    if !keep_open || close_modal {
        state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id)
            .close_cfg_modal();
    }
}
