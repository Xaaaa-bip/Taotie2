//! DatabaseTab: Glutton-style split (`230px` left connection/schema tree,
//! right vertical split with TOP `58%` result grid and BOTTOM `42%` SQL editor).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use egui::{Frame, Key, Margin, RichText, Stroke, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::backend::{PendingResult, PluginExecuteResponse};
use crate::ui::components::{
    code_block, copy_to_clipboard, error_banner, flat_bar_frame, ghost_button,
    highlight_code_layout_job, hline, icon_button, paint_icon, primary_button, secondary_button,
    IconKind,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::workbench::common::{
    build_module_params, pretty_json, take_tab_refresh, tree_chevron_button, wb_empty_table_hint,
    wb_header_cell, wb_table_cell_bg, workbench_table_frame, workbench_toolbar,
};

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
    selected_db: String,
    selected_table: Option<String>,
    selected_row_idx: Option<usize>,

    exec_mode: String,
    sql_query: String,
    result_filter: String,
    raw_mode: bool,
    result_value: Option<Value>,
    result_text: String,
    last_elapsed_ms: Option<u64>,
    error: Option<String>,

    cfg_modal_idx: Option<usize>,
    cfg_draft: DbConnConfig,

    pending_load_cfgs: Option<PendingResult<Option<String>>>,
    pending_load_legacy: Option<PendingResult<Option<String>>>,
    pending_save_cfgs: Option<PendingResult<()>>,
    pending_plugin_query: Option<PendingResult<PluginExecuteResponse>>,
    pending_module: Option<PendingResult<Value>>,
    pending_tree: Option<(TreeLoadKind, PendingResult<Value>)>,
    query_started_at: Option<Instant>,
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
            selected_db: String::new(),
            selected_table: None,
            selected_row_idx: None,
            exec_mode: "select".to_string(),
            sql_query: "SELECT 1;".to_string(),
            result_filter: String::new(),
            raw_mode: false,
            result_value: None,
            result_text: String::new(),
            last_elapsed_ms: None,
            error: None,
            cfg_modal_idx: None,
            cfg_draft: DbConnConfig::default(),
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

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let cfgs_key = format!("db.configs.{shell_id}");
    let legacy_key = format!("db.config.{shell_id}");
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Database);

    let mut do_save_cfgs = false;
    let mut do_run_query = false;
    let mut do_run_module: Option<&'static str> = None;
    let mut do_fetch_dbs: Option<usize> = None;
    let mut do_fetch_tables: Option<(usize, String)> = None;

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

    ui.spacing_mut().item_spacing = Vec2::ZERO;

    // 1. Left 230px Glutton Connection/Schema Tree
    egui::SidePanel::left(egui::Id::new(("db_left_tree", shell_id)))
        .default_width(230.0)
        .min_width(170.0)
        .max_width(320.0)
        .resizable(true)
        .show_separator_line(false)
        .frame(
            Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(Margin::ZERO),
        )
        .show_inside(ui, |ui| {
            let panel_rect = ui.max_rect();
            let st = state
                .workbench_store
                .get_or_default::<DatabaseTabState>(shell_id);

            flat_bar_frame(&palette)
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                    ui.horizontal(|ui| {
                        paint_icon(ui, IconKind::Database, 13.5, palette.accent);
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("数据库 ({})", st.configs.len()))
                                .size(12.0)
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(
                                ui,
                                &palette,
                                IconKind::Refresh,
                                13.0,
                                "列出当前配置下的数据库",
                            )
                            .clicked()
                            {
                                do_fetch_dbs = Some(st.active_idx);
                            }
                            if icon_button(ui, &palette, IconKind::Plus, 13.0, "新建数据库连接配置")
                                .clicked()
                            {
                                st.cfg_modal_idx = Some(usize::MAX);
                                st.cfg_draft = DbConnConfig {
                                    name: format!("连接 {}", st.configs.len() + 1),
                                    ..DbConnConfig::default()
                                };
                            }
                        });
                    });
                });
            hline(ui, &palette);

            Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("db_tree_scroll", shell_id))
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                            let cfg_count = st.configs.len();
                            for idx in 0..cfg_count {
                                let cfg = st.configs[idx].clone();
                                let expanded = st.expanded_cfgs.contains(&idx);
                                let is_active = st.active_idx == idx
                                    && st.selected_table.is_none()
                                    && st.selected_db.is_empty();
                                ui.horizontal(|ui| {
                                    if tree_chevron_button(ui, &palette, expanded).clicked() {
                                        if expanded {
                                            st.expanded_cfgs.remove(&idx);
                                        } else {
                                            st.expanded_cfgs.insert(idx);
                                            if !st.dbs_by_cfg.contains_key(&idx) {
                                                do_fetch_dbs = Some(idx);
                                            }
                                        }
                                    }
                                    paint_icon(ui, IconKind::Database, 13.0, palette.accent);
                                    let label = format!("{} [{}]", cfg.display_name(), cfg.driver);
                                    let resp = ui
                                        .add(egui::SelectableLabel::new(
                                            is_active,
                                            RichText::new(label).size(12.0),
                                        ))
                                        .on_hover_text(format!("{}:{}", cfg.host, cfg.port));
                                    if resp.clicked() {
                                        st.active_idx = idx;
                                        st.selected_db = cfg.database.clone();
                                        st.selected_table = None;
                                    }
                                    if resp.double_clicked() {
                                        st.active_idx = idx;
                                        do_fetch_dbs = Some(idx);
                                    }
                                    resp.context_menu(|ui| {
                                        if ui.button("列出数据库").clicked() {
                                            st.active_idx = idx;
                                            do_fetch_dbs = Some(idx);
                                            ui.close_menu();
                                        }
                                        if ui.button("测试连接").clicked() {
                                            st.active_idx = idx;
                                            do_run_module = Some("test");
                                            ui.close_menu();
                                        }
                                        if ui.button("编辑配置").clicked() {
                                            st.active_idx = idx;
                                            st.cfg_modal_idx = Some(idx);
                                            st.cfg_draft = cfg.clone();
                                            ui.close_menu();
                                        }
                                        if st.configs.len() > 1 && ui.button("删除配置").clicked()
                                        {
                                            st.configs.remove(idx);
                                            if st.active_idx >= st.configs.len() {
                                                st.active_idx = st.configs.len().saturating_sub(1);
                                            }
                                            do_save_cfgs = true;
                                            ui.close_menu();
                                        }
                                    });
                                });

                                if expanded {
                                    let dbs = st.dbs_by_cfg.get(&idx).cloned().unwrap_or_default();
                                    for db in dbs {
                                        let db_key = format!("{idx}::{db}");
                                        let db_exp = st.expanded_dbs.contains(&db_key);
                                        let db_sel = st.active_idx == idx
                                            && st.selected_db == db
                                            && st.selected_table.is_none();
                                        ui.horizontal(|ui| {
                                            ui.add_space(13.0);
                                            if tree_chevron_button(ui, &palette, db_exp).clicked() {
                                                if db_exp {
                                                    st.expanded_dbs.remove(&db_key);
                                                } else {
                                                    st.expanded_dbs.insert(db_key.clone());
                                                    if !st.tables_by_db.contains_key(&db_key) {
                                                        do_fetch_tables = Some((idx, db.clone()));
                                                    }
                                                }
                                            }
                                            paint_icon(
                                                ui,
                                                IconKind::Folder,
                                                12.5,
                                                palette.folder_accent,
                                            );
                                            let resp = ui.add(egui::SelectableLabel::new(
                                                db_sel,
                                                RichText::new(&db).monospace().size(11.5),
                                            ));
                                            if resp.clicked() {
                                                st.active_idx = idx;
                                                st.selected_db = db.clone();
                                                st.configs[idx].database = db.clone();
                                                st.selected_table = None;
                                            }
                                            if resp.double_clicked() {
                                                st.active_idx = idx;
                                                st.selected_db = db.clone();
                                                st.configs[idx].database = db.clone();
                                                do_fetch_tables = Some((idx, db.clone()));
                                            }
                                            resp.context_menu(|ui| {
                                                if ui.button("列出数据表").clicked() {
                                                    st.active_idx = idx;
                                                    st.selected_db = db.clone();
                                                    st.configs[idx].database = db.clone();
                                                    do_fetch_tables = Some((idx, db.clone()));
                                                    ui.close_menu();
                                                }
                                                if ui.button("复制库名").clicked() {
                                                    copy_to_clipboard(ui.ctx(), &db);
                                                    ui.close_menu();
                                                }
                                            });
                                        });

                                        if db_exp {
                                            let tbls = st
                                                .tables_by_db
                                                .get(&db_key)
                                                .cloned()
                                                .unwrap_or_default();
                                            for tbl in tbls {
                                                let tbl_sel = st.active_idx == idx
                                                    && st.selected_db == db
                                                    && st.selected_table.as_deref()
                                                        == Some(tbl.as_str());
                                                ui.horizontal(|ui| {
                                                    ui.add_space(28.0);
                                                    paint_icon(
                                                        ui,
                                                        IconKind::File,
                                                        12.0,
                                                        palette.text_muted,
                                                    );
                                                    let resp = ui.add(egui::SelectableLabel::new(
                                                        tbl_sel,
                                                        RichText::new(&tbl).monospace().size(11.5),
                                                    ));
                                                    if resp.clicked() {
                                                        st.active_idx = idx;
                                                        st.selected_db = db.clone();
                                                        st.configs[idx].database = db.clone();
                                                        st.selected_table = Some(tbl.clone());
                                                    }
                                                    if resp.double_clicked() {
                                                        st.active_idx = idx;
                                                        st.selected_db = db.clone();
                                                        st.configs[idx].database = db.clone();
                                                        st.selected_table = Some(tbl.clone());
                                                        st.exec_mode = "select".to_string();
                                                        st.sql_query = format!(
                                                            "SELECT * FROM {tbl} LIMIT 100;"
                                                        );
                                                        do_run_query = true;
                                                    }
                                                    resp.context_menu(|ui| {
                                                        if ui.button("预览前 100 行").clicked()
                                                        {
                                                            st.active_idx = idx;
                                                            st.selected_db = db.clone();
                                                            st.configs[idx].database = db.clone();
                                                            st.selected_table = Some(tbl.clone());
                                                            st.exec_mode = "select".to_string();
                                                            st.sql_query = format!(
                                                                "SELECT * FROM {tbl} LIMIT 100;"
                                                            );
                                                            do_run_query = true;
                                                            ui.close_menu();
                                                        }
                                                        if ui.button("复制表名").clicked() {
                                                            copy_to_clipboard(ui.ctx(), &tbl);
                                                            ui.close_menu();
                                                        }
                                                    });
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        });
                });

            let div_x = panel_rect.right() - 0.5;
            ui.painter().line_segment(
                [
                    egui::pos2(div_x, panel_rect.top()),
                    egui::pos2(div_x, panel_rect.bottom()),
                ],
                Stroke::new(1.0_f32, palette.divider),
            );
        });

    // 2. Right Side: Flush DataGrip 38% SQL Editor (Top) / 62% Result Grid (Bottom)
    egui::CentralPanel::default()
        .frame(Frame::NONE.fill(palette.bg_base).inner_margin(Margin::ZERO))
        .show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let err_copy = state
                .workbench_store
                .get::<DatabaseTabState>(shell_id)
                .and_then(|s| s.error.clone());
            if let Some(err) = err_copy {
                if error_banner(ui, &palette, &err) {
                    state
                        .workbench_store
                        .get_or_default::<DatabaseTabState>(shell_id)
                        .error = None;
                }
                hline(ui, &palette);
            }

            // 2a. Glutton-style Bottom SQL Editor & Execution Bar (~42%, min 170px)
            let sql_panel_h = (ui.available_height() * 0.42).clamp(170.0, 290.0);
            egui::TopBottomPanel::bottom(egui::Id::new(("db_sql_bottom", shell_id)))
                .exact_height(sql_panel_h)
                .show_separator_line(false)
                .frame(Frame::NONE.fill(palette.code_bg).inner_margin(Margin::ZERO))
                .show_inside(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    hline(ui, &palette);
                    workbench_toolbar(ui, &palette, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        let st = state
                            .workbench_store
                            .get_or_default::<DatabaseTabState>(shell_id);
                        let running =
                            st.pending_plugin_query.is_some() || st.pending_module.is_some();

                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled_ui(!running, |ui| {
                                    primary_button(ui, &palette, "执行 SQL")
                                })
                                .inner
                                .on_hover_text("Ctrl+Enter 执行 SQL")
                                .clicked()
                            {
                                if st.exec_mode == "execute" {
                                    do_run_module = Some("execute");
                                } else {
                                    do_run_query = true;
                                }
                            }
                            if running {
                                ui.spinner();
                            }

                            egui::ComboBox::from_id_salt(("db_exec_mode", shell_id))
                                .selected_text(&st.exec_mode)
                                .width(78.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut st.exec_mode,
                                        "select".to_string(),
                                        "select",
                                    );
                                    ui.selectable_value(
                                        &mut st.exec_mode,
                                        "execute".to_string(),
                                        "execute",
                                    );
                                });

                            ui.label(RichText::new("库:").size(12.0).color(palette.text_muted));
                            let idx = st.active_idx.min(st.configs.len().saturating_sub(1));
                            let mut db_buf = st.selected_db.clone();
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut db_buf)
                                        .desired_width(105.0)
                                        .hint_text("可选库名"),
                                )
                                .changed()
                            {
                                st.selected_db = db_buf.clone();
                                if let Some(c) = st.configs.get_mut(idx) {
                                    c.database = db_buf;
                                }
                            }

                            egui::ComboBox::from_id_salt(("db_sql_examples", shell_id))
                                .selected_text("常用 SQL")
                                .width(108.0)
                                .show_ui(ui, |ui| {
                                    for (lbl, sql) in SQL_EXAMPLES {
                                        if ui.selectable_label(false, *lbl).clicked() {
                                            st.sql_query = (*sql).to_string();
                                        }
                                    }
                                });

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_space(4.0);
                                    if secondary_button(ui, &palette, "清空").clicked() {
                                        st.sql_query.clear();
                                    }
                                    if secondary_button(ui, &palette, "测试连接").clicked() {
                                        do_run_module = Some("test");
                                    }
                                    if secondary_button(ui, &palette, "检测驱动").clicked() {
                                        do_run_module = Some("drivers");
                                    }
                                    if secondary_button(ui, &palette, "编辑配置").clicked() {
                                        st.cfg_modal_idx = Some(idx);
                                        st.cfg_draft = st.configs[idx].clone();
                                    }
                                },
                            );
                        });
                    });

                    let ed_h = (ui.available_height() - 1.0).max(72.0);
                    let st = state
                        .workbench_store
                        .get_or_default::<DatabaseTabState>(shell_id);
                    let running = st.pending_plugin_query.is_some() || st.pending_module.is_some();
                    Frame::NONE
                        .fill(palette.code_bg)
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt(("db_sql_scroll", shell_id))
                                .min_scrolled_height((ed_h - 14.0).max(56.0))
                                .max_height((ed_h - 14.0).max(56.0))
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let mut layouter = |ui: &egui::Ui, s: &str, wrap_w: f32| {
                                        let job = highlight_code_layout_job(
                                            &palette, s, "sql", wrap_w, 12.5,
                                        );
                                        ui.fonts(|f| f.layout_job(job))
                                    };
                                    let resp = ui.add_sized(
                                        egui::vec2(ui.available_width(), (ed_h - 16.0).max(54.0)),
                                        egui::TextEdit::multiline(&mut st.sql_query)
                                            .font(egui::TextStyle::Monospace)
                                            .text_color(palette.code_fg)
                                            .frame(false)
                                            .hint_text("输入 SQL 语句，按 Ctrl+Enter 执行...")
                                            .layouter(&mut layouter),
                                    );
                                    if (resp.has_focus() || resp.lost_focus())
                                        && ui.input(|i| {
                                            i.modifiers.ctrl && i.key_pressed(Key::Enter)
                                        })
                                        && !running
                                    {
                                        if st.exec_mode == "execute" {
                                            do_run_module = Some("execute");
                                        } else {
                                            do_run_query = true;
                                        }
                                    }
                                });
                        });
                });

            // 2b. Top Query Result Data Grid (fills remaining ~58% height)
            egui::CentralPanel::default()
                .frame(
                    Frame::NONE
                        .fill(palette.bg_surface)
                        .inner_margin(Margin::ZERO),
                )
                .show_inside(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let (raw_mode, result_text, parsed_table, elapsed_ms) = {
                        let st = state
                            .workbench_store
                            .get_or_default::<DatabaseTabState>(shell_id);
                        let tbl = st.result_value.as_ref().and_then(extract_table);
                        (st.raw_mode, st.result_text.clone(), tbl, st.last_elapsed_ms)
                    };

                    let mut export_csv_data: Option<(Vec<String>, Vec<Vec<String>>)> = None;
                    let mut copy_res: Option<String> = None;
                    let mut copied_res = false;
                    flat_bar_frame(&palette)
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            ui.horizontal(|ui| {
                                let st = state
                                    .workbench_store
                                    .get_or_default::<DatabaseTabState>(shell_id);
                                let q = st.result_filter.trim().to_ascii_lowercase();
                                let stats_txt = if let Some((cols, rows)) = &parsed_table {
                                    let matched = if q.is_empty() {
                                        rows.len()
                                    } else {
                                        rows.iter()
                                            .filter(|r| {
                                                r.iter()
                                                    .any(|c| c.to_ascii_lowercase().contains(&q))
                                            })
                                            .count()
                                    };
                                    format!("查询结果: {matched} 行 × {} 列", cols.len())
                                } else {
                                    "查询结果".to_string()
                                };
                                ui.label(
                                    RichText::new(stats_txt)
                                        .size(12.0)
                                        .strong()
                                        .color(palette.text_primary),
                                );
                                if let Some(ms) = elapsed_ms {
                                    ui.label(
                                        RichText::new(format!("{ms} ms"))
                                            .size(11.5)
                                            .color(palette.text_muted),
                                    );
                                }
                                ui.add(
                                    egui::TextEdit::singleline(&mut st.result_filter)
                                        .desired_width(140.0)
                                        .hint_text("过滤结果..."),
                                );
                                if !st.result_filter.is_empty()
                                    && ghost_button(ui, &palette, "×", false)
                                        .on_hover_text("清除过滤")
                                        .clicked()
                                {
                                    st.result_filter.clear();
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.add_space(4.0);
                                        ui.checkbox(&mut st.raw_mode, "原始 JSON");
                                        if !result_text.is_empty() {
                                            copy_res = Some(result_text.clone());
                                        }
                                        if let Some((cols, rows)) = &parsed_table {
                                            if secondary_button(ui, &palette, "导出 CSV").clicked()
                                            {
                                                export_csv_data =
                                                    Some((cols.clone(), rows.clone()));
                                            }
                                        }
                                        if copy_res.is_some()
                                            && secondary_button(ui, &palette, "复制").clicked()
                                        {
                                            if let Some(raw) = copy_res.take() {
                                                copy_to_clipboard(ui.ctx(), &raw);
                                                copied_res = true;
                                            }
                                        }
                                    },
                                );
                            });
                        });
                    if copied_res {
                        state.toast_info("结果已复制到剪贴板");
                    }
                    hline(ui, &palette);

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

                    ui.add_space(4.0);

                    let avail_h = ui.available_height().max(150.0);
                    let mut rendered_table = false;
                    if !raw_mode {
                        if let Some((cols, rows)) = parsed_table {
                            rendered_table = true;
                            let q = state
                                .workbench_store
                                .get_or_default::<DatabaseTabState>(shell_id)
                                .result_filter
                                .trim()
                                .to_ascii_lowercase();
                            let filtered_rows: Vec<&Vec<String>> = rows
                                .iter()
                                .filter(|r| {
                                    q.is_empty()
                                        || r.iter().any(|c| c.to_ascii_lowercase().contains(&q))
                                })
                                .collect();

                            let selected_row_idx = state
                                .workbench_store
                                .get::<DatabaseTabState>(shell_id)
                                .and_then(|s| s.selected_row_idx);
                            let mut next_selected_row: Option<usize> = None;
                            let mut copy_cell_text: Option<String> = None;

                            workbench_table_frame(&palette).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                egui::ScrollArea::horizontal()
                                    .id_salt(("db_tbl_h", shell_id))
                                    .show(ui, |ui| {
                                        let mut builder = TableBuilder::new(ui)
                                            .id_salt(("db_tbl", shell_id))
                                            .striped(false)
                                            .resizable(true)
                                            .min_scrolled_height((avail_h - 10.0).max(120.0))
                                            .max_scroll_height((avail_h - 10.0).max(120.0));
                                        for _ in &cols {
                                            builder = builder
                                                .column(Column::initial(136.0).at_least(72.0));
                                        }
                                        builder
                                            .header(30.0, |mut header| {
                                                for c in &cols {
                                                    header.col(|ui| {
                                                        wb_header_cell(ui, &palette, c, false, 0.0);
                                                    });
                                                }
                                            })
                                            .body(|body| {
                                                body.rows(28.0, filtered_rows.len(), |mut row| {
                                                    let row_idx = row.index();
                                                    let r = filtered_rows[row_idx];
                                                    let is_sel = selected_row_idx == Some(row_idx);
                                                    for (col_idx, cell) in r.iter().enumerate() {
                                                        row.col(|ui| {
                                                            let resp = wb_table_cell_bg(
                                                                ui,
                                                                &palette,
                                                                egui::Id::new((
                                                                    "db_cell", shell_id, row_idx,
                                                                    col_idx,
                                                                )),
                                                                is_sel,
                                                                col_idx == 0,
                                                                row_idx,
                                                            );
                                                            ui.add_space(8.0);
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(cell)
                                                                        .monospace()
                                                                        .size(11.5),
                                                                )
                                                                .truncate()
                                                                .selectable(false),
                                                            )
                                                            .on_hover_text(cell);
                                                            if resp.clicked() {
                                                                next_selected_row = Some(row_idx);
                                                            }
                                                            resp.context_menu(|ui| {
                                                                if ui.button("复制单元格").clicked()
                                                                {
                                                                    copy_cell_text =
                                                                        Some(cell.clone());
                                                                    ui.close_menu();
                                                                }
                                                                if ui
                                                                    .button("复制整行 (TSV)")
                                                                    .clicked()
                                                                {
                                                                    copy_cell_text =
                                                                        Some(r.join("\t"));
                                                                    ui.close_menu();
                                                                }
                                                            });
                                                        });
                                                    }
                                                });
                                            });
                                    });
                            });
                            if let Some(sel_idx) = next_selected_row {
                                state
                                    .workbench_store
                                    .get_or_default::<DatabaseTabState>(shell_id)
                                    .selected_row_idx = Some(sel_idx);
                            }
                            if let Some(txt) = copy_cell_text {
                                copy_to_clipboard(ui.ctx(), &txt);
                                state.toast_info("已复制到剪贴板");
                            }
                        }
                    }

                    if !rendered_table {
                        if result_text.is_empty() {
                            workbench_table_frame(&palette).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                TableBuilder::new(ui)
                                    .id_salt(("db_empty_tbl", shell_id))
                                    .striped(false)
                                    .min_scrolled_height(32.0)
                                    .max_scroll_height(32.0)
                                    .column(Column::initial(180.0).at_least(120.0))
                                    .column(Column::remainder().at_least(200.0))
                                    .header(30.0, |mut header| {
                                        header.col(|ui| {
                                            wb_header_cell(ui, &palette, "字段 / 列", false, 0.0);
                                        });
                                        header.col(|ui| {
                                            wb_header_cell(ui, &palette, "查询结果", false, 0.0);
                                        });
                                    })
                                    .body(|_| {});
                                wb_empty_table_hint(
                                    ui,
                                    &palette,
                                    "暂无查询结果 — 在下方输入 SQL 后点击「执行 SQL」（或 Ctrl+Enter）查看结果集",
                                );
                            });
                        } else {
                            code_block(
                                ui,
                                &palette,
                                &format!("db_out_{shell_id}"),
                                Some("数据库返回结果"),
                                &result_text,
                                avail_h,
                            );
                        }
                    }
                });
        });

    // Connection Config Modal
    let modal_idx = state
        .workbench_store
        .get::<DatabaseTabState>(shell_id)
        .and_then(|s| s.cfg_modal_idx);
    if let Some(target_idx) = modal_idx {
        let mut keep_open = true;
        let title = if target_idx == usize::MAX {
            "新建数据库连接"
        } else {
            "编辑数据库连接"
        };
        egui::Window::new(title)
            .id(egui::Id::new(("db_cfg_modal", shell_id)))
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<DatabaseTabState>(shell_id);
                egui::Grid::new(("db_cfg_modal_grid", shell_id))
                    .num_columns(2)
                    .striped(false)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("配置名称:");
                        ui.add(
                            egui::TextEdit::singleline(&mut st.cfg_draft.name).desired_width(240.0),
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
                            egui::TextEdit::singleline(&mut st.cfg_draft.host).desired_width(240.0),
                        );
                        ui.end_row();
                        ui.label("端口:");
                        ui.add(egui::DragValue::new(&mut st.cfg_draft.port).range(0..=65535));
                        ui.end_row();
                        ui.label("默认数据库:");
                        ui.add(
                            egui::TextEdit::singleline(&mut st.cfg_draft.database)
                                .desired_width(240.0),
                        );
                        ui.end_row();
                        ui.label("用户名:");
                        ui.add(
                            egui::TextEdit::singleline(&mut st.cfg_draft.username)
                                .desired_width(240.0),
                        );
                        ui.end_row();
                        ui.label("密码:");
                        ui.add(
                            egui::TextEdit::singleline(&mut st.cfg_draft.password)
                                .password(true)
                                .desired_width(240.0),
                        );
                        ui.end_row();
                        ui.label("字符编码:");
                        ui.add(
                            egui::TextEdit::singleline(&mut st.cfg_draft.charset)
                                .desired_width(240.0),
                        );
                        ui.end_row();
                    });

                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, &palette, "保存配置").clicked() {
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
                        st.cfg_modal_idx = None;
                        do_save_cfgs = true;
                    }
                    if secondary_button(ui, &palette, "取消").clicked() {
                        st.cfg_modal_idx = None;
                    }
                });
            });
        if !keep_open {
            state
                .workbench_store
                .get_or_default::<DatabaseTabState>(shell_id)
                .cfg_modal_idx = None;
        }
    }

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
    if do_run_query {
        let conn_val = serde_json::to_value(&active_cfg).unwrap_or(Value::Null);
        st.query_started_at = Some(Instant::now());
        st.pending_plugin_query = Some(backend.execute_plugin(
            shell_id,
            "db.query",
            json!({ "connection": conn_val, "sql": st.sql_query.trim() }),
        ));
    }
    if let Some(action) = do_run_module {
        let conn_val = serde_json::to_value(&active_cfg).unwrap_or(Value::Null);
        st.query_started_at = Some(Instant::now());
        st.pending_module = Some(backend.invoke_module(
            shell_id,
            "database",
            build_module_params(
                action,
                json!({ "connection": conn_val, "sql": st.sql_query.trim() }),
            ),
        ));
    }
    if let Some(idx) = do_fetch_dbs {
        if let Some(cfg) = st.configs.get(idx).cloned() {
            let conn_val = serde_json::to_value(&cfg).unwrap_or(Value::Null);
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
            let conn_val = serde_json::to_value(&cfg).unwrap_or(Value::Null);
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
