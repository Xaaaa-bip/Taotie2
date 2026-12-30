//! FileManagerTab: High-density Explorer + Single-File Inline Editor (`30px` navigation &
//! interactive breadcrumb bar, `26px` contextual action bar with synced flat context menu,
//! resizable `200px` directory tree via `split_two_panes_resizable`, `28px/26px` sortable file
//! table with native drag-and-drop upload, `24px` bottom status bar with in-place transfer
//! progress/cancel, and single-file inline editor with instant local encoding switch & dirty guard).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;

use egui::{CornerRadius, FontId, Frame, Key, Margin, Rect, RichText, Stroke, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use serde_json::{json, Value};

use ws_core::encoding::{decode_text, encode_text};
use ws_core::model::TextEncoding;

use crate::backend::{
    FileDownloadResult, FileEntry, FileReadResult, FileTransferRecord, PendingResult, UploadInput,
};
use crate::ui::components::{
    confirm_dialog_window, copy_to_clipboard, danger_button, detect_code_lang, error_banner,
    format_bytes, ghost_button, hline, icon_button, icon_text_button, paint_icon,
    paint_icon_in_rect, primary_button, secondary_button, set_table_hovered_row, status_badge,
    toolbar_strip, vline, BadgeTone, CodeLang, ConfirmDialogOutcome, ConfirmDialogSpec,
    ConfirmTone, IconKind,
};
use crate::ui::state::{
    DesktopAppState, LogLevel, TargetConnState, TasksDrawerTab, UiEvent, WorkbenchTab, ZipModalMode,
};
use crate::ui::theme::{metrics, semibold_font_for, Palette};
use crate::ui::workbench::common::{
    build_module_params, format_encoding_label, numbered_workbench_code_area_with_lang,
    request_tab_switch, set_text_edit_cursor_end, split_two_panes_resizable, take_tab_refresh,
    tree_chevron_button, wb_empty_table_hint, wb_header_cell, wb_sortable_header_cell,
    wb_table_cell_bg_hover, workbench_table_frame, SplitPaneSpec,
};

const BINARY_HEX_PREVIEW_BYTES: usize = 4096;
const BINARY_HEX_FULL_MAX_BYTES: usize = 256 * 1024;

fn format_binary_preview(bytes: &[u8], total_size: usize, full: bool) -> String {
    let limit = if full {
        BINARY_HEX_FULL_MAX_BYTES
    } else {
        BINARY_HEX_PREVIEW_BYTES
    };
    let shown = bytes.len().min(limit);
    let mut out = String::with_capacity(shown * 4 + 160);
    out.push_str(&format!(
        "[二进制文件: {}]\n",
        format_bytes(total_size as u64)
    ));
    if bytes.len() < total_size {
        out.push_str(&format!(
            "仅读取前 {}（文件总大小 {}）\n",
            format_bytes(bytes.len() as u64),
            format_bytes(total_size as u64)
        ));
    }
    out.push_str(&format!(
        "\n十六进制（显示 {} 字节）:\n\n",
        format_bytes(shown as u64)
    ));
    for (row, chunk) in bytes[..shown].chunks(16).enumerate() {
        out.push_str(&format!("{:08x}  ", row * 16));
        for i in 0..16 {
            if i < chunk.len() {
                out.push_str(&format!("{:02x} ", chunk[i]));
            } else {
                out.push_str("   ");
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push_str(" |");
        for &b in chunk {
            out.push(if (0x20..=0x7e).contains(&b) {
                b as char
            } else {
                '.'
            });
        }
        out.push_str("|\n");
    }
    if shown < bytes.len() {
        out.push_str(&format!(
            "\n... 未显示剩余 {}（当前预览上限 {}）\n",
            format_bytes((bytes.len() - shown) as u64),
            format_bytes(limit as u64)
        ));
    }
    out
}

const FM_FOOTER_H: f32 = 22.0;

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
    Modified,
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum DirtyGuardAction {
    CloseEditor,
    Navigate(String),
    ReloadEditor,
}

#[derive(Debug, Clone)]
struct QueuedUpload {
    remote_path: String,
    local_path: Option<PathBuf>,
    data: Option<Vec<u8>>,
    local_name: Option<String>,
}

struct FileManagerState {
    initialized: bool,
    pending_reload: bool,
    current_path: String,
    path_input: String,
    editing_path_bar: bool,
    focus_path_bar: bool,
    focus_filter_bar: bool,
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
    preview_raw_bytes: Vec<u8>,
    preview_is_binary: bool,
    preview_hex_full: bool,
    preview_truncated: bool,
    preview_size: usize,
    preview_dirty: bool,
    preview_encoding: Option<TextEncoding>,
    dirty_guard_action: Option<DirtyGuardAction>,
    pending_save_then: Option<DirtyGuardAction>,
    editor_find_open: bool,
    editor_find_query: String,
    editor_find_match_idx: usize,
    focus_editor_find: bool,
    error: Option<String>,

    create_modal: Option<CreateModalKind>,
    create_name_input: String,
    create_file_content: String,

    rename_target: Option<String>,
    rename_new_name: String,

    delete_confirm_path: Option<String>,

    upload_queue: Vec<QueuedUpload>,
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
            pending_reload: false,
            current_path: "/".to_string(),
            path_input: "/".to_string(),
            editing_path_bar: false,
            focus_path_bar: false,
            focus_filter_bar: false,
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
            preview_raw_bytes: Vec::new(),
            preview_is_binary: false,
            preview_hex_full: false,
            preview_truncated: false,
            preview_size: 0,
            preview_dirty: false,
            preview_encoding: None,
            dirty_guard_action: None,
            pending_save_then: None,
            editor_find_open: false,
            editor_find_query: String::new(),
            editor_find_match_idx: 0,
            focus_editor_find: false,
            error: None,
            create_modal: None,
            create_name_input: String::new(),
            create_file_content: String::new(),
            rename_target: None,
            rename_new_name: String::new(),
            delete_confirm_path: None,
            upload_queue: Vec::new(),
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

impl FileManagerState {
    fn close_editor_now(&mut self) {
        self.preview_path = None;
        self.preview_text.clear();
        self.preview_raw_bytes.clear();
        self.preview_is_binary = false;
        self.preview_hex_full = false;
        self.preview_truncated = false;
        self.preview_size = 0;
        self.preview_dirty = false;
        self.preview_encoding = None;
        self.dirty_guard_action = None;
        self.pending_save_then = None;
        self.editor_find_open = false;
        self.editor_find_query.clear();
        self.editor_find_match_idx = 0;
        self.focus_editor_find = false;
    }

    /// Locally re-decode `preview_raw_bytes` with `enc` without re-downloading.
    fn redecode_preview(&mut self, enc: TextEncoding) {
        self.preview_encoding = Some(enc);
        if !self.preview_is_binary || !self.preview_raw_bytes.is_empty() {
            self.preview_text = decode_text(&self.preview_raw_bytes, enc);
            self.preview_is_binary = false;
            self.preview_dirty = false;
        }
    }

    /// Request closing the inline editor. If unsaved edits exist, arms the dirty guard
    /// confirmation bar and returns `false` instead of discarding changes.
    fn request_close_editor(&mut self) -> bool {
        if self.preview_path.is_some() && self.preview_dirty {
            self.dirty_guard_action = Some(DirtyGuardAction::CloseEditor);
            return false;
        }
        self.close_editor_now();
        true
    }

    /// Request navigating to `target`. If the inline editor has unsaved edits, arms the dirty
    /// guard and returns `None`; otherwise closes any clean editor and returns `Some(target)`.
    fn request_navigate(&mut self, target: String) -> Option<String> {
        let trimmed = target.trim().to_string();
        if trimmed.is_empty() {
            return None;
        }
        if self.preview_path.is_some() && self.preview_dirty {
            self.dirty_guard_action = Some(DirtyGuardAction::Navigate(trimmed));
            return None;
        }
        let old = self.current_path.clone();
        if !old.is_empty() && old != trimmed {
            self.nav_history.push(old);
        }
        self.close_editor_now();
        self.path_input = trimmed.clone();
        self.editing_path_bar = false;
        Some(trimmed)
    }

    fn apply_dirty_guard_action(
        &mut self,
        action: DirtyGuardAction,
        nav_to: &mut Option<String>,
        read_path: &mut Option<String>,
    ) {
        self.dirty_guard_action = None;
        self.pending_save_then = None;
        match action {
            DirtyGuardAction::CloseEditor => {
                self.close_editor_now();
            }
            DirtyGuardAction::Navigate(target) => {
                let old = self.current_path.clone();
                if !old.is_empty() && old != target {
                    self.nav_history.push(old);
                }
                self.close_editor_now();
                self.path_input = target.clone();
                self.editing_path_bar = false;
                *nav_to = Some(target);
            }
            DirtyGuardAction::ReloadEditor => {
                if let Some(path) = self.preview_path.clone() {
                    *read_path = Some(path);
                }
            }
        }
    }
}

/// Cross-module navigation helper used by `base_info` (e.g. clicking WebRoot) to jump directly
/// into `FileManager` at `path` and trigger directory loading while preserving dirty-editor safety.
#[allow(dead_code)]
pub(super) fn navigate_to_path(state: &mut DesktopAppState, shell_id: &str, path: &str) {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return;
    }
    {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        let was_initialized = st.initialized;
        st.initialized = true;
        if st.preview_path.is_some() && st.preview_dirty {
            st.dirty_guard_action = Some(DirtyGuardAction::Navigate(trimmed.to_string()));
        } else {
            if was_initialized && !st.current_path.is_empty() && st.current_path != trimmed {
                let old = st.current_path.clone();
                st.nav_history.push(old);
            }
            st.close_editor_now();
            st.current_path = trimmed.to_string();
            st.path_input = trimmed.to_string();
            st.editing_path_bar = false;
            if is_windows_path(trimmed) {
                st.tree_win_expanded = true;
                st.tree_unix_expanded = false;
            }
            if !st.visited_dirs.iter().any(|d| d == trimmed) {
                st.visited_dirs.push(trimmed.to_string());
                if st.visited_dirs.len() > 24 {
                    st.visited_dirs.remove(0);
                }
            }
            for (_, full) in breadcrumb_segments(trimmed) {
                st.expanded_tree.insert(normalize_dir_key(&full));
            }
            st.pending_reload = true;
        }
    }
    request_tab_switch(state, shell_id, WorkbenchTab::FileManager);
}

fn short_encoding_label(enc: TextEncoding) -> &'static str {
    match enc {
        TextEncoding::Auto => "Auto",
        TextEncoding::Utf8 => "UTF-8",
        TextEncoding::Gbk => "GBK",
        TextEncoding::Gb2312 => "GB2312",
    }
}

fn entry_modified_display(entry: &FileEntry) -> String {
    entry
        .modified
        .clone()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| entry.modified_at.map(format_unix_time))
        .unwrap_or_else(|| "-".to_string())
}

fn entry_modified_sort_key(entry: &FileEntry) -> (i64, String) {
    let ts = entry.modified_at.unwrap_or_else(|| {
        entry
            .modified
            .as_deref()
            .and_then(|s| {
                chrono::NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M:%S")
                    .ok()
                    .map(|dt| dt.and_utc().timestamp())
            })
            .unwrap_or(i64::MIN)
    });
    (
        ts,
        entry.modified.as_deref().unwrap_or("").trim().to_string(),
    )
}

fn find_editor_matches(text: &str, query: &str) -> Vec<(usize, usize)> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let q_lower = q.to_ascii_lowercase();
    let mut matches = Vec::new();
    for (line_idx, line) in text.lines().enumerate() {
        let line_lower = line.to_ascii_lowercase();
        let mut start = 0usize;
        while let Some(pos) = line_lower[start..].find(&q_lower) {
            let byte_pos = start + pos;
            let col = line_lower[..byte_pos].chars().count() + 1;
            matches.push((line_idx + 1, col));
            start = byte_pos + q_lower.len().max(1);
            if start >= line_lower.len() {
                break;
            }
        }
    }
    matches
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
    let mut uploads: Vec<QueuedUpload> = Vec::new();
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
    let os_known_unix = matches!(
        &conn_state,
        TargetConnState::Online { info, .. }
            if !info.os.trim().is_empty() && !info.os.to_ascii_lowercase().contains("windows")
    );
    let mut open_test_modal = false;
    let mut cancel_list_pending = false;
    let mut cancel_xfer_id: Option<String> = None;
    let mut open_transfers_drawer = false;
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
            let ext_reload = std::mem::take(&mut st.pending_reload);
            if force_refresh || ext_reload {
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
                    st.dirty_guard_action = None;
                    st.pending_save_then = None;
                    st.preview_encoding = Some(file.text_encoding.unwrap_or(shell_encoding));
                    st.preview_truncated = file.truncated;
                    st.preview_raw_bytes = file.data;
                    if let Some(text) = file.text {
                        st.preview_is_binary = false;
                        st.preview_text = text;
                    } else {
                        st.preview_is_binary = true;
                        st.preview_hex_full = false;
                        st.preview_text = format_binary_preview(
                            &st.preview_raw_bytes,
                            file.size,
                            st.preview_hex_full,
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
                    let enc = st.preview_encoding.unwrap_or(shell_encoding);
                    st.preview_raw_bytes = encode_text(&st.preview_text, enc);
                    st.preview_size = st.preview_raw_bytes.len();
                    toast_ok = Some(format!("文件保存成功 ({})", format_bytes(written as u64)));
                    refresh_after_mutation = true;
                    if let Some(after_save) = st.pending_save_then.take() {
                        st.apply_dirty_guard_action(after_save, &mut nav_to, &mut read_path);
                    }
                }
                Err(e) => {
                    st.pending_save_then = None;
                    toast_err = Some(format!("写入文件失败: {e}"));
                }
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

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let show_tree = state
        .workbench_store
        .get_or_default::<FileManagerState>(shell_id)
        .show_tree;

    {
        let mut frame = FmFrameCtx {
            shell_id,
            palette,
            shell_encoding,
            is_online,
            os_known_win,
            os_known_unix,
            state,
            nav_to: &mut nav_to,
            read_path: &mut read_path,
            write_pair: &mut write_pair,
            uploads: &mut uploads,
            download_req: &mut download_req,
            open_zip: &mut open_zip,
            open_test_modal: &mut open_test_modal,
            cancel_list_pending: &mut cancel_list_pending,
            cancel_xfer_id: &mut cancel_xfer_id,
            open_transfers_drawer: &mut open_transfers_drawer,
            copy_toast: &mut copy_toast,
        };

        let total_avail_w = ui.available_width();
        let safe_w = if total_avail_w.is_finite() {
            total_avail_w.max(16.0)
        } else {
            800.0
        };
        let total_avail_h = ui.available_height();
        let safe_h = if total_avail_h.is_finite() {
            total_avail_h.max(144.0)
        } else {
            520.0
        };
        let status_h = FM_FOOTER_H;
        let body_h = (safe_h - status_h).max(120.0);

        ui.allocate_ui_with_layout(
            Vec2::new(safe_w, body_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                if show_tree {
                    let usable_w = (safe_w - 4.0).max(2.0);
                    let min_first = 150.0_f32.min(usable_w * 0.4);
                    let max_first = 320.0_f32.min((usable_w - 260.0).max(min_first));
                    let min_second = (usable_w - max_first).max(260.0_f32.min(usable_w * 0.6));
                    let default_ratio = (200.0 / usable_w).clamp(0.05, 0.95);
                    let spec = SplitPaneSpec::new(
                        egui::Id::new(("fm_tree_split", shell_id)),
                        default_ratio,
                        min_first,
                        min_second,
                    );
                    split_two_panes_resizable(
                        ui,
                        &palette,
                        spec,
                        &mut frame,
                        |ui, f, h| render_left_tree(ui, f, h),
                        |ui, f, h| render_right_pane(ui, f, h),
                    );
                } else {
                    render_right_pane(ui, &mut frame, body_h);
                }
            },
        );

        render_bottom_status_bar(ui, &mut frame, safe_w);
    }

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

    if let Some(tid) = cancel_xfer_id {
        let _ = backend.cancel_transfer(tid);
        state.toast_info("已请求取消当前文件传输");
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
        let win_resp = egui::Window::new("文件属性")
            .id(egui::Id::new(("fm_prop_modal", shell_id)))
            .order(egui::Order::Middle)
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
                        ui.label(
                            RichText::new("名称:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.label(
                            RichText::new(&entry.name)
                                .font(FontId::monospace(metrics::FONT_SM))
                                .color(palette.text_primary),
                        );
                        ui.end_row();
                        ui.label(
                            RichText::new("绝对路径:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.label(
                            RichText::new(&entry.path)
                                .font(FontId::monospace(metrics::FONT_SM))
                                .color(palette.text_primary),
                        );
                        ui.end_row();
                        ui.label(
                            RichText::new("类型:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.label(
                            RichText::new(if entry.is_dir { "目录" } else { "文件" })
                                .size(metrics::FONT_SM),
                        );
                        ui.end_row();
                        ui.label(
                            RichText::new("大小:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.label(
                            RichText::new(if entry.is_dir {
                                "-".to_string()
                            } else {
                                format!("{} ({} 字节)", format_bytes(entry.size), entry.size)
                            })
                            .size(metrics::FONT_SM),
                        );
                        ui.end_row();
                        ui.label(
                            RichText::new("文件权限:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [110.0, metrics::CONTROL_H],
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
                        ui.label(
                            RichText::new("文件修改时间:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [190.0, metrics::CONTROL_H],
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
                                .size(metrics::FONT_XS)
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
        if let Some(inner) = win_resp {
            ui.ctx().move_to_top(inner.response.layer_id);
        }
        if let Some((path, attr_type, attr)) = attr_request {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            st.op_started_at = Some(Instant::now());
            st.pending_prop_attr = Some(backend.set_file_attr(shell_id, path, attr_type, attr));
        }
        let esc_close = state
            .workbench_store
            .get::<FileManagerState>(shell_id)
            .is_some_and(|s| s.pending_prop_attr.is_none())
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        if !keep_open || esc_close {
            state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id)
                .properties_entry = None;
        }
    }

    // Modals: Create dir/file, Rename, Delete confirm (all Order::Middle + move_to_top)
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
        let win_resp = egui::Window::new(title)
            .id(egui::Id::new(("fm_create_modal", shell_id)))
            .order(egui::Order::Middle)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id);
                ui.label(
                    RichText::new(format!("当前目录: {}", st.current_path))
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
                let name_resp = ui.add(
                    egui::TextEdit::singleline(&mut st.create_name_input)
                        .desired_width(340.0)
                        .hint_text(match kind {
                            CreateModalKind::Mkdir => "目录名称或完整路径",
                            CreateModalKind::NewFile => "文件名称或完整路径",
                        }),
                );
                if kind == CreateModalKind::NewFile {
                    ui.label(
                        RichText::new("文件内容:")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.add(
                        egui::TextEdit::multiline(&mut st.create_file_content)
                            .font(egui::TextStyle::Monospace)
                            .desired_rows(6)
                            .desired_width(340.0),
                    );
                }
                ui.add_space(6.0);
                let submit_enter = kind == CreateModalKind::Mkdir
                    && (name_resp.has_focus() || name_resp.lost_focus())
                    && ui.input(|i| i.key_pressed(Key::Enter));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, &palette, "确定").clicked() || submit_enter {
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
        if let Some(inner) = win_resp {
            ui.ctx().move_to_top(inner.response.layer_id);
        }
        let esc_close = ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        if !open || modal_kind.is_none() || esc_close {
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
        let win_resp = egui::Window::new("重命名路径")
            .id(egui::Id::new(("fm_rename_modal", shell_id)))
            .order(egui::Order::Middle)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id);
                ui.label(
                    RichText::new(format!("原路径: {old_path}"))
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
                let name_resp = ui.add(
                    egui::TextEdit::singleline(&mut st.rename_new_name)
                        .desired_width(340.0)
                        .hint_text("输入新名称或新完整路径"),
                );
                ui.add_space(6.0);
                let submit_enter = (name_resp.has_focus() || name_resp.lost_focus())
                    && ui.input(|i| i.key_pressed(Key::Enter));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, &palette, "确定").clicked() || submit_enter {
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
        if let Some(inner) = win_resp {
            ui.ctx().move_to_top(inner.response.layer_id);
        }
        let esc_close = ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        if !keep_open || esc_close {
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
        let outcome = confirm_dialog_window(
            ui.ctx(),
            &palette,
            &ConfirmDialogSpec {
                id: egui::Id::new(("fm_del_modal", shell_id)),
                title: "确认删除",
                confirm_label: "确认删除",
                cancel_label: "取消",
                tone: ConfirmTone::Danger,
                busy: false,
                busy_label: None,
                error: None,
            },
            |ui| {
                ui.label(
                    RichText::new("确认删除以下远端路径（不可恢复）：")
                        .size(metrics::FONT_SM)
                        .color(palette.danger),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&target)
                        .font(FontId::monospace(metrics::FONT_SM))
                        .color(palette.text_primary),
                );
            },
        );
        match outcome {
            ConfirmDialogOutcome::Confirmed => {
                delete_path = Some(target);
                state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id)
                    .delete_confirm_path = None;
            }
            ConfirmDialogOutcome::Cancelled => {
                state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id)
                    .delete_confirm_path = None;
            }
            ConfirmDialogOutcome::Open => {}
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
                    "path": old_path,
                    "oldPath": old_path,
                    "newPath": new_path,
                    "src": old_path,
                    "dst": new_path,
                }),
            ),
        ));
    }
    if !uploads.is_empty() {
        let added = uploads.len();
        {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            st.upload_queue.extend(uploads);
        }
        if added > 1 {
            state.toast_info(format!(
                "已加入 {added} 个上传任务，可在底栏或传输队列查看进度"
            ));
        } else {
            state.toast_info("已提交上传任务，可在底栏或传输队列查看进度");
        }
    }
    let next_upload = {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        if st.pending_upload.is_none() && !st.upload_queue.is_empty() {
            Some(st.upload_queue.remove(0))
        } else {
            None
        }
    };
    if let Some(item) = next_upload {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_upload = Some(backend.upload_file(UploadInput {
            shell_id: shell_id.to_string(),
            remote_path: item.remote_path,
            local_path: item.local_path,
            data: item.data,
            local_name: item.local_name,
        }));
    }
    if let Some((remote_path, save_to)) = download_req {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_download = Some(backend.download_file(shell_id, remote_path, Some(save_to)));
        state.toast_info("已提交下载任务，可在底栏或传输队列查看进度");
    }
    if let Some((mode, path)) = open_zip {
        state.emit_event(UiEvent::OpenZipModal {
            shell_id: shell_id.to_string(),
            mode,
            path,
        });
    }
}

struct FmFrameCtx<'a> {
    shell_id: &'a str,
    palette: Palette,
    shell_encoding: TextEncoding,
    is_online: bool,
    os_known_win: bool,
    os_known_unix: bool,
    state: &'a mut DesktopAppState,
    nav_to: &'a mut Option<String>,
    read_path: &'a mut Option<String>,
    write_pair: &'a mut Option<(String, Vec<u8>)>,
    uploads: &'a mut Vec<QueuedUpload>,
    download_req: &'a mut Option<(String, PathBuf)>,
    open_zip: &'a mut Option<(ZipModalMode, String)>,
    open_test_modal: &'a mut bool,
    cancel_list_pending: &'a mut bool,
    cancel_xfer_id: &'a mut Option<String>,
    open_transfers_drawer: &'a mut bool,
    copy_toast: &'a mut Option<&'static str>,
}

fn tree_micro_button(
    ui: &mut Ui,
    palette: &Palette,
    tip: &str,
    paint_glyph: impl FnOnce(&egui::Painter, Rect, egui::Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_hover,
            );
        }
        let fg = if resp.hovered() {
            palette.text_primary
        } else {
            palette.text_muted
        };
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(12.0));
        paint_glyph(ui.painter(), icon_rect, fg);
    }
    resp.on_hover_text(tip)
}

fn paint_collapse_all_glyph(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let st = Stroke::new(metrics::STROKE_ICON, color);
    let cx = rect.center().x;
    let cy = rect.center().y;
    let w = rect.width() * 0.28;
    // Top inward chevron
    painter.line_segment(
        [
            egui::pos2(cx - w, rect.top() + 1.5),
            egui::pos2(cx, cy - 2.0),
        ],
        st,
    );
    painter.line_segment(
        [
            egui::pos2(cx + w, rect.top() + 1.5),
            egui::pos2(cx, cy - 2.0),
        ],
        st,
    );
    // Center hairline
    painter.line_segment(
        [
            egui::pos2(rect.left() + 1.5, cy),
            egui::pos2(rect.right() - 1.5, cy),
        ],
        st,
    );
    // Bottom inward chevron
    painter.line_segment(
        [
            egui::pos2(cx - w, rect.bottom() - 1.5),
            egui::pos2(cx, cy + 2.0),
        ],
        st,
    );
    painter.line_segment(
        [
            egui::pos2(cx + w, rect.bottom() - 1.5),
            egui::pos2(cx, cy + 2.0),
        ],
        st,
    );
}

fn fm_popup_menu_item(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    enabled: bool,
    danger: bool,
) -> bool {
    let w = ui.available_width().max(140.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, metrics::CONTROL_H), sense);
    if ui.is_rect_visible(rect) {
        if enabled && resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                if danger {
                    palette.danger_soft
                } else {
                    palette.bg_hover
                },
            );
        }
        let fg = if !enabled {
            palette.text_disabled
        } else if danger {
            palette.danger
        } else {
            palette.text_primary
        };
        let font = FontId::proportional(metrics::FONT_SM);
        let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font, fg));
        let pos = egui::pos2(rect.left() + 8.0, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(pos, galley, fg);
    }
    enabled && resp.clicked()
}

fn render_tree_node_list(
    ui: &mut Ui,
    palette: &Palette,
    shell_id: &str,
    st: &mut FileManagerState,
    nodes: Vec<DiskTreeNode>,
    nav_to: &mut Option<String>,
) {
    let cur_key = normalize_dir_key(&st.current_path);
    for (idx, node) in nodes.into_iter().enumerate() {
        let node_key = normalize_dir_key(&node.full_path);
        let selected = node_key == cur_key;
        let is_expanded = st.expanded_tree.contains(&node_key);
        let row_w = ui.available_width().max(60.0);
        let (row_rect, _) =
            ui.allocate_exact_size(Vec2::new(row_w, metrics::CONTROL_H), egui::Sense::hover());

        let indent = 6.0 + node.depth as f32 * 12.0;
        let chev_x = row_rect.left() + indent;
        let chev_rect = Rect::from_min_size(
            egui::pos2(chev_x, row_rect.top()),
            Vec2::new(16.0, metrics::CONTROL_H),
        );
        let click_left = if node.has_children {
            chev_rect.right()
        } else {
            row_rect.left()
        };
        let click_rect = Rect::from_min_max(egui::pos2(click_left, row_rect.top()), row_rect.max);

        let base_id = egui::Id::new(("fm_tree_node", shell_id, &node_key, idx));
        let chev_resp = if node.has_children {
            Some(ui.interact(chev_rect, base_id.with("chev"), egui::Sense::click()))
        } else {
            None
        };
        let row_resp = ui
            .interact(click_rect, base_id.with("row"), egui::Sense::click())
            .on_hover_text(&node.full_path);

        let hovered = row_resp.hovered() || chev_resp.as_ref().is_some_and(|r| r.hovered());
        if ui.is_rect_visible(row_rect) {
            let p = ui.painter();
            if selected {
                p.rect_filled(
                    row_rect,
                    CornerRadius::same(metrics::RADIUS_CTRL),
                    palette.bg_selected,
                );
                let accent_bar = Rect::from_min_max(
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

            if node.has_children {
                let chev_kind = if is_expanded {
                    IconKind::ChevronDown
                } else {
                    IconKind::ChevronRight
                };
                let chev_col = if chev_resp.as_ref().is_some_and(|r| r.hovered()) {
                    palette.text_primary
                } else {
                    palette.text_muted
                };
                let icon_box = Rect::from_center_size(chev_rect.center(), Vec2::splat(11.0));
                paint_icon_in_rect(p, icon_box, chev_kind, chev_col);
            }

            let folder_left = row_rect.left() + indent + 17.0;
            let folder_rect = Rect::from_center_size(
                egui::pos2(folder_left + 6.5, row_rect.center().y),
                Vec2::splat(13.0),
            );
            paint_icon_in_rect(p, folder_rect, IconKind::Folder, palette.folder_accent);

            let text_left = folder_left + 17.0;
            let text_right = (row_rect.right() - 6.0).max(text_left + 8.0);
            let text_clip = Rect::from_min_max(
                egui::pos2(text_left, row_rect.top()),
                egui::pos2(text_right, row_rect.bottom()),
            );
            let label_col = if selected && !palette.mode.is_dark() {
                palette.accent_text
            } else {
                palette.text_primary
            };
            let font = FontId::monospace(metrics::FONT_SM);
            let galley = ui.fonts(|f| f.layout_no_wrap(node.label.clone(), font, label_col));
            let text_pos = egui::pos2(text_left, row_rect.center().y - galley.size().y * 0.5);
            p.with_clip_rect(text_clip.intersect(ui.clip_rect()))
                .galley(text_pos, galley, label_col);
        }

        if chev_resp.is_some_and(|r| r.clicked()) {
            if is_expanded {
                st.expanded_tree.remove(&node_key);
            } else {
                st.expanded_tree.insert(node_key);
            }
        } else if row_resp.clicked() {
            if let Some(target) = st.request_navigate(node.full_path) {
                st.expanded_tree.insert(node_key);
                *nav_to = Some(target);
            }
        }
    }
}

fn render_left_tree(ui: &mut Ui, frame: &mut FmFrameCtx<'_>, _total_h: f32) {
    let FmFrameCtx {
        shell_id,
        palette,
        os_known_win,
        os_known_unix,
        state,
        nav_to,
        ..
    } = frame;
    let shell_id = *shell_id;
    let palette = *palette;
    let os_known_win = *os_known_win;
    let os_known_unix = *os_known_unix;
    let nav_to: &mut Option<String> = nav_to;

    ui.painter()
        .rect_filled(ui.max_rect(), CornerRadius::ZERO, palette.bg_surface);
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    // Tree header strip (aligned with Right Top Bar 1 height = TOOLBAR_H)
    toolbar_strip(ui, &palette, metrics::TOOLBAR_H, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("目录")
                    .font(semibold_font_for(ui, metrics::FONT_SM))
                    .color(palette.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                if tree_micro_button(ui, &palette, "全部折叠", paint_collapse_all_glyph).clicked()
                {
                    let st = state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id);
                    st.expanded_tree.clear();
                }
                if tree_micro_button(ui, &palette, "刷新当前目录", |p, r, fg| {
                    paint_icon_in_rect(p, r, IconKind::Refresh, fg);
                })
                .clicked()
                {
                    let cur = state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id)
                        .current_path
                        .clone();
                    *nav_to = Some(cur);
                }
            });
        });
    });

    let scroll_h = (ui.available_height() - 8.0).max(24.0);
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(4, 4))
        .show(ui, |ui| {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            let detected_win = os_known_win
                || is_windows_path(&st.current_path)
                || st.entries.iter().any(|e| is_windows_path(&e.path))
                || st.visited_dirs.iter().any(|p| is_windows_path(p));

            egui::ScrollArea::vertical()
                .id_salt(("fm_tree_scroll", shell_id))
                .max_height(scroll_h)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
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
                        render_tree_node_list(ui, &palette, shell_id, st, nodes, nav_to);
                    } else if os_known_unix {
                        let nodes = build_disk_tree(
                            UNIX_QUICK_DIRS,
                            &st.visited_dirs,
                            &st.current_path,
                            &st.entries,
                            &st.expanded_tree,
                        );
                        render_tree_node_list(ui, &palette, shell_id, st, nodes, nav_to);
                    } else {
                        // OS not yet probed: group Unix and Windows roots cleanly.
                        ui.horizontal(|ui| {
                            if tree_chevron_button(ui, &palette, st.tree_unix_expanded).clicked() {
                                st.tree_unix_expanded = !st.tree_unix_expanded;
                            }
                            if ui
                                .selectable_label(
                                    false,
                                    RichText::new("Linux / Unix 路径")
                                        .font(semibold_font_for(ui, metrics::FONT_XS))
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
                            render_tree_node_list(ui, &palette, shell_id, st, nodes, nav_to);
                        }

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if tree_chevron_button(ui, &palette, st.tree_win_expanded).clicked() {
                                st.tree_win_expanded = !st.tree_win_expanded;
                            }
                            if ui
                                .selectable_label(
                                    false,
                                    RichText::new("Windows 驱动器")
                                        .font(semibold_font_for(ui, metrics::FONT_XS))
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
                            render_tree_node_list(ui, &palette, shell_id, st, nodes, nav_to);
                        }
                    }
                });
        });
}

fn render_right_pane(ui: &mut Ui, frame: &mut FmFrameCtx<'_>, _total_h: f32) {
    let palette = frame.palette;
    ui.painter()
        .rect_filled(ui.max_rect(), CornerRadius::ZERO, palette.bg_surface);
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    let is_editing = frame
        .state
        .workbench_store
        .get::<FileManagerState>(frame.shell_id)
        .is_some_and(|s| s.preview_path.is_some());

    if is_editing {
        render_inline_editor(ui, frame);
    } else {
        render_nav_breadcrumb_bar(ui, frame);
        render_action_sub_bar(ui, frame);
        render_file_table_area(ui, frame);
    }
}

fn render_nav_breadcrumb_bar(ui: &mut Ui, frame: &mut FmFrameCtx<'_>) {
    let FmFrameCtx {
        shell_id,
        palette,
        state,
        nav_to,
        cancel_list_pending,
        ..
    } = frame;
    let shell_id = *shell_id;
    let palette = *palette;
    let nav_to: &mut Option<String> = nav_to;
    let cancel_list_pending: &mut bool = cancel_list_pending;

    toolbar_strip(ui, &palette, metrics::TOOLBAR_H, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        let loading = st.pending_list.is_some();
        let modal_open = st.create_modal.is_some()
            || st.rename_target.is_some()
            || st.delete_confirm_path.is_some()
            || st.properties_entry.is_some();

        if !modal_open {
            let (ctrl_l, ctrl_f) = ui.input(|i| {
                let cmd = i.modifiers.ctrl || i.modifiers.command;
                (cmd && i.key_pressed(Key::L), cmd && i.key_pressed(Key::F))
            });
            if ctrl_l {
                st.editing_path_bar = true;
                st.path_input = st.current_path.clone();
                st.focus_path_bar = true;
            }
            if ctrl_f {
                st.focus_filter_bar = true;
            }
        }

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
                    fm_back_icon_button(ui, &palette, 14.0, "后退")
                })
                .inner
                .clicked()
            {
                if let Some(prev) = st.nav_history.pop() {
                    st.path_input = prev.clone();
                    st.editing_path_bar = false;
                    *nav_to = Some(prev);
                }
            }
            if icon_button(ui, &palette, IconKind::ArrowUp, 14.0, "返回上级目录").clicked() {
                let parent = parent_remote_path(&st.current_path);
                if parent != st.current_path {
                    if let Some(target) = st.request_navigate(parent) {
                        *nav_to = Some(target);
                    }
                }
            }
            if icon_button(ui, &palette, IconKind::Refresh, 13.0, "刷新当前目录").clicked() {
                *nav_to = Some(st.current_path.clone());
            }

            vline(ui, &palette);

            let right_reserve = if loading { 228.0 } else { 154.0 };
            let crumb_w = (ui.available_width() - right_reserve).max(120.0);
            let path_id = egui::Id::new(("fm_path_input", shell_id));

            if st.editing_path_bar {
                let edit = ui.add_sized(
                    [crumb_w, metrics::CONTROL_H],
                    egui::TextEdit::singleline(&mut st.path_input)
                        .id(path_id)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("输入远程路径，Enter 跳转，Esc 取消"),
                );
                if st.focus_path_bar {
                    edit.request_focus();
                    set_text_edit_cursor_end(ui.ctx(), path_id, &st.path_input);
                    st.focus_path_bar = false;
                }
                let esc_pressed = ui.input(|i| i.key_pressed(Key::Escape));
                let enter_pressed = (edit.lost_focus() || edit.has_focus())
                    && ui.input(|i| i.key_pressed(Key::Enter));
                if esc_pressed {
                    st.path_input = st.current_path.clone();
                    st.editing_path_bar = false;
                } else if enter_pressed {
                    let target = st.path_input.trim().to_string();
                    st.editing_path_bar = false;
                    if let Some(next) = st.request_navigate(target) {
                        *nav_to = Some(next);
                    }
                } else if edit.lost_focus() {
                    st.path_input = st.current_path.clone();
                    st.editing_path_bar = false;
                }
            } else {
                // Interactive clickable breadcrumb container
                let (box_rect, _) = ui.allocate_exact_size(
                    Vec2::new(crumb_w, metrics::CONTROL_H),
                    egui::Sense::hover(),
                );
                if ui.is_rect_visible(box_rect) {
                    ui.painter().rect_filled(
                        box_rect,
                        CornerRadius::same(metrics::RADIUS_CTRL),
                        palette.bg_surface,
                    );
                    ui.painter().rect_stroke(
                        box_rect,
                        CornerRadius::same(metrics::RADIUS_CTRL),
                        Stroke::new(metrics::STROKE_UI, palette.border),
                        egui::StrokeKind::Inside,
                    );
                }

                let segs = breadcrumb_segments(&st.current_path);
                let visible_segs: Vec<(String, Option<String>)> = if segs.len() > 6 {
                    let mut out = Vec::with_capacity(6);
                    out.push((segs[0].0.clone(), Some(segs[0].1.clone())));
                    out.push(("…".to_string(), None));
                    for (lbl, full) in &segs[segs.len() - 4..] {
                        out.push((lbl.clone(), Some(full.clone())));
                    }
                    out
                } else {
                    segs.into_iter().map(|(l, f)| (l, Some(f))).collect()
                };

                let mut seg_nav: Option<String> = None;
                let mut enter_edit = false;
                let max_seg_right = (box_rect.right() - 26.0).max(box_rect.left() + 48.0);
                let mut cursor_x = box_rect.left() + 5.0;

                for (idx, (lbl, target_opt)) in visible_segs.iter().enumerate() {
                    if idx > 0 {
                        let sep_font = FontId::proportional(metrics::FONT_SM);
                        let sep_galley = ui.fonts(|f| {
                            f.layout_no_wrap("›".to_string(), sep_font, palette.text_muted)
                        });
                        let sep_w = sep_galley.size().x + 4.0;
                        if cursor_x + sep_w >= max_seg_right {
                            break;
                        }
                        let sep_pos = egui::pos2(
                            cursor_x + 2.0,
                            box_rect.center().y - sep_galley.size().y * 0.5,
                        );
                        ui.painter()
                            .with_clip_rect(box_rect.intersect(ui.clip_rect()))
                            .galley(sep_pos, sep_galley, palette.text_muted);
                        cursor_x += sep_w;
                    }

                    let is_last = idx + 1 == visible_segs.len();
                    let font = if is_last {
                        semibold_font_for(ui, metrics::FONT_SM)
                    } else {
                        FontId::proportional(metrics::FONT_SM)
                    };
                    let fg_base = if is_last {
                        palette.text_primary
                    } else {
                        palette.text_muted
                    };
                    let measure =
                        ui.fonts(|f| f.layout_no_wrap(lbl.clone(), font.clone(), fg_base));
                    let avail = (max_seg_right - cursor_x).max(0.0);
                    if avail < 14.0 {
                        break;
                    }
                    let pill_w = (measure.size().x + 10.0).min(avail);
                    let pill_rect = Rect::from_min_size(
                        egui::pos2(cursor_x, box_rect.top() + 2.0),
                        Vec2::new(pill_w, (metrics::CONTROL_H - 4.0).max(16.0)),
                    );
                    let sense = if target_opt.is_some() {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    };
                    let seg_resp = ui.interact(
                        pill_rect,
                        egui::Id::new(("fm_crumb_seg", shell_id, idx)),
                        sense,
                    );
                    if ui.is_rect_visible(pill_rect) {
                        let hovered = target_opt.is_some() && seg_resp.hovered();
                        if hovered {
                            ui.painter().rect_filled(
                                pill_rect,
                                CornerRadius::same(metrics::RADIUS_INSET),
                                palette.bg_hover,
                            );
                        }
                        let fg = if is_last || hovered {
                            palette.text_primary
                        } else {
                            palette.text_muted
                        };
                        let galley = ui.fonts(|f| f.layout_no_wrap(lbl.clone(), font, fg));
                        let tpos = egui::pos2(
                            pill_rect.left() + 5.0,
                            pill_rect.center().y - galley.size().y * 0.5,
                        );
                        let clip = pill_rect.shrink2(Vec2::new(2.0, 0.0));
                        ui.painter()
                            .with_clip_rect(clip.intersect(ui.clip_rect()))
                            .galley(tpos, galley, fg);
                    }
                    if let Some(target) = target_opt {
                        let seg_resp = seg_resp.on_hover_text(target);
                        if seg_resp.double_clicked() {
                            enter_edit = true;
                        } else if seg_resp.clicked() && target != &st.current_path {
                            seg_nav = Some(target.clone());
                        }
                    }
                    cursor_x += pill_w + 1.0;
                }

                // Empty space to the right of segments switches breadcrumb into text path input
                let empty_rect = Rect::from_min_max(
                    egui::pos2(cursor_x.min(box_rect.right() - 22.0), box_rect.top() + 1.0),
                    egui::pos2(box_rect.right() - 1.0, box_rect.bottom() - 1.0),
                );
                let empty_resp = ui
                    .interact(
                        empty_rect,
                        egui::Id::new(("fm_crumb_empty", shell_id)),
                        egui::Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::Text)
                    .on_hover_text("点击输入路径 (Ctrl+L)");
                if empty_resp.clicked() || enter_edit {
                    st.editing_path_bar = true;
                    st.path_input = st.current_path.clone();
                    st.focus_path_bar = true;
                } else if let Some(target) = seg_nav {
                    if let Some(next) = st.request_navigate(target) {
                        *nav_to = Some(next);
                    }
                }
            }

            // Right side: filename filter (Ctrl+F) + loading indicator
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                let filter_id = egui::Id::new(("fm_filter_input", shell_id));
                let filter_edit = ui.add_sized(
                    [136.0, metrics::CONTROL_H],
                    egui::TextEdit::singleline(&mut st.filter_text)
                        .id(filter_id)
                        .hint_text("过滤文件名 (Ctrl+F)"),
                );
                if st.focus_filter_bar {
                    filter_edit.request_focus();
                    st.focus_filter_bar = false;
                }
                if !st.filter_text.is_empty()
                    && ghost_button(ui, &palette, "×", false)
                        .on_hover_text("清除过滤")
                        .clicked()
                {
                    st.filter_text.clear();
                }
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        *cancel_list_pending = true;
                    }
                    ui.spinner();
                }
            });
        });
    });
}

fn render_action_sub_bar(ui: &mut Ui, frame: &mut FmFrameCtx<'_>) {
    let palette = frame.palette;
    let shell_id = frame.shell_id;

    let (current_path, sel_path, sel_entry, active_xfer_count) = {
        let st = frame
            .state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        let sel_entry = st
            .selected_path
            .as_ref()
            .and_then(|p| st.entries.iter().find(|e| e.path == *p).cloned());
        let active_xfer_count = frame
            .state
            .transfers
            .iter()
            .filter(|t| {
                t.shell_id == shell_id
                    && (t.status.eq_ignore_ascii_case("running")
                        || t.status.eq_ignore_ascii_case("queued"))
            })
            .count();
        (
            st.current_path.clone(),
            st.selected_path.clone(),
            sel_entry,
            active_xfer_count,
        )
    };
    let has_sel = sel_path.is_some();
    let has_file = sel_entry.as_ref().is_some_and(|e| !e.is_dir);
    let has_entry = sel_entry.is_some();

    toolbar_strip(ui, &palette, metrics::SUB_BAR_H, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        ui.horizontal(|ui| {
            // 1. 上传
            if icon_text_button(ui, &palette, IconKind::Upload, "上传", false).clicked() {
                if let Some(local) = rfd::FileDialog::new().pick_file() {
                    let fname = local
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("upload.bin")
                        .to_string();
                    let remote = join_remote_path(&current_path, &fname);
                    frame.uploads.push(QueuedUpload {
                        remote_path: remote,
                        local_path: Some(local),
                        data: None,
                        local_name: Some(fname),
                    });
                }
            }

            // 2. 下载
            if ui
                .add_enabled_ui(has_file, |ui| {
                    icon_text_button(ui, &palette, IconKind::Download, "下载", false)
                })
                .inner
                .clicked()
            {
                if let Some(sel) = sel_path.clone() {
                    let fname = sel.rsplit(['/', '\\']).next().unwrap_or("download.bin");
                    if let Some(local) = rfd::FileDialog::new().set_file_name(fname).save_file() {
                        *frame.download_req = Some((sel, local));
                    }
                }
            }

            // 3. 新建 ▼ (文件 / 目录)
            let new_popup_id = ui.make_persistent_id(("fm_new_menu_popup", shell_id));
            let new_open = ui.memory(|m| m.is_popup_open(new_popup_id));
            let new_btn = icon_text_button(ui, &palette, IconKind::Plus, "新建 ▼", new_open);
            if new_btn.clicked() {
                ui.memory_mut(|m| m.toggle_popup(new_popup_id));
            }
            egui::popup_above_or_below_widget(
                ui,
                new_popup_id,
                &new_btn,
                egui::AboveOrBelow::Below,
                egui::PopupCloseBehavior::CloseOnClickOutside,
                |ui| {
                    ui.set_min_width(148.0);
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                    if fm_popup_menu_item(ui, &palette, "新建文件", true, false) {
                        let st = frame
                            .state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id);
                        st.create_modal = Some(CreateModalKind::NewFile);
                        st.create_name_input.clear();
                        st.create_file_content.clear();
                        ui.memory_mut(|m| m.close_popup());
                    }
                    if fm_popup_menu_item(ui, &palette, "新建目录", true, false) {
                        let st = frame
                            .state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id);
                        st.create_modal = Some(CreateModalKind::Mkdir);
                        st.create_name_input.clear();
                        ui.memory_mut(|m| m.close_popup());
                    }
                },
            );

            vline(ui, &palette);

            // 4. 编辑
            if ui
                .add_enabled_ui(has_file, |ui| {
                    icon_text_button(ui, &palette, IconKind::Edit, "编辑", false)
                })
                .inner
                .clicked()
            {
                if let Some(sel) = sel_path.clone() {
                    *frame.read_path = Some(sel);
                }
            }

            // 5. 删除
            if ui
                .add_enabled_ui(has_sel, |ui| {
                    icon_text_button(ui, &palette, IconKind::Trash, "删除", false)
                })
                .inner
                .clicked()
            {
                if let Some(sel) = sel_path.clone() {
                    let st = frame
                        .state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id);
                    st.delete_confirm_path = Some(sel);
                }
            }

            // 6. 属性
            if ui
                .add_enabled_ui(has_entry, |ui| {
                    icon_text_button(ui, &palette, IconKind::Info, "属性", false)
                })
                .inner
                .clicked()
            {
                if let Some(entry) = sel_entry.clone() {
                    let st = frame
                        .state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id);
                    open_properties_dialog(st, &entry);
                }
            }

            vline(ui, &palette);

            // 7. 更多 ▼ (重命名 / 复制路径 / 压缩 / 查看压缩包 / 传输队列)
            let more_popup_id = ui.make_persistent_id(("fm_more_menu_popup", shell_id));
            let more_open = ui.memory(|m| m.is_popup_open(more_popup_id));
            let more_btn = icon_text_button(ui, &palette, IconKind::Menu, "更多 ▼", more_open);
            if more_btn.clicked() {
                ui.memory_mut(|m| m.toggle_popup(more_popup_id));
            }
            egui::popup_above_or_below_widget(
                ui,
                more_popup_id,
                &more_btn,
                egui::AboveOrBelow::Below,
                egui::PopupCloseBehavior::CloseOnClickOutside,
                |ui| {
                    ui.set_min_width(164.0);
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                    if fm_popup_menu_item(ui, &palette, "重命名 (F2)", has_sel, false) {
                        if let Some(sel) = sel_path.clone() {
                            let st = frame
                                .state
                                .workbench_store
                                .get_or_default::<FileManagerState>(shell_id);
                            st.rename_new_name =
                                sel.rsplit(['/', '\\']).next().unwrap_or("").to_string();
                            st.rename_target = Some(sel);
                        }
                        ui.memory_mut(|m| m.close_popup());
                    }
                    if fm_popup_menu_item(ui, &palette, "复制路径", has_sel, false) {
                        if let Some(sel) = sel_path.clone() {
                            copy_to_clipboard(ui.ctx(), &sel);
                            *frame.copy_toast = Some("路径已复制到剪贴板");
                        }
                        ui.memory_mut(|m| m.close_popup());
                    }
                    hline(ui, &palette);
                    let is_zip = sel_entry
                        .as_ref()
                        .is_some_and(|e| e.name.to_ascii_lowercase().ends_with(".zip"));
                    if fm_popup_menu_item(ui, &palette, "压缩", true, false) {
                        let target = sel_path.clone().unwrap_or_else(|| current_path.clone());
                        *frame.open_zip = Some((ZipModalMode::Compress, target));
                        ui.memory_mut(|m| m.close_popup());
                    }
                    if fm_popup_menu_item(ui, &palette, "查看压缩包", true, false) {
                        let target = sel_path
                            .clone()
                            .unwrap_or_else(|| "/tmp/archive.zip".to_string());
                        *frame.open_zip = Some((ZipModalMode::Inspect, target));
                        ui.memory_mut(|m| m.close_popup());
                    }
                    if is_zip && fm_popup_menu_item(ui, &palette, "解压 Zip", true, false) {
                        if let Some(sel) = sel_path.clone() {
                            *frame.open_zip = Some((ZipModalMode::Extract, sel));
                        }
                        ui.memory_mut(|m| m.close_popup());
                    }
                    hline(ui, &palette);
                    let xfer_lbl = if active_xfer_count > 0 {
                        format!("传输队列 ({active_xfer_count})")
                    } else {
                        "传输队列".to_string()
                    };
                    if fm_popup_menu_item(ui, &palette, &xfer_lbl, true, false) {
                        *frame.open_transfers_drawer = true;
                        ui.memory_mut(|m| m.close_popup());
                    }
                },
            );
        });
    });
}

fn render_file_table_area(ui: &mut Ui, frame: &mut FmFrameCtx<'_>) {
    let FmFrameCtx {
        shell_id,
        palette,
        is_online,
        state,
        nav_to,
        read_path,
        uploads,
        download_req,
        open_zip,
        open_test_modal,
        cancel_list_pending,
        open_transfers_drawer,
        copy_toast,
        ..
    } = frame;
    let shell_id = *shell_id;
    let palette = *palette;
    let is_online = *is_online;
    let nav_to: &mut Option<String> = nav_to;
    let read_path: &mut Option<String> = read_path;
    let uploads: &mut Vec<QueuedUpload> = uploads;
    let download_req: &mut Option<(String, PathBuf)> = download_req;
    let open_zip: &mut Option<(ZipModalMode, String)> = open_zip;
    let open_test_modal: &mut bool = open_test_modal;
    let cancel_list_pending: &mut bool = cancel_list_pending;
    let open_transfers_drawer: &mut bool = open_transfers_drawer;
    let copy_toast: &mut Option<&'static str> = copy_toast;

    let st = state
        .workbench_store
        .get_or_default::<FileManagerState>(shell_id);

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
            FileSortCol::Modified => entry_modified_sort_key(a).cmp(&entry_modified_sort_key(b)),
        };
        if sort_asc {
            ord
        } else {
            ord.reverse()
        }
    });

    let modal_open = st.create_modal.is_some()
        || st.rename_target.is_some()
        || st.delete_confirm_path.is_some()
        || st.properties_entry.is_some();
    let popup_open = ui.ctx().memory(|m| m.any_popup_open());

    // Keyboard navigation when table has focus (no text input / modal / popup active)
    if !ui.ctx().wants_keyboard_input() && !modal_open && !popup_open {
        let (k_down, k_up, k_enter, k_back, k_f2, k_del) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Backspace),
                i.key_pressed(Key::F2),
                i.key_pressed(Key::Delete),
            )
        });
        let cur_idx = st
            .selected_path
            .as_deref()
            .and_then(|sel| filtered.iter().position(|e| e.path == sel));

        if k_down && !filtered.is_empty() {
            let next = cur_idx
                .map(|idx| (idx + 1).min(filtered.len() - 1))
                .unwrap_or(0);
            st.selected_path = Some(filtered[next].path.clone());
        } else if k_up && !filtered.is_empty() {
            let prev = cur_idx
                .map(|idx| idx.saturating_sub(1))
                .unwrap_or(filtered.len() - 1);
            st.selected_path = Some(filtered[prev].path.clone());
        } else if k_enter {
            if let Some(entry) = cur_idx.and_then(|idx| filtered.get(idx)) {
                if entry.is_dir {
                    if let Some(target) = st.request_navigate(entry.path.clone()) {
                        *nav_to = Some(target);
                    }
                } else {
                    *read_path = Some(entry.path.clone());
                }
            }
        } else if k_back {
            let parent = parent_remote_path(&st.current_path);
            if parent != st.current_path {
                if let Some(target) = st.request_navigate(parent) {
                    *nav_to = Some(target);
                }
            }
        } else if k_f2 {
            if let Some(entry) = cur_idx.and_then(|idx| filtered.get(idx)) {
                st.rename_new_name = entry.name.clone();
                st.rename_target = Some(entry.path.clone());
            }
        } else if k_del {
            if let Some(entry) = cur_idx.and_then(|idx| filtered.get(idx)) {
                st.delete_confirm_path = Some(entry.path.clone());
            }
        }
    }

    // Native OS drag-and-drop upload
    let (has_hovered_files, dropped_files) = ui
        .ctx()
        .input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
    if !modal_open && !dropped_files.is_empty() {
        for df in dropped_files {
            if let Some(local_path) = df.path {
                let fname = local_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("upload.bin")
                    .to_string();
                let remote = join_remote_path(&st.current_path, &fname);
                uploads.push(QueuedUpload {
                    remote_path: remote,
                    local_path: Some(local_path),
                    data: None,
                    local_name: Some(fname),
                });
            } else if let Some(bytes) = df.bytes {
                let fname = if df.name.trim().is_empty() {
                    "upload.bin".to_string()
                } else {
                    df.name.trim().to_string()
                };
                let remote = join_remote_path(&st.current_path, &fname);
                uploads.push(QueuedUpload {
                    remote_path: remote,
                    local_path: None,
                    data: Some(bytes.to_vec()),
                    local_name: Some(fname),
                });
            }
        }
    }

    let table_avail_h = ui.available_height().max(120.0);
    let table_outer_rect = Rect::from_min_size(
        ui.cursor().min,
        Vec2::new(ui.available_width().max(60.0), table_avail_h),
    );
    let content_h = metrics::TABLE_HEADER_H + filtered.len() as f32 * metrics::TABLE_ROW_H;
    let table_h = if filtered.is_empty() {
        metrics::TABLE_HEADER_H
    } else {
        content_h.min(table_avail_h)
    };
    let table_hover_id = format!("fm_table_{shell_id}");
    let mut next_hovered: Option<usize> = None;

    workbench_table_frame(&palette).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        TableBuilder::new(ui)
            .id_salt(("fm_table", shell_id))
            .striped(false)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .min_scrolled_height(table_h)
            .max_scroll_height(table_h)
            .column(Column::remainder().at_least(200.0))
            .column(Column::initial(96.0).at_least(72.0))
            .column(Column::initial(148.0).at_least(120.0))
            .column(Column::initial(84.0).at_least(64.0))
            .header(metrics::TABLE_HEADER_H, |mut header| {
                header.col(|ui| {
                    if wb_sortable_header_cell(
                        ui,
                        &palette,
                        "名称",
                        FileSortCol::Name,
                        sort_col,
                        sort_asc,
                    ) {
                        if st.sort_col == FileSortCol::Name {
                            st.sort_asc = !st.sort_asc;
                        } else {
                            st.sort_col = FileSortCol::Name;
                            st.sort_asc = true;
                        }
                    }
                });
                header.col(|ui| {
                    if wb_sortable_header_cell(
                        ui,
                        &palette,
                        "大小",
                        FileSortCol::Size,
                        sort_col,
                        sort_asc,
                    ) {
                        if st.sort_col == FileSortCol::Size {
                            st.sort_asc = !st.sort_asc;
                        } else {
                            st.sort_col = FileSortCol::Size;
                            st.sort_asc = false;
                        }
                    }
                });
                header.col(|ui| {
                    if wb_sortable_header_cell(
                        ui,
                        &palette,
                        "修改时间",
                        FileSortCol::Modified,
                        sort_col,
                        sort_asc,
                    ) {
                        if st.sort_col == FileSortCol::Modified {
                            st.sort_asc = !st.sort_asc;
                        } else {
                            st.sort_col = FileSortCol::Modified;
                            st.sort_asc = false;
                        }
                    }
                });
                header.col(|ui| {
                    wb_header_cell(ui, &palette, "权限", false, 0.0);
                });
            })
            .body(|body| {
                body.rows(metrics::TABLE_ROW_H, filtered.len(), |mut row| {
                    let row_idx = row.index();
                    let entry = &filtered[row_idx];
                    let is_selected = st.selected_path.as_deref() == Some(entry.path.as_str());

                    let mut attach_row_interact = |resp: egui::Response| {
                        if resp.hovered() {
                            next_hovered = Some(row_idx);
                        }
                        let resp = resp.on_hover_text(&entry.path);
                        if resp.clicked() {
                            st.selected_path = Some(entry.path.clone());
                        }
                        if resp.double_clicked() {
                            if entry.is_dir {
                                if let Some(target) = st.request_navigate(entry.path.clone()) {
                                    *nav_to = Some(target);
                                }
                            } else {
                                *read_path = Some(entry.path.clone());
                            }
                        }
                        // 100% synced flat row context menu (all 10 actions)
                        resp.context_menu(|ui| {
                            if entry.is_dir {
                                if ui.button("打开目录").clicked() {
                                    if let Some(target) = st.request_navigate(entry.path.clone()) {
                                        *nav_to = Some(target);
                                    }
                                    ui.close_menu();
                                }
                            } else {
                                if ui.button("编辑").clicked() {
                                    *read_path = Some(entry.path.clone());
                                    ui.close_menu();
                                }
                                if ui.button("下载").clicked() {
                                    if let Some(save_to) = rfd::FileDialog::new()
                                        .set_file_name(&entry.name)
                                        .save_file()
                                    {
                                        *download_req = Some((entry.path.clone(), save_to));
                                    }
                                    ui.close_menu();
                                }
                            }
                            ui.separator();
                            if ui.button("上传").clicked() {
                                if let Some(local) = rfd::FileDialog::new().pick_file() {
                                    let fname = local
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("upload.bin")
                                        .to_string();
                                    let remote = join_remote_path(&st.current_path, &fname);
                                    uploads.push(QueuedUpload {
                                        remote_path: remote,
                                        local_path: Some(local),
                                        data: None,
                                        local_name: Some(fname),
                                    });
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
                            ui.separator();
                            if ui.button("重命名").clicked() {
                                st.rename_new_name = entry.name.clone();
                                st.rename_target = Some(entry.path.clone());
                                ui.close_menu();
                            }
                            if ui.button("复制路径").clicked() {
                                copy_to_clipboard(ui.ctx(), &entry.path);
                                *copy_toast = Some("已复制绝对路径");
                                ui.close_menu();
                            }
                            if ui.button("属性").clicked() {
                                open_properties_dialog(st, entry);
                                ui.close_menu();
                            }
                            ui.separator();
                            if entry.name.to_ascii_lowercase().ends_with(".zip") {
                                if ui.button("查看压缩包").clicked() {
                                    *open_zip = Some((ZipModalMode::Inspect, entry.path.clone()));
                                    ui.close_menu();
                                }
                                if ui.button("解压 Zip").clicked() {
                                    *open_zip = Some((ZipModalMode::Extract, entry.path.clone()));
                                    ui.close_menu();
                                }
                            } else {
                                if ui.button("压缩").clicked() {
                                    *open_zip = Some((ZipModalMode::Compress, entry.path.clone()));
                                    ui.close_menu();
                                }
                                if ui.button("查看压缩包").clicked() {
                                    *open_zip = Some((ZipModalMode::Inspect, entry.path.clone()));
                                    ui.close_menu();
                                }
                            }
                            if ui.button("传输队列").clicked() {
                                *open_transfers_drawer = true;
                                ui.close_menu();
                            }
                            if ui.button("刷新").clicked() {
                                *nav_to = Some(st.current_path.clone());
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
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            &palette,
                            egui::Id::new(("fm_col_name", shell_id, row_idx)),
                            &table_hover_id,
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
                            palette.accent_text
                        } else {
                            palette.text_primary
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(&entry.name)
                                    .size(metrics::FONT_SM)
                                    .color(name_col),
                            )
                            .truncate()
                            .selectable(false),
                        );
                        attach_row_interact(resp);
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            &palette,
                            egui::Id::new(("fm_col_size", shell_id, row_idx)),
                            &table_hover_id,
                            is_selected,
                            false,
                            row_idx,
                        );
                        let size_txt = if entry.is_dir {
                            "-".to_string()
                        } else {
                            format_bytes(entry.size)
                        };
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(10.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(size_txt)
                                        .font(FontId::monospace(metrics::FONT_XS))
                                        .color(palette.text_primary),
                                )
                                .selectable(false),
                            );
                        });
                        attach_row_interact(resp);
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            &palette,
                            egui::Id::new(("fm_col_mtime", shell_id, row_idx)),
                            &table_hover_id,
                            is_selected,
                            false,
                            row_idx,
                        );
                        ui.add_space(8.0);
                        let mtime_txt = entry_modified_display(entry);
                        ui.add(
                            egui::Label::new(
                                RichText::new(mtime_txt)
                                    .font(FontId::monospace(metrics::FONT_XS))
                                    .color(palette.text_muted),
                            )
                            .truncate()
                            .selectable(false),
                        );
                        attach_row_interact(resp);
                    });

                    row.col(|ui| {
                        let resp = wb_table_cell_bg_hover(
                            ui,
                            &palette,
                            egui::Id::new(("fm_col_perm", shell_id, row_idx)),
                            &table_hover_id,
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
                                    .font(FontId::monospace(metrics::FONT_XS))
                                    .color(palette.text_muted),
                            )
                            .selectable(false),
                        );
                        attach_row_interact(resp);
                    });
                });
            });
        set_table_hovered_row(ui, &table_hover_id, next_hovered);

        // Blank area below table rows (and empty states) with empty-area context menu
        let rem_h = (table_avail_h - table_h).max(0.0);
        if rem_h > 4.0 || filtered.is_empty() {
            let area_h = rem_h.max(if filtered.is_empty() { 92.0 } else { 4.0 });
            let area_w = ui.available_width().max(60.0);
            ui.allocate_ui_with_layout(
                Vec2::new(area_w, area_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let empty_rect = ui.max_rect();
                    let bg_resp = ui.interact(
                        empty_rect,
                        egui::Id::new(("fm_empty_area", shell_id)),
                        egui::Sense::click(),
                    );
                    if bg_resp.clicked() && !filtered.is_empty() {
                        st.selected_path = None;
                    }
                    bg_resp.context_menu(|ui| {
                        if ui.button("上传").clicked() {
                            if let Some(local) = rfd::FileDialog::new().pick_file() {
                                let fname = local
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("upload.bin")
                                    .to_string();
                                let remote = join_remote_path(&st.current_path, &fname);
                                uploads.push(QueuedUpload {
                                    remote_path: remote,
                                    local_path: Some(local),
                                    data: None,
                                    local_name: Some(fname),
                                });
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
                        ui.separator();
                        if ui.button("刷新").clicked() {
                            *nav_to = Some(st.current_path.clone());
                            ui.close_menu();
                        }
                    });

                    if filtered.is_empty() {
                        if st.pending_list.is_some() {
                            ui.add_space(36.0);
                            ui.horizontal(|ui| {
                                let pad = ((ui.available_width() - 240.0) * 0.5).max(16.0);
                                ui.add_space(pad);
                                ui.spinner();
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("正在读取远程目录...")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.add_space(8.0);
                                if secondary_button(ui, &palette, "取消").clicked() {
                                    *cancel_list_pending = true;
                                }
                            });
                        } else if !q.is_empty() {
                            wb_empty_table_hint(ui, &palette, "当前过滤条件下无匹配文件");
                        } else if !is_online && st.entries.is_empty() {
                            ui.add_space(36.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("目录尚未加载")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.add_space(8.0);
                                let font = FontId::proportional(metrics::FONT_MD);
                                let btn_pad_x =
                                    ui.spacing().button_padding.x * 2.0 + metrics::STROKE_UI * 2.0;
                                let w_load = ui.fonts(|f| {
                                    f.layout_no_wrap(
                                        "加载目录".to_string(),
                                        font.clone(),
                                        palette.text_primary,
                                    )
                                    .size()
                                    .x
                                }) + btn_pad_x;
                                let w_test = ui.fonts(|f| {
                                    f.layout_no_wrap(
                                        "测试连接".to_string(),
                                        font,
                                        palette.text_primary,
                                    )
                                    .size()
                                    .x
                                }) + btn_pad_x;
                                let gap = 6.0;
                                let total_w = w_load + w_test + gap;
                                ui.allocate_ui_with_layout(
                                    Vec2::new(total_w, metrics::CONTROL_H),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        if secondary_button(ui, &palette, "加载目录").clicked()
                                        {
                                            *nav_to = Some(st.current_path.clone());
                                        }
                                        if secondary_button(ui, &palette, "测试连接").clicked()
                                        {
                                            *open_test_modal = true;
                                        }
                                    },
                                );
                            });
                        } else {
                            wb_empty_table_hint(
                                ui,
                                &palette,
                                "当前目录为空，可点击上方「上传」「新建 ▼」或直接拖拽本地文件上传",
                            );
                        }
                    }
                },
            );
        }
    });

    // Crisp 2px accent inner border when hovering OS files over the table
    if has_hovered_files && !modal_open {
        let p = ui.painter();
        p.rect_stroke(
            table_outer_rect.shrink(1.0),
            CornerRadius::same(metrics::RADIUS_CTRL),
            Stroke::new(2.0_f32, palette.accent),
            egui::StrokeKind::Middle,
        );
        let hint_font = semibold_font_for(ui, metrics::FONT_SM);
        let hint_text = format!("释放以上传到 {}", st.current_path);
        let galley = ui.fonts(|f| f.layout_no_wrap(hint_text, hint_font, palette.accent_text));
        let pill_size = galley.size() + Vec2::new(24.0, 12.0);
        let pill_rect = Rect::from_center_size(table_outer_rect.center(), pill_size);
        p.rect_filled(
            pill_rect,
            CornerRadius::same(metrics::RADIUS_CTRL),
            palette.bg_elevated,
        );
        p.rect_stroke(
            pill_rect,
            CornerRadius::same(metrics::RADIUS_CTRL),
            Stroke::new(metrics::STROKE_UI, palette.accent),
            egui::StrokeKind::Inside,
        );
        let text_pos = pill_rect.center() - galley.size() * 0.5;
        p.galley(text_pos, galley, palette.accent_text);
    }
}

fn render_inline_editor(ui: &mut Ui, frame: &mut FmFrameCtx<'_>) {
    let FmFrameCtx {
        shell_id,
        palette,
        shell_encoding,
        state,
        nav_to,
        read_path,
        write_pair,
        copy_toast,
        ..
    } = frame;
    let shell_id = *shell_id;
    let palette = *palette;
    let shell_encoding = *shell_encoding;
    let nav_to: &mut Option<String> = nav_to;
    let read_path: &mut Option<String> = read_path;
    let write_pair: &mut Option<(String, Vec<u8>)> = write_pair;
    let copy_toast: &mut Option<&'static str> = copy_toast;

    let st = state
        .workbench_store
        .get_or_default::<FileManagerState>(shell_id);
    let Some(edit_path) = st.preview_path.clone() else {
        return;
    };

    let modal_open = st.create_modal.is_some()
        || st.rename_target.is_some()
        || st.delete_confirm_path.is_some()
        || st.properties_entry.is_some();
    let popup_open = ui.ctx().memory(|m| m.any_popup_open());
    let active_enc = st.preview_encoding.unwrap_or(shell_encoding);

    if !modal_open {
        let (ctrl_s, ctrl_f, esc) = ui.input(|i| {
            let cmd = i.modifiers.ctrl || i.modifiers.command;
            (
                cmd && i.key_pressed(Key::S),
                cmd && i.key_pressed(Key::F),
                i.key_pressed(Key::Escape),
            )
        });
        if ctrl_s && !st.preview_is_binary && !st.preview_truncated && st.pending_write.is_none() {
            *write_pair = Some((edit_path.clone(), encode_text(&st.preview_text, active_enc)));
        } else if ctrl_f {
            st.editor_find_open = true;
            st.focus_editor_find = true;
        } else if esc && !popup_open {
            if st.editor_find_open {
                st.editor_find_open = false;
            } else if st.dirty_guard_action.is_some() {
                st.dirty_guard_action = None;
            } else if st.request_close_editor() {
                return;
            }
        }
    }

    let file_name = edit_path
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(edit_path.as_str());

    // Single-file inline editor header bar (TOOLBAR_H = 30px)
    let mut closed_now = false;
    toolbar_strip(ui, &palette, metrics::TOOLBAR_H, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        ui.horizontal(|ui| {
            let tree_tip = if st.show_tree {
                "隐藏左侧目录树"
            } else {
                "显示左侧目录树"
            };
            if icon_button(ui, &palette, IconKind::SidebarToggle, 14.0, tree_tip).clicked() {
                st.show_tree = !st.show_tree;
            }

            // Single active file tab pill
            let tab_inner = Frame::NONE
                .fill(palette.bg_base)
                .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                    paint_icon(ui, IconKind::File, 13.0, palette.text_muted);
                    ui.label(
                        RichText::new(file_name)
                            .font(semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.text_primary),
                    )
                    .on_hover_text(&edit_path);
                    if st.preview_dirty {
                        ui.label(
                            RichText::new("●")
                                .size(metrics::FONT_XS)
                                .color(palette.warning),
                        )
                        .on_hover_text("存在未保存修改");
                    }
                    if ui
                        .small_button(
                            RichText::new("×")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        )
                        .on_hover_text("关闭编辑器 (Esc)")
                        .clicked()
                    {
                        closed_now = st.request_close_editor();
                    }
                });
            let tab_rect = tab_inner.response.rect;
            let underline = Rect::from_min_max(
                egui::pos2(tab_rect.left() + 4.0, tab_rect.bottom() - 2.0),
                egui::pos2(tab_rect.right() - 4.0, tab_rect.bottom()),
            );
            ui.painter()
                .rect_filled(underline, CornerRadius::ZERO, palette.accent);

            if st.preview_is_binary {
                status_badge(ui, &palette, "二进制只读", BadgeTone::Neutral);
                if st.preview_raw_bytes.len() > BINARY_HEX_PREVIEW_BYTES {
                    let label = if st.preview_hex_full {
                        "仅显示前 4 KB"
                    } else {
                        "显示全部十六进制"
                    };
                    if secondary_button(ui, &palette, label)
                        .on_hover_text("切换二进制十六进制预览范围")
                        .clicked()
                    {
                        st.preview_hex_full = !st.preview_hex_full;
                        st.preview_text = format_binary_preview(
                            &st.preview_raw_bytes,
                            st.preview_size,
                            st.preview_hex_full,
                        );
                    }
                }
            } else if st.preview_truncated {
                status_badge(ui, &palette, "仅读取前 5 MB（只读）", BadgeTone::Warning);
            } else if st.preview_dirty {
                status_badge(ui, &palette, "未保存", BadgeTone::Warning);
            }
            if st.pending_read.is_some() || st.pending_write.is_some() {
                ui.spinner();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                if !st.preview_is_binary
                    && !st.preview_truncated
                    && ui
                        .add_enabled_ui(st.pending_write.is_none(), |ui| {
                            if st.preview_dirty {
                                primary_button(ui, &palette, "保存修改")
                            } else {
                                secondary_button(ui, &palette, "保存修改")
                            }
                        })
                        .inner
                        .on_hover_text("Ctrl+S 保存")
                        .clicked()
                {
                    *write_pair =
                        Some((edit_path.clone(), encode_text(&st.preview_text, active_enc)));
                }

                if secondary_button(ui, &palette, "重载").clicked() {
                    if st.preview_dirty {
                        st.dirty_guard_action = Some(DirtyGuardAction::ReloadEditor);
                    } else {
                        *read_path = Some(edit_path.clone());
                    }
                }
                if secondary_button(ui, &palette, "复制").clicked() {
                    copy_to_clipboard(ui.ctx(), &st.preview_text);
                    *copy_toast = Some("已复制文件内容");
                }
                if icon_button(ui, &palette, IconKind::Search, 13.0, "查找 (Ctrl+F)").clicked() {
                    st.editor_find_open = !st.editor_find_open;
                    if st.editor_find_open {
                        st.focus_editor_find = true;
                    }
                }

                // Local instant encoding switcher (zero re-download)
                if !st.preview_is_binary || !st.preview_raw_bytes.is_empty() {
                    let mut chosen_enc = active_enc;
                    egui::ComboBox::from_id_salt(("fm_editor_encoding", shell_id))
                        .width(78.0)
                        .selected_text(
                            RichText::new(short_encoding_label(active_enc)).size(metrics::FONT_SM),
                        )
                        .show_ui(ui, |ui| {
                            for enc in [
                                TextEncoding::Auto,
                                TextEncoding::Utf8,
                                TextEncoding::Gbk,
                                TextEncoding::Gb2312,
                            ] {
                                ui.selectable_value(
                                    &mut chosen_enc,
                                    enc,
                                    short_encoding_label(enc),
                                );
                            }
                        });
                    if chosen_enc != active_enc {
                        st.redecode_preview(chosen_enc);
                    }
                }
            });
        });
    });

    if closed_now {
        return;
    }

    // Inline Dirty-Guard Confirmation Bar (palette.warning_soft)
    if let Some(pending_action) = st.dirty_guard_action.clone() {
        let bar_resp = Frame::NONE
            .fill(palette.warning_soft)
            .inner_margin(Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                    paint_icon(ui, IconKind::Alert, 13.0, palette.warning);
                    ui.label(
                        RichText::new("当前文件有未保存修改，继续操作将丢失更改")
                            .font(semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        let can_save = !st.preview_is_binary
                            && !st.preview_truncated
                            && st.pending_write.is_none();
                        if ui
                            .add_enabled_ui(can_save, |ui| primary_button(ui, &palette, "先保存"))
                            .inner
                            .clicked()
                        {
                            st.dirty_guard_action = None;
                            st.pending_save_then = Some(pending_action.clone());
                            *write_pair = Some((
                                edit_path.clone(),
                                encode_text(&st.preview_text, active_enc),
                            ));
                        }
                        if secondary_button(ui, &palette, "取消").clicked() {
                            st.dirty_guard_action = None;
                        }
                        if danger_button(ui, &palette, "放弃未保存修改").clicked() {
                            st.apply_dirty_guard_action(pending_action.clone(), nav_to, read_path);
                        }
                    });
                });
            });
        let r = bar_resp.response.rect;
        ui.painter().line_segment(
            [
                egui::pos2(r.left(), r.bottom()),
                egui::pos2(r.right(), r.bottom()),
            ],
            Stroke::new(metrics::STROKE_UI, palette.warning),
        );
        if st.preview_path.is_none() {
            return;
        }
    }

    // Inline Ctrl+F Search Bar
    if st.editor_find_open {
        let matches = find_editor_matches(&st.preview_text, &st.editor_find_query);
        if !matches.is_empty() {
            st.editor_find_match_idx %= matches.len();
        } else {
            st.editor_find_match_idx = 0;
        }

        let bar_resp = Frame::NONE
            .fill(palette.bg_elevated)
            .inner_margin(Margin::symmetric(8, 2))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.set_min_height(metrics::CONTROL_H);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                    paint_icon(ui, IconKind::Search, 13.0, palette.text_muted);
                    let find_id = egui::Id::new(("fm_editor_find_input", shell_id));
                    let find_resp = ui.add_sized(
                        [180.0, metrics::CONTROL_H],
                        egui::TextEdit::singleline(&mut st.editor_find_query)
                            .id(find_id)
                            .hint_text("查找内容... (Enter 下一个)"),
                    );
                    if st.focus_editor_find {
                        find_resp.request_focus();
                        st.focus_editor_find = false;
                    }
                    if find_resp.changed() {
                        st.editor_find_match_idx = 0;
                    }
                    if find_resp.has_focus() && !matches.is_empty() {
                        let (enter, shift) =
                            ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.shift));
                        if enter {
                            if shift {
                                st.editor_find_match_idx = if st.editor_find_match_idx == 0 {
                                    matches.len() - 1
                                } else {
                                    st.editor_find_match_idx - 1
                                };
                            } else {
                                st.editor_find_match_idx =
                                    (st.editor_find_match_idx + 1) % matches.len();
                            }
                        }
                    }

                    if ui
                        .add_enabled_ui(!matches.is_empty(), |ui| {
                            ghost_button(ui, &palette, "↑", false)
                        })
                        .inner
                        .on_hover_text("上一处")
                        .clicked()
                    {
                        st.editor_find_match_idx = if st.editor_find_match_idx == 0 {
                            matches.len() - 1
                        } else {
                            st.editor_find_match_idx - 1
                        };
                    }
                    if ui
                        .add_enabled_ui(!matches.is_empty(), |ui| {
                            ghost_button(ui, &palette, "↓", false)
                        })
                        .inner
                        .on_hover_text("下一处")
                        .clicked()
                    {
                        st.editor_find_match_idx = (st.editor_find_match_idx + 1) % matches.len();
                    }

                    if st.editor_find_query.trim().is_empty() {
                        ui.label(
                            RichText::new("输入关键词查找")
                                .size(metrics::FONT_XS)
                                .color(palette.text_muted),
                        );
                    } else if matches.is_empty() {
                        ui.label(
                            RichText::new("0 / 0 无匹配")
                                .font(FontId::monospace(metrics::FONT_XS))
                                .color(palette.danger),
                        );
                    } else {
                        let (line_no, col_no) = matches[st.editor_find_match_idx];
                        ui.label(
                            RichText::new(format!(
                                "{}/{} · 第 {line_no} 行, 第 {col_no} 列",
                                st.editor_find_match_idx + 1,
                                matches.len()
                            ))
                            .font(FontId::monospace(metrics::FONT_XS))
                            .color(palette.text_primary),
                        );
                        if let Some(snippet) = st.preview_text.lines().nth(line_no - 1) {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(snippet.trim())
                                        .font(FontId::monospace(metrics::FONT_XS))
                                        .color(palette.text_muted),
                                )
                                .truncate(),
                            );
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ghost_button(ui, &palette, "×", false)
                            .on_hover_text("关闭查找 (Esc)")
                            .clicked()
                        {
                            st.editor_find_open = false;
                        }
                    });
                });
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

    let ed_h = ui.available_height().max(120.0);
    let editable = !st.preview_is_binary && !st.preview_truncated;
    let lang = if st.preview_is_binary {
        CodeLang::Plain
    } else {
        detect_code_lang(file_name)
    };
    if numbered_workbench_code_area_with_lang(
        ui,
        &palette,
        &format!("fm_rsfile_{shell_id}"),
        &mut st.preview_text,
        lang,
        editable,
        ed_h,
    ) {
        st.preview_dirty = true;
    }
}

fn render_bottom_status_bar(ui: &mut Ui, frame: &mut FmFrameCtx<'_>, width: f32) {
    let palette = frame.palette;
    let shell_id = frame.shell_id;
    let shell_encoding = frame.shell_encoding;

    let active_xfers: Vec<FileTransferRecord> = frame
        .state
        .transfers
        .iter()
        .filter(|t| {
            t.shell_id == shell_id
                && (t.status.eq_ignore_ascii_case("running")
                    || t.status.eq_ignore_ascii_case("queued"))
        })
        .cloned()
        .collect();

    let (is_editing, left_summary, selected_path) = {
        let st = frame
            .state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        if st.preview_path.is_some() {
            let lines = st.preview_text.lines().count().max(1);
            let enc = st.preview_encoding.unwrap_or(shell_encoding);
            (
                true,
                format!(
                    "{} · {lines} 行 · {}",
                    format_bytes(st.preview_size as u64),
                    format_encoding_label(enc)
                ),
                st.preview_path.clone(),
            )
        } else {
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
            (
                false,
                format!(
                    "{file_count} 文件 · {dir_count} 目录 · 总大小 {}",
                    format_bytes(total_bytes)
                ),
                st.selected_path.clone(),
            )
        }
    };

    ui.allocate_ui_with_layout(
        Vec2::new(width.max(16.0), FM_FOOTER_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let bar_rect = ui.max_rect();
            if ui.is_rect_visible(bar_rect) {
                let p = ui.painter();
                p.rect_filled(bar_rect, CornerRadius::ZERO, palette.bg_elevated);
                p.line_segment(
                    [
                        egui::pos2(bar_rect.left(), bar_rect.top() + 0.5),
                        egui::pos2(bar_rect.right(), bar_rect.top() + 0.5),
                    ],
                    Stroke::new(metrics::STROKE_UI, palette.divider),
                );
            }
            ui.set_clip_rect(bar_rect.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            ui.add_space(8.0);
            ui.label(
                RichText::new(left_summary)
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                ui.add_space(8.0);
                if let Some(xfer) = active_xfers.first() {
                    let frac = if xfer.bytes_total > 0 {
                        (xfer.bytes_done as f32 / xfer.bytes_total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let pct = (frac * 100.0).round() as u32;

                    // Compact inline × cancel button
                    let (cancel_rect, cancel_resp) =
                        ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::click());
                    if ui.is_rect_visible(cancel_rect) {
                        if cancel_resp.hovered() {
                            ui.painter().rect_filled(
                                cancel_rect,
                                CornerRadius::same(metrics::RADIUS_INSET),
                                palette.danger_soft,
                            );
                        }
                        let fg = if cancel_resp.hovered() {
                            palette.danger
                        } else {
                            palette.text_muted
                        };
                        let g = ui.fonts(|f| {
                            f.layout_no_wrap(
                                "×".to_string(),
                                FontId::proportional(metrics::FONT_SM),
                                fg,
                            )
                        });
                        ui.painter()
                            .galley(cancel_rect.center() - g.size() * 0.5, g, fg);
                    }
                    if cancel_resp.on_hover_text("取消当前传输").clicked() {
                        *frame.cancel_xfer_id = Some(xfer.id.clone());
                    }

                    if active_xfers.len() > 1
                        && ui
                            .add(
                                egui::Label::new(
                                    RichText::new(format!("+{}", active_xfers.len() - 1))
                                        .size(metrics::FONT_XS)
                                        .color(palette.accent_text),
                                )
                                .sense(egui::Sense::click()),
                            )
                            .on_hover_text("打开传输队列查看全部任务")
                            .clicked()
                    {
                        *frame.open_transfers_drawer = true;
                    }

                    ui.label(
                        RichText::new(format!("{pct}%"))
                            .font(FontId::monospace(metrics::FONT_XS))
                            .color(palette.text_primary),
                    );

                    // In-place compact progress bar (96x8)
                    let (pb_rect, pb_resp) =
                        ui.allocate_exact_size(Vec2::new(96.0, 8.0), egui::Sense::click());
                    if ui.is_rect_visible(pb_rect) {
                        let p = ui.painter();
                        p.rect_filled(
                            pb_rect,
                            CornerRadius::same(metrics::RADIUS_INSET),
                            palette.bg_base,
                        );
                        let fill_w = (pb_rect.width() * frac).clamp(0.0, pb_rect.width());
                        if fill_w > 0.5 {
                            let fill_rect = Rect::from_min_size(
                                pb_rect.min,
                                Vec2::new(fill_w, pb_rect.height()),
                            );
                            p.rect_filled(
                                fill_rect,
                                CornerRadius::same(metrics::RADIUS_INSET),
                                palette.accent,
                            );
                        }
                        p.rect_stroke(
                            pb_rect,
                            CornerRadius::same(metrics::RADIUS_INSET),
                            Stroke::new(metrics::STROKE_UI, palette.border),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if pb_resp
                        .on_hover_text(format!(
                            "{} {} ({}/{}) — 点击打开传输队列",
                            xfer.direction,
                            xfer.local_name,
                            format_bytes(xfer.bytes_done),
                            format_bytes(xfer.bytes_total)
                        ))
                        .clicked()
                    {
                        *frame.open_transfers_drawer = true;
                    }

                    let arrow = if xfer.direction.eq_ignore_ascii_case("upload") {
                        "↑"
                    } else {
                        "↓"
                    };
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new(format!("{arrow} {}", xfer.local_name))
                                    .size(metrics::FONT_XS)
                                    .color(palette.text_muted),
                            )
                            .truncate()
                            .sense(egui::Sense::click()),
                        )
                        .on_hover_text("打开传输队列")
                        .clicked()
                    {
                        *frame.open_transfers_drawer = true;
                    }
                } else if let Some(sel) = selected_path {
                    let prefix = if is_editing { "" } else { "已选: " };
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{prefix}{sel}"))
                                .font(FontId::monospace(metrics::FONT_XS))
                                .color(palette.text_muted),
                        )
                        .truncate(),
                    );
                } else {
                    ui.label(
                        RichText::new("支持拖拽本地文件上传")
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    );
                }
            });
        },
    );
}

/// Frameless `icon_button`-matched back arrow (`←`) so `[←]`, `[↑]`, and `[↻]` share identical geometry & hover chrome.
fn fm_back_icon_button(ui: &mut Ui, palette: &Palette, size: f32, tip: &str) -> egui::Response {
    let btn_size = Vec2::splat((size + 10.0).max(metrics::CONTROL_H));
    let (rect, resp) = ui.allocate_exact_size(btn_size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        if enabled && resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_hover,
            );
        }
        let fg = if !enabled {
            palette.text_disabled
        } else if resp.hovered() {
            palette.text_primary
        } else {
            palette.text_muted
        };
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(size));
        let b = icon_rect.shrink(icon_rect.width() * 0.08);
        let sw =
            (icon_rect.width() / 14.0 * metrics::STROKE_ICON).clamp(metrics::STROKE_ICON, 1.65);
        let st = Stroke::new(sw, fg);
        let p = |fx: f32, fy: f32| -> egui::Pos2 {
            egui::pos2(b.left() + b.width() * fx, b.top() + b.height() * fy)
        };
        let painter = ui.painter();
        painter.line_segment([p(0.84, 0.50), p(0.18, 0.50)], st);
        painter.add(egui::epaint::PathShape::line(
            vec![p(0.42, 0.24), p(0.18, 0.50), p(0.42, 0.76)],
            st,
        ));
    }
    resp.on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::BackendHandle;
    use crate::ui::workbench::common::take_tab_switch;

    #[test]
    fn file_manager_breadcrumb_encoding_redecode_and_dirty_guard() {
        // 1. Breadcrumb segments produce exact path prefixes on both Unix and Windows paths.
        assert_eq!(
            breadcrumb_segments("/var/www/html"),
            vec![
                ("/".to_string(), "/".to_string()),
                ("var".to_string(), "/var".to_string()),
                ("www".to_string(), "/var/www".to_string()),
                ("html".to_string(), "/var/www/html".to_string()),
            ]
        );
        assert_eq!(
            breadcrumb_segments(r"C:\inetpub\wwwroot\app"),
            vec![
                (r"C:\".to_string(), r"C:\".to_string()),
                ("inetpub".to_string(), r"C:\inetpub".to_string()),
                ("wwwroot".to_string(), r"C:\inetpub\wwwroot".to_string()),
                ("app".to_string(), r"C:\inetpub\wwwroot\app".to_string()),
            ]
        );

        // 2. GBK raw bytes locally re-decode to "中文" when switching encoding without re-downloading.
        let mut st = FileManagerState {
            preview_path: Some("/tmp/gbk_sample.txt".to_string()),
            preview_raw_bytes: b"\xd6\xd0\xce\xc4".to_vec(),
            preview_is_binary: false,
            ..Default::default()
        };
        st.redecode_preview(TextEncoding::Utf8);
        assert_ne!(st.preview_text, "中文");

        st.redecode_preview(TextEncoding::Gbk);
        assert_eq!(st.preview_text, "中文");
        assert_eq!(st.preview_encoding, Some(TextEncoding::Gbk));
        assert!(!st.preview_dirty);

        // 3. Dirty guard intercepts closing and directory navigation instead of silently discarding edits.
        st.preview_text.push_str("-edited");
        st.preview_dirty = true;

        assert!(!st.request_close_editor());
        assert_eq!(st.preview_path.as_deref(), Some("/tmp/gbk_sample.txt"));
        assert_eq!(st.dirty_guard_action, Some(DirtyGuardAction::CloseEditor));
        assert!(st.preview_dirty);

        assert!(st.request_navigate("/var/log".to_string()).is_none());
        assert_eq!(st.preview_path.as_deref(), Some("/tmp/gbk_sample.txt"));
        assert_eq!(
            st.dirty_guard_action,
            Some(DirtyGuardAction::Navigate("/var/log".to_string()))
        );

        // Confirming discard executes the guarded navigation cleanly.
        let mut nav_to = None;
        let mut read_path = None;
        let action = st.dirty_guard_action.clone().unwrap();
        st.apply_dirty_guard_action(action, &mut nav_to, &mut read_path);
        assert_eq!(nav_to.as_deref(), Some("/var/log"));
        assert!(st.preview_path.is_none());
        assert!(!st.preview_dirty);
        assert!(st.dirty_guard_action.is_none());

        // 4. Shared cross-module navigate_to_path helper updates path and switches to FileManager.
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut app = DesktopAppState::new(backend);
        navigate_to_path(&mut app, "shell-1", "/var/www/html");
        assert_eq!(
            take_tab_switch(&mut app, "shell-1"),
            Some(WorkbenchTab::FileManager)
        );
        let stored = app
            .workbench_store
            .get::<FileManagerState>("shell-1")
            .expect("file manager state");
        assert_eq!(stored.current_path, "/var/www/html");
        assert_eq!(stored.path_input, "/var/www/html");
        assert!(stored.pending_reload);
    }
}
