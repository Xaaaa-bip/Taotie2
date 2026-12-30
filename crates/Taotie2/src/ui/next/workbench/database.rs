//! DatabaseTab: resizable connection/schema tree + right workspace with SQL
//! editor and sortable result grid / JSON view (cpui port).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use base64::Engine as _;
use cpui::{FileDialog, FileDialogOutcome, Shortcut, Sort, SortDirection, TableColumn, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::backend::{PendingResult, PluginExecuteResponse};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::next::theme::Palette;
use crate::ui::next::workbench::common::{
    build_module_params, pretty_json, take_tab_refresh, wb_empty_table_hint, workbench_toolbar,
};

const SQL_HISTORY_MAX: usize = 20;
const ROW_NUM_COL_W: f32 = 38.0;
const CFG_MODAL_KEY: &str = "db_cfg_modal";
const DRIVER_PICK_KEY: &str = "db_driver_pick";
const EXPORT_CSV_KEY: &str = "db_export_csv";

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
                let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
                let file_name = std::path::Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("provider.dll")
                    .to_string();
                obj.insert(
                    "driverDllBase64".to_string(),
                    Value::String(encoded.clone()),
                );
                obj.insert(
                    "driverDllName".to_string(),
                    Value::String(file_name.clone()),
                );
                obj.insert("driverJarBase64".to_string(), Value::String(encoded));
                obj.insert("driverJarName".to_string(), Value::String(file_name));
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

    split_tree_w: f32,
    split_sql_h: f32,
    export_csv: Option<(Vec<String>, Vec<Vec<String>>)>,
    export_in_flight: Option<String>,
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
            split_tree_w: 0.0,
            split_sql_h: 0.0,
            export_csv: None,
            export_in_flight: None,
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

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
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

    // Non-blocking file dialog results.
    if let Some(outcome) = ui.file_dialog_outcome(EXPORT_CSV_KEY) {
        match outcome {
            FileDialogOutcome::Chosen(paths) => {
                if let Some(path) = paths.first().cloned() {
                    if let Some(csv_buf) = state
                        .workbench_store
                        .get_or_default::<DatabaseTabState>(shell_id)
                        .export_in_flight
                        .take()
                    {
                        match std::fs::write(&path, csv_buf.as_bytes()) {
                            Ok(()) => state.toast_success(format!("已导出 CSV: {}", path.display())),
                            Err(e) => state.toast_error(format!("导出 CSV 失败: {e}")),
                        }
                    }
                } else {
                    state
                        .workbench_store
                        .get_or_default::<DatabaseTabState>(shell_id)
                        .export_in_flight = None;
                }
            }
            _ => {
                state
                    .workbench_store
                    .get_or_default::<DatabaseTabState>(shell_id)
                    .export_in_flight = None;
            }
        }
    }
    let export_req = state
        .workbench_store
        .get_or_default::<DatabaseTabState>(shell_id)
        .export_csv
        .take();
    if let Some((cols, rows)) = export_req {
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
        ui.show_file_dialog(
            EXPORT_CSV_KEY,
            FileDialog::save_file().file_name("query_result.csv"),
        );
        state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id)
            .export_in_flight = Some(csv_buf);
    }
    if let Some(path) = ui
        .file_dialog_result(DRIVER_PICK_KEY)
        .and_then(|paths| paths.first().cloned())
    {
        state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id)
            .cfg_draft
            .driver_dll_path = path.display().to_string();
    }

    let modal_open = state
        .workbench_store
        .get::<DatabaseTabState>(shell_id)
        .is_some_and(|s| s.cfg_modal_idx.is_some());
    if !modal_open && ui.shortcut_pressed(Shortcut::command('f')) {
        state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id)
            .focus_result_filter = true;
    }

    let (win_w, win_h) = ui.window_size();
    let mut tree_w = state
        .workbench_store
        .get_or_default::<DatabaseTabState>(shell_id)
        .split_tree_w;
    if tree_w <= 0.0 {
        tree_w = 220.0;
    }
    ui.resizable(&mut tree_w)
        .min(160.0)
        .min_rest(260.0)
        .first(|ui| {
            render_left_tree(ui, shell_id, &palette, state, &backend, &cfgs_key);
        })
        .second(|ui| {
            render_right_workspace(ui, shell_id, &palette, state, &backend, win_w, win_h);
        });
    state
        .workbench_store
        .get_or_default::<DatabaseTabState>(shell_id)
        .split_tree_w = tree_w;

    render_cfg_modal(ui, shell_id, &palette, state, &backend, &cfgs_key);
}

fn render_left_tree(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &crate::backend::BackendHandle,
    cfgs_key: &str,
) {
    ui.column()
        .fill()
        .bg(if palette.mode.is_dark() {
            palette.bg_surface
        } else {
            palette.bg_elevated
        })
        .gap(0)
        .children(|ui| {
            components::toolbar_strip(ui, palette, |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<DatabaseTabState>(shell_id);
                let tree_loading = st.pending_tree.is_some();
                ui.row()
                    .fill()
                    .items_center()
                    .px(8)
                    .gap(4)
                    .children(|ui| {
                        ui.text(format!("数据库 ({})", st.configs.len()))
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_primary);
                        if tree_loading {
                            ui.spinner();
                        }
                        ui.spacer();
                        if ui
                            .button("刷新")
                            .ghost()
                            .small()
                            .w(36.0)
                            .tooltip("列出当前配置下的数据库")
                            .clicked()
                        {
                            let idx = st.active_idx;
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
                        }
                        if ui
                            .button("+")
                            .ghost()
                            .small()
                            .w(24.0)
                            .tooltip("新建数据库连接配置")
                            .clicked()
                        {
                            let draft = DbConnConfig {
                                name: format!("连接 {}", st.configs.len() + 1),
                                ..DbConnConfig::default()
                            };
                            st.open_cfg_modal(usize::MAX, draft);
                            ui.open_dialog(CFG_MODAL_KEY);
                        }
                    });
            });

            components::toolbar_strip(ui, palette, |ui| {
                ui.row()
                    .fill()
                    .items_center()
                    .px(8)
                    .gap(4)
                    .children(|ui| {
                        let st = state
                            .workbench_store
                            .get_or_default::<DatabaseTabState>(shell_id);
                        ui.text_input(&mut st.tree_filter)
                            .small()
                            .w_fill()
                            .placeholder("过滤库 / 表...");
                        if !st.tree_filter.is_empty()
                            && ui
                                .button("×")
                                .ghost()
                                .small()
                                .w(22.0)
                                .tooltip("清除过滤")
                                .clicked()
                        {
                            st.tree_filter.clear();
                        }
                    });
            });

            let loading_dbs_idx = match state
                .workbench_store
                .get::<DatabaseTabState>(shell_id)
            {
                Some(st) => match &st.pending_tree {
                    Some((TreeLoadKind::Databases(idx), _)) => Some(*idx),
                    _ => None,
                },
                None => None,
            };
            let loading_tables_key = state
                .workbench_store
                .get::<DatabaseTabState>(shell_id)
                .and_then(|st| match &st.pending_tree {
                    Some((TreeLoadKind::Tables(idx, db), _)) => Some((*idx, db.clone())),
                    _ => None,
                });

            ui.column()
                .fill()
                .px(6)
                .py(4)
                .gap(2)
                .children(|ui| {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(2).children(|ui| {
                            let tq = state
                                .workbench_store
                                .get_or_default::<DatabaseTabState>(shell_id)
                                .tree_filter
                                .trim()
                                .to_ascii_lowercase();
                            let cfg_count = state
                                .workbench_store
                                .get_or_default::<DatabaseTabState>(shell_id)
                                .configs
                                .len();
                            let mut rendered_any = false;
                            let mut delete_cfg_idx: Option<usize> = None;

                            for idx in 0..cfg_count {
                                let (cfg, dbs, expanded, is_active, label, cfg_tip) = {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<DatabaseTabState>(shell_id);
                                    let cfg = st.configs[idx].clone();
                                    let dbs = st.dbs_by_cfg.get(&idx).cloned().unwrap_or_default();
                                    let expanded = st.expanded_cfgs.contains(&idx)
                                        || (!tq.is_empty()
                                            && dbs.iter().any(|d| d.to_ascii_lowercase().contains(&tq)));
                                    let is_active = st.active_idx == idx
                                        && st.selected_table.is_none()
                                        && st.selected_db.is_empty();
                                    let label = format!("{} [{}]", cfg.display_name(), cfg.driver);
                                    let cfg_tip = format!("{}:{}", cfg.host, cfg.port);
                                    (cfg, dbs, expanded, is_active, label, cfg_tip)
                                };
                                let cfg_matches = tq.is_empty()
                                    || cfg.display_name().to_ascii_lowercase().contains(&tq)
                                    || cfg.driver.to_ascii_lowercase().contains(&tq)
                                    || cfg.host.to_ascii_lowercase().contains(&tq);
                                let mut matched_db_entries: Vec<(String, Vec<String>, bool)> =
                                    Vec::new();
                                {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<DatabaseTabState>(shell_id);
                                    for db in &dbs {
                                        let db_key = format!("{idx}::{db}");
                                        let tbls = st
                                            .tables_by_db
                                            .get(&db_key)
                                            .cloned()
                                            .unwrap_or_default();
                                        if tq.is_empty() {
                                            matched_db_entries.push((db.clone(), tbls, false));
                                        } else {
                                            let db_matches =
                                                db.to_ascii_lowercase().contains(&tq);
                                            let matched_tbls: Vec<String> = tbls
                                                .iter()
                                                .filter(|t| t.to_ascii_lowercase().contains(&tq))
                                                .cloned()
                                                .collect();
                                            if cfg_matches || db_matches || !matched_tbls.is_empty() {
                                                let visible_tbls =
                                                    if cfg_matches || db_matches {
                                                        tbls
                                                    } else {
                                                        matched_tbls
                                                    };
                                                let auto_expand_db =
                                                    !db_matches && !visible_tbls.is_empty();
                                                matched_db_entries.push((
                                                    db.clone(),
                                                    visible_tbls,
                                                    auto_expand_db,
                                                ));
                                            }
                                        }
                                    }
                                }
                                if !tq.is_empty() && !cfg_matches && matched_db_entries.is_empty() {
                                    continue;
                                }
                                rendered_any = true;

                                // Config row.
                                let mut chev_clicked = false;
                                let mut row_resp_clicked = false;
                                let mut row_resp_dbl = false;
                                let mut ctx_action: Option<&'static str> = None;
                                let row_resp = ui
                                    .row()
                                    .w_fill()
                                    .items_center()
                                    .gap(2)
                                    .children_with_response(|ui| {
                                        let chev = ui
                                            .button(if expanded { "▾" } else { "▸" })
                                            .ghost()
                                            .small()
                                            .w(18.0)
                                            .response();
                                        chev_clicked = chev.clicked();
                                        let btn = ui.button(label.as_str()).small().w_fill();
                                        let btn = if is_active { btn.primary() } else { btn.ghost() };
                                        let resp = btn.tooltip(cfg_tip.clone()).response();
                                        row_resp_clicked = resp.clicked();
                                        row_resp_dbl = resp.double_clicked();
                                        resp
                                    })
                                    .1;
                                ui.context_menu(&row_resp).children(|ui| {
                                    if ui.menu_item("列出数据库").clicked() {
                                        ctx_action = Some("list_dbs");
                                    }
                                    if ui.menu_item("测试连接").clicked() {
                                        ctx_action = Some("test");
                                    }
                                    if ui.menu_item("编辑配置").clicked() {
                                        ctx_action = Some("edit");
                                    }
                                    if cfg_count > 1 && ui.menu_item("删除配置").danger().clicked() {
                                        ctx_action = Some("delete");
                                    }
                                });
                                if chev_clicked {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<DatabaseTabState>(shell_id);
                                    if st.expanded_cfgs.contains(&idx) {
                                        st.expanded_cfgs.remove(&idx);
                                    } else {
                                        st.expanded_cfgs.insert(idx);
                                        if !st.dbs_by_cfg.contains_key(&idx) {
                                            let conn_val = conn_value(&cfg);
                                            st.pending_tree = Some((
                                                TreeLoadKind::Databases(idx),
                                                backend.invoke_module(
                                                    shell_id,
                                                    "database",
                                                    build_module_params(
                                                        "databases",
                                                        json!({ "connection": conn_val }),
                                                    ),
                                                ),
                                            ));
                                        }
                                    }
                                }
                                if row_resp_clicked && !row_resp_dbl {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<DatabaseTabState>(shell_id);
                                    st.active_idx = idx;
                                    st.selected_db = cfg.database.clone();
                                    st.selected_table = None;
                                }
                                if row_resp_dbl {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<DatabaseTabState>(shell_id);
                                    st.active_idx = idx;
                                    let conn_val = conn_value(&cfg);
                                    st.pending_tree = Some((
                                        TreeLoadKind::Databases(idx),
                                        backend.invoke_module(
                                            shell_id,
                                            "database",
                                            build_module_params(
                                                "databases",
                                                json!({ "connection": conn_val }),
                                            ),
                                        ),
                                    ));
                                }
                                match ctx_action {
                                    Some("list_dbs") => {
                                        let st = state
                                            .workbench_store
                                            .get_or_default::<DatabaseTabState>(shell_id);
                                        st.active_idx = idx;
                                        let conn_val = conn_value(&cfg);
                                        st.pending_tree = Some((
                                            TreeLoadKind::Databases(idx),
                                            backend.invoke_module(
                                                shell_id,
                                                "database",
                                                build_module_params(
                                                    "databases",
                                                    json!({ "connection": conn_val }),
                                                ),
                                            ),
                                        ));
                                    }
                                    Some("test") => {
                                        let st = state
                                            .workbench_store
                                            .get_or_default::<DatabaseTabState>(shell_id);
                                        st.active_idx = idx;
                                        let conn_val = conn_value(&cfg);
                                        st.query_started_at = Some(Instant::now());
                                        st.pending_module = Some(backend.invoke_module(
                                            shell_id,
                                            "database",
                                            build_module_params(
                                                "test",
                                                json!({ "connection": conn_val }),
                                            ),
                                        ));
                                    }
                                    Some("edit") => {
                                        state
                                            .workbench_store
                                            .get_or_default::<DatabaseTabState>(shell_id)
                                            .active_idx = idx;
                                        state
                                            .workbench_store
                                            .get_or_default::<DatabaseTabState>(shell_id)
                                            .open_cfg_modal(idx, cfg.clone());
                                        ui.open_dialog(CFG_MODAL_KEY);
                                    }
                                    Some("delete") => delete_cfg_idx = Some(idx),
                                    _ => {}
                                }

                                if loading_dbs_idx == Some(idx) {
                                    ui.row().items_center().gap(6).px(18).children(|ui| {
                                        ui.spinner();
                                        ui.text("正在加载数据库...")
                                            .text_sm()
                                            .text_color(palette.text_muted);
                                    });
                                }

                                if expanded {
                                    if !dbs.is_empty() || loading_dbs_idx == Some(idx) || cfg_matches
                                    {
                                        if dbs.is_empty() && loading_dbs_idx != Some(idx) {
                                            if ui
                                                .button("↻ 点击加载数据库列表...")
                                                .ghost()
                                                .small()
                                                .tooltip("连接并列出当前配置的数据库")
                                                .clicked()
                                            {
                                                let st = state
                                                    .workbench_store
                                                    .get_or_default::<DatabaseTabState>(shell_id);
                                                st.active_idx = idx;
                                                let conn_val = conn_value(&cfg);
                                                st.pending_tree = Some((
                                                    TreeLoadKind::Databases(idx),
                                                    backend.invoke_module(
                                                        shell_id,
                                                        "database",
                                                        build_module_params(
                                                            "databases",
                                                            json!({ "connection": conn_val }),
                                                        ),
                                                    ),
                                                ));
                                            }
                                        }
                                        for (db, tbls, auto_expand_db) in matched_db_entries {
                                            let db_key = format!("{idx}::{db}");
                                            let db_exp = state
                                                .workbench_store
                                                .get_or_default::<DatabaseTabState>(shell_id)
                                                .expanded_dbs
                                                .contains(&db_key)
                                                || auto_expand_db;
                                            let db_sel = {
                                                let st = state
                                                    .workbench_store
                                                    .get_or_default::<DatabaseTabState>(shell_id);
                                                st.active_idx == idx
                                                    && st.selected_db == db
                                                    && st.selected_table.is_none()
                                            };
                                            let mut db_chev = false;
                                            let mut db_clicked = false;
                                            let mut db_dbl = false;
                                            let mut db_action: Option<&'static str> = None;
                                            let db_row = ui
                                                .row()
                                                .w_fill()
                                                .items_center()
                                                .pl(13.0)
                                                .gap(2)
                                                .children_with_response(|ui| {
                                                    let chev = ui
                                                        .button(if db_exp { "▾" } else { "▸" })
                                                        .ghost()
                                                        .small()
                                                        .w(18.0)
                                                        .response();
                                                    db_chev = chev.clicked();
                                                    let btn = ui
                                                        .button(format!("▸ {db}"))
                                                        .small()
                                                        .w_fill();
                                                    let btn = if db_sel {
                                                        btn.primary()
                                                    } else {
                                                        btn.ghost()
                                                    };
                                                    let resp = btn.response();
                                                    db_clicked = resp.clicked();
                                                    db_dbl = resp.double_clicked();
                                                    resp
                                                })
                                                .1;
                                            ui.context_menu(&db_row).children(|ui| {
                                                if ui.menu_item("列出数据表").clicked() {
                                                    db_action = Some("list_tables");
                                                }
                                                if ui.menu_item("复制库名").clicked() {
                                                    db_action = Some("copy");
                                                }
                                            });
                                            if db_chev {
                                                let st = state
                                                    .workbench_store
                                                    .get_or_default::<DatabaseTabState>(shell_id);
                                                if st.expanded_dbs.contains(&db_key) {
                                                    st.expanded_dbs.remove(&db_key);
                                                } else {
                                                    st.expanded_dbs.insert(db_key.clone());
                                                    if !st.tables_by_db.contains_key(&db_key) {
                                                        let mut cfg2 = cfg.clone();
                                                        cfg2.database = db.clone();
                                                        let conn_val = conn_value(&cfg2);
                                                        st.pending_tree = Some((
                                                            TreeLoadKind::Tables(
                                                                idx,
                                                                db.clone(),
                                                            ),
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
                                            if db_clicked && !db_dbl {
                                                let st = state
                                                    .workbench_store
                                                    .get_or_default::<DatabaseTabState>(shell_id);
                                                st.active_idx = idx;
                                                st.selected_db = db.clone();
                                                st.configs[idx].database = db.clone();
                                                st.selected_table = None;
                                            }
                                            if db_dbl || db_action == Some("list_tables") {
                                                let st = state
                                                    .workbench_store
                                                    .get_or_default::<DatabaseTabState>(shell_id);
                                                st.active_idx = idx;
                                                st.selected_db = db.clone();
                                                st.configs[idx].database = db.clone();
                                                let mut cfg2 = cfg.clone();
                                                cfg2.database = db.clone();
                                                let conn_val = conn_value(&cfg2);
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
                                            if db_action == Some("copy") {
                                                ui.copy_text(db.clone());
                                                state.toast_info("已复制库名到剪贴板");
                                            }

                                            if loading_tables_key
                                                .as_ref()
                                                .is_some_and(|(li, ldb)| {
                                                    *li == idx && ldb == &db
                                                })
                                            {
                                                ui.row().items_center().gap(6).px(30).children(|ui| {
                                                    ui.spinner();
                                                    ui.text("正在加载数据表...")
                                                        .text_sm()
                                                        .text_color(palette.text_muted);
                                                });
                                            }

                                            if db_exp {
                                                for tbl in tbls {
                                                    let tbl_sel = {
                                                        let st = state
                                                            .workbench_store
                                                            .get_or_default::<DatabaseTabState>(
                                                                shell_id,
                                                            );
                                                        st.active_idx == idx
                                                            && st.selected_db == db
                                                            && st.selected_table.as_deref()
                                                                == Some(tbl.as_str())
                                                    };
                                                    let mut tbl_clicked = false;
                                                    let mut tbl_dbl = false;
                                                    let mut tbl_action: Option<&'static str> = None;
                                                    let tbl_row = ui
                                                        .row()
                                                        .w_fill()
                                                        .pl(28.0)
                                                        .gap(2)
                                                        .children_with_response(|ui| {
                                                            let btn = ui
                                                                .button(tbl.as_str())
                                                                .small()
                                                                .w_fill();
                                                            let btn = if tbl_sel {
                                                                btn.primary()
                                                            } else {
                                                                btn.ghost()
                                                            };
                                                            let resp = btn.response();
                                                            tbl_clicked = resp.clicked();
                                                            tbl_dbl = resp.double_clicked();
                                                            resp
                                                        })
                                                        .1;
                                                    ui.context_menu(&tbl_row).children(|ui| {
                                                        if ui.menu_item("预览前 100 行").clicked() {
                                                            tbl_action = Some("preview");
                                                        }
                                                        if ui.menu_item("统计行数 (COUNT)").clicked() {
                                                            tbl_action = Some("count");
                                                        }
                                                        if ui.menu_item("查看建表语句").clicked() {
                                                            tbl_action = Some("ddl");
                                                        }
                                                        ui.menu_separator();
                                                        if ui.menu_item("复制表名").clicked() {
                                                            tbl_action = Some("copy");
                                                        }
                                                    });
                                                    if tbl_clicked && !tbl_dbl {
                                                        let st = state
                                                            .workbench_store
                                                            .get_or_default::<DatabaseTabState>(
                                                                shell_id,
                                                            );
                                                        st.active_idx = idx;
                                                        st.selected_db = db.clone();
                                                        st.configs[idx].database = db.clone();
                                                        st.selected_table = Some(tbl.clone());
                                                    }
                                                    if tbl_dbl || tbl_action.is_some() {
                                                        let sql = match tbl_action {
                                                            Some("count") => build_count_sql(&tbl),
                                                            Some("ddl") => {
                                                                build_ddl_sql(&cfg.driver, &tbl)
                                                            }
                                                            Some("copy") => String::new(),
                                                            _ => build_preview_sql(
                                                                &cfg.driver, &tbl,
                                                            ),
                                                        };
                                                        if tbl_action == Some("copy") {
                                                            ui.copy_text(tbl.clone());
                                                            state.toast_info("已复制表名到剪贴板");
                                                        } else {
                                                            let st = state
                                                                .workbench_store
                                                                .get_or_default::<DatabaseTabState>(
                                                                    shell_id,
                                                                );
                                                            st.active_idx = idx;
                                                            st.selected_db = db.clone();
                                                            st.configs[idx].database = db.clone();
                                                            st.selected_table = Some(tbl.clone());
                                                            st.exec_mode = "select".to_string();
                                                            st.sql_query = sql;
                                                            let sql_trimmed = st.sql_query.trim().to_string();
                                                            st.push_history(&sql_trimmed);
                                                            let mut cfg2 = cfg.clone();
                                                            cfg2.database = db.clone();
                                                            let conn_val = conn_value(&cfg2);
                                                            st.query_started_at = Some(Instant::now());
                                                            st.pending_plugin_query = Some(
                                                                backend.execute_plugin(
                                                                    shell_id,
                                                                    "db.query",
                                                                    json!({ "connection": conn_val, "sql": sql_trimmed }),
                                                                ),
                                                            );
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            if let Some(rm_idx) = delete_cfg_idx {
                                let st = state
                                    .workbench_store
                                    .get_or_default::<DatabaseTabState>(shell_id);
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
                                    if let Ok(json_str) = serde_json::to_string(&st.configs) {
                                        st.pending_save_cfgs =
                                            Some(backend.set_setting(cfgs_key, json_str));
                                    }
                                }
                            }

                            if !rendered_any && !tq.is_empty() {
                                ui.column().pt(12).w_fill().children(|ui| {
                                    ui.text("无匹配的连接、库或表")
                                        .text_sm()
                                        .text_color(palette.text_muted);
                                });
                            }
                        });
                    });
                });
        });
}

fn render_right_workspace(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &crate::backend::BackendHandle,
    _win_w: f32,
    win_h: f32,
) {
    ui.column().fill().gap(0).children(|ui| {
        // 1. Top connection bar.
        workbench_toolbar(ui, palette, |ui| {
            ui.row()
                .fill()
                .items_center()
                .px(10)
                .gap(6)
                .children(|ui| {
                    let st = state
                        .workbench_store
                        .get_or_default::<DatabaseTabState>(shell_id);
                    let running =
                        st.pending_plugin_query.is_some() || st.pending_module.is_some();
                    let idx = st.active_idx.min(st.configs.len().saturating_sub(1));
                    let active_cfg = st.configs.get(idx).cloned().unwrap_or_default();

                    let cfg_opts: Vec<(usize, String)> = st
                        .configs
                        .iter()
                        .enumerate()
                        .map(|(i, c)| (i, c.display_name()))
                        .collect();
                    let mut chosen_idx = idx;
                    ui.select(&mut chosen_idx, &cfg_opts).w(146.0).small();
                    if chosen_idx != st.active_idx {
                        st.active_idx = chosen_idx;
                        st.selected_db = st.configs[chosen_idx].database.clone();
                        st.selected_table = None;
                    }
                    ui.text(format!(
                        "{} · {}:{}",
                        active_cfg.driver, active_cfg.host, active_cfg.port
                    ))
                    .mono()
                    .text_sm()
                    .text_color(palette.text_muted);
                    ui.vertical_separator();
                    ui.text("库:")
                        .text_sm()
                        .text_color(palette.text_muted);
                    let mut db_buf = st.selected_db.clone();
                    if ui
                        .text_input(&mut db_buf)
                        .small()
                        .w(104.0)
                        .placeholder("默认库名")
                        .changed()
                    {
                        st.selected_db = db_buf.clone();
                        if let Some(c) = st.configs.get_mut(idx) {
                            c.database = db_buf;
                        }
                    }
                    ui.spacer();
                    if ui
                        .button("编辑")
                        .outline()
                        .small()
                        .tooltip("编辑当前数据库连接配置")
                        .clicked()
                    {
                        st.open_cfg_modal(idx, active_cfg.clone());
                        ui.open_dialog(CFG_MODAL_KEY);
                    }
                    if ui
                        .button("测试")
                        .outline()
                        .small()
                        .disabled(running)
                        .tooltip("测试当前数据库连接")
                        .clicked()
                    {
                        let conn_val = conn_value(&active_cfg);
                        st.query_started_at = Some(Instant::now());
                        st.pending_module = Some(backend.invoke_module(
                            shell_id,
                            "database",
                            build_module_params("test", json!({ "connection": conn_val })),
                        ));
                    }
                    if ui
                        .button("驱动")
                        .outline()
                        .small()
                        .disabled(running)
                        .tooltip("检测目标可用数据库驱动")
                        .clicked()
                    {
                        let conn_val = conn_value(&active_cfg);
                        st.query_started_at = Some(Instant::now());
                        st.pending_module = Some(backend.invoke_module(
                            shell_id,
                            "database",
                            build_module_params("drivers", json!({ "connection": conn_val })),
                        ));
                    }
                });
        });

        // Error banner.
        let err_copy = state
            .workbench_store
            .get::<DatabaseTabState>(shell_id)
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
                    .get_or_default::<DatabaseTabState>(shell_id)
                    .error = None;
            }
            components::hline(ui, palette);
        }
        ui.column().h(4).w_fill();
        components::hline(ui, palette);

        // 2. Vertical resizable split: SQL editor + result panel.
        let mut sql_h = state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id)
            .split_sql_h;
        let usable_h = (win_h - 130.0).max(200.0);
        if sql_h <= 0.0 {
            sql_h = (usable_h * 0.34).clamp(120.0, 260.0);
        }
        ui.resizable(&mut sql_h)
            .vertical()
            .min(96.0)
            .min_rest(120.0)
            .first(|ui| {
                render_sql_editor(ui, shell_id, palette, state, backend);
            })
            .second(|ui| {
                render_result_panel(ui, shell_id, palette, state, win_h);
            });
        state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id)
            .split_sql_h = sql_h;
    });
}

fn render_sql_editor(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &crate::backend::BackendHandle,
) {
    ui.column()
        .fill()
        .bg(palette.code_bg)
        .gap(0)
        .children(|ui| {
            components::toolbar_strip(ui, palette, |ui| {
                ui.row()
                    .fill()
                    .items_center()
                    .px(10)
                    .gap(6)
                    .children(|ui| {
                        let st = state
                            .workbench_store
                            .get_or_default::<DatabaseTabState>(shell_id);
                        let running =
                            st.pending_plugin_query.is_some() || st.pending_module.is_some();
                        if ui
                            .button("执行 (Ctrl+Enter)")
                            .primary()
                            .small()
                            .disabled(running)
                            .tooltip("执行当前 SQL (Ctrl+Enter)")
                            .clicked()
                        {
                            let sql_trimmed = st.sql_query.trim().to_string();
                            let idx = st.active_idx.min(st.configs.len().saturating_sub(1));
                            let active_cfg = st.configs.get(idx).cloned().unwrap_or_default();
                            let conn_val = conn_value(&active_cfg);
                            st.query_started_at = Some(Instant::now());
                            if st.exec_mode == "execute" {
                                st.push_history(&sql_trimmed);
                                st.pending_module = Some(backend.invoke_module(
                                    shell_id,
                                    "database",
                                    build_module_params(
                                        "execute",
                                        json!({ "connection": conn_val, "sql": sql_trimmed }),
                                    ),
                                ));
                            } else {
                                st.push_history(&sql_trimmed);
                                st.pending_plugin_query = Some(backend.execute_plugin(
                                    shell_id,
                                    "db.query",
                                    json!({ "connection": conn_val, "sql": sql_trimmed }),
                                ));
                            }
                        }
                        if running {
                            ui.spinner();
                        }
                        let mode_opts = [
                            ("select".to_string(), "查询 (SELECT)".to_string()),
                            ("execute".to_string(), "更新 (DML)".to_string()),
                        ];
                        let mut mode = st.exec_mode.clone();
                        ui.select(&mut mode, &mode_opts).w(118.0).small();
                        if mode != st.exec_mode {
                            st.exec_mode = mode;
                        }
                        let example_resp = ui.button("常用 SQL ▼").outline().small().response();
                        ui.popover(&example_resp).children(|ui| {
                            ui.column().w(200.0).gap(1).children(|ui| {
                                for (lbl, sql) in SQL_EXAMPLES {
                                    if ui.menu_item(*lbl).clicked() {
                                        st.sql_query = (*sql).to_string();
                                    }
                                }
                            });
                        });
                        let hist_label = format!("历史 ({}/{SQL_HISTORY_MAX})", st.sql_history.len());
                        let hist_resp = ui.button(hist_label).outline().small().response();
                        ui.popover(&hist_resp).children(|ui| {
                            ui.column().w(360.0).gap(1).children(|ui| {
                                if st.sql_history.is_empty() {
                                    ui.text("暂无执行历史")
                                        .text_sm()
                                        .text_color(palette.text_muted);
                                } else {
                                    let history_snapshot = st.sql_history.clone();
                                    for sql in history_snapshot {
                                        let preview = truncate_sql_preview(&sql, 56);
                                        if ui.menu_item(preview).tooltip(sql.clone()).clicked()
                                        {
                                            st.sql_query = sql;
                                        }
                                    }
                                    ui.menu_separator();
                                    if ui.menu_item("清空历史").clicked() {
                                        st.sql_history.clear();
                                    }
                                }
                            });
                        });
                        ui.spacer();
                        if ui.button("清空").outline().small().clicked() {
                            st.sql_query.clear();
                        }
                    });
            });
            components::hline(ui, palette);

            let st = state
                .workbench_store
                .get_or_default::<DatabaseTabState>(shell_id);
            ui.column()
                .fill()
                .bg(palette.code_bg)
                .children(|ui| {
                    code_editor::render(
                        ui,
                        palette,
                        &format!("db_sql_editor_{shell_id}"),
                        &mut st.sql_query,
                        CodeLang::Sql,
                        true,
                        false,
                        true,
                        "输入 SQL 语句，按 Ctrl+Enter 执行...",
                    );
                });
        });
}

fn render_result_panel(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    win_h: f32,
) {
    ui.column()
        .fill()
        .bg(palette.bg_surface)
        .gap(0)
        .children(|ui| {
            let (parsed_table, elapsed_ms, has_result_text, raw_result_text, sort_col, sort_asc) = {
                let st = state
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

            let filter_q = state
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
                        filter_q.is_empty()
                            || r.iter().any(|c| c.to_ascii_lowercase().contains(&filter_q))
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

            let mut do_copy_result = false;
            let mut last_sort_update: Option<Option<usize>> = None;
            let mut selected_update: Option<usize> = None;
            let mut copy_cell_text: Option<String> = None;

            // Result top bar.
            components::toolbar_strip(ui, palette, |ui| {
                ui.row()
                    .fill()
                    .items_center()
                    .px(10)
                    .gap(6)
                    .children(|ui| {
                        let st = state
                            .workbench_store
                            .get_or_default::<DatabaseTabState>(shell_id);
                        for (raw, label) in [(false, "表格"), (true, "JSON")] {
                            let active = st.raw_mode == raw;
                            let btn = ui.button(label).small();
                            let btn = if active { btn.primary() } else { btn.ghost() };
                            if btn.clicked() {
                                st.raw_mode = raw;
                            }
                        }
                        ui.vertical_separator();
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
                        if let Some(txt) = stats_txt {
                            ui.text(txt)
                                .text_sm()
                                .font_semibold()
                                .text_color(if parsed_table.is_some() {
                                    palette.text_primary
                                } else {
                                    palette.text_muted
                                });
                        }
                        if let Some(ms) = elapsed_ms {
                            ui.text(format!("{ms} ms"))
                                .mono()
                                .text_sm()
                                .text_color(palette.text_muted);
                        }
                        let focus_req = st.focus_result_filter;
                        let filter_resp = ui
                            .text_input(&mut st.result_filter)
                            .small()
                            .w(140.0)
                            .placeholder("过滤结果 (Ctrl+F)...")
                            .response();
                        if focus_req {
                            ui.focus(&filter_resp);
                            st.focus_result_filter = false;
                        }
                        if !st.result_filter.is_empty()
                            && ui
                                .button("×")
                                .ghost()
                                .small()
                                .w(22.0)
                                .tooltip("清除过滤")
                                .clicked()
                        {
                            st.result_filter.clear();
                        }
                        ui.spacer();
                        if has_result_text && ui.button("复制").outline().small().clicked() {
                            do_copy_result = true;
                        }
                        if let Some((cols, rows)) = &parsed_table {
                            if ui.button("导出 CSV").outline().small().clicked() {
                                let export_rows = visible_indices
                                    .iter()
                                    .map(|&i| rows[i].clone())
                                    .collect::<Vec<_>>();
                                st.export_csv = Some((cols.clone(), export_rows));
                            }
                        }
                    });
            });

            if do_copy_result {
                ui.copy_text(raw_result_text.clone());
                state.toast_info("结果已复制到剪贴板");
            }

            let raw_mode = state
                .workbench_store
                .get_or_default::<DatabaseTabState>(shell_id)
                .raw_mode;

            if !raw_mode {
                if let Some((cols, rows)) = parsed_table.clone() {
                    if visible_indices.is_empty() {
                        wb_empty_table_hint(
                            ui,
                            palette,
                            "无匹配过滤条件的数据行 — 请调整或清除过滤关键字",
                        );
                    } else {
                        let selected_row_idx = state
                            .workbench_store
                            .get::<DatabaseTabState>(shell_id)
                            .and_then(|s| s.selected_row_idx);
                        let mut selected_visible: Option<usize> = selected_row_idx
                            .and_then(|orig| visible_indices.iter().position(|&i| i == orig));
                        let selected_before = selected_visible;

                        let mut table_cols: Vec<TableColumn> =
                            Vec::with_capacity(cols.len() + 1);
                        table_cols.push(TableColumn::new("#").w(ROW_NUM_COL_W));
                        for (ci, c) in cols.iter().enumerate() {
                            let col = if ci + 1 == cols.len() {
                                TableColumn::new(c.as_str()).w_fill().sortable()
                            } else {
                                TableColumn::new(c.as_str()).w(150.0).sortable()
                            };
                            table_cols.push(col);
                        }
                        let sort_index = sort_col.map(|sc| sc + 1);
                        let mut sort: Option<Sort> = sort_index.map(|idx| {
                            if sort_asc {
                                Sort::ascending(idx)
                            } else {
                                Sort::descending(idx)
                            }
                        });
                        let table_h = (win_h - 420.0).max(140.0);
                        let table = ui
                            .table(&table_cols, visible_indices.len())
                            .row_height(26.0)
                            .h(table_h)
                            .selected(&mut selected_visible)
                            .sort(&mut sort)
                            .show(|row, vis_idx| {
                                let orig_idx = visible_indices[vis_idx];
                                let r = &rows[orig_idx];
                                let row_resp = row.response();
                                row.cell(|ui| {
                                    ui.context_menu(&row_resp).children(|ui| {
                                        if ui.menu_item("复制整行 (TSV)").clicked() {
                                            copy_cell_text = Some(r.join("\t"));
                                        }
                                    });
                                    ui.text((vis_idx + 1).to_string())
                                        .mono()
                                        .text_sm()
                                        .muted();
                                });
                                for col_idx in 0..cols.len() {
                                    let cell = r
                                        .get(col_idx)
                                        .map(String::as_str)
                                        .unwrap_or("");
                                    let null_cell = is_null_cell(cell);
                                    row.cell(|ui| {
                                        let text = if null_cell { "NULL" } else { cell };
                                        let color = if null_cell {
                                            palette.text_muted
                                        } else {
                                            palette.text_primary
                                        };
                                        let cell_resp = ui
                                            .text(text)
                                            .mono()
                                            .text_sm()
                                            .text_color(color)
                                            .truncate()
                                            .tooltip(if null_cell { "NULL" } else { cell })
                                            .response();
                                        ui.context_menu(&cell_resp).children(|ui| {
                                            if ui.menu_item("复制单元格").clicked() {
                                                copy_cell_text = Some(cell.to_string());
                                            }
                                            if ui.menu_item("复制整行 (TSV)").clicked() {
                                                copy_cell_text = Some(r.join("\t"));
                                            }
                                        });
                                    });
                                }
                            });
                        if table.sort_changed() {
                            if let Some(s) = sort {
                                if s.column == 0 {
                                    last_sort_update = Some(None);
                                } else {
                                    last_sort_update = Some(Some(s.column - 1));
                                    let _ = s.direction == SortDirection::Ascending;
                                }
                            }
                        }
                        if selected_visible != selected_before {
                            if let Some(i) = selected_visible {
                                selected_update = Some(visible_indices[i]);
                            }
                        }
                    }
                }
            }

            if raw_mode || parsed_table.is_none() {
                let st = state
                    .workbench_store
                    .get_or_default::<DatabaseTabState>(shell_id);
                if st.result_text.is_empty() {
                    wb_empty_table_hint(
                        ui,
                        palette,
                        "暂无查询结果 — 在上方输入 SQL 后点击「执行 (Ctrl+Enter)」查看结果集",
                    );
                } else {
                    let table_h = (win_h - 420.0).max(140.0);
                    ui.column()
                        .fill()
                        .bg(palette.code_bg)
                        .p(8)
                        .children(|ui| {
                            ui.column()
                                .w_fill()
                                .h(table_h)
                                .children(|ui| {
                                    code_editor::render(
                                        ui,
                                        palette,
                                        &format!("db_result_{shell_id}"),
                                        &mut st.result_text,
                                        CodeLang::Auto,
                                        false,
                                        false,
                                        true,
                                        "",
                                    );
                                });
                        });
                }
            }

            if let Some(sel_idx) = selected_update {
                state
                    .workbench_store
                    .get_or_default::<DatabaseTabState>(shell_id)
                    .selected_row_idx = Some(sel_idx);
            }
            if let Some(target_sort) = last_sort_update {
                let st = state
                    .workbench_store
                    .get_or_default::<DatabaseTabState>(shell_id);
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
                ui.copy_text(txt);
                state.toast_info("已复制到剪贴板");
            }
        });
}

fn render_cfg_modal(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &crate::backend::BackendHandle,
    cfgs_key: &str,
) {
    let modal_idx = state
        .workbench_store
        .get::<DatabaseTabState>(shell_id)
        .and_then(|s| s.cfg_modal_idx);
    let Some(target_idx) = modal_idx else {
        return;
    };
    if !ui.is_dialog_open(CFG_MODAL_KEY) {
        ui.open_dialog(CFG_MODAL_KEY);
    }
    let runtime_lower = state
        .find_shell(shell_id)
        .map(|s| format!("{:?}", s.runtime).to_ascii_lowercase())
        .unwrap_or_default();
    let is_dotnet_target = ws_family::family_for_runtime(&runtime_lower).is_some_and(|f| {
        matches!(
            f.id,
            ws_family::FamilyId::CSharp | ws_family::FamilyId::NetCore
        )
    });
    let is_java_target = ws_family::family_for_runtime(&runtime_lower)
        .is_some_and(|f| matches!(f.id, ws_family::FamilyId::Java));
    let title = if target_idx == usize::MAX {
        "新建数据库连接"
    } else {
        "编辑数据库连接"
    };

    let mut close_modal = false;
    let mut save_modal = false;
    let mut test_modal = false;
    let mut pick_driver = false;

    ui.dialog(CFG_MODAL_KEY).title(title).children(|ui| {
        ui.column().w(420.0).gap(6).children(|ui| {
            let st = state
                .workbench_store
                .get_or_default::<DatabaseTabState>(shell_id);
            let testing = st.pending_modal_test.is_some();

            let mut row = |label: &str,
                           ui: &mut Ui<'_>,
                           f: &mut dyn FnMut(&mut Ui<'_>)| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text(label).w(100.0).text_sm().muted();
                    f(ui);
                });
            };

            row("配置名称:", ui, &mut |ui| {
                ui.text_input(&mut st.cfg_draft.name).small().w_fill();
            });
            let drivers: &[(&str, u16)] = &[
                ("mysql", 3306),
                ("postgresql", 5432),
                ("mssql", 1433),
                ("oracle", 1521),
                ("sqlite", 0),
                ("h2", 0),
                ("dm", 5236),
                ("kingbase", 54321),
            ];
            let driver_opts: Vec<(String, String)> = drivers
                .iter()
                .filter(|(drv, _)| !(is_dotnet_target && *drv == "h2"))
                .map(|(drv, _)| ((*drv).to_string(), (*drv).to_string()))
                .collect();
            row("数据库驱动:", ui, &mut |ui| {
                let mut drv = st.cfg_draft.driver.clone();
                if !driver_opts.iter().any(|(v, _)| *v == drv) {
                    drv = "mysql".to_string();
                }
                ui.select(&mut drv, &driver_opts).w(220.0).small();
                if drv != st.cfg_draft.driver {
                    st.cfg_draft.driver = drv.clone();
                    if let Some((_, port)) = drivers.iter().find(|(d, _)| *d == drv.as_str()) {
                        if *port > 0 {
                            st.cfg_draft.port = *port;
                        }
                    }
                }
            });
            row("主机地址:", ui, &mut |ui| {
                ui.text_input(&mut st.cfg_draft.host).small().w_fill();
            });
            row("端口:", ui, &mut |ui| {
                ui.number_input(&mut st.cfg_draft.port, 0..=65535)
                    .w(110.0);
            });
            row("默认数据库:", ui, &mut |ui| {
                ui.text_input(&mut st.cfg_draft.database)
                    .small()
                    .w_fill();
            });
            row("用户名:", ui, &mut |ui| {
                ui.text_input(&mut st.cfg_draft.username)
                    .small()
                    .w_fill();
            });
            row("密码:", ui, &mut |ui| {
                let show_password = st.cfg_show_password;
                if show_password {
                    ui.text_input(&mut st.cfg_draft.password).small().w_fill();
                } else {
                    ui.text_input(&mut st.cfg_draft.password)
                        .small()
                        .password()
                        .w_fill();
                }
                let toggle_lbl = if st.cfg_show_password { "隐藏" } else { "显示" };
                if ui
                    .button(toggle_lbl)
                    .outline()
                    .small()
                    .tooltip(if st.cfg_show_password {
                        "隐藏密码"
                    } else {
                        "显示密码"
                    })
                    .clicked()
                {
                    st.cfg_show_password = !st.cfg_show_password;
                }
            });
            row("字符编码:", ui, &mut |ui| {
                ui.text_input(&mut st.cfg_draft.charset)
                    .small()
                    .w_fill();
            });

            let (driver_label, driver_hint, pick_label, filter_name, filter_exts) =
                if is_java_target {
                    (
                        "驱动 JAR (Java，可选):",
                        "mssql-jdbc.jar / ojdbc.jar / postgresql.jar ...",
                        "选择 JAR",
                        "Java Driver JAR",
                        &["jar"][..],
                    )
                } else {
                    (
                        "驱动 DLL (C#，可选):",
                        "MySql.Data.dll / Npgsql.dll / DmProvider.dll ...",
                        "选择 DLL",
                        ".NET Assembly",
                        &["dll", "exe"][..],
                    )
                };
            row(driver_label, ui, &mut |ui| {
                ui.text_input(&mut st.cfg_draft.driver_dll_path)
                    .small()
                    .w_fill()
                    .placeholder(driver_hint);
                if ui
                    .button(pick_label)
                    .outline()
                    .small()
                    .clicked()
                {
                    pick_driver = true;
                }
            });
            let _ = filter_name;
            let _ = filter_exts;

            if testing {
                ui.row().items_center().gap(6).children(|ui| {
                    ui.spinner();
                    ui.text("正在测试连接...")
                        .text_sm()
                        .text_color(palette.text_muted);
                });
            } else if let Some((ok, msg)) = st.modal_test_status.clone() {
                let (bg, fg) = if ok {
                    (palette.success_soft, palette.success)
                } else {
                    (palette.danger_soft, palette.danger)
                };
                ui.column()
                    .w_fill()
                    .bg(bg)
                    .border(1.0, fg)
                    .rounded(3.0)
                    .px(8)
                    .py(5)
                    .children(|ui| {
                        ui.text(msg.as_str()).text_sm().text_color(fg);
                    });
            }

            components::hline(ui, palette);
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                if ui
                    .button("测试连接")
                    .outline()
                    .small()
                    .disabled(testing)
                    .tooltip("使用当前表单参数测试数据库连接")
                    .clicked()
                {
                    test_modal = true;
                }
                ui.spacer();
                if ui.button("取消").outline().small().clicked() {
                    close_modal = true;
                }
                if ui.button("保存配置").primary().small().clicked() {
                    save_modal = true;
                }
            });
            let _ = &mut row;
        });
    });

    if pick_driver {
        let exts: &[&str] = if is_java_target {
            &["jar"]
        } else {
            &["dll", "exe"]
        };
        let filter = if is_java_target {
            "Java Driver JAR"
        } else {
            ".NET Assembly"
        };
        ui.show_file_dialog(
            DRIVER_PICK_KEY,
            FileDialog::open_file().filter(filter, exts),
        );
    }
    if test_modal {
        let st = state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id);
        let draft_val = conn_value(&st.cfg_draft);
        st.modal_test_status = None;
        st.modal_test_started_at = Some(Instant::now());
        st.pending_modal_test = Some(backend.invoke_module(
            shell_id,
            "database",
            build_module_params("test", json!({ "connection": draft_val })),
        ));
    }
    if save_modal {
        let st = state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id);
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
        if let Ok(json_str) = serde_json::to_string(&st.configs) {
            st.pending_save_cfgs = Some(backend.set_setting(cfgs_key, json_str));
        }
        close_modal = true;
    }
    if close_modal || ui.dialog_dismissed(CFG_MODAL_KEY) {
        state
            .workbench_store
            .get_or_default::<DatabaseTabState>(shell_id)
            .close_cfg_modal();
        ui.close_dialog(CFG_MODAL_KEY);
    }
}
