//! FileManagerTab: explorer tree, interactive breadcrumb bar, action bar,
//! sortable file table, inline editor with encoding switch & dirty guard, and
//! transfer status strip (cpui port).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;

use cpui::{FileDialog, FileDialogOutcome, Key, Shortcut, Sort, SortDirection, TableColumn, Ui};
use serde_json::{json, Value};

use ws_core::encoding::{decode_text, encode_text};

use crate::backend::{
    BackendHandle, FileDownloadResult, FileEntry, FileReadResult, FileTransferRecord,
    PendingResult, TextEncoding, UploadInput,
};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::state::{
    DesktopAppState, LogLevel, TargetConnState, TasksDrawerTab, UiEvent, WorkbenchTab, ZipModalMode,
};
use crate::ui::next::theme::Palette;
use crate::ui::next::workbench::common::{
    build_module_params, format_encoding_label, request_tab_switch, take_tab_refresh,
    wb_empty_table_hint, workbench_toolbar,
};

const BINARY_HEX_PREVIEW_BYTES: usize = 4096;
const BINARY_HEX_FULL_MAX_BYTES: usize = 256 * 1024;
const UPLOAD_PICK_KEY: &str = "fm_upload_pick";
const DOWNLOAD_SAVE_KEY: &str = "fm_download_save";
const PROP_DIALOG_KEY: &str = "fm_prop_modal";
const CREATE_DIALOG_KEY: &str = "fm_create_modal";
const RENAME_DIALOG_KEY: &str = "fm_rename_modal";
const DELETE_DIALOG_KEY: &str = "fm_delete_modal";

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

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

    split_tree_w: f32,
    download_pick: Option<(String, String)>,
    download_dialog_remote: Option<String>,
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
            split_tree_w: 0.0,
            download_pick: None,
            download_dialog_remote: None,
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

    fn redecode_preview(&mut self, enc: TextEncoding) {
        self.preview_encoding = Some(enc);
        if !self.preview_is_binary || !self.preview_raw_bytes.is_empty() {
            self.preview_text = decode_text(&self.preview_raw_bytes, enc);
            self.preview_is_binary = false;
            self.preview_dirty = false;
        }
    }

    fn request_close_editor(&mut self) -> bool {
        if self.preview_path.is_some() && self.preview_dirty {
            self.dirty_guard_action = Some(DirtyGuardAction::CloseEditor);
            return false;
        }
        self.close_editor_now();
        true
    }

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

/// Cross-module navigation helper used by `base_info` to jump directly into a directory.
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

fn fm_do_list(
    st: &mut FileManagerState,
    backend: &BackendHandle,
    shell_id: &str,
    path: String,
) {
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

fn fm_do_read(
    st: &mut FileManagerState,
    backend: &BackendHandle,
    shell_id: &str,
    path: String,
) {
    st.op_started_at = Some(Instant::now());
    st.pending_read = Some(backend.read_file(shell_id, path));
}

fn fm_do_write(
    st: &mut FileManagerState,
    backend: &BackendHandle,
    shell_id: &str,
    path: String,
) {
    let enc = st.preview_encoding.unwrap_or(TextEncoding::Utf8);
    let bytes = encode_text(&st.preview_text, enc);
    st.op_started_at = Some(Instant::now());
    st.pending_write = Some(backend.write_file(shell_id, path, bytes));
}

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::FileManager);
    let shell_encoding = state
        .find_shell(shell_id)
        .map(|s| s.encoding)
        .unwrap_or(TextEncoding::Auto);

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

    let mut toast_ok: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut refresh_after_mutation = false;
    let mut online_ms: Option<u64> = None;
    let mut sync_online = false;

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
            if is_online {
                fm_do_list(st, &backend, shell_id, st.current_path.clone());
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
                fm_do_list(st, &backend, shell_id, st.current_path.clone());
            }
        }
    }

    // Handle file dialog results (cpui dialogs are non-blocking).
    if let Some(path) = ui
        .file_dialog_result(UPLOAD_PICK_KEY)
        .and_then(|paths| paths.first().cloned())
    {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("upload.bin")
            .to_string();
        let remote = join_remote_path(&st.current_path, &fname);
        st.upload_queue.push(QueuedUpload {
            remote_path: remote,
            local_path: Some(path),
            data: None,
            local_name: Some(fname),
        });
    }
    if let Some(outcome) = ui.file_dialog_outcome(DOWNLOAD_SAVE_KEY) {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        match outcome {
            FileDialogOutcome::Chosen(paths) => {
                if let Some(local) = paths.first().cloned() {
                    if let Some(remote) = st.download_dialog_remote.take() {
                        st.op_started_at = Some(Instant::now());
                        st.pending_download =
                            Some(backend.download_file(shell_id, remote, Some(local)));
                    }
                } else {
                    st.download_dialog_remote = None;
                }
            }
            _ => st.download_dialog_remote = None,
        }
    }
    let download_req = state
        .workbench_store
        .get_or_default::<FileManagerState>(shell_id)
        .download_pick
        .take();
    if let Some((remote, fname)) = download_req {
        ui.show_file_dialog(
            DOWNLOAD_SAVE_KEY,
            FileDialog::save_file().file_name(fname),
        );
        state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .download_dialog_remote = Some(remote);
    }

    // Drag & drop local files -> upload queue.
    let dropped: Vec<PathBuf> = ui.dropped_files().to_vec();
    if !dropped.is_empty() {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        for local in dropped {
            let fname = local
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("upload.bin")
                .to_string();
            let remote = join_remote_path(&st.current_path, &fname);
            st.upload_queue.push(QueuedUpload {
                remote_path: remote,
                local_path: Some(local),
                data: None,
                local_name: Some(fname),
            });
        }
    }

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
                        let mut nav = None;
                        let mut read = None;
                        st.apply_dirty_guard_action(after_save, &mut nav, &mut read);
                        if let Some(target) = nav {
                            fm_do_list(st, &backend, shell_id, target);
                        } else if let Some(path) = read {
                            fm_do_read(st, &backend, shell_id, path);
                        }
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
            match res {
                Ok(dl) => {
                    sync_online = true;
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
    if refresh_after_mutation {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        let cur = st.current_path.clone();
        fm_do_list(st, &backend, shell_id, cur);
    }

    if let Some(ok) = toast_ok {
        state.toast_success(ok.clone());
        state.push_log(LogLevel::Info, format!("[{shell_id}] {ok}"));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    // Error banner.
    let err_copy = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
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
                .get_or_default::<FileManagerState>(shell_id)
                .error = None;
        }
        ui.column().h(4).w_fill();
    }

    let mut copy_toast: Option<&'static str> = None;
    let mut open_zip: Option<(ZipModalMode, String)> = None;
    let mut open_transfers_drawer = false;
    let mut cancel_xfer_id: Option<String> = None;

    let preview_open = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .is_some_and(|s| s.preview_path.is_some());

    if preview_open {
        // Ctrl+S / Esc / Ctrl+F shortcuts.
        if ui.shortcut_pressed(Shortcut::command('s')) {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            if !st.preview_is_binary && !st.preview_truncated && st.pending_write.is_none() {
                if let Some(path) = st.preview_path.clone() {
                    fm_do_write(st, &backend, shell_id, path);
                }
            }
        }
        if ui.shortcut_pressed(Shortcut::command('f')) {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            st.editor_find_open = true;
            st.focus_editor_find = true;
        }
        if ui.key_pressed(Key::Escape) {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            if st.editor_find_open {
                st.editor_find_open = false;
            } else if st.dirty_guard_action.is_some() {
                st.dirty_guard_action = None;
            } else if st.preview_path.is_some() {
                st.request_close_editor();
            }
        }
        render_inline_editor(
            ui,
            shell_id,
            &palette,
            state,
            &backend,
            shell_encoding,
            &mut copy_toast,
            &mut open_transfers_drawer,
        );
    } else {
        if ui.shortcut_pressed(Shortcut::command('l')) {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            st.editing_path_bar = true;
            st.path_input = st.current_path.clone();
            st.focus_path_bar = true;
        }
        if ui.shortcut_pressed(Shortcut::command('f')) {
            state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id)
                .focus_filter_bar = true;
        }
        render_browser(
            ui,
            shell_id,
            &palette,
            state,
            &backend,
            os_known_win,
            os_known_unix,
            &mut copy_toast,
            &mut open_zip,
            &mut open_transfers_drawer,
        );
    }

    render_bottom_status_bar(
        ui,
        shell_id,
        &palette,
        state,
        shell_encoding,
        &mut cancel_xfer_id,
        &mut open_transfers_drawer,
    );

    // Deferred upload queue dispatch.
    {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        if st.pending_upload.is_none() && !st.upload_queue.is_empty() {
            let item = st.upload_queue.remove(0);
            st.op_started_at = Some(Instant::now());
            st.pending_upload = Some(backend.upload_file(UploadInput {
                shell_id: shell_id.to_string(),
                remote_path: item.remote_path,
                local_path: item.local_path,
                data: item.data,
                local_name: item.local_name,
            }));
            state.toast_info("已提交上传任务，可在底栏或传输队列查看进度");
        }
    }

    if let Some(msg) = copy_toast {
        state.toast_info(msg);
    }
    if let Some((mode, path)) = open_zip {
        state.emit_event(UiEvent::OpenZipModal {
            shell_id: shell_id.to_string(),
            mode,
            path,
        });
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

    render_properties_dialog(ui, shell_id, &palette, state, &backend, &mut copy_toast);
    render_create_dialog(ui, shell_id, &palette, state, &backend, shell_encoding);
    render_rename_dialog(ui, shell_id, &palette, state, &backend);
    render_delete_dialog(ui, shell_id, &palette, state, &backend);
    if let Some(msg) = copy_toast {
        state.toast_info(msg);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_browser(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &BackendHandle,
    os_known_win: bool,
    os_known_unix: bool,
    copy_toast: &mut Option<&'static str>,
    open_zip: &mut Option<(ZipModalMode, String)>,
    open_transfers_drawer: &mut bool,
) {
    let show_tree = state
        .workbench_store
        .get_or_default::<FileManagerState>(shell_id)
        .show_tree;
    let (_, win_h) = ui.window_size();
    if show_tree {
        let mut tree_w = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .split_tree_w;
        if tree_w <= 0.0 {
            tree_w = 200.0;
        }
        ui.resizable(&mut tree_w)
            .min(150.0)
            .min_rest(260.0)
            .first(|ui| {
                render_tree_pane(
                    ui,
                    shell_id,
                    palette,
                    state,
                    backend,
                    os_known_win,
                    os_known_unix,
                );
            })
            .second(|ui| {
                render_right_pane(
                    ui,
                    shell_id,
                    palette,
                    state,
                    backend,
                    win_h,
                    copy_toast,
                    open_zip,
                    open_transfers_drawer,
                );
            });
        state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .split_tree_w = tree_w;
    } else {
        render_right_pane(
            ui,
            shell_id,
            palette,
            state,
            backend,
            win_h,
            copy_toast,
            open_zip,
            open_transfers_drawer,
        );
    }
}

fn render_tree_pane(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &BackendHandle,
    os_known_win: bool,
    os_known_unix: bool,
) {
    ui.column()
        .fill()
        .bg(palette.bg_surface)
        .gap(0)
        .children(|ui| {
            components::toolbar_strip(ui, palette, |ui| {
                ui.row().fill().items_center().px(8).gap(4).children(|ui| {
                    ui.text("目录")
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.text_muted);
                    ui.spacer();
                    if ui
                        .button("折叠")
                        .ghost()
                        .small()
                        .tooltip("全部折叠")
                        .clicked()
                    {
                        state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id)
                            .expanded_tree
                            .clear();
                    }
                    if ui
                        .button("刷新")
                        .ghost()
                        .small()
                        .tooltip("刷新当前目录")
                        .clicked()
                    {
                        let st = state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id);
                        let cur = st.current_path.clone();
                        fm_do_list(st, backend, shell_id, cur);
                    }
                });
            });

            ui.column()
                .fill()
                .px(4)
                .py(4)
                .gap(1)
                .children(|ui| {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(1).children(|ui| {
                            let (detected_win, win_expanded, unix_expanded) = {
                                let st = state
                                    .workbench_store
                                    .get_or_default::<FileManagerState>(shell_id);
                                (
                                    os_known_win
                                        || is_windows_path(&st.current_path)
                                        || st.entries.iter().any(|e| is_windows_path(&e.path))
                                        || st.visited_dirs.iter().any(|p| is_windows_path(p)),
                                    st.tree_win_expanded,
                                    st.tree_unix_expanded,
                                )
                            };
                            if detected_win {
                                let nodes = {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<FileManagerState>(shell_id);
                                    let visited_win: Vec<String> = st
                                        .visited_dirs
                                        .iter()
                                        .filter(|p| is_windows_path(p))
                                        .cloned()
                                        .collect();
                                    let cur_win = if is_windows_path(&st.current_path) {
                                        st.current_path.clone()
                                    } else {
                                        String::new()
                                    };
                                    let entries = st.entries.clone();
                                    let expanded = st.expanded_tree.clone();
                                    build_disk_tree(
                                        WINDOWS_QUICK_DIRS,
                                        &visited_win,
                                        &cur_win,
                                        &entries,
                                        &expanded,
                                    )
                                };
                                render_tree_node_list(ui, shell_id, palette, state, backend, nodes);
                            } else if os_known_unix {
                                let nodes = {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<FileManagerState>(shell_id);
                                    let visited: Vec<String> = st.visited_dirs.clone();
                                    let cur = st.current_path.clone();
                                    let entries = st.entries.clone();
                                    let expanded = st.expanded_tree.clone();
                                    build_disk_tree(
                                        UNIX_QUICK_DIRS,
                                        &visited,
                                        &cur,
                                        &entries,
                                        &expanded,
                                    )
                                };
                                render_tree_node_list(ui, shell_id, palette, state, backend, nodes);
                            } else {
                                let mut toggle_unix = false;
                                let mut toggle_win = false;
                                ui.row().items_center().gap(4).children(|ui| {
                                    if ui
                                        .button(if unix_expanded { "▾" } else { "▸" })
                                        .ghost()
                                        .small()
                                        .w(18.0)
                                        .clicked()
                                        || ui
                                            .button("Linux / Unix 路径")
                                            .ghost()
                                            .small()
                                            .clicked()
                                    {
                                        toggle_unix = true;
                                    }
                                });
                                if toggle_unix {
                                    state
                                        .workbench_store
                                        .get_or_default::<FileManagerState>(shell_id)
                                        .tree_unix_expanded = !unix_expanded;
                                }
                                if unix_expanded {
                                    let nodes = {
                                        let st = state
                                            .workbench_store
                                            .get_or_default::<FileManagerState>(shell_id);
                                        let visited_unix: Vec<String> = st
                                            .visited_dirs
                                            .iter()
                                            .filter(|p| !is_windows_path(p))
                                            .cloned()
                                            .collect();
                                        let cur_unix = if is_windows_path(&st.current_path) {
                                            String::new()
                                        } else {
                                            st.current_path.clone()
                                        };
                                        let entries = st.entries.clone();
                                        let expanded = st.expanded_tree.clone();
                                        build_disk_tree(
                                            UNIX_QUICK_DIRS,
                                            &visited_unix,
                                            &cur_unix,
                                            &entries,
                                            &expanded,
                                        )
                                    };
                                    render_tree_node_list(
                                        ui, shell_id, palette, state, backend, nodes,
                                    );
                                }
                                ui.column().h(4).w_fill();
                                ui.row().items_center().gap(4).children(|ui| {
                                    if ui
                                        .button(if win_expanded { "▾" } else { "▸" })
                                        .ghost()
                                        .small()
                                        .w(18.0)
                                        .clicked()
                                        || ui
                                            .button("Windows 驱动器")
                                            .ghost()
                                            .small()
                                            .clicked()
                                    {
                                        toggle_win = true;
                                    }
                                });
                                if toggle_win {
                                    state
                                        .workbench_store
                                        .get_or_default::<FileManagerState>(shell_id)
                                        .tree_win_expanded = !win_expanded;
                                }
                                if win_expanded {
                                    let nodes = {
                                        let st = state
                                            .workbench_store
                                            .get_or_default::<FileManagerState>(shell_id);
                                        let visited_win: Vec<String> = st
                                            .visited_dirs
                                            .iter()
                                            .filter(|p| is_windows_path(p))
                                            .cloned()
                                            .collect();
                                        let cur_win = if is_windows_path(&st.current_path) {
                                            st.current_path.clone()
                                        } else {
                                            String::new()
                                        };
                                        let entries = st.entries.clone();
                                        let expanded = st.expanded_tree.clone();
                                        build_disk_tree(
                                            WINDOWS_QUICK_DIRS,
                                            &visited_win,
                                            &cur_win,
                                            &entries,
                                            &expanded,
                                        )
                                    };
                                    render_tree_node_list(
                                        ui, shell_id, palette, state, backend, nodes,
                                    );
                                }
                            }
                        });
                    });
                });
        });
}

fn render_tree_node_list(
    ui: &mut Ui<'_>,
    shell_id: &str,
    _palette: &Palette,
    state: &mut DesktopAppState,
    backend: &BackendHandle,
    nodes: Vec<DiskTreeNode>,
) {
    for node in nodes {
        let key = normalize_dir_key(&node.full_path);
        let (expanded, selected) = {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            (
                st.expanded_tree.contains(&key),
                normalize_dir_key(&st.current_path) == key,
            )
        };
        let mut chev_clicked = false;
        let mut row_clicked = false;
        ui.row()
            .w_fill()
            .items_center()
            .pl(4.0 + node.depth as f32 * 12.0)
            .gap(2)
            .children(|ui| {
                if node.has_children {
                    let chev = ui
                        .button(if expanded { "▾" } else { "▸" })
                        .ghost()
                        .small()
                        .w(18.0)
                        .response();
                    chev_clicked = chev.clicked();
                } else {
                    ui.column().w(18.0);
                }
                let btn = ui.button(node.label.as_str()).small().w_fill();
                let btn = if selected { btn.primary() } else { btn.ghost() };
                let r = btn.tooltip(node.full_path.clone()).response();
                row_clicked = r.clicked();
            });
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        if chev_clicked {
            if st.expanded_tree.contains(&key) {
                st.expanded_tree.remove(&key);
            } else {
                st.expanded_tree.insert(key.clone());
            }
        }
        if row_clicked {
            if let Some(target) = st.request_navigate(node.full_path.clone()) {
                fm_do_list(st, backend, shell_id, target);
            }
        }
    }
}

fn render_right_pane(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &BackendHandle,
    win_h: f32,
    copy_toast: &mut Option<&'static str>,
    open_zip: &mut Option<(ZipModalMode, String)>,
    open_transfers_drawer: &mut bool,
) {
    ui.column().fill().gap(0).children(|ui| {
        // Navigation / breadcrumb bar.
        workbench_toolbar(ui, palette, |ui| {
            ui.row()
                .fill()
                .items_center()
                .px(8)
                .gap(4)
                .children(|ui| {
                    let st = state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id);
                    let loading = st.pending_list.is_some();
                    let modal_open = st.create_modal.is_some()
                        || st.rename_target.is_some()
                        || st.delete_confirm_path.is_some()
                        || st.properties_entry.is_some();

                    if ui
                        .button(if st.show_tree { "◧" } else { "▢" })
                        .ghost()
                        .small()
                        .w(24.0)
                        .tooltip(if st.show_tree {
                            "隐藏左侧目录树"
                        } else {
                            "显示左侧目录树"
                        })
                        .clicked()
                    {
                        st.show_tree = !st.show_tree;
                    }
                    if ui
                        .button("←")
                        .ghost()
                        .small()
                        .w(24.0)
                        .disabled(st.nav_history.is_empty())
                        .tooltip("后退")
                        .clicked()
                    {
                        if let Some(prev) = st.nav_history.pop() {
                            fm_do_list(st, backend, shell_id, prev);
                        }
                    }
                    if ui
                        .button("↑")
                        .ghost()
                        .small()
                        .w(24.0)
                        .tooltip("返回上级目录")
                        .clicked()
                    {
                        let parent = parent_remote_path(&st.current_path);
                        if parent != st.current_path {
                            if let Some(target) = st.request_navigate(parent) {
                                fm_do_list(st, backend, shell_id, target);
                            }
                        }
                    }
                    if ui
                        .button("↻")
                        .ghost()
                        .small()
                        .w(24.0)
                        .tooltip("刷新当前目录")
                        .clicked()
                    {
                        let cur = st.current_path.clone();
                        if let Some(target) = st.request_navigate(cur) {
                            fm_do_list(st, backend, shell_id, target);
                        }
                    }
                    ui.vertical_separator();

                    if st.editing_path_bar {
                        let focus_req = st.focus_path_bar;
                        let resp = ui
                            .text_input(&mut st.path_input)
                            .mono()
                            .small()
                            .w_fill()
                            .placeholder("输入远程路径，Enter 跳转，Esc 取消")
                            .response();
                        if focus_req {
                            ui.focus(&resp);
                            st.focus_path_bar = false;
                        }
                        if ui.key_pressed(Key::Escape) {
                            st.path_input = st.current_path.clone();
                            st.editing_path_bar = false;
                        } else if resp.submitted() {
                            let target = st.path_input.trim().to_string();
                            st.editing_path_bar = false;
                            if let Some(next) = st.request_navigate(target) {
                                fm_do_list(st, backend, shell_id, next);
                            }
                        }
                    } else {
                        let segs = breadcrumb_segments(&st.current_path);
                        let visible: Vec<(String, Option<String>)> = if segs.len() > 6 {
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
                        ui.row()
                            .h_fill()
                            .w_fill()
                            .items_center()
                            .gap(1)
                            .children(|ui| {
                                let mut target_nav: Option<String> = None;
                                for (lbl, target) in visible {
                                    match target {
                                        Some(target) => {
                                            let is_cur = target == st.current_path;
                                            let btn = ui.button(lbl).small();
                                            let btn = if is_cur { btn.primary() } else { btn.ghost() };
                                            if btn.tooltip(target.clone()).clicked() && !is_cur {
                                                target_nav = Some(target);
                                            }
                                        }
                                        None => {
                                            ui.text("…").text_sm().muted();
                                        }
                                    }
                                }
                                ui.spacer();
                                if ui
                                    .button("✎")
                                    .ghost()
                                    .small()
                                    .w(24.0)
                                    .tooltip("点击输入路径 (Ctrl+L)")
                                    .clicked()
                                {
                                    st.editing_path_bar = true;
                                    st.path_input = st.current_path.clone();
                                    st.focus_path_bar = true;
                                }
                                if let Some(target) = target_nav {
                                    if let Some(next) = st.request_navigate(target) {
                                        fm_do_list(st, backend, shell_id, next);
                                    }
                                }
                            });
                    }

                    let focus_filter = st.focus_filter_bar;
                    let filter_resp = ui
                        .text_input(&mut st.filter_text)
                        .small()
                        .w(136.0)
                        .placeholder("过滤文件名 (Ctrl+F)")
                        .response();
                    if focus_filter {
                        ui.focus(&filter_resp);
                        st.focus_filter_bar = false;
                    }
                    if !st.filter_text.is_empty()
                        && ui
                            .button("×")
                            .ghost()
                            .small()
                            .w(22.0)
                            .tooltip("清除过滤")
                            .clicked()
                    {
                        st.filter_text.clear();
                    }
                    if loading {
                        ui.spinner();
                        if ui.button("取消").outline().small().clicked() {
                            st.pending_list = None;
                            st.op_started_at = None;
                        }
                    }
                    let _ = modal_open;
                });
        });

        // Action bar.
        components::toolbar_strip(ui, palette, |ui| {
            ui.row()
                .fill()
                .items_center()
                .px(8)
                .gap(4)
                .children(|ui| {
                    let st = state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id);
                    let sel_entry = st
                        .selected_path
                        .as_ref()
                        .and_then(|p| st.entries.iter().find(|e| e.path == *p).cloned());
                    let has_sel = sel_entry.is_some();
                    let has_file = sel_entry.as_ref().is_some_and(|e| !e.is_dir);
                    let current_path = st.current_path.clone();
                    let sel_path = st.selected_path.clone();

                    if ui.button("上传").outline().small().clicked() {
                        ui.show_file_dialog(UPLOAD_PICK_KEY, FileDialog::open_file());
                    }
                    if ui
                        .button("下载")
                        .outline()
                        .small()
                        .disabled(!has_file)
                        .clicked()
                    {
                        if let Some(sel) = sel_path.clone() {
                            let fname = sel
                                .rsplit(['/', '\\'])
                                .next()
                                .unwrap_or("download.bin")
                                .to_string();
                            st.download_pick = Some((sel, fname));
                        }
                    }
                    let new_resp = ui.button("新建 ▼").outline().small().response();
                    ui.popover(&new_resp).children(|ui| {
                        ui.column().w(150.0).gap(2).children(|ui| {
                            if ui.menu_item("新建文件").clicked() {
                                st.create_modal = Some(CreateModalKind::NewFile);
                                st.create_name_input.clear();
                                st.create_file_content.clear();
                                ui.open_dialog(CREATE_DIALOG_KEY);
                            }
                            if ui.menu_item("新建目录").clicked() {
                                st.create_modal = Some(CreateModalKind::Mkdir);
                                st.create_name_input.clear();
                                ui.open_dialog(CREATE_DIALOG_KEY);
                            }
                        });
                    });
                    ui.vertical_separator();
                    if ui
                        .button("编辑")
                        .outline()
                        .small()
                        .disabled(!has_file)
                        .clicked()
                    {
                        if let Some(sel) = sel_path.clone() {
                            fm_do_read(st, backend, shell_id, sel);
                        }
                    }
                    if ui
                        .button("删除")
                        .outline()
                        .small()
                        .disabled(!has_sel)
                        .clicked()
                    {
                        if let Some(sel) = sel_path.clone() {
                            st.delete_confirm_path = Some(sel);
                            ui.open_dialog(DELETE_DIALOG_KEY);
                        }
                    }
                    if ui
                        .button("属性")
                        .outline()
                        .small()
                        .disabled(!has_sel)
                        .clicked()
                    {
                        if let Some(entry) = sel_entry.clone() {
                            open_properties_dialog(st, &entry);
                            ui.open_dialog(PROP_DIALOG_KEY);
                        }
                    }
                    ui.vertical_separator();
                    let more_resp = ui.button("更多 ▼").outline().small().response();
                    ui.popover(&more_resp).children(|ui| {
                        ui.column().w(170.0).gap(2).children(|ui| {
                            if ui
                                .menu_item("重命名 (F2)")
                                .disabled(!has_sel)
                                .clicked()
                            {
                                if let Some(sel) = sel_path.clone() {
                                    st.rename_new_name = sel
                                        .rsplit(['/', '\\'])
                                        .next()
                                        .unwrap_or("")
                                        .to_string();
                                    st.rename_target = Some(sel);
                                    ui.open_dialog(RENAME_DIALOG_KEY);
                                }
                            }
                            if ui.menu_item("复制路径").disabled(!has_sel).clicked() {
                                if let Some(sel) = sel_path.clone() {
                                    ui.copy_text(sel);
                                    *copy_toast = Some("已复制绝对路径");
                                }
                            }
                            ui.menu_separator();
                            if ui.menu_item("压缩").clicked() {
                                let target = sel_path.clone().unwrap_or(current_path.clone());
                                *open_zip = Some((ZipModalMode::Compress, target));
                            }
                            if ui.menu_item("查看压缩包").clicked() {
                                let target = sel_path
                                    .clone()
                                    .unwrap_or_else(|| "/tmp/archive.zip".to_string());
                                *open_zip = Some((ZipModalMode::Inspect, target));
                            }
                            if sel_entry
                                .as_ref()
                                .is_some_and(|e| e.name.to_ascii_lowercase().ends_with(".zip"))
                                && ui.menu_item("解压 Zip").clicked()
                            {
                                if let Some(sel) = sel_path.clone() {
                                    *open_zip = Some((ZipModalMode::Extract, sel));
                                }
                            }
                            ui.menu_separator();
                            if ui.menu_item("传输队列").clicked() {
                                *open_transfers_drawer = true;
                            }
                        });
                    });
                    ui.spacer();
                    if ui.button("刷新").outline().small().clicked() {
                        if let Some(target) = st.request_navigate(current_path) {
                            fm_do_list(st, backend, shell_id, target);
                        }
                    }
                });
        });

        // Filter + sort entries.
        let q = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .filter_text
            .trim()
            .to_ascii_lowercase();
        let (sort_col, sort_asc) = {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            (st.sort_col, st.sort_asc)
        };
        let mut filtered: Vec<FileEntry> = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .entries
            .iter()
            .filter(|e| q.is_empty() || e.name.to_ascii_lowercase().contains(&q))
            .cloned()
            .collect();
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
                FileSortCol::Modified => {
                    entry_modified_sort_key(a).cmp(&entry_modified_sort_key(b))
                }
            };
            if sort_asc {
                ord
            } else {
                ord.reverse()
            }
        });

        let selected_path = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .selected_path
            .clone();
        let mut selected_row: Option<usize> = selected_path
            .as_deref()
            .and_then(|p| filtered.iter().position(|e| e.path == p));
        let selected_before = selected_row;

        let table_h = (win_h - 190.0).max(140.0);
        if filtered.is_empty() {
            wb_empty_table_hint(
                ui,
                palette,
                if q.is_empty() {
                    "目录为空"
                } else {
                    "无匹配的文件或目录"
                },
            );
        } else {
            let columns = [
                TableColumn::new("名称").w_fill().sortable(),
                TableColumn::new("大小").w(96.0).sortable(),
                TableColumn::new("修改时间").w(148.0).sortable(),
                TableColumn::new("权限").w(84.0),
            ];
            let sort_index = match sort_col {
                FileSortCol::Name => 0,
                FileSortCol::Size => 1,
                FileSortCol::Modified => 2,
            };
            let mut sort: Option<Sort> = Some(if sort_asc {
                Sort::ascending(sort_index)
            } else {
                Sort::descending(sort_index)
            });
            let table = ui
                .table(&columns, filtered.len())
                .row_height(26.0)
                .h(table_h)
                .selected(&mut selected_row)
                .sort(&mut sort)
                .show(|row, idx| {
                    let entry = &filtered[idx];
                    let row_resp = row.response();
                    if row_resp.double_clicked() {
                        if entry.is_dir {
                            let st = state
                                .workbench_store
                                .get_or_default::<FileManagerState>(shell_id);
                            if let Some(target) = st.request_navigate(entry.path.clone()) {
                                fm_do_list(st, backend, shell_id, target);
                            }
                        } else {
                            let st = state
                                .workbench_store
                                .get_or_default::<FileManagerState>(shell_id);
                            fm_do_read(st, backend, shell_id, entry.path.clone());
                        }
                    }
                    row.cell(|ui| {
                        ui.context_menu(&row_resp).children(|ui| {
                            let st = state
                                .workbench_store
                                .get_or_default::<FileManagerState>(shell_id);
                            if entry.is_dir {
                                if ui.menu_item("打开目录").clicked() {
                                    if let Some(target) = st.request_navigate(entry.path.clone())
                                    {
                                        fm_do_list(st, backend, shell_id, target);
                                    }
                                }
                            } else {
                                if ui.menu_item("编辑").clicked() {
                                    fm_do_read(st, backend, shell_id, entry.path.clone());
                                }
                                if ui.menu_item("下载").clicked() {
                                    st.download_pick =
                                        Some((entry.path.clone(), entry.name.clone()));
                                }
                            }
                            ui.menu_separator();
                            if ui.menu_item("上传").clicked() {
                                ui.show_file_dialog(UPLOAD_PICK_KEY, FileDialog::open_file());
                            }
                            if ui.menu_item("新建文件").clicked() {
                                st.create_modal = Some(CreateModalKind::NewFile);
                                st.create_name_input.clear();
                                st.create_file_content.clear();
                                ui.open_dialog(CREATE_DIALOG_KEY);
                            }
                            if ui.menu_item("新建目录").clicked() {
                                st.create_modal = Some(CreateModalKind::Mkdir);
                                st.create_name_input.clear();
                                ui.open_dialog(CREATE_DIALOG_KEY);
                            }
                            ui.menu_separator();
                            if ui.menu_item("重命名").clicked() {
                                st.rename_new_name = entry.name.clone();
                                st.rename_target = Some(entry.path.clone());
                                ui.open_dialog(RENAME_DIALOG_KEY);
                            }
                            if ui.menu_item("复制路径").clicked() {
                                ui.copy_text(entry.path.clone());
                                *copy_toast = Some("已复制绝对路径");
                            }
                            if ui.menu_item("属性").clicked() {
                                open_properties_dialog(st, entry);
                                ui.open_dialog(PROP_DIALOG_KEY);
                            }
                            ui.menu_separator();
                            if entry.name.to_ascii_lowercase().ends_with(".zip") {
                                if ui.menu_item("查看压缩包").clicked() {
                                    *open_zip =
                                        Some((ZipModalMode::Inspect, entry.path.clone()));
                                }
                                if ui.menu_item("解压 Zip").clicked() {
                                    *open_zip =
                                        Some((ZipModalMode::Extract, entry.path.clone()));
                                }
                            } else {
                                if ui.menu_item("压缩").clicked() {
                                    *open_zip =
                                        Some((ZipModalMode::Compress, entry.path.clone()));
                                }
                                if ui.menu_item("查看压缩包").clicked() {
                                    *open_zip =
                                        Some((ZipModalMode::Inspect, entry.path.clone()));
                                }
                            }
                            if ui.menu_item("传输队列").clicked() {
                                *open_transfers_drawer = true;
                            }
                            if ui.menu_item("删除").danger().clicked() {
                                st.delete_confirm_path = Some(entry.path.clone());
                                ui.open_dialog(DELETE_DIALOG_KEY);
                            }
                        });
                        ui.text(if entry.is_dir {
                            format!("▸ {}", entry.name)
                        } else {
                            entry.name.clone()
                        })
                        .text_sm()
                        .truncate()
                        .tooltip(entry.path.clone());
                    });
                    row.text(if entry.is_dir {
                        "-".to_string()
                    } else {
                        format_bytes(entry.size)
                    })
                    .text_sm()
                    .muted();
                    row.text(entry_modified_display(entry))
                        .text_sm()
                        .muted()
                        .truncate();
                    row.text(
                        entry
                            .permission
                            .clone()
                            .filter(|p| !p.trim().is_empty())
                            .unwrap_or_else(|| "-".to_string()),
                    )
                    .mono()
                    .text_sm();
                });
            if table.sort_changed() {
                if let Some(s) = sort {
                    let col = match s.column {
                        0 => FileSortCol::Name,
                        1 => FileSortCol::Size,
                        _ => FileSortCol::Modified,
                    };
                    let st = state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id);
                    st.sort_col = col;
                    st.sort_asc = s.direction == SortDirection::Ascending;
                }
            }
        }
        if selected_row != selected_before {
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            if let Some(i) = selected_row {
                if let Some(e) = filtered.get(i) {
                    st.selected_path = Some(e.path.clone());
                }
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_inline_editor(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &BackendHandle,
    shell_encoding: TextEncoding,
    copy_toast: &mut Option<&'static str>,
    open_transfers_drawer: &mut bool,
) {
    let _ = open_transfers_drawer;
    let edit_path = state
        .workbench_store
        .get_or_default::<FileManagerState>(shell_id)
        .preview_path
        .clone();
    let Some(edit_path) = edit_path else {
        return;
    };
    let file_name = edit_path
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(edit_path.as_str())
        .to_string();

    ui.column().fill().gap(0).children(|ui| {
        // Editor header.
        workbench_toolbar(ui, palette, |ui| {
            ui.row()
                .fill()
                .items_center()
                .px(8)
                .gap(6)
                .children(|ui| {
                    let st = state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id);
                    let active_enc = st.preview_encoding.unwrap_or(shell_encoding);
                    if ui
                        .button(if st.show_tree { "◧" } else { "▢" })
                        .ghost()
                        .small()
                        .w(24.0)
                        .clicked()
                    {
                        st.show_tree = !st.show_tree;
                    }
                    ui.text(file_name.as_str())
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.text_primary)
                        .tooltip(edit_path.clone());
                    if st.preview_dirty {
                        ui.row().size(6.0, 6.0).rounded_full().bg(palette.warning);
                        components::status_badge(ui, "未保存", BadgeTone::Warning);
                    }
                    if st.preview_is_binary {
                        components::status_badge(ui, "二进制只读", BadgeTone::Neutral);
                        if st.preview_raw_bytes.len() > BINARY_HEX_PREVIEW_BYTES {
                            let label = if st.preview_hex_full {
                                "仅显示前 4 KB"
                            } else {
                                "显示全部十六进制"
                            };
                            if ui
                                .button(label)
                                .outline()
                                .small()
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
                        components::status_badge(ui, "仅读取前 5 MB（只读）", BadgeTone::Warning);
                    }
                    if st.pending_read.is_some() || st.pending_write.is_some() {
                        ui.spinner();
                    }
                    ui.spacer();
                    let mut chosen_enc = active_enc;
                    let enc_opts = [
                        (TextEncoding::Auto, "Auto"),
                        (TextEncoding::Utf8, "UTF-8"),
                        (TextEncoding::Gbk, "GBK"),
                        (TextEncoding::Gb2312, "GB2312"),
                    ];
                    ui.select(&mut chosen_enc, &enc_opts).w(84.0).small();
                    if chosen_enc != active_enc {
                        st.redecode_preview(chosen_enc);
                    }
                    if ui
                        .button("查找")
                        .outline()
                        .small()
                        .tooltip("查找 (Ctrl+F)")
                        .clicked()
                    {
                        st.editor_find_open = !st.editor_find_open;
                        if st.editor_find_open {
                            st.focus_editor_find = true;
                        }
                    }
                    if ui
                        .button("复制")
                        .outline()
                        .small()
                        .clicked()
                    {
                        ui.copy_text(st.preview_text.clone());
                        *copy_toast = Some("已复制文件内容");
                    }
                    if ui.button("重载").outline().small().clicked() {
                        if st.preview_dirty {
                            st.dirty_guard_action = Some(DirtyGuardAction::ReloadEditor);
                        } else {
                            fm_do_read(st, backend, shell_id, edit_path.clone());
                        }
                    }
                    if ui
                        .button(if st.preview_dirty {
                            "保存修改"
                        } else {
                            "保存"
                        })
                        .primary()
                        .small()
                        .disabled(
                            st.preview_is_binary
                                || st.preview_truncated
                                || st.pending_write.is_some(),
                        )
                        .tooltip("Ctrl+S 保存")
                        .clicked()
                    {
                        fm_do_write(st, backend, shell_id, edit_path.clone());
                    }
                    if ui
                        .button("×")
                        .ghost()
                        .small()
                        .w(22.0)
                        .tooltip("关闭编辑器 (Esc)")
                        .clicked()
                    {
                        st.request_close_editor();
                    }
                });
        });
        components::hline(ui, palette);

        let dirty_guard = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .dirty_guard_action
            .clone();
        if let Some(pending_action) = dirty_guard {
            let mut save_then = false;
            let mut cancel = false;
            let mut discard = false;
            ui.column()
                .w_fill()
                .bg(palette.warning_soft)
                .px(10)
                .py(4)
                .children(|ui| {
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        let st = state
                            .workbench_store
                            .get_or_default::<FileManagerState>(shell_id);
                        ui.text("当前文件有未保存修改，继续操作将丢失更改")
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_primary)
                            .truncate()
                            .w_fill();
                        let can_save = !st.preview_is_binary
                            && !st.preview_truncated
                            && st.pending_write.is_none();
                        if ui
                            .button("先保存")
                            .primary()
                            .small()
                            .disabled(!can_save)
                            .clicked()
                        {
                            save_then = true;
                        }
                        if ui.button("取消").outline().small().clicked() {
                            cancel = true;
                        }
                        if ui
                            .button("放弃未保存修改")
                            .danger()
                            .small()
                            .clicked()
                        {
                            discard = true;
                        }
                    });
                });
            components::hline(ui, palette);
            let st = state
                .workbench_store
                .get_or_default::<FileManagerState>(shell_id);
            if save_then {
                st.dirty_guard_action = None;
                st.pending_save_then = Some(pending_action);
                fm_do_write(st, backend, shell_id, edit_path.clone());
            } else if cancel {
                st.dirty_guard_action = None;
            } else if discard {
                let mut nav = None;
                let mut read = None;
                st.apply_dirty_guard_action(pending_action, &mut nav, &mut read);
                if let Some(target) = nav {
                    fm_do_list(st, backend, shell_id, target);
                } else if let Some(path) = read {
                    fm_do_read(st, backend, shell_id, path);
                }
            }
        }

        // Inline find bar.
        let find_open = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .editor_find_open;
        if find_open {
            ui.column()
                .w_fill()
                .bg(palette.bg_elevated)
                .px(8)
                .py(3)
                .children(|ui| {
                    let st = state
                        .workbench_store
                        .get_or_default::<FileManagerState>(shell_id);
                    let matches = find_editor_matches(&st.preview_text, &st.editor_find_query);
                    if !matches.is_empty() {
                        st.editor_find_match_idx %= matches.len();
                    } else {
                        st.editor_find_match_idx = 0;
                    }
                    let focus_req = st.focus_editor_find;
                    let find_resp = ui
                        .text_input(&mut st.editor_find_query)
                        .mono()
                        .small()
                        .w(200.0)
                        .placeholder("查找内容...")
                        .response();
                    if focus_req {
                        ui.focus(&find_resp);
                        st.focus_editor_find = false;
                    }
                    if find_resp.changed() {
                        st.editor_find_match_idx = 0;
                    }
                    if find_resp.focused() && ui.key_pressed(Key::Enter) && !matches.is_empty() {
                        st.editor_find_match_idx =
                            (st.editor_find_match_idx + 1) % matches.len();
                    }
                    if ui
                        .button("↑")
                        .ghost()
                        .small()
                        .disabled(matches.is_empty())
                        .clicked()
                    {
                        st.editor_find_match_idx = if st.editor_find_match_idx == 0 {
                            matches.len().saturating_sub(1)
                        } else {
                            st.editor_find_match_idx - 1
                        };
                    }
                    if ui
                        .button("↓")
                        .ghost()
                        .small()
                        .disabled(matches.is_empty())
                        .clicked()
                    {
                        st.editor_find_match_idx =
                            (st.editor_find_match_idx + 1) % matches.len().max(1);
                    }
                    if st.editor_find_query.trim().is_empty() {
                        ui.text("输入关键词查找")
                            .text_sm()
                            .text_color(palette.text_muted);
                    } else if matches.is_empty() {
                        ui.text("0 / 0 无匹配")
                            .mono()
                            .text_sm()
                            .text_color(palette.danger);
                    } else {
                        let (line_no, col_no) = matches[st.editor_find_match_idx];
                        ui.text(format!(
                            "{}/{} · 第 {line_no} 行, 第 {col_no} 列",
                            st.editor_find_match_idx + 1,
                            matches.len()
                        ))
                        .mono()
                        .text_sm()
                        .text_color(palette.text_primary);
                        if let Some(snippet) = st.preview_text.lines().nth(line_no - 1) {
                            ui.text(snippet.trim())
                                .mono()
                                .text_sm()
                                .muted()
                                .truncate()
                                .w_fill();
                        }
                    }
                    ui.spacer();
                    if ui
                        .button("×")
                        .ghost()
                        .small()
                        .w(22.0)
                        .tooltip("关闭查找 (Esc)")
                        .clicked()
                    {
                        st.editor_find_open = false;
                    }
                });
            components::hline(ui, palette);
        }

        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        let editable = !st.preview_is_binary && !st.preview_truncated;
        let preview_lang = st
            .preview_path
            .as_deref()
            .map(CodeLang::detect)
            .unwrap_or(CodeLang::Auto);
        ui.column()
            .fill()
            .bg(palette.code_bg)
            .children(|ui| {
                let changed = code_editor::render(
                    ui,
                    palette,
                    &format!("fm_editor_{shell_id}"),
                    &mut st.preview_text,
                    preview_lang,
                    editable,
                    true,
                    true,
                    "",
                );
                if editable && changed {
                    st.preview_dirty = true;
                }
            });
    });
}

fn render_bottom_status_bar(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    shell_encoding: TextEncoding,
    cancel_xfer_id: &mut Option<String>,
    open_transfers_drawer: &mut bool,
) {
    let active_xfers: Vec<FileTransferRecord> = state
        .transfers
        .iter()
        .filter(|t| {
            t.shell_id == shell_id
                && (t.status.eq_ignore_ascii_case("running")
                    || t.status.eq_ignore_ascii_case("queued"))
        })
        .cloned()
        .collect();

    let (left_summary, selected_path) = {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        if st.preview_path.is_some() {
            let lines = st.preview_text.lines().count().max(1);
            let enc = st.preview_encoding.unwrap_or(shell_encoding);
            (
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
                format!(
                    "{file_count} 文件 · {dir_count} 目录 · 总大小 {}",
                    format_bytes(total_bytes)
                ),
                st.selected_path.clone(),
            )
        }
    };

    components::hline(ui, palette);
    ui.column()
        .w_fill()
        .h(22.0)
        .bg(palette.bg_elevated)
        .px(8)
        .children(|ui| {
            ui.row().fill().items_center().gap(6).children(|ui| {
                ui.text(left_summary)
                    .text_sm()
                    .text_color(palette.text_muted);
                ui.spacer();
                if let Some(xfer) = active_xfers.first() {
                    let frac = if xfer.bytes_total > 0 {
                        (xfer.bytes_done as f32 / xfer.bytes_total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let pct = (frac * 100.0).round() as u32;
                    if ui
                        .button("×")
                        .ghost()
                        .small()
                        .w(20.0)
                        .tooltip("取消当前传输")
                        .clicked()
                    {
                        *cancel_xfer_id = Some(xfer.id.clone());
                    }
                    let arrow = if xfer.direction.eq_ignore_ascii_case("upload") {
                        "↑"
                    } else {
                        "↓"
                    };
                    if ui
                        .button(format!("{arrow} {} · {pct}%", xfer.local_name))
                        .ghost()
                        .small()
                        .tooltip(format!(
                            "{} {} ({}/{}) — 点击打开传输队列",
                            xfer.direction,
                            xfer.local_name,
                            format_bytes(xfer.bytes_done),
                            format_bytes(xfer.bytes_total)
                        ))
                        .clicked()
                    {
                        *open_transfers_drawer = true;
                    }
                    if active_xfers.len() > 1
                        && ui
                            .button(format!("+{}", active_xfers.len() - 1))
                            .ghost()
                            .small()
                            .clicked()
                    {
                        *open_transfers_drawer = true;
                    }
                } else if let Some(sel) = selected_path {
                    ui.text(format!("已选: {sel}"))
                        .mono()
                        .text_sm()
                        .text_color(palette.text_muted)
                        .truncate();
                } else {
                    ui.text("支持拖拽本地文件上传")
                        .text_sm()
                        .text_color(palette.text_muted);
                }
            });
        });
}

fn render_properties_dialog(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &BackendHandle,
    copy_toast: &mut Option<&'static str>,
) {
    let entry = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .and_then(|s| s.properties_entry.clone());
    let Some(entry) = entry else {
        return;
    };
    if !ui.is_dialog_open(PROP_DIALOG_KEY) {
        ui.open_dialog(PROP_DIALOG_KEY);
    }
    let mut close = false;
    let mut attr_request: Option<(String, String, String)> = None;
    ui.dialog(PROP_DIALOG_KEY)
        .title("文件属性")
        .children(|ui| {
            ui.column().w(420.0).gap(6).children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id);
                ui.row().w_fill().gap(8).children(|ui| {
                    ui.text("名称:").w(96.0).text_sm().muted();
                    ui.text(entry.name.as_str()).mono().text_sm();
                });
                ui.row().w_fill().gap(8).children(|ui| {
                    ui.text("绝对路径:").w(96.0).text_sm().muted();
                    ui.text(entry.path.as_str())
                        .mono()
                        .text_sm()
                        .truncate()
                        .w_fill()
                        .tooltip(entry.path.clone());
                });
                ui.row().w_fill().gap(8).children(|ui| {
                    ui.text("类型:").w(96.0).text_sm().muted();
                    ui.text(if entry.is_dir { "目录" } else { "文件" })
                        .text_sm();
                });
                ui.row().w_fill().gap(8).children(|ui| {
                    ui.text("大小:").w(96.0).text_sm().muted();
                    ui.text(if entry.is_dir {
                        "-".to_string()
                    } else {
                        format!("{} ({} 字节)", format_bytes(entry.size), entry.size)
                    })
                    .text_sm();
                });
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text("文件权限:").w(96.0).text_sm().muted();
                    ui.text_input(&mut st.properties_permission_input)
                        .mono()
                        .small()
                        .w(110.0)
                        .placeholder("RWX");
                    if ui
                        .button("修改")
                        .outline()
                        .small()
                        .disabled(st.pending_prop_attr.is_some())
                        .clicked()
                    {
                        attr_request = Some((
                            entry.path.clone(),
                            "fileBasicAttr".to_string(),
                            st.properties_permission_input.trim().to_string(),
                        ));
                    }
                });
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text("修改时间:").w(96.0).text_sm().muted();
                    ui.text_input(&mut st.properties_time_input)
                        .mono()
                        .small()
                        .w(190.0)
                        .placeholder("yyyy-MM-dd HH:mm:ss");
                    if ui
                        .button("修改")
                        .outline()
                        .small()
                        .disabled(st.pending_prop_attr.is_some())
                        .clicked()
                    {
                        attr_request = Some((
                            entry.path.clone(),
                            "fileTimeAttr".to_string(),
                            st.properties_time_input.trim().to_string(),
                        ));
                    }
                });
                if st.pending_prop_attr.is_some() {
                    ui.row().items_center().gap(6).children(|ui| {
                        ui.spinner();
                        ui.text("正在修改文件属性...")
                            .text_sm()
                            .text_color(palette.text_muted);
                    });
                }
                components::hline(ui, palette);
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    if ui.button("复制路径").outline().small().clicked() {
                        ui.copy_text(entry.path.clone());
                        *copy_toast = Some("路径已复制到剪贴板");
                    }
                    ui.spacer();
                    if ui.button("关闭").primary().small().clicked() {
                        close = true;
                    }
                });
            });
        });
    if let Some((path, attr_type, attr)) = attr_request {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_prop_attr = Some(backend.set_file_attr(shell_id, path, attr_type, attr));
    }
    if close || ui.dialog_dismissed(PROP_DIALOG_KEY) {
        state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .properties_entry = None;
        ui.close_dialog(PROP_DIALOG_KEY);
    }
}

fn render_create_dialog(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &BackendHandle,
    shell_encoding: TextEncoding,
) {
    let kind = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .and_then(|s| s.create_modal);
    let Some(kind) = kind else {
        return;
    };
    if !ui.is_dialog_open(CREATE_DIALOG_KEY) {
        ui.open_dialog(CREATE_DIALOG_KEY);
    }
    let title = match kind {
        CreateModalKind::Mkdir => "新建目录",
        CreateModalKind::NewFile => "新建文件",
    };
    let mut close = false;
    let mut confirmed = false;
    ui.dialog(CREATE_DIALOG_KEY)
        .title(title)
        .children(|ui| {
            ui.column().w(420.0).gap(6).children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id);
                ui.text(format!("当前目录: {}", st.current_path))
                    .text_sm()
                    .text_color(palette.text_muted);
                let name_resp = ui
                    .text_input(&mut st.create_name_input)
                    .w_fill()
                    .placeholder(match kind {
                        CreateModalKind::Mkdir => "目录名称或完整路径",
                        CreateModalKind::NewFile => "文件名称或完整路径",
                    })
                    .response();
                if kind == CreateModalKind::NewFile {
                    ui.text("文件内容:")
                        .text_sm()
                        .text_color(palette.text_muted);
                    ui.textarea(&mut st.create_file_content)
                        .mono()
                        .multiline(6)
                        .w_fill();
                }
                if kind == CreateModalKind::Mkdir
                    && name_resp.focused()
                    && ui.key_pressed(Key::Enter)
                {
                    confirmed = true;
                }
                components::hline(ui, palette);
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.spacer();
                    if ui.button("取消").outline().small().clicked() {
                        close = true;
                    }
                    if ui.button("确定").primary().small().clicked() {
                        confirmed = true;
                    }
                });
            });
        });
    if confirmed {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        let raw = st.create_name_input.trim().to_string();
        if !raw.is_empty() {
            let full = if raw.starts_with('/') || raw.contains(':') {
                raw
            } else {
                join_remote_path(&st.current_path, &raw)
            };
            st.op_started_at = Some(Instant::now());
            match kind {
                CreateModalKind::Mkdir => {
                    st.pending_mkdir = Some(backend.mkdir(shell_id, full));
                }
                CreateModalKind::NewFile => {
                    let bytes = encode_text(&st.create_file_content, shell_encoding);
                    st.pending_write = Some(backend.write_file(shell_id, full, bytes));
                }
            }
            st.create_modal = None;
            ui.close_dialog(CREATE_DIALOG_KEY);
        }
    } else if close || ui.dialog_dismissed(CREATE_DIALOG_KEY) {
        state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .create_modal = None;
        ui.close_dialog(CREATE_DIALOG_KEY);
    }
}

fn render_rename_dialog(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &BackendHandle,
) {
    let old_path = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .and_then(|s| s.rename_target.clone());
    let Some(old_path) = old_path else {
        return;
    };
    if !ui.is_dialog_open(RENAME_DIALOG_KEY) {
        ui.open_dialog(RENAME_DIALOG_KEY);
    }
    let mut close = false;
    let mut confirmed = false;
    ui.dialog(RENAME_DIALOG_KEY)
        .title("重命名路径")
        .children(|ui| {
            ui.column().w(420.0).gap(6).children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<FileManagerState>(shell_id);
                ui.text(format!("原路径: {old_path}"))
                    .text_sm()
                    .muted();
                let name_resp = ui
                    .text_input(&mut st.rename_new_name)
                    .w_fill()
                    .placeholder("输入新名称或新完整路径")
                    .response();
                if name_resp.focused() && ui.key_pressed(Key::Enter) {
                    confirmed = true;
                }
                components::hline(ui, palette);
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.spacer();
                    if ui.button("取消").outline().small().clicked() {
                        close = true;
                    }
                    if ui.button("确定").primary().small().clicked() {
                        confirmed = true;
                    }
                });
            });
        });
    if confirmed {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        let new_raw = st.rename_new_name.trim().to_string();
        if !new_raw.is_empty() {
            let new_full = if new_raw.starts_with('/') || new_raw.contains(':') {
                new_raw
            } else {
                join_remote_path(&parent_remote_path(&old_path), &new_raw)
            };
            st.op_started_at = Some(Instant::now());
            st.pending_rename = Some(backend.invoke_module(
                shell_id,
                "filemanager",
                build_module_params(
                    "rename",
                    json!({
                        "path": old_path,
                        "oldPath": old_path,
                        "newPath": new_full,
                        "src": old_path,
                        "dst": new_full,
                    }),
                ),
            ));
            st.rename_target = None;
            ui.close_dialog(RENAME_DIALOG_KEY);
        }
    } else if close || ui.dialog_dismissed(RENAME_DIALOG_KEY) {
        state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .rename_target = None;
        ui.close_dialog(RENAME_DIALOG_KEY);
    }
}

fn render_delete_dialog(
    ui: &mut Ui<'_>,
    shell_id: &str,
    palette: &Palette,
    state: &mut DesktopAppState,
    backend: &BackendHandle,
) {
    let target = state
        .workbench_store
        .get::<FileManagerState>(shell_id)
        .and_then(|s| s.delete_confirm_path.clone());
    let Some(target) = target else {
        return;
    };
    if !ui.is_dialog_open(DELETE_DIALOG_KEY) {
        ui.open_dialog(DELETE_DIALOG_KEY);
    }
    let mut close = false;
    let mut confirmed = false;
    ui.dialog(DELETE_DIALOG_KEY)
        .title("确认删除")
        .children(|ui| {
            ui.column().w(420.0).gap(8).children(|ui| {
                ui.text("确认删除以下远端路径（不可恢复）：")
                    .text_sm()
                    .text_color(palette.danger);
                ui.text(target.as_str()).mono().text_sm();
                components::hline(ui, palette);
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.spacer();
                    if ui.button("取消").outline().small().clicked() {
                        close = true;
                    }
                    if ui.button("确认删除").danger().small().clicked() {
                        confirmed = true;
                    }
                });
            });
        });
    if confirmed {
        let st = state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id);
        st.op_started_at = Some(Instant::now());
        st.pending_delete = Some(backend.delete_file(shell_id, target));
        st.delete_confirm_path = None;
        ui.close_dialog(DELETE_DIALOG_KEY);
    } else if close || ui.dialog_dismissed(DELETE_DIALOG_KEY) {
        state
            .workbench_store
            .get_or_default::<FileManagerState>(shell_id)
            .delete_confirm_path = None;
        ui.close_dialog(DELETE_DIALOG_KEY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_path_helpers_handle_unix_and_windows() {
        assert_eq!(normalize_dir_key("/tmp/"), "/tmp");
        assert_eq!(normalize_dir_key("C:\\Windows\\"), "C:\\Windows");
        assert_eq!(normalize_dir_key("C:\\"), "C:\\");
        assert_eq!(parent_remote_path("/var/www/html"), "/var/www");
        assert_eq!(parent_remote_path("/"), "/");
        assert_eq!(parent_remote_path("C:\\Windows\\System32"), "C:\\Windows");
        assert_eq!(parent_remote_path("C:\\"), "C:\\");
        assert_eq!(join_remote_path("/tmp", "a.txt"), "/tmp/a.txt");
        assert_eq!(join_remote_path("/", "a.txt"), "/a.txt");
        assert_eq!(
            join_remote_path("C:\\Windows", "a.txt"),
            "C:\\Windows\\a.txt"
        );
    }

    #[test]
    fn breadcrumb_segments_walk_paths() {
        let unix = breadcrumb_segments("/var/www/html");
        assert_eq!(
            unix,
            vec![
                ("/".to_string(), "/".to_string()),
                ("var".to_string(), "/var".to_string()),
                ("www".to_string(), "/var/www".to_string()),
                ("html".to_string(), "/var/www/html".to_string()),
            ]
        );
        let win = breadcrumb_segments("C:\\Windows\\System32");
        assert_eq!(
            win,
            vec![
                ("C:\\".to_string(), "C:\\".to_string()),
                ("Windows".to_string(), "C:\\Windows".to_string()),
                ("System32".to_string(), "C:\\Windows\\System32".to_string()),
            ]
        );
    }

    #[test]
    fn editor_find_matches_reports_line_and_column() {
        let text = "alpha\nbeta ALPHA\ngamma";
        let matches = find_editor_matches(text, "alpha");
        assert_eq!(matches, vec![(1, 1), (2, 6)]);
    }
}
