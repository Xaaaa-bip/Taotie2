//! FileManagerTab: JetBrains IDEA New UI Explorer + Editor (`34px` single breadcrumb/action bar,
//! flush `160px` directory tree, vector icon listing without ASCII brackets, `22px` stats strip,
//! and IDEA tab-style inline code editor).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;

use egui::{CornerRadius, Frame, Key, Margin, Rect, RichText, Stroke, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use serde_json::{json, Value};

use ws_core::encoding::encode_text;
use ws_core::model::TextEncoding;

use crate::backend::{
    FileDownloadResult, FileEntry, FileReadResult, FileTransferRecord, PendingResult, UploadInput,
};
use crate::ui::components::{
    copy_to_clipboard, danger_button, error_banner, flat_bar_frame, format_bytes, ghost_button,
    hline, icon_button, paint_icon, primary_button, secondary_button, status_badge, BadgeTone,
    IconKind,
};
use crate::ui::state::{
    DesktopAppState, LogLevel, TargetConnState, TasksDrawerTab, UiEvent, WorkbenchTab, ZipModalMode,
};
use crate::ui::workbench::common::{
    build_module_params, numbered_workbench_code_area, take_tab_refresh, tree_chevron_button,
    wb_empty_table_hint, wb_header_cell, wb_table_cell_bg, workbench_table_frame,
    workbench_toolbar,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CreateModalKind {
    Mkdir,
    NewFile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum FileSortCol {
    #[default]
    Name,
    Size,
}

const WINDOWS_QUICK_DIRS: &[&str] = &["C:\\", "D:\\", "E:\\"];
const UNIX_QUICK_DIRS: &[&str] = &["/", "/tmp", "/var/www", "/etc", "/home"];

fn is_windows_path(p: &str) -> bool {
    let t = p.trim();
    t.contains(":\\")
        || (t.len() >= 2 && t.as_bytes()[0].is_ascii_alphabetic() && t.as_bytes()[1] == b':')
        || (t.len() >= 4
            && t.starts_with('/')
            && t.as_bytes()[1].is_ascii_alphabetic()
            && t.as_bytes()[2] == b':')
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskTreeNode {
    pub label: String,
    pub full_path: String,
    pub depth: usize,
    pub has_children: bool,
}

/// Build a deterministic flattened hierarchical directory tree from quick roots, visited dirs, and
/// discovered subdirectory entries.
pub fn build_disk_tree(
    roots: &[&str],
    visited: &[String],
    current: &str,
    entries: &[FileEntry],
    expanded: &BTreeSet<String>,
) -> Vec<DiskTreeNode> {
    let mut children: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut top_roots: BTreeMap<String, String> = BTreeMap::new();

    for &r in roots {
        let norm = normalize_dir_key(r);
        top_roots.insert(norm.clone(), r.to_string());
    }

    let mut all_paths: Vec<String> = visited.to_vec();
    if !current.trim().is_empty() {
        all_paths.push(current.to_string());
    }
    for e in entries {
        if e.is_dir {
            all_paths.push(e.path.clone());
        }
    }

    for raw in all_paths {
        let segs = breadcrumb_segments(&raw);
        if segs.is_empty() {
            continue;
        }
        let (root_lbl, root_path) = (&segs[0].0, &segs[0].1);
        top_roots
            .entry(normalize_dir_key(root_path))
            .or_insert_with(|| root_lbl.clone());

        for pair in segs.windows(2) {
            let parent_key = normalize_dir_key(&pair[0].1);
            let child_lbl = pair[1].0.clone();
            let child_path = pair[1].1.clone();
            children
                .entry(parent_key)
                .or_default()
                .insert(child_lbl, child_path);
        }
    }

    let mut out = Vec::new();
    for (root_key, root_label) in top_roots {
        let root_full = if root_label.ends_with('\\') || root_label == "/" {
            root_label.clone()
        } else {
            root_key.clone()
        };
        let has_kids = children
            .get(&root_key)
            .map(|m| !m.is_empty())
            .unwrap_or(false);
        out.push(DiskTreeNode {
            label: root_label,
            full_path: root_full,
            depth: 0,
            has_children: has_kids,
        });
        if has_kids && expanded.contains(&root_key) {
            collect_tree_children(&root_key, 1, &children, expanded, &mut out);
        }
    }
    out
}

fn collect_tree_children(
    parent_key: &str,
    depth: usize,
    children: &BTreeMap<String, BTreeMap<String, String>>,
    expanded: &BTreeSet<String>,
    out: &mut Vec<DiskTreeNode>,
) {
    if depth > 8 {
        return;
    }
    let Some(map) = children.get(parent_key) else {
        return;
    };
    for (label, full_path) in map {
        let key = normalize_dir_key(full_path);
        let has_kids = children.get(&key).map(|m| !m.is_empty()).unwrap_or(false);
        out.push(DiskTreeNode {
            label: label.clone(),
            full_path: full_path.clone(),
            depth,
            has_children: has_kids,
        });
        if has_kids && expanded.contains(&key) {
            collect_tree_children(&key, depth + 1, children, expanded, out);
        }
    }
}

fn normalize_dir_key(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed == "/" {
        return "/".to_string();
    }
    if trimmed.contains('\\') {
        let stripped = trimmed.trim_end_matches('\\');
        if stripped.ends_with(':') {
            return format!("{stripped}\\");
        }
        return stripped.to_string();
    }
    trimmed.trim_end_matches('/').to_string()
}

struct FileManagerState {
    initialized: bool,
    current_path: String,
    path_input: String,
    nav_history: Vec<String>,
    visited_dirs: Vec<String>,
    expanded_tree: BTreeSet<String>,
    show_tree: bool,
    tree_unix_expanded: bool,
    tree_win_expanded: bool,
    filter_text: String,
    sort_col: FileSortCol,
    sort_asc: bool,
    entries: Vec<FileEntry>,
    selected_path: Option<String>,
    properties_entry: Option<FileEntry>,
    properties_permission_input: String,
    properties_time_input: String,
    pending_prop_attr: Option<PendingResult<Value>>,
    preview_path: Option<String>,
    preview_text: String,
    preview_is_binary: bool,
    preview_truncated: bool,
    preview_size: usize,
    preview_dirty: bool,
    preview_encoding: Option<TextEncoding>,
    error: Option<String>,

    create_modal: Option<CreateModalKind>,
    create_name_input: String,
    create_file_content: String,

    rename_target: Option<String>,
    rename_new_name: String,

    delete_confirm_path: Option<String>,

    op_started_at: Option<Instant>,
    pending_list: Option<PendingResult<Vec<FileEntry>>>,
    pending_read: Option<PendingResult<FileReadResult>>,
    pending_write: Option<PendingResult<usize>>,
    pending_mkdir: Option<PendingResult<()>>,
    pending_delete: Option<PendingResult<()>>,
    pending_rename: Option<PendingResult<Value>>,
    pending_upload: Option<PendingResult<FileTransferRecord>>,
    pending_download: Option<PendingResult<FileDownloadResult>>,
}

impl Default for FileManagerState {
    fn default() -> Self {
        let mut expanded_tree = BTreeSet::new();
        expanded_tree.insert("/".to_string());
        Self {
            initialized: false,
            current_path: "/".to_string(),
            path_input: "/".to_string(),
            nav_history: Vec::new(),
            visited_dirs: vec!["/".to_string()],
            expanded_tree,
            show_tree: true,
            tree_unix_expanded: true,
            tree_win_expanded: false,
            filter_text: String::new(),
            sort_col: FileSortCol::Name,
            sort_asc: true,
            entries: Vec::new(),
            selected_path: None,
            properties_entry: None,
            properties_permission_input: String::new(),
            properties_time_input: String::new(),
            pending_prop_attr: None,
            preview_path: None,
            preview_text: String::new(),
            preview_is_binary: false,
            preview_truncated: false,
            preview_size: 0,
            preview_dirty: false,
            preview_encoding: None,
            error: None,
            create_modal: None,
            create_name_input: String::new(),
            create_file_content: String::new(),
            rename_target: None,
            rename_new_name: String::new(),
            delete_confirm_path: None,
            op_started_at: None,
            pending_list: None,
            pending_read: None,
            pending_write: None,
            pending_mkdir: None,
            pending_delete: None,
            pending_rename: None,
            pending_upload: None,
            pending_download: None,
        }
    }
}

fn format_unix_time(secs: i64) -> String {
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| secs.to_string())
}

fn open_properties_dialog(st: &mut FileManagerState, entry: &FileEntry) {
    st.properties_permission_input = entry
        .permission
        .clone()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "RW".to_string());
    st.properties_time_input = entry
        .modified
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| entry.modified_at.map(format_unix_time).unwrap_or_default());
    st.properties_entry = Some(entry.clone());
}

fn join_remote_path(base: &str, name: &str) -> String {
    let clean_name = name.trim().trim_start_matches(['/', '\\']);
    if base.is_empty() || base == "/" {
        format!("/{clean_name}")
    } else if base.ends_with('/') || base.ends_with('\\') {
        format!("{base}{clean_name}")
    } else if base.contains('\\') {
        format!("{base}\\{clean_name}")
    } else {
        format!("{base}/{clean_name}")
    }
}

pub fn parent_remote_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    if trimmed.contains('\\') {
        let stripped = trimmed.trim_end_matches('\\');
        if let Some(pos) = stripped.rfind('\\') {
            let parent = &stripped[..pos];
            if parent.ends_with(':') {
                return format!("{parent}\\");
            }
            return if parent.is_empty() {
                "\\".to_string()
            } else {
                parent.to_string()
            };
        }
        return trimmed.to_string();
    }
    let stripped = trimmed.trim_end_matches('/');
    match stripped.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(pos) => stripped[..pos].to_string(),
    }
}

pub fn breadcrumb_segments(path: &str) -> Vec<(String, String)> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return vec![("/".to_string(), "/".to_string())];
    }
    let sep = if trimmed.contains('\\') { '\\' } else { '/' };
    let mut segs = Vec::new();
    if sep == '/' {
        segs.push(("/".to_string(), "/".to_string()));
        let mut acc = String::new();
        for part in trimmed.split('/').filter(|p| !p.is_empty()) {
            acc.push('/');
            acc.push_str(part);
            segs.push((part.to_string(), acc.clone()));
        }
    } else {
        let mut acc = String::new();
        for (idx, part) in trimmed.split('\\').filter(|p| !p.is_empty()).enumerate() {
            if idx == 0 && part.ends_with(':') {
                acc = format!("{part}\\");
                segs.push((acc.clone(), acc.clone()));
            } else {
                if !acc.ends_with('\\') && !acc.is_empty() {
                    acc.push('\\');
                }
                acc.push_str(part);
                segs.push((part.to_string(), acc.clone()));
            }
        }
    }
    segs
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::FileManager);
    let shell_encoding = state
        .find_shell(shell_id)
        .map(|s| s.encoding)
        .unwrap_or(TextEncoding::Auto);

    let mut nav_to: Option<String> = None;
    let mut read_path: Option<String> = None;
    let mut write_pair: Option<(String, Vec<u8>)> = None;
    let mut mkdir_path: Option<String> = None;
    let mut delete_path: Option<String> = None;
    let mut rename_pair: Option<(String, String)> = None;
    let mut upload_req: Option<(PathBuf, String)> = None;
    let mut download_req: Option<(String, PathBuf)> = None;
    let mut open_zip: Option<(ZipModalMode, String)> = None;

    let conn_state = state
        .shell_states
        .get(shell_id)
        .cloned()
        .unwrap_or_default();
    let is_online = matches!(conn_state, TargetConnState::Online { .. });
    let os_known_win = matches!(
        &conn_state,
        TargetConnState::Online { info, .. }
            if info.os.to_ascii_lowercase().contains("windows")
    );
    let mut open_test_modal = false;
    let mut cancel_list_pending = false;
    let mut copy_toast: Option<&'static str> = None;

    {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            if os_known_win {
                st.current_path = "C:\\".to_string();
                st.path_input = "C:\\".to_string();
                st.visited_dirs = vec!["C:\\".to_string(), "C:\\Windows".to_string()];
                st.tree_win_expanded = true;
                st.tree_unix_expanded = false;
                st.expanded_tree.clear();
                st.expanded_tree.insert("C:\\".to_string());
            }
            // Do not auto-fire remote directory listing when target is untested/offline.
            if is_online {
                nav_to = Some(st.current_path.clone());
            }
        } else {
            if os_known_win
                && st.current_path == "/"
                && st.entries.is_empty()
                && st.nav_history.is_empty()
                && st.pending_list.is_none()
            {
                st.current_path = "C:\\".to_string();
                st.path_input = "C:\\".to_string();
                st.visited_dirs = vec!["C:\\".to_string(), "C:\\Windows".to_string()];
                st.tree_win_expanded = true;
                st.tree_unix_expanded = false;
                st.expanded_tree.insert("C:\\".to_string());
            }
            if force_refresh {
                nav_to = Some(st.current_path.clone());
            }
        }
    }

    let mut toast_ok: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut refresh_after_mutation = false;
    let mut online_ms: Option<u64> = None;
    let mut sync_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);

        if let Some(res) = PendingResult::poll_slot(&mut st.pending_list) {
            let ms = st
                .op_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(mut list) => {
                    sync_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    list.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
                    if let Some(first_win) = list.iter().find(|e| is_windows_path(&e.path)) {
                        st.tree_win_expanded = true;
                        st.tree_unix_expanded = false;
                        if st.current_path == "/" {
                            let resolved = parent_remote_path(&first_win.path);
                            if is_windows_path(&resolved) {
                                st.current_path = resolved.clone();
                                st.path_input = resolved.clone();
                                st.visited_dirs.retain(|d| d != "/");
                                for d in ["C:\\".to_string(), "C:\\Windows".to_string(), resolved] {
                                    if !st.visited_dirs.contains(&d) {
                                        st.visited_dirs.push(d);
                                    }
                                }
                            }
                        }
                    }
                    st.entries = list;
                    st.error = None;
                    for (_, full) in breadcrumb_segments(&st.current_path) {
                        st.expanded_tree.insert(normalize_dir_key(&full));
                    }
                }
                Err(e) => {
                    let msg = format!("读取目录失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_read) {
            let ms = st
                .op_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(file) => {
                    sync_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.preview_path = Some(file.path);
                    st.preview_size = file.size;
                    st.preview_dirty = false;
                    st.preview_encoding = file.text_encoding;
                    st.preview_truncated = file.truncated;
                    if let Some(text) = file.text {
                        st.preview_is_binary = false;
                        st.preview_text = text;
                    } else {
                        st.preview_is_binary = true;
                        let preview_hex: String = file
                            .data
                            .iter()
                            .take(256)
                            .map(|b| format!("{b:02x}"))
                            .collect::<Vec<_>>()
                            .join(" ");
                        st.preview_text = format!(
                            "[二进制文件: {}]\n\n前 256 字节十六进制:\n{preview_hex}",
                            format_bytes(file.size as u64)
                        );
                    }
                }
                Err(e) => {
                    let msg = format!("读取文件失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_write) {
            let ms = st
                .op_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(written) => {
                    sync_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.preview_dirty = false;
                    toast_ok = Some(format!("文件保存成功 ({})", format_bytes(written as u64)));
                    refresh_after_mutation = true;
                }
                Err(e) => toast_err = Some(format!("写入文件失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_prop_attr) {
            match res {
                Ok(_) => {
                    st.properties_entry = None;
                    toast_ok = Some("文件属性修改成功".to_string());
                    refresh_after_mutation = true;
                }
                Err(e) => toast_err = Some(format!("修改文件属性失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_mkdir) {
            let ms = st
                .op_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(()) => {
                    sync_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    toast_ok = Some("目录创建成功".to_string());
                    refresh_after_mutation = true;
                }
                Err(e) => toast_err = Some(format!("创建目录失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_delete) {
            let ms = st
                .op_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(()) => {
                    sync_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    toast_ok = Some("目标路径已删除".to_string());
                    refresh_after_mutation = true;
                }
                Err(e) => toast_err = Some(format!("删除失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_rename) {
            let ms = st
                .op_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(_) => {
                    sync_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    toast_ok = Some("重命名完成".to_string());
                    refresh_after_mutation = true;
                }
                Err(e) => toast_err = Some(format!("重命名失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_upload) {
            let ms = st
                .op_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(rec) => {
                    sync_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    toast_ok = Some(format!("上传完成: {}", rec.remote_path));
                    refresh_after_mutation = true;
                }
                Err(e) => toast_err = Some(format!("上传失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_download) {
            let ms = st
                .op_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(dl) => {
                    sync_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    let saved = dl
                        .saved_to
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| dl.path.clone());
                    toast_ok = Some(format!(
                        "下载完成: {} ({})",
                        saved,
                        format_bytes(dl.size as u64)
                    ));
                }
                Err(e) => toast_err = Some(format!("下载失败: {e}")),
            }
        }
    }

    if sync_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    if refresh_after_mutation && nav_to.is_none() {
        let cur = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .current_path
            .clone();
        nav_to = Some(cur);
    }

    if let Some(ok) = toast_ok {
        state.toast_success(ok.clone());
        state.push_log(LogLevel::Info, format!("[{shell_id}] {ok}"));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let err_copy = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id)
                .error = None;
        }
        ui.add_space(4.0);
    }

    // Inline active file transfer bar for this shell
    let active_xfers: Vec<FileTransferRecord> = state
        .transfers
        .iter()
        .filter(|t| t.shell_id == shell_id && (t.status == "running" || t.status == "queued"))
        .cloned()
        .collect();
    if !active_xfers.is_empty() {
        let mut cancel_xfer_id: Option<String> = None;
        workbench_toolbar(ui, &palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                for xfer in &active_xfers {
                    let frac = if xfer.bytes_total > 0 {
                        (xfer.bytes_done as f32 / xfer.bytes_total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    ui.label(
                        RichText::new(format!(
                            "{} {} ({}/{})",
                            xfer.direction,
                            xfer.local_name,
                            format_bytes(xfer.bytes_done),
                            format_bytes(xfer.bytes_total)
                        ))
                        .size(11.5),
                    );
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .desired_width(110.0)
                            .show_percentage(),
                    );
                    if secondary_button(ui, &palette, "取消").clicked() {
                        cancel_xfer_id = Some(xfer.id.clone());
                    }
                }
            });
        });
        if let Some(tid) = cancel_xfer_id {
            let _ = backend.cancel_transfer(tid);
        }
        ui.add_space(4.0);
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;

    let mut open_transfers_drawer = false;
    let is_editing = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .map(|s| s.preview_path.is_some())
        .unwrap_or(false);

    // 1. Top path bar (always-editable path field + nav buttons + filter)
    if !is_editing {
        workbench_toolbar(ui, &palette, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            let loading = st.pending_list.is_some();

            ui.horizontal(|ui| {
                let tree_tip = if st.show_tree {
                    "隐藏左侧目录树"
                } else {
                    "显示左侧目录树"
                };
                if icon_button(ui, &palette, IconKind::SidebarToggle, 14.0, tree_tip).clicked() {
                    st.show_tree = !st.show_tree;
                }
                if ui
                    .add_enabled_ui(!st.nav_history.is_empty(), |ui| {
                        secondary_button(ui, &palette, "←")
                    })
                    .inner
                    .on_hover_text("后退")
                    .clicked()
                {
                    if let Some(prev) = st.nav_history.pop() {
                        st.preview_path = None;
                        st.path_input = prev.clone();
                        nav_to = Some(prev);
                    }
                }
                if icon_button(ui, &palette, IconKind::ArrowUp, 14.0, "返回上级目录").clicked()
                {
                    let parent = parent_remote_path(&st.current_path);
                    let old = st.current_path.clone();
                    st.nav_history.push(old);
                    st.preview_path = None;
                    st.path_input = parent.clone();
                    nav_to = Some(parent);
                }
                if icon_button(ui, &palette, IconKind::Refresh, 13.5, "刷新当前目录").clicked()
                {
                    nav_to = Some(st.current_path.clone());
                }

                ui.separator();

                // Path field: always editable at the top.
                let path_id = egui::Id::new(("fm_path_input", shell_id));
                let right_reserve = 260.0;
                let path_w = (ui.available_width() - right_reserve).clamp(180.0, 900.0);
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut st.path_input)
                        .id(path_id)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(path_w)
                        .hint_text("输入路径后按 Enter 跳转"),
                );
                if ui.input(|i| i.modifiers.ctrl && i.key_pressed(Key::L)) {
                    edit.request_focus();
                }
                let enter_pressed = (edit.lost_focus() || edit.has_focus())
                    && ui.input(|i| i.key_pressed(Key::Enter));
                if enter_pressed || secondary_button(ui, &palette, "前往").clicked() {
                    let target = st.path_input.trim().to_string();
                    if !target.is_empty() {
                        let old = st.current_path.clone();
                        if old != target {
                            st.nav_history.push(old);
                        }
                        st.preview_path = None;
                        nav_to = Some(target);
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                    if loading {
                        if secondary_button(ui, &palette, "取消").clicked() {
                            cancel_list_pending = true;
                        }
                        ui.spinner();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut st.filter_text)
                            .desired_width(120.0)
                            .hint_text("过滤文件名..."),
                    );
                    if !st.filter_text.is_empty()
                        && ghost_button(ui, &palette, "×", false)
                            .on_hover_text("清除过滤")
                            .clicked()
                    {
                        st.filter_text.clear();
                    }
                });
            });
        });

        // Bottom 26px Explorer Status Bar
        egui::TopBottomPanel::bottom(egui::Id::new(("fm_bottom_stats", shell_id)))
            .exact_height(26.0)
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .fill(palette.bg_elevated)
                    .inner_margin(Margin::ZERO),
            )
            .show_inside(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                hline(ui, &palette);
                Frame::NONE
                    .fill(palette.bg_elevated)
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let st = state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id);
                        let q = st.filter_text.trim().to_ascii_lowercase();
                        let mut dir_count = 0usize;
                        let mut file_count = 0usize;
                        let mut total_bytes = 0u64;
                        for e in &st.entries {
                            if !q.is_empty() && !e.name.to_ascii_lowercase().contains(&q) {
                                continue;
                            }
                            if e.is_dir {
                                dir_count += 1;
                            } else {
                                file_count += 1;
                                total_bytes = total_bytes.saturating_add(e.size);
                            }
                        }
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{file_count} 个文件 · {dir_count} 个文件夹 · 总大小 {}",
                                    format_bytes(total_bytes)
                                ))
                                .size(11.5)
                                .color(palette.text_muted),
                            );
                            if let Some(sel) = &st.selected_path {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("已选: {sel}"))
                                                    .size(11.5)
                                                    .monospace()
                                                    .color(palette.text_muted),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );
                            }
                        });
                    });
            });

        // Bottom file operation toolbar
        egui::TopBottomPanel::bottom(egui::Id::new(("fm_bottom_tools", shell_id)))
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .fill(palette.bg_surface)
                    .inner_margin(Margin::symmetric(8, 4)),
            )
            .show_inside(ui, |ui| {
                hline(ui, &palette);
                let (current_path, sel_path, sel_entry) = {
                    let st = state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id);
                    let sel_entry = st
                        .selected_path
                        .as_ref()
                        .and_then(|p| st.entries.iter().find(|e| e.path == *p).cloned());
                    (st.current_path.clone(), st.selected_path.clone(), sel_entry)
                };
                let has_sel = sel_path.is_some();
                let has_file = sel_entry.as_ref().is_some_and(|e| !e.is_dir);
                let has_entry = sel_entry.is_some();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 3.0);
                    for label in ["上传", "大文件上传"] {
                        if secondary_button(ui, &palette, label).clicked() {
                            if let Some(local) = rfd::FileDialog::new().pick_file() {
                                let fname = local
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("upload.bin");
                                let remote = join_remote_path(&current_path, fname);
                                upload_req = Some((local, remote));
                            }
                        }
                    }
                    if secondary_button(ui, &palette, "刷新").clicked() {
                        nav_to = Some(current_path.clone());
                    }
                    ui.separator();
                    if secondary_button(ui, &palette, "新建文件").clicked() {
                        let st = state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id);
                        st.create_modal = Some(CreateModalKind::NewFile);
                        st.create_name_input.clear();
                        st.create_file_content.clear();
                    }
                    if secondary_button(ui, &palette, "新建目录").clicked() {
                        let st = state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id);
                        st.create_modal = Some(CreateModalKind::Mkdir);
                        st.create_name_input.clear();
                    }
                    if ui
                        .add_enabled_ui(has_sel, |ui| secondary_button(ui, &palette, "重命名"))
                        .inner
                        .clicked()
                    {
                        if let Some(sel) = sel_path.clone() {
                            let st = state
                                .workbench_store
                                .get_or_default::<FileManagerState>(shell_id);
                            st.rename_new_name =
                                sel.rsplit(['/', '\\']).next().unwrap_or("").to_string();
                            st.rename_target = Some(sel);
                        }
                    }
                    if ui
                        .add_enabled_ui(has_sel, |ui| secondary_button(ui, &palette, "删除"))
                        .inner
                        .clicked()
                    {
                        if let Some(sel) = sel_path.clone() {
                            let st = state
                                .workbench_store
                                .get_or_default::<FileManagerState>(shell_id);
                            st.delete_confirm_path = Some(sel);
                        }
                    }
                    ui.separator();
                    if ui
                        .add_enabled_ui(has_file, |ui| secondary_button(ui, &palette, "编辑"))
                        .inner
                        .clicked()
                    {
                        if let Some(sel) = sel_path.clone() {
                            read_path = Some(sel);
                        }
                    }
                    for label in ["下载", "大文件下载"] {
                        if ui
                            .add_enabled_ui(has_file, |ui| secondary_button(ui, &palette, label))
                            .inner
                            .clicked()
                        {
                            if let Some(sel) = sel_path.clone() {
                                let fname =
                                    sel.rsplit(['/', '\\']).next().unwrap_or("download.bin");
                                if let Some(local) =
                                    rfd::FileDialog::new().set_file_name(fname).save_file()
                                {
                                    download_req = Some((sel, local));
                                }
                            }
                        }
                    }
                    if ui
                        .add_enabled_ui(has_sel, |ui| secondary_button(ui, &palette, "复制路径"))
                        .inner
                        .clicked()
                    {
                        if let Some(sel) = sel_path.clone() {
                            copy_to_clipboard(ui.ctx(), &sel);
                            state.toast_info("路径已复制到剪贴板");
                        }
                    }
                    if ui
                        .add_enabled_ui(has_entry, |ui| secondary_button(ui, &palette, "属性"))
                        .inner
                        .clicked()
                    {
                        if let Some(entry) = sel_entry.clone() {
                            let st = state
                                .workbench_store
                                .get_or_default::<FileManagerState>(shell_id);
                            open_properties_dialog(st, &entry);
                        }
                    }
                    ui.separator();
                    if secondary_button(ui, &palette, "压缩").clicked() {
                        let target = sel_path.clone().unwrap_or_else(|| current_path.clone());
                        open_zip = Some((ZipModalMode::Compress, target));
                    }
                    if secondary_button(ui, &palette, "查看压缩包").clicked() {
                        let target = sel_path
                            .clone()
                            .unwrap_or_else(|| "/tmp/archive.zip".to_string());
                        open_zip = Some((ZipModalMode::Inspect, target));
                    }
                    let active_xfer_count = state
                        .transfers
                        .iter()
                        .filter(|t| {
                            t.shell_id == shell_id
                                && (t.status == "running" || t.status == "queued")
                        })
                        .count();
                    if secondary_button(ui, &palette, "传输队列").clicked() {
                        open_transfers_drawer = true;
                    }
                    if active_xfer_count > 0 {
                        status_badge(
                            ui,
                            &palette,
                            &format!("传输中 {active_xfer_count}"),
                            BadgeTone::Info,
                        );
                    }
                });
            });
    }

    // 2. Left 230px Directory Tree (`目录`)
    let show_tree = state
        .workbench_store
        .get_or_default::<FileManagerState>(shell_id)
        .show_tree;
    if show_tree {
        egui::SidePanel::left(egui::Id::new(("fm_dir_tree", shell_id)))
            .default_width(230.0)
            .min_width(160.0)
            .max_width(340.0)
            .resizable(true)
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .fill(palette.bg_surface)
                    .inner_margin(Margin::ZERO),
            )
            .show_inside(ui, |ui| {
                let panel_rect = ui.max_rect();
                flat_bar_frame(&palette)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_height(18.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("目录")
                                    .size(12.0)
                                    .strong()
                                    .color(palette.text_muted),
                            );
                        });
                    });
                hline(ui, &palette);

                let os_known_win = matches!(
                    state.shell_states.get(shell_id),
                    Some(TargetConnState::Online { info, .. })
                        if info.os.to_ascii_lowercase().contains("windows")
                );
                let os_known_unix = matches!(
                    state.shell_states.get(shell_id),
                    Some(TargetConnState::Online { info, .. })
                        if !info.os.trim().is_empty()
                            && !info.os.to_ascii_lowercase().contains("windows")
                );

                let st = state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id);
                let detected_win = os_known_win
                    || is_windows_path(&st.current_path)
                    || st.entries.iter().any(|e| is_windows_path(&e.path))
                    || st.visited_dirs.iter().any(|p| is_windows_path(p));
                let cur_key = normalize_dir_key(&st.current_path);

                let render_tree_nodes =
                    |ui: &mut Ui,
                     st: &mut FileManagerState,
                     nodes: Vec<DiskTreeNode>,
                     nav_to: &mut Option<String>| {
                        for node in nodes {
                            let node_key = normalize_dir_key(&node.full_path);
                            let selected = node_key == cur_key;
                            let is_expanded = st.expanded_tree.contains(&node_key);
                            ui.horizontal(|ui| {
                                ui.add_space(node.depth as f32 * 11.0);
                                if node.has_children {
                                    if tree_chevron_button(ui, &palette, is_expanded).clicked() {
                                        if is_expanded {
                                            st.expanded_tree.remove(&node_key);
                                        } else {
                                            st.expanded_tree.insert(node_key.clone());
                                        }
                                    }
                                } else {
                                    ui.add_space(14.0);
                                }
                                paint_icon(ui, IconKind::Folder, 13.0, palette.folder_accent);
                                let resp = ui
                                    .add(egui::SelectableLabel::new(
                                        selected,
                                        RichText::new(&node.label).monospace().size(12.0),
                                    ))
                                    .on_hover_text(&node.full_path);
                                if resp.clicked() {
                                    let old = st.current_path.clone();
                                    st.nav_history.push(old);
                                    st.preview_path = None;
                                    st.expanded_tree.insert(node_key);
                                    *nav_to = Some(node.full_path);
                                }
                            });
                        }
                    };

                Frame::NONE
                    .fill(palette.bg_surface)
                    .inner_margin(Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("fm_tree_scroll", shell_id))
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                            )
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
                                if detected_win {
                                    let visited_win: Vec<String> = st
                                        .visited_dirs
                                        .iter()
                                        .filter(|p| is_windows_path(p))
                                        .cloned()
                                        .collect();
                                    let cur_win = if is_windows_path(&st.current_path) {
                                        st.current_path.as_str()
                                    } else {
                                        ""
                                    };
                                    let nodes = build_disk_tree(
                                        WINDOWS_QUICK_DIRS,
                                        &visited_win,
                                        cur_win,
                                        &st.entries,
                                        &st.expanded_tree,
                                    );
                                    render_tree_nodes(ui, st, nodes, &mut nav_to);
                                } else if os_known_unix {
                                    let nodes = build_disk_tree(
                                        UNIX_QUICK_DIRS,
                                        &st.visited_dirs,
                                        &st.current_path,
                                        &st.entries,
                                        &st.expanded_tree,
                                    );
                                    render_tree_nodes(ui, st, nodes, &mut nav_to);
                                } else {
                                    // OS not yet probed: group Unix and Windows roots cleanly into collapsible sections.
                                    ui.horizontal(|ui| {
                                        if tree_chevron_button(ui, &palette, st.tree_unix_expanded)
                                            .clicked()
                                        {
                                            st.tree_unix_expanded = !st.tree_unix_expanded;
                                        }
                                        if ui
                                            .selectable_label(
                                                false,
                                                RichText::new("Linux / Unix 路径")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(palette.text_muted),
                                            )
                                            .clicked()
                                        {
                                            st.tree_unix_expanded = !st.tree_unix_expanded;
                                        }
                                    });
                                    if st.tree_unix_expanded {
                                        let visited_unix: Vec<String> = st
                                            .visited_dirs
                                            .iter()
                                            .filter(|p| !is_windows_path(p))
                                            .cloned()
                                            .collect();
                                        let cur_unix = if is_windows_path(&st.current_path) {
                                            ""
                                        } else {
                                            st.current_path.as_str()
                                        };
                                        let nodes = build_disk_tree(
                                            UNIX_QUICK_DIRS,
                                            &visited_unix,
                                            cur_unix,
                                            &st.entries,
                                            &st.expanded_tree,
                                        );
                                        render_tree_nodes(ui, st, nodes, &mut nav_to);
                                    }

                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        if tree_chevron_button(ui, &palette, st.tree_win_expanded)
                                            .clicked()
                                        {
                                            st.tree_win_expanded = !st.tree_win_expanded;
                                        }
                                        if ui
                                            .selectable_label(
                                                false,
                                                RichText::new("Windows 驱动器")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(palette.text_muted),
                                            )
                                            .clicked()
                                        {
                                            st.tree_win_expanded = !st.tree_win_expanded;
                                        }
                                    });
                                    if st.tree_win_expanded {
                                        let visited_win: Vec<String> = st
                                            .visited_dirs
                                            .iter()
                                            .filter(|p| is_windows_path(p))
                                            .cloned()
                                            .collect();
                                        let cur_win = if is_windows_path(&st.current_path) {
                                            st.current_path.as_str()
                                        } else {
                                            ""
                                        };
                                        let nodes = build_disk_tree(
                                            WINDOWS_QUICK_DIRS,
                                            &visited_win,
                                            cur_win,
                                            &st.entries,
                                            &st.expanded_tree,
                                        );
                                        render_tree_nodes(ui, st, nodes, &mut nav_to);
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
    }

    // 3. Right Side: Full-Width Dense File Table or Inline Editor
    egui::CentralPanel::default()
        .frame(
            Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(Margin::ZERO),
        )
        .show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;

            // Center Full-Width Dense File Table or Inline Code Editor
            egui::CentralPanel::default()
                .frame(
                    Frame::NONE
                        .fill(palette.bg_surface)
                        .inner_margin(Margin::ZERO),
                )
                .show_inside(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let st = state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id);

                    if let Some(edit_path) = st.preview_path.clone() {
                        // IDEA Tab-Style Inline Editor Header Bar + Ctrl+S / Esc
                        if !st.preview_is_binary
                            && !st.preview_truncated
                            && st.pending_write.is_none()
                            && ui.input(|i| i.modifiers.ctrl && i.key_pressed(Key::S))
                        {
                            let enc = st.preview_encoding.unwrap_or(shell_encoding);
                            write_pair =
                                Some((edit_path.clone(), encode_text(&st.preview_text, enc)));
                        } else if !st.preview_dirty
                            && st.create_modal.is_none()
                            && st.rename_target.is_none()
                            && st.delete_confirm_path.is_none()
                            && ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            st.preview_path = None;
                            st.preview_text.clear();
                            st.preview_dirty = false;
                            return;
                        }

                        flat_bar_frame(&palette)
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                ui.horizontal(|ui| {
                                    let file_name = edit_path
                                        .rsplit(['/', '\\'])
                                        .next()
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or(edit_path.as_str());
                                    let tab_bg = palette.bg_base;
                                    let tab_inner = Frame::NONE
                                        .fill(tab_bg)
                                        .corner_radius(CornerRadius::same(4))
                                        .inner_margin(Margin::symmetric(8, 4))
                                        .show(ui, |ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                                            paint_icon(
                                                ui,
                                                IconKind::File,
                                                13.0,
                                                palette.text_muted,
                                            );
                                            ui.label(
                                                RichText::new(file_name)
                                                    .size(12.0)
                                                    .strong()
                                                    .color(palette.text_primary),
                                            )
                                            .on_hover_text(&edit_path);
                                            if ui
                                                .small_button(
                                                    RichText::new("×")
                                                        .size(12.0)
                                                        .color(palette.text_muted),
                                                )
                                                .on_hover_text("关闭编辑器 (Esc)")
                                                .clicked()
                                            {
                                                st.preview_path = None;
                                                st.preview_text.clear();
                                                st.preview_dirty = false;
                                            }
                                        });
                                    let tab_rect = tab_inner.response.rect;
                                    let underline = Rect::from_min_max(
                                        egui::pos2(tab_rect.left() + 4.0, tab_rect.bottom() - 2.0),
                                        egui::pos2(tab_rect.right() - 4.0, tab_rect.bottom()),
                                    );
                                    ui.painter().rect_filled(underline, 0.0, palette.accent);

                                    let lines = st.preview_text.lines().count();
                                    let meta_txt = format!(
                                        "{} · {} 行",
                                        format_bytes(st.preview_size as u64),
                                        lines
                                    );
                                    ui.label(
                                        RichText::new(meta_txt)
                                            .size(11.5)
                                            .color(palette.text_muted),
                                    );
                                    if st.preview_is_binary {
                                        status_badge(
                                            ui,
                                            &palette,
                                            "二进制只读",
                                            BadgeTone::Neutral,
                                        );
                                    } else if st.preview_truncated {
                                        status_badge(
                                            ui,
                                            &palette,
                                            "仅读取前 5 MB（只读）",
                                            BadgeTone::Warning,
                                        );
                                    } else if st.preview_dirty {
                                        status_badge(ui, &palette, "未保存 *", BadgeTone::Warning);
                                    }
                                    if st.pending_read.is_some() || st.pending_write.is_some() {
                                        ui.spinner();
                                    }

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if !st.preview_is_binary
                                                && !st.preview_truncated
                                                && ui
                                                    .add_enabled_ui(
                                                        st.pending_write.is_none(),
                                                        |ui| {
                                                            primary_button(ui, &palette, "保存修改")
                                                        },
                                                    )
                                                    .inner
                                                    .on_hover_text("Ctrl+S 保存")
                                                    .clicked()
                                            {
                                                let enc =
                                                    st.preview_encoding.unwrap_or(shell_encoding);
                                                write_pair = Some((
                                                    edit_path.clone(),
                                                    encode_text(&st.preview_text, enc),
                                                ));
                                            }
                                            if secondary_button(ui, &palette, "重载").clicked() {
                                                read_path = Some(edit_path.clone());
                                            }
                                            if secondary_button(ui, &palette, "复制").clicked() {
                                                copy_to_clipboard(ui.ctx(), &st.preview_text);
                                            }
                                        },
                                    );
                                });
                            });
                        hline(ui, &palette);

                        let ed_h = ui.available_height().max(180.0);
                        let editable = !st.preview_is_binary && !st.preview_truncated;
                        if numbered_workbench_code_area(
                            ui,
                            &palette,
                            &format!("fm_rsfile_{shell_id}"),
                            &mut st.preview_text,
                            editable,
                            ed_h,
                        ) {
                            st.preview_dirty = true;
                        }
                        return;
                    }

                    // DataView File Table Mode
                    if !ui.ctx().wants_keyboard_input()
                        && st.create_modal.is_none()
                        && st.rename_target.is_none()
                        && st.delete_confirm_path.is_none()
                        && ui.input(|i| i.key_pressed(Key::Backspace))
                    {
                        let parent = parent_remote_path(&st.current_path);
                        if parent != st.current_path {
                            let old = st.current_path.clone();
                            st.nav_history.push(old);
                            st.path_input = parent.clone();
                            nav_to = Some(parent);
                        }
                    }

                    let q = st.filter_text.trim().to_ascii_lowercase();
                    let mut filtered: Vec<FileEntry> = st
                        .entries
                        .iter()
                        .filter(|e| q.is_empty() || e.name.to_ascii_lowercase().contains(&q))
                        .cloned()
                        .collect();
                    let sort_col = st.sort_col;
                    let sort_asc = st.sort_asc;
                    filtered.sort_by(|a, b| {
                        let dir_ord = b.is_dir.cmp(&a.is_dir);
                        if dir_ord != std::cmp::Ordering::Equal {
                            return dir_ord;
                        }
                        let ord = match sort_col {
                            FileSortCol::Name => a
                                .name
                                .to_ascii_lowercase()
                                .cmp(&b.name.to_ascii_lowercase()),
                            FileSortCol::Size => a.size.cmp(&b.size),
                        };
                        if sort_asc {
                            ord
                        } else {
                            ord.reverse()
                        }
                    });

                    let avail_h = ui.available_height().max(180.0);
                    let table_h = if filtered.is_empty() { 32.0 } else { avail_h };
                    workbench_table_frame(&palette).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        TableBuilder::new(ui)
                            .id_salt(("fm_table", shell_id))
                            .striped(false)
                            .resizable(true)
                            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                            .min_scrolled_height(table_h)
                            .max_scroll_height(table_h)
                            .column(Column::remainder().at_least(220.0))
                            .column(Column::initial(104.0).at_least(72.0))
                            .column(Column::initial(138.0).at_least(96.0))
                            .column(Column::initial(84.0).at_least(64.0))
                            .header(30.0, |mut header| {
                                let name_hdr = if sort_col == FileSortCol::Name {
                                    if sort_asc {
                                        "名称 ▲"
                                    } else {
                                        "名称 ▼"
                                    }
                                } else {
                                    "名称"
                                };
                                let size_hdr = if sort_col == FileSortCol::Size {
                                    if sort_asc {
                                        "大小 ▲"
                                    } else {
                                        "大小 ▼"
                                    }
                                } else {
                                    "大小"
                                };
                                header.col(|ui| {
                                    wb_header_cell(ui, &palette, name_hdr, false, 0.0);
                                    if ui
                                        .interact(
                                            ui.max_rect(),
                                            egui::Id::new(("fm_hdr_name", shell_id)),
                                            egui::Sense::click(),
                                        )
                                        .clicked()
                                    {
                                        if st.sort_col == FileSortCol::Name {
                                            st.sort_asc = !st.sort_asc;
                                        } else {
                                            st.sort_col = FileSortCol::Name;
                                            st.sort_asc = true;
                                        }
                                    }
                                });
                                header.col(|ui| {
                                    wb_header_cell(ui, &palette, size_hdr, true, 10.0);
                                    if ui
                                        .interact(
                                            ui.max_rect(),
                                            egui::Id::new(("fm_hdr_size", shell_id)),
                                            egui::Sense::click(),
                                        )
                                        .clicked()
                                    {
                                        if st.sort_col == FileSortCol::Size {
                                            st.sort_asc = !st.sort_asc;
                                        } else {
                                            st.sort_col = FileSortCol::Size;
                                            st.sort_asc = false;
                                        }
                                    }
                                });
                                for h in ["修改时间", "权限"] {
                                    header.col(|ui| {
                                        wb_header_cell(ui, &palette, h, false, 0.0);
                                    });
                                }
                            })
                            .body(|body| {
                                body.rows(28.0, filtered.len(), |mut row| {
                                    let row_idx = row.index();
                                    let entry = &filtered[row_idx];
                                    let is_selected =
                                        st.selected_path.as_deref() == Some(entry.path.as_str());

                                    let mut attach_row_interact = |resp: egui::Response| {
                                        let resp = resp.on_hover_text(&entry.path);
                                        if resp.clicked() {
                                            st.selected_path = Some(entry.path.clone());
                                        }
                                        if resp.double_clicked() {
                                            if entry.is_dir {
                                                let old = st.current_path.clone();
                                                st.nav_history.push(old);
                                                st.path_input = entry.path.clone();
                                                nav_to = Some(entry.path.clone());
                                            } else {
                                                read_path = Some(entry.path.clone());
                                            }
                                        }
                                        resp.context_menu(|ui| {
                                            if entry.is_dir {
                                                if ui.button("打开目录").clicked() {
                                                    let old = st.current_path.clone();
                                                    st.nav_history.push(old);
                                                    st.path_input = entry.path.clone();
                                                    nav_to = Some(entry.path.clone());
                                                    ui.close_menu();
                                                }
                                            } else {
                                                if ui.button("打开 / 编辑").clicked() {
                                                    read_path = Some(entry.path.clone());
                                                    ui.close_menu();
                                                }
                                                if ui.button("下载到本地").clicked() {
                                                    if let Some(save_to) = rfd::FileDialog::new()
                                                        .set_file_name(&entry.name)
                                                        .save_file()
                                                    {
                                                        download_req =
                                                            Some((entry.path.clone(), save_to));
                                                    }
                                                    ui.close_menu();
                                                }
                                            }
                                            if ui.button("上传到当前目录").clicked() {
                                                if let Some(local) =
                                                    rfd::FileDialog::new().pick_file()
                                                {
                                                    let fname = local
                                                        .file_name()
                                                        .and_then(|n| n.to_str())
                                                        .unwrap_or("upload.bin");
                                                    let remote =
                                                        join_remote_path(&st.current_path, fname);
                                                    upload_req = Some((local, remote));
                                                }
                                                ui.close_menu();
                                            }
                                            if ui.button("新建文件").clicked() {
                                                st.create_modal = Some(CreateModalKind::NewFile);
                                                st.create_name_input.clear();
                                                st.create_file_content.clear();
                                                ui.close_menu();
                                            }
                                            if ui.button("新建目录").clicked() {
                                                st.create_modal = Some(CreateModalKind::Mkdir);
                                                st.create_name_input.clear();
                                                ui.close_menu();
                                            }
                                            if ui.button("重命名").clicked() {
                                                st.rename_new_name = entry.name.clone();
                                                st.rename_target = Some(entry.path.clone());
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            if entry.name.to_ascii_lowercase().ends_with(".zip") {
                                                if ui.button("查看 Zip").clicked() {
                                                    open_zip = Some((
                                                        ZipModalMode::Inspect,
                                                        entry.path.clone(),
                                                    ));
                                                    ui.close_menu();
                                                }
                                                if ui.button("解压 Zip").clicked() {
                                                    open_zip = Some((
                                                        ZipModalMode::Extract,
                                                        entry.path.clone(),
                                                    ));
                                                    ui.close_menu();
                                                }
                                            } else if ui.button("压缩为 Zip").clicked() {
                                                open_zip = Some((
                                                    ZipModalMode::Compress,
                                                    entry.path.clone(),
                                                ));
                                                ui.close_menu();
                                            }
                                            if ui.button("复制绝对路径").clicked() {
                                                copy_to_clipboard(ui.ctx(), &entry.path);
                                                copy_toast = Some("已复制绝对路径");
                                                ui.close_menu();
                                            }
                                            if ui.button("属性").clicked() {
                                                open_properties_dialog(st, entry);
                                                ui.close_menu();
                                            }
                                            if ui.button("刷新").clicked() {
                                                nav_to = Some(st.current_path.clone());
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            if ui.button("删除").clicked() {
                                                st.delete_confirm_path = Some(entry.path.clone());
                                                ui.close_menu();
                                            }
                                        });
                                    };

                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg(
                                            ui,
                                            &palette,
                                            egui::Id::new(("fm_col_name", shell_id, row_idx)),
                                            is_selected,
                                            true,
                                            row_idx,
                                        );
                                        ui.add_space(8.0);
                                        let (icon_kind, icon_color) = if entry.is_dir {
                                            (IconKind::Folder, palette.folder_accent)
                                        } else {
                                            (IconKind::File, palette.text_muted)
                                        };
                                        paint_icon(ui, icon_kind, 14.0, icon_color);
                                        ui.add_space(6.0);
                                        let name_col = if is_selected && !palette.mode.is_dark() {
                                            palette.accent
                                        } else {
                                            palette.text_primary
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&entry.name)
                                                    .size(12.5)
                                                    .color(name_col),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                        attach_row_interact(resp);
                                    });

                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg(
                                            ui,
                                            &palette,
                                            egui::Id::new(("fm_col_size", shell_id, row_idx)),
                                            is_selected,
                                            false,
                                            row_idx,
                                        );
                                        let size_txt = if entry.is_dir {
                                            "-".to_string()
                                        } else {
                                            format_bytes(entry.size)
                                        };
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(10.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(size_txt)
                                                            .monospace()
                                                            .size(11.5),
                                                    )
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                        attach_row_interact(resp);
                                    });

                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg(
                                            ui,
                                            &palette,
                                            egui::Id::new(("fm_col_mtime", shell_id, row_idx)),
                                            is_selected,
                                            false,
                                            row_idx,
                                        );
                                        ui.add_space(8.0);
                                        let mtime_txt = entry
                                            .modified
                                            .clone()
                                            .filter(|t| !t.trim().is_empty())
                                            .or_else(|| entry.modified_at.map(format_unix_time))
                                            .unwrap_or_else(|| "-".to_string());
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(mtime_txt)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(palette.text_muted),
                                            )
                                            .selectable(false),
                                        );
                                        attach_row_interact(resp);
                                    });

                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg(
                                            ui,
                                            &palette,
                                            egui::Id::new(("fm_col_perm", shell_id, row_idx)),
                                            is_selected,
                                            false,
                                            row_idx,
                                        );
                                        ui.add_space(8.0);
                                        let perm_txt = entry
                                            .permission
                                            .clone()
                                            .filter(|p| !p.trim().is_empty())
                                            .unwrap_or_else(|| {
                                                if entry.is_dir {
                                                    "d---".to_string()
                                                } else {
                                                    "----".to_string()
                                                }
                                            });
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(perm_txt)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(palette.text_muted),
                                            )
                                            .selectable(false),
                                        );
                                        attach_row_interact(resp);
                                    });
                                });
                            });

                        if filtered.is_empty() {
                            if st.pending_list.is_some() {
                                ui.add_space(36.0);
                                ui.horizontal(|ui| {
                                    let pad = ((ui.available_width() - 260.0) * 0.5).max(16.0);
                                    ui.add_space(pad);
                                    ui.spinner();
                                    ui.label(
                                        RichText::new("正在读取远程目录...")
                                            .size(12.5)
                                            .color(palette.text_muted),
                                    );
                                    if secondary_button(ui, &palette, "取消").clicked() {
                                        cancel_list_pending = true;
                                    }
                                });
                            } else if !q.is_empty() {
                                wb_empty_table_hint(ui, &palette, "当前过滤条件下无匹配文件");
                            } else if !is_online && st.entries.is_empty() {
                                ui.add_space(36.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("目录尚未加载")
                                            .size(12.5)
                                            .color(palette.text_muted),
                                    );
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        let pad = ((ui.available_width() - 180.0) * 0.5).max(16.0);
                                        ui.add_space(pad);
                                        if secondary_button(ui, &palette, "加载目录").clicked()
                                        {
                                            nav_to = Some(st.current_path.clone());
                                        }
                                        if secondary_button(ui, &palette, "测试连接").clicked()
                                        {
                                            open_test_modal = true;
                                        }
                                    });
                                });
                            } else {
                                wb_empty_table_hint(
                                    ui,
                                    &palette,
                                    "当前目录为空，可点击上方「上传」或「新建 ▼」添加项目",
                                );
                            }
                        }
                    });
                });
        });

    if cancel_list_pending {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.pending_list = None;
        st.op_started_at = None;
    }
    if open_test_modal {
        state.emit_event(UiEvent::OpenTestShellModal(shell_id.to_string()));
    }
    if let Some(msg) = copy_toast {
        state.toast_info(msg);
    }

    if open_transfers_drawer {
        state.emit_event(UiEvent::OpenTasksDrawer {
            tab: TasksDrawerTab::Transfers,
        });
    }

    let prop_entry = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .and_then(|s| s.properties_entry.clone());
    if let Some(entry) = prop_entry {
        let mut keep_open = true;
        let mut attr_request: Option<(String, String, String)> = None;
        egui::Window::new("文件属性")
            .id(egui::Id::new(("fm_prop_modal", shell_id)))
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id);
                egui::Grid::new(("fm_prop_grid", shell_id))
                    .num_columns(2)
                    .striped(false)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("名称:").color(palette.text_muted));
                        ui.label(RichText::new(&entry.name).monospace().strong());
                        ui.end_row();
                        ui.label(RichText::new("绝对路径:").color(palette.text_muted));
                        ui.label(RichText::new(&entry.path).monospace());
                        ui.end_row();
                        ui.label(RichText::new("类型:").color(palette.text_muted));
                        ui.label(if entry.is_dir { "目录" } else { "文件" });
                        ui.end_row();
                        ui.label(RichText::new("大小:").color(palette.text_muted));
                        ui.label(if entry.is_dir {
                            "-".to_string()
                        } else {
                            format!("{} ({} 字节)", format_bytes(entry.size), entry.size)
                        });
                        ui.end_row();
                        ui.label(RichText::new("文件权限:").color(palette.text_muted));
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [110.0, 22.0],
                                egui::TextEdit::singleline(&mut st.properties_permission_input)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text("RWX"),
                            );
                            if ui
                                .add_enabled_ui(st.pending_prop_attr.is_none(), |ui| {
                                    secondary_button(ui, &palette, "修改")
                                })
                                .inner
                                .clicked()
                            {
                                attr_request = Some((
                                    entry.path.clone(),
                                    "fileBasicAttr".to_string(),
                                    st.properties_permission_input.trim().to_string(),
                                ));
                            }
                        });
                        ui.end_row();
                        ui.label(RichText::new("文件修改时间:").color(palette.text_muted));
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [190.0, 22.0],
                                egui::TextEdit::singleline(&mut st.properties_time_input)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text("yyyy-MM-dd HH:mm:ss"),
                            );
                            if ui
                                .add_enabled_ui(st.pending_prop_attr.is_none(), |ui| {
                                    secondary_button(ui, &palette, "修改")
                                })
                                .inner
                                .clicked()
                            {
                                attr_request = Some((
                                    entry.path.clone(),
                                    "fileTimeAttr".to_string(),
                                    st.properties_time_input.trim().to_string(),
                                ));
                            }
                        });
                        ui.end_row();
                    });
                if st.pending_prop_attr.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new("正在修改文件属性...")
                                .size(11.5)
                                .color(palette.text_muted),
                        );
                    });
                }
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, &palette, "关闭").clicked() {
                        state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id)
                            .properties_entry = None;
                    }
                    if secondary_button(ui, &palette, "复制路径").clicked() {
                        copy_to_clipboard(ui.ctx(), &entry.path);
                        state.toast_info("路径已复制到剪贴板");
                    }
                });
            });
        if let Some((path, attr_type, attr)) = attr_request {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            st.op_started_at = Some(Instant::now());
            st.pending_prop_attr = Some(backend.set_file_attr(shell_id, path, attr_type, attr));
        }
        if !keep_open {
            state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id)
                .properties_entry = None;
        }
    }

    // Modals: Create dir/file, Rename, Delete confirm
    let mut modal_kind = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .and_then(|s| s.create_modal);
    if let Some(kind) = modal_kind {
        let mut open = true;
        let title = match kind {
            CreateModalKind::Mkdir => "新建目录",
            CreateModalKind::NewFile => "新建文件",
        };
        egui::Window::new(title)
            .id(egui::Id::new(("fm_create_modal", shell_id)))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id);
                ui.label(format!("当前目录: {}", st.current_path));
                ui.add(
                    egui::TextEdit::singleline(&mut st.create_name_input)
                        .desired_width(340.0)
                        .hint_text(match kind {
                            CreateModalKind::Mkdir => "目录名称或完整路径",
                            CreateModalKind::NewFile => "文件名称或完整路径",
                        }),
                );
                if kind == CreateModalKind::NewFile {
                    ui.label("文件内容:");
                    ui.add(
                        egui::TextEdit::multiline(&mut st.create_file_content)
                            .font(egui::TextStyle::Monospace)
                            .desired_rows(6)
                            .desired_width(340.0),
                    );
                }
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, &palette, "确定").clicked() {
                        let raw = st.create_name_input.trim();
                        if !raw.is_empty() {
                            let full = if raw.starts_with('/') || raw.contains(':') {
                                raw.to_string()
                            } else {
                                join_remote_path(&st.current_path, raw)
                            };
                            match kind {
                                CreateModalKind::Mkdir => mkdir_path = Some(full),
                                CreateModalKind::NewFile => {
                                    write_pair = Some((
                                        full,
                                        encode_text(&st.create_file_content, shell_encoding),
                                    ));
                                }
                            }
                            modal_kind = None;
                        }
                    }
                    if secondary_button(ui, &palette, "取消").clicked() {
                        modal_kind = None;
                    }
                });
            });
        if !open || modal_kind.is_none() {
            state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id)
                .create_modal = None;
        }
    }

    let rename_src = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .and_then(|s| s.rename_target.clone());
    if let Some(old_path) = rename_src {
        let mut keep_open = true;
        egui::Window::new("重命名路径")
            .id(egui::Id::new(("fm_rename_modal", shell_id)))
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id);
                ui.label(format!("原路径: {old_path}"));
                ui.add(
                    egui::TextEdit::singleline(&mut st.rename_new_name)
                        .desired_width(340.0)
                        .hint_text("输入新名称或新完整路径"),
                );
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, &palette, "确定").clicked() {
                        let new_raw = st.rename_new_name.trim();
                        if !new_raw.is_empty() {
                            let new_full = if new_raw.starts_with('/') || new_raw.contains(':') {
                                new_raw.to_string()
                            } else {
                                join_remote_path(&parent_remote_path(&old_path), new_raw)
                            };
                            rename_pair = Some((old_path.clone(), new_full));
                            st.rename_target = None;
                        }
                    }
                    if secondary_button(ui, &palette, "取消").clicked() {
                        st.rename_target = None;
                    }
                });
            });
        if !keep_open {
            state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id)
                .rename_target = None;
        }
    }

    let del_target = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .and_then(|s| s.delete_confirm_path.clone());
    if let Some(target) = del_target {
        let mut keep_open = true;
        egui::Window::new("确认删除")
            .id(egui::Id::new(("fm_del_modal", shell_id)))
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label(RichText::new("确认删除以下远端路径（不可恢复）：").color(palette.danger));
                ui.label(RichText::new(&target).monospace().strong());
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if danger_button(ui, &palette, "确认删除").clicked() {
                        delete_path = Some(target.clone());
                        state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id)
                            .delete_confirm_path = None;
                    }
                    if secondary_button(ui, &palette, "取消").clicked() {
                        state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id)
                            .delete_confirm_path = None;
                    }
                });
            });
        if !keep_open {
            state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id)
                .delete_confirm_path = None;
        }
    }

    // Dispatch deferred ops
    if let Some(path) = nav_to {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.current_path = path.clone();
        st.path_input = path.clone();
        if !st.visited_dirs.contains(&path) {
            st.visited_dirs.push(path.clone());
            if st.visited_dirs.len() > 24 {
                st.visited_dirs.remove(0);
            }
        }
        for (_, full) in breadcrumb_segments(&path) {
            st.expanded_tree.insert(normalize_dir_key(&full));
        }
        st.op_started_at = Some(Instant::now());
        st.pending_list = Some(backend.list_files(shell_id, path));
    }
    if let Some(path) = read_path {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_read = Some(backend.read_file(shell_id, path));
    }
    if let Some((path, bytes)) = write_pair {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_write = Some(backend.write_file(shell_id, path, bytes));
    }
    if let Some(path) = mkdir_path {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_mkdir = Some(backend.mkdir(shell_id, path));
    }
    if let Some(path) = delete_path {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_delete = Some(backend.delete_file(shell_id, path));
    }
    if let Some((old_path, new_path)) = rename_pair {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_rename = Some(backend.invoke_module(
            shell_id,
            "filemanager",
            build_module_params(
                "rename",
                json!({
                    "oldPath": old_path,
                    "newPath": new_path,
                    "src": old_path,
                    "dst": new_path,
                }),
            ),
        ));
    }
    if let Some((local_path, remote_path)) = upload_req {
        let local_name = local_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string());
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_upload = Some(backend.upload_file(UploadInput {
            shell_id: shell_id.to_string(),
            remote_path,
            local_path: Some(local_path),
            data: None,
            local_name,
        }));
        state.toast_info("已提交上传任务，可在传输队列查看进度");
    }
    if let Some((remote_path, save_to)) = download_req {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_download = Some(backend.download_file(shell_id, remote_path, Some(save_to)));
        state.toast_info("已提交下载任务，可在传输队列查看进度");
    }
    if let Some((mode, path)) = open_zip {
        state.emit_event(UiEvent::OpenZipModal {
            shell_id: shell_id.to_string(),
            mode,
            path,
        });
    }
}
