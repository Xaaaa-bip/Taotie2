//! TaskManagerTab: Remote host process list, sorting, filtering, safe kill confirmation, and detail view.

use std::cmp::Ordering;
use std::time::Instant;

use egui::{CornerRadius, Margin, RichText, Stroke, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use serde_json::{json, Value};

use crate::backend::{PendingResult, RuntimeKind};
use crate::ui::components::{
    code_block, copy_to_clipboard, danger_button, danger_primary_button, error_banner,
    format_bytes, ghost_button, hline, primary_button, secondary_button, set_table_hovered_row,
    vline,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::theme::{self, metrics};
use crate::ui::workbench::common::{
    build_module_params, pretty_json, take_tab_refresh, wb_empty_table_hint, wb_header_cell,
    wb_sortable_header_cell, wb_table_cell_bg_hover, workbench_table_frame, workbench_toolbar,
};

fn module_display_label(id: &str) -> &str {
    match id {
        "taskmanager" => "通用进程列表",
        "taskmanager_linux" => "Linux 进程",
        "taskmanager_win_x64" => "Windows x64 进程",
        "taskmanager_win_x86" => "Windows x86 进程",
        "process_list" => "轻量进程列表",
        other => other,
    }
}

#[derive(Debug, Clone)]
pub struct ProcessRow {
    pub pid: String,
    pub ppid: String,
    pub name: String,
    pub user: String,
    pub cpu: String,
    pub mem: String,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TaskSortCol {
    #[default]
    Pid,
    Ppid,
    Name,
    User,
    Cpu,
    Mem,
    Detail,
}

struct TaskManagerState {
    initialized: bool,
    user_picked_module: bool,
    module_name: String,
    filter_text: String,
    raw_mode: bool,
    sort_col: TaskSortCol,
    sort_asc: bool,
    processes: Vec<ProcessRow>,
    selected_pid: Option<String>,
    pending_kill: Option<(String, String)>,
    raw_output: String,
    error: Option<String>,
    list_started_at: Option<Instant>,
    kill_started_at: Option<Instant>,
    pending_list: Option<PendingResult<Value>>,
    pending_kill_rpc: Option<PendingResult<Value>>,
}

impl Default for TaskManagerState {
    fn default() -> Self {
        Self {
            initialized: false,
            user_picked_module: false,
            module_name: "taskmanager".to_string(),
            filter_text: String::new(),
            raw_mode: false,
            sort_col: TaskSortCol::Pid,
            sort_asc: true,
            processes: Vec::new(),
            selected_pid: None,
            pending_kill: None,
            raw_output: String::new(),
            error: None,
            list_started_at: None,
            kill_started_at: None,
            pending_list: None,
            pending_kill_rpc: None,
        }
    }
}

fn parse_cpu_value(item: &Value) -> String {
    for key in [
        "cpu",
        "CPU",
        "cpuPercent",
        "cpu_percent",
        "cpuUsage",
        "cpu_usage",
        "%CPU",
        "pcpu",
    ] {
        if let Some(v) = item.get(key) {
            match v {
                Value::String(s) if !s.trim().is_empty() => return s.trim().to_string(),
                Value::Number(n) => {
                    if let Some(f) = n.as_f64() {
                        return format!("{f:.1}%");
                    }
                }
                _ => {}
            }
        }
    }
    for key in ["cpuTime", "cpu_time"] {
        if let Some(v) = item.get(key) {
            match v {
                Value::String(s) if !s.trim().is_empty() => return s.trim().to_string(),
                Value::Number(n) => return n.to_string(),
                _ => {}
            }
        }
    }
    "-".to_string()
}

fn parse_mem_value(item: &Value) -> String {
    for key in ["memPercent", "mem_percent", "%MEM", "pmem"] {
        if let Some(v) = item.get(key) {
            match v {
                Value::String(s) if !s.trim().is_empty() => return s.trim().to_string(),
                Value::Number(n) => {
                    if let Some(f) = n.as_f64() {
                        return format!("{f:.1}%");
                    }
                }
                _ => {}
            }
        }
    }
    for key in [
        "workingSet",
        "working_set",
        "workingSetSize",
        "WorkingSetSize",
        "memoryBytes",
        "memBytes",
        "mem_bytes",
    ] {
        if let Some(v) = item.get(key) {
            match v {
                Value::String(s) if !s.trim().is_empty() => return s.trim().to_string(),
                Value::Number(n) => {
                    if let Some(u) = n.as_u64() {
                        return format_bytes(u);
                    }
                }
                _ => {}
            }
        }
    }
    for key in [
        "mem",
        "MEM",
        "memory",
        "Memory",
        "memUsage",
        "mem_usage",
        "rss",
        "RSS",
        "vmRss",
    ] {
        if let Some(v) = item.get(key) {
            match v {
                Value::String(s) if !s.trim().is_empty() => return s.trim().to_string(),
                Value::Number(n) => {
                    if let Some(u) = n.as_u64() {
                        if u >= 1024 {
                            return format_bytes(u);
                        }
                        return u.to_string();
                    }
                    if let Some(f) = n.as_f64() {
                        return format!("{f:.1}%");
                    }
                }
                _ => {}
            }
        }
    }
    "-".to_string()
}

fn cmd_basename(cmd: &str) -> String {
    let first = cmd.split_whitespace().next().unwrap_or("");
    let trimmed = first.trim_matches('"').trim_matches('\'');
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed).trim();
    if base.is_empty() {
        "-".to_string()
    } else {
        base.to_string()
    }
}

fn parse_csv_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                cur.push('"');
                let _ = chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if c == ',' && !in_quotes {
            fields.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    fields.push(cur.trim().to_string());
    fields
}

fn parse_process_text_lines(raw: &str) -> Vec<ProcessRow> {
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return Vec::new();
    }

    let first_upper = lines[0].to_ascii_uppercase();
    // 1. Linux `ps aux`
    if first_upper.starts_with("USER")
        && first_upper.contains("PID")
        && first_upper.contains("%CPU")
    {
        return lines
            .iter()
            .skip(1)
            .filter_map(|line| {
                let tokens: Vec<&str> = line.split_whitespace().collect();
                if tokens.len() < 11 {
                    return None;
                }
                let detail = tokens[10..].join(" ");
                let name = cmd_basename(&detail);
                let cpu = if tokens[2].ends_with('%') {
                    tokens[2].to_string()
                } else {
                    format!("{}%", tokens[2])
                };
                let mem = if tokens[3].ends_with('%') {
                    tokens[3].to_string()
                } else {
                    format!("{}%", tokens[3])
                };
                Some(ProcessRow {
                    pid: tokens[1].to_string(),
                    ppid: "-".to_string(),
                    name,
                    user: tokens[0].to_string(),
                    cpu,
                    mem,
                    detail,
                })
            })
            .collect();
    }

    // 2. Linux `ps -ef`
    if (first_upper.starts_with("UID") || first_upper.starts_with("USER"))
        && first_upper.contains("PID")
        && first_upper.contains("PPID")
    {
        return lines
            .iter()
            .skip(1)
            .filter_map(|line| {
                let tokens: Vec<&str> = line.split_whitespace().collect();
                if tokens.len() < 8 {
                    return None;
                }
                let detail = tokens[7..].join(" ");
                let name = cmd_basename(&detail);
                Some(ProcessRow {
                    pid: tokens[1].to_string(),
                    ppid: tokens[2].to_string(),
                    name,
                    user: tokens[0].to_string(),
                    cpu: tokens[3].to_string(),
                    mem: "-".to_string(),
                    detail,
                })
            })
            .collect();
    }

    // 3. Windows `tasklist /FO CSV`
    if lines[0].starts_with('"') && lines[0].contains(',') {
        return lines
            .iter()
            .filter_map(|line| {
                let cols = parse_csv_fields(line);
                if cols.len() < 5 {
                    return None;
                }
                if cols[1].is_empty()
                    || cols[1].eq_ignore_ascii_case("PID")
                    || !cols[1].chars().all(|c| c.is_ascii_digit())
                {
                    return None;
                }
                Some(ProcessRow {
                    pid: cols[1].clone(),
                    ppid: "-".to_string(),
                    name: if cols[0].is_empty() {
                        "-".to_string()
                    } else {
                        cols[0].clone()
                    },
                    user: "-".to_string(),
                    cpu: "-".to_string(),
                    mem: if cols[4].is_empty() {
                        "-".to_string()
                    } else {
                        cols[4].clone()
                    },
                    detail: String::new(),
                })
            })
            .collect();
    }

    // 4. Windows tabular `tasklist`
    if let Some(sep_idx) = lines.iter().position(|l| l.starts_with("===")) {
        return lines
            .iter()
            .skip(sep_idx + 1)
            .filter_map(|line| {
                let tokens: Vec<&str> = line.split_whitespace().collect();
                if tokens.len() < 5 {
                    return None;
                }
                let pid_idx = tokens
                    .iter()
                    .enumerate()
                    .skip(1)
                    .find(|(_, tok)| tok.chars().all(|c| c.is_ascii_digit()))?
                    .0;
                let name = tokens[..pid_idx].join(" ");
                let pid = tokens[pid_idx].to_string();
                let mem = if tokens.len() >= pid_idx + 4 {
                    tokens[pid_idx + 3..].join(" ")
                } else {
                    "-".to_string()
                };
                Some(ProcessRow {
                    pid,
                    ppid: "-".to_string(),
                    name,
                    user: "-".to_string(),
                    cpu: "-".to_string(),
                    mem,
                    detail: String::new(),
                })
            })
            .collect();
    }

    Vec::new()
}

pub fn parse_processes(val: &Value) -> Vec<ProcessRow> {
    let arr = val
        .as_array()
        .or_else(|| val.get("processes").and_then(Value::as_array))
        .or_else(|| val.get("data").and_then(Value::as_array))
        .or_else(|| val.get("list").and_then(Value::as_array))
        .or_else(|| val.get("items").and_then(Value::as_array));

    if let Some(items) = arr {
        if !items.is_empty() && items.iter().all(Value::is_string) {
            let joined = items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n");
            return parse_process_text_lines(&joined);
        }
        return items
            .iter()
            .map(|item| {
                let scalar = |keys: &[&str]| -> String {
                    for key in keys {
                        if let Some(v) = item.get(*key) {
                            let txt = match v {
                                Value::String(s) => s.trim().to_string(),
                                Value::Null => String::new(),
                                other => other.to_string(),
                            };
                            if !txt.is_empty() {
                                return txt;
                            }
                        }
                    }
                    "-".to_string()
                };
                let text = |keys: &[&str]| -> String {
                    for key in keys {
                        if let Some(s) = item
                            .get(*key)
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                        {
                            return s.to_string();
                        }
                    }
                    String::new()
                };
                let pid = scalar(&["pid", "PID", "processId", "process_id", "id"]);
                let ppid = scalar(&[
                    "ppid",
                    "PPID",
                    "parentPid",
                    "parent_pid",
                    "parentProcessId",
                    "parentProcessID",
                    "ParentProcessId",
                ]);
                let name = {
                    let n = text(&[
                        "name",
                        "comm",
                        "processName",
                        "ProcessName",
                        "imageName",
                        "ImageName",
                    ]);
                    if n.is_empty() {
                        "-".to_string()
                    } else {
                        n
                    }
                };
                let user = {
                    let u = text(&["user", "owner", "userName", "username", "Owner", "User"]);
                    if u.is_empty() {
                        "-".to_string()
                    } else {
                        u
                    }
                };
                let cpu = parse_cpu_value(item);
                let mem = parse_mem_value(item);
                let detail = text(&[
                    "cmd",
                    "cmdline",
                    "commandLine",
                    "CommandLine",
                    "command",
                    "args",
                    "path",
                    "exe",
                    "executable",
                ]);
                ProcessRow {
                    pid,
                    ppid,
                    name,
                    user,
                    cpu,
                    mem,
                    detail,
                }
            })
            .collect();
    }

    let raw_str = val
        .as_str()
        .or_else(|| val.get("output").and_then(Value::as_str))
        .or_else(|| val.get("stdout").and_then(Value::as_str))
        .or_else(|| val.get("text").and_then(Value::as_str))
        .or_else(|| val.get("raw").and_then(Value::as_str))
        .or_else(|| val.get("data").and_then(Value::as_str))
        .or_else(|| val.get("processes").and_then(Value::as_str));

    raw_str.map(parse_process_text_lines).unwrap_or_default()
}

fn parse_u64_metric(raw: &str) -> Option<u64> {
    let clean: String = raw.trim().chars().filter(|c| *c != ',').collect();
    clean.parse::<u64>().ok()
}

fn parse_cpu_metric(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "-" {
        return None;
    }
    if trimmed.contains(':') {
        let parts: Vec<&str> = trimmed.split(':').collect();
        if parts.len() == 2 || parts.len() == 3 {
            let mut total = 0.0_f64;
            for p in parts {
                let v = p.trim().parse::<f64>().ok()?;
                total = total * 60.0 + v;
            }
            return Some(total);
        }
    }
    let clean = trimmed
        .trim_end_matches('%')
        .trim_end_matches('s')
        .trim()
        .replace(',', "");
    clean.parse::<f64>().ok()
}

fn parse_mem_metric(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "-" {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    let (num_part, mult) = if let Some(s) = upper.strip_suffix('%') {
        (s, 1.0_f64)
    } else if let Some(s) = upper
        .strip_suffix("TIB")
        .or_else(|| upper.strip_suffix("TB"))
        .or_else(|| upper.strip_suffix('T'))
    {
        (s, 1024.0_f64 * 1024.0 * 1024.0 * 1024.0)
    } else if let Some(s) = upper
        .strip_suffix("GIB")
        .or_else(|| upper.strip_suffix("GB"))
        .or_else(|| upper.strip_suffix('G'))
    {
        (s, 1024.0_f64 * 1024.0 * 1024.0)
    } else if let Some(s) = upper
        .strip_suffix("MIB")
        .or_else(|| upper.strip_suffix("MB"))
        .or_else(|| upper.strip_suffix('M'))
    {
        (s, 1024.0_f64 * 1024.0)
    } else if let Some(s) = upper
        .strip_suffix("KIB")
        .or_else(|| upper.strip_suffix("KB"))
        .or_else(|| upper.strip_suffix('K'))
    {
        (s, 1024.0_f64)
    } else if let Some(s) = upper.strip_suffix('B') {
        (s, 1.0_f64)
    } else {
        (upper.as_str(), 1.0_f64)
    };
    let clean = num_part.trim().replace(',', "");
    clean.parse::<f64>().ok().map(|v| v * mult)
}

fn cmp_opt_u64(a: Option<u64>, b: Option<u64>, asc: bool) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => {
            if asc {
                x.cmp(&y)
            } else {
                y.cmp(&x)
            }
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn cmp_opt_f64(a: Option<f64>, b: Option<f64>, asc: bool) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => {
            if asc {
                x.total_cmp(&y)
            } else {
                y.total_cmp(&x)
            }
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn matches_process_filter(row: &ProcessRow, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    if let Some(target_ppid) = query.strip_prefix("ppid:") {
        let target = target_ppid.trim();
        return target.is_empty() || row.ppid.eq_ignore_ascii_case(target);
    }
    row.pid.to_ascii_lowercase().contains(query)
        || row.ppid.to_ascii_lowercase().contains(query)
        || row.name.to_ascii_lowercase().contains(query)
        || row.user.to_ascii_lowercase().contains(query)
        || row.detail.to_ascii_lowercase().contains(query)
}

fn compare_process_rows(a: &ProcessRow, b: &ProcessRow, col: TaskSortCol, asc: bool) -> Ordering {
    let ord = match col {
        TaskSortCol::Pid => cmp_opt_u64(parse_u64_metric(&a.pid), parse_u64_metric(&b.pid), asc),
        TaskSortCol::Ppid => cmp_opt_u64(parse_u64_metric(&a.ppid), parse_u64_metric(&b.ppid), asc),
        TaskSortCol::Name => {
            let cmp = a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase());
            if asc {
                cmp
            } else {
                cmp.reverse()
            }
        }
        TaskSortCol::User => {
            let cmp = a
                .user
                .to_ascii_lowercase()
                .cmp(&b.user.to_ascii_lowercase());
            if asc {
                cmp
            } else {
                cmp.reverse()
            }
        }
        TaskSortCol::Cpu => cmp_opt_f64(parse_cpu_metric(&a.cpu), parse_cpu_metric(&b.cpu), asc),
        TaskSortCol::Mem => cmp_opt_f64(parse_mem_metric(&a.mem), parse_mem_metric(&b.mem), asc),
        TaskSortCol::Detail => {
            let cmp = a
                .detail
                .to_ascii_lowercase()
                .cmp(&b.detail.to_ascii_lowercase());
            if asc {
                cmp
            } else {
                cmp.reverse()
            }
        }
    };
    ord.then_with(|| cmp_opt_u64(parse_u64_metric(&a.pid), parse_u64_metric(&b.pid), true))
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let runtime = state.find_shell(shell_id).map(|s| s.runtime);
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::TaskManager);

    let mut do_refresh = force_refresh;
    let mut kill_pid: Option<String> = None;

    // The bundled `taskmanager` runtime module auto-detects Windows/Linux on the target.
    let java_default = "taskmanager";

    let is_online = matches!(
        state.shell_states.get(shell_id),
        Some(crate::ui::state::TargetConnState::Online { .. })
    );
    {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            st.module_name = match runtime {
                Some(RuntimeKind::NetFramework | RuntimeKind::NetCore) => "taskmanager".to_string(),
                Some(RuntimeKind::Java) => java_default.to_string(),
                _ => "taskmanager".to_string(),
            };
            if is_online {
                do_refresh = true;
            }
        } else if !st.user_picked_module
            && runtime == Some(RuntimeKind::Java)
            && st.module_name != java_default
        {
            st.module_name = java_default.to_string();
            st.error = None;
            if is_online {
                do_refresh = true;
            }
        }
    }

    let mut toast_ok: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;
    {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_list) {
            let ms = st
                .list_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.raw_output = pretty_json(&v);
                    st.processes = parse_processes(&v);
                }
                Err(e) => {
                    let msg = if e.to_string().contains("stream too short for header") {
                        format!(
                            "拉取进程列表失败: {e}（提示：当前服务端可能处于 Mini 模式或未搭载该平台进程模块，可切换模块重试）"
                        )
                    } else {
                        format!("拉取进程列表失败: {e}")
                    };
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_kill_rpc) {
            let ms = st
                .kill_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.raw_output = pretty_json(&v);
                    st.pending_kill = None;
                    if v.get("success").and_then(serde_json::Value::as_bool) == Some(false) {
                        let detail = v
                            .get("error")
                            .and_then(serde_json::Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .or_else(|| {
                                v.get("output")
                                    .and_then(serde_json::Value::as_str)
                                    .filter(|s| !s.trim().is_empty())
                            })
                            .unwrap_or("系统拒绝结束该进程");
                        toast_err = Some(format!("结束进程失败: {}", detail.trim()));
                    } else {
                        toast_ok = Some("已发送结束进程请求".to_string());
                        do_refresh = true;
                    }
                }
                Err(e) => toast_err = Some(format!("结束进程失败: {e}")),
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }

    if let Some(ok) = toast_ok {
        state.toast_success(ok.clone());
        state.push_log(LogLevel::Info, format!("[{shell_id}] {ok}"));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let filter_input_id = egui::Id::new(("tm_filter_input", shell_id));
    let popup_open = ui.memory(|m| m.any_popup_open());
    let focus_filter = ui.input_mut(|i| {
        i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
            || i.consume_key(egui::Modifiers::CTRL, egui::Key::F)
    });
    if focus_filter {
        ui.memory_mut(|m| m.request_focus(filter_input_id));
    }

    // Keyboard shortcuts: Esc cancels inline kill confirmation; Delete opens inline confirmation for selected row.
    {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        if st.pending_kill.is_some()
            && !popup_open
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            st.pending_kill = None;
        } else if !st.raw_mode
            && !popup_open
            && !ui.ctx().wants_keyboard_input()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
        {
            if let Some(proc_item) = st
                .selected_pid
                .as_deref()
                .and_then(|sel_pid| st.processes.iter().find(|r| r.pid == sel_pid))
            {
                st.pending_kill = Some((proc_item.pid.clone(), proc_item.name.clone()));
            }
        }
    }

    let mut copy_json_toast = false;
    let mut cancel_list = false;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        let loading = st.pending_list.is_some();
        let query_lower = st.filter_text.trim().to_ascii_lowercase();
        let matched_count = if query_lower.is_empty() {
            st.processes.len()
        } else {
            st.processes
                .iter()
                .filter(|r| matches_process_filter(r, &query_lower))
                .count()
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("模块:")
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
            egui::ComboBox::from_id_salt(("tm_module", shell_id))
                .selected_text(module_display_label(&st.module_name))
                .width(150.0)
                .show_ui(ui, |ui| {
                    let module_choices: &[&str] =
                        if matches!(runtime, Some(RuntimeKind::NetCore | RuntimeKind::NodeJs)) {
                            &["taskmanager"]
                        } else {
                            &[
                                "taskmanager",
                                "taskmanager_win_x64",
                                "taskmanager_linux",
                                "taskmanager_win_x86",
                            ]
                        };
                    for m in module_choices {
                        if ui
                            .selectable_value(
                                &mut st.module_name,
                                m.to_string(),
                                module_display_label(m),
                            )
                            .changed()
                        {
                            st.user_picked_module = true;
                            st.pending_kill = None;
                        }
                    }
                });
            ui.label(
                RichText::new("过滤:")
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
            let filter_resp = ui.add(
                egui::TextEdit::singleline(&mut st.filter_text)
                    .id(filter_input_id)
                    .desired_width(236.0)
                    .hint_text("过滤 PID / 进程 / 用户 (Ctrl+F)..."),
            );
            if focus_filter {
                filter_resp.request_focus();
            }
            if !st.filter_text.is_empty()
                && ghost_button(ui, &palette, "×", false)
                    .on_hover_text("清除过滤")
                    .clicked()
            {
                st.filter_text.clear();
            }
            ui.checkbox(&mut st.raw_mode, "原始 JSON");
            ui.add_space(2.0);
            vline(ui, &palette);
            ui.add_space(2.0);
            let count_text = if query_lower.is_empty() {
                format!("共 {} 个进程", st.processes.len())
            } else {
                format!("{} / {} 个进程", matched_count, st.processes.len())
            };
            ui.label(
                RichText::new(count_text)
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
            if !st.raw_output.is_empty() && secondary_button(ui, &palette, "复制 JSON").clicked()
            {
                copy_to_clipboard(ui.ctx(), &st.raw_output);
                copy_json_toast = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                if ui
                    .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, "刷新进程"))
                    .inner
                    .clicked()
                {
                    do_refresh = true;
                }
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        cancel_list = true;
                    }
                    ui.spinner();
                }
            });
        });
    });
    if cancel_list {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        st.pending_list = None;
        st.list_started_at = None;
    }
    if copy_json_toast {
        state.toast_info("已复制到剪贴板");
    }

    // Inline anti-misclick kill confirmation bar (TOOLBAR_H = 30px, palette.danger_soft).
    let (pending_kill_view, killing_now) = {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        (st.pending_kill.clone(), st.pending_kill_rpc.is_some())
    };
    if let Some((confirm_pid, confirm_name)) = pending_kill_view {
        let mut cancel_confirm = false;
        let h = metrics::TOOLBAR_H;
        let pad_y = ((h - metrics::CONTROL_H) * 0.5).round().clamp(1.0, 6.0) as i8;
        let inner_min_h = (h - f32::from(pad_y) * 2.0).max(metrics::CONTROL_H);
        let resp = egui::Frame::NONE
            .fill(palette.danger_soft)
            .inner_margin(Margin::symmetric(8, pad_y))
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                if avail_w.is_finite() && avail_w > 0.0 {
                    ui.set_min_width(avail_w);
                }
                ui.set_min_height(inner_min_h);
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("确认结束进程 {confirm_name} (PID {confirm_pid})？"))
                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.danger),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        if secondary_button(ui, &palette, "取消").clicked() {
                            cancel_confirm = true;
                        }
                        if ui
                            .add_enabled_ui(!killing_now, |ui| {
                                danger_primary_button(ui, &palette, "确认结束")
                            })
                            .inner
                            .clicked()
                        {
                            kill_pid = Some(confirm_pid.clone());
                            cancel_confirm = true;
                        }
                    });
                });
            });
        let r = resp.response.rect;
        ui.painter().line_segment(
            [
                egui::pos2(r.left(), r.bottom()),
                egui::pos2(r.right(), r.bottom()),
            ],
            Stroke::new(metrics::STROKE_UI, palette.danger.linear_multiply(0.45)),
        );
        if cancel_confirm {
            state
                .workbench_store
                .get_or_default::<TaskManagerState>(shell_id)
                .pending_kill = None;
        }
    }

    let err_copy = state
        .workbench_store
        .get::<TaskManagerState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<TaskManagerState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    let (raw_mode, raw_out, rows, q, selected_pid, loading_now, sort_col, sort_asc) = {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        (
            st.raw_mode,
            st.raw_output.clone(),
            st.processes.clone(),
            st.filter_text.trim().to_ascii_lowercase(),
            st.selected_pid.clone(),
            st.pending_list.is_some(),
            st.sort_col,
            st.sort_asc,
        )
    };

    if raw_mode {
        if raw_out.is_empty() {
            workbench_table_frame(&palette).show(ui, |ui| {
                wb_empty_table_hint(
                    ui,
                    &palette,
                    "暂无原始 JSON 数据 — 点击上方「刷新进程」获取目标主机进程列表",
                );
            });
        } else {
            code_block(
                ui,
                &palette,
                &format!("tm_raw_{shell_id}"),
                Some("进程返回结果"),
                &raw_out,
                (ui.available_height() - 36.0).max(180.0),
            );
        }
    } else {
        let mut filtered: Vec<&ProcessRow> = rows
            .iter()
            .filter(|r| matches_process_filter(r, &q))
            .collect();
        filtered.sort_by(|a, b| compare_process_rows(a, b, sort_col, sort_asc));

        let selected_proc = selected_pid
            .as_deref()
            .and_then(|pid| rows.iter().find(|r| r.pid == pid))
            .cloned();
        let detail_strip_h: f32 = if selected_proc.is_some() { 84.0 } else { 0.0 };

        let avail_w = ui.available_width();
        let pane_w = if avail_w.is_finite() && avail_w > 0.0 {
            avail_w
        } else {
            640.0
        };
        let avail_h = ui.available_height();
        let table_area_h = if avail_h.is_finite() {
            (avail_h - detail_strip_h).max(if filtered.is_empty() { 110.0 } else { 140.0 })
        } else {
            260.0
        };

        let table_hover_id = format!("tm_table_{shell_id}");
        let mut next_hovered_row: Option<usize> = None;
        let mut next_selected_pid: Option<Option<String>> = None;
        let mut next_sort: Option<(TaskSortCol, bool)> = None;
        let mut copy_text_req: Option<(String, &'static str)> = None;
        let mut filter_children_pid: Option<String> = None;
        let mut request_kill_confirm: Option<(String, String)> = None;
        let mut cancel_list_empty = false;

        ui.allocate_ui_with_layout(
            Vec2::new(pane_w, table_area_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                workbench_table_frame(&palette)
                    .with_full_width_header_bg()
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let tbl_h = if filtered.is_empty() {
                            metrics::TABLE_HEADER_H + 2.0
                        } else {
                            table_area_h
                        };
                        let width_bucket = (pane_w / 8.0).round() as i32;
                        TableBuilder::new(ui)
                            .id_salt(("tm_proc_table", shell_id, width_bucket))
                            .striped(false)
                            .resizable(true)
                            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                            .min_scrolled_height(tbl_h)
                            .max_scroll_height(tbl_h)
                            .column(Column::initial(70.0).at_least(54.0))
                            .column(Column::initial(70.0).at_least(54.0))
                            .column(Column::initial(160.0).at_least(100.0))
                            .column(Column::initial(120.0).at_least(80.0))
                            .column(Column::initial(64.0).at_least(50.0))
                            .column(Column::initial(84.0).at_least(62.0))
                            .column(Column::remainder().at_least(140.0))
                            .column(Column::exact(68.0))
                            .header(metrics::TABLE_HEADER_H, |mut header| {
                                let cols = [
                                    ("PID", TaskSortCol::Pid),
                                    ("PPID", TaskSortCol::Ppid),
                                    ("进程名", TaskSortCol::Name),
                                    ("用户", TaskSortCol::User),
                                    ("CPU", TaskSortCol::Cpu),
                                    ("内存", TaskSortCol::Mem),
                                    ("命令行", TaskSortCol::Detail),
                                ];
                                for (label, col) in cols {
                                    header.col(|ui| {
                                        if wb_sortable_header_cell(
                                            ui, &palette, label, col, sort_col, sort_asc,
                                        ) {
                                            if col == sort_col {
                                                next_sort = Some((col, !sort_asc));
                                            } else {
                                                let default_asc = !matches!(
                                                    col,
                                                    TaskSortCol::Cpu | TaskSortCol::Mem
                                                );
                                                next_sort = Some((col, default_asc));
                                            }
                                        }
                                    });
                                }
                                header.col(|ui| {
                                    wb_header_cell(ui, &palette, "操作", false, 0.0);
                                });
                            })
                            .body(|body| {
                                body.rows(metrics::TABLE_ROW_H, filtered.len(), |mut row| {
                                    let row_idx = row.index();
                                    let proc_item = filtered[row_idx];
                                    let is_sel =
                                        selected_pid.as_deref() == Some(proc_item.pid.as_str());

                                    let mut bind_interact =
                                        |resp: egui::Response, extra_hovered: bool| {
                                            if resp.hovered() || extra_hovered {
                                                next_hovered_row = Some(row_idx);
                                            }
                                            if resp.clicked() {
                                                next_selected_pid =
                                                    Some(Some(proc_item.pid.clone()));
                                            }
                                            resp.context_menu(|ui| {
                                                if ui.button("复制 PID").clicked() {
                                                    copy_text_req =
                                                        Some((proc_item.pid.clone(), "已复制 PID"));
                                                    ui.close_menu();
                                                }
                                                if ui.button("复制进程名").clicked() {
                                                    copy_text_req = Some((
                                                        proc_item.name.clone(),
                                                        "已复制进程名",
                                                    ));
                                                    ui.close_menu();
                                                }
                                                if !proc_item.detail.is_empty()
                                                    && ui.button("复制命令行").clicked()
                                                {
                                                    copy_text_req = Some((
                                                        proc_item.detail.clone(),
                                                        "已复制命令行",
                                                    ));
                                                    ui.close_menu();
                                                }
                                                if ui.button("筛选子进程").clicked() {
                                                    filter_children_pid =
                                                        Some(proc_item.pid.clone());
                                                    ui.close_menu();
                                                }
                                                ui.separator();
                                                if ui.button("结束进程").clicked() {
                                                    request_kill_confirm = Some((
                                                        proc_item.pid.clone(),
                                                        proc_item.name.clone(),
                                                    ));
                                                    next_selected_pid =
                                                        Some(Some(proc_item.pid.clone()));
                                                    ui.close_menu();
                                                }
                                            });
                                        };

                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tm_pid", shell_id, row_idx)),
                                            &table_hover_id,
                                            is_sel,
                                            true,
                                            row_idx,
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(10.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&proc_item.pid)
                                                            .monospace()
                                                            .size(metrics::FONT_SM),
                                                    )
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                        bind_interact(resp, false);
                                    });
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tm_ppid", shell_id, row_idx)),
                                            &table_hover_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(10.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&proc_item.ppid)
                                                            .monospace()
                                                            .size(metrics::FONT_SM)
                                                            .color(palette.text_muted),
                                                    )
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                        bind_interact(resp, false);
                                    });
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tm_name", shell_id, row_idx)),
                                            &table_hover_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        ui.add_space(8.0);
                                        let lbl = ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(&proc_item.name)
                                                        .size(metrics::FONT_SM)
                                                        .color(palette.text_primary),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            )
                                            .on_hover_text(&proc_item.name);
                                        bind_interact(resp, lbl.hovered());
                                    });
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tm_user", shell_id, row_idx)),
                                            &table_hover_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        ui.add_space(8.0);
                                        let lbl = ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(&proc_item.user)
                                                        .size(metrics::FONT_SM)
                                                        .color(palette.text_muted),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            )
                                            .on_hover_text(&proc_item.user);
                                        bind_interact(resp, lbl.hovered());
                                    });
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tm_cpu", shell_id, row_idx)),
                                            &table_hover_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(10.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&proc_item.cpu)
                                                            .monospace()
                                                            .size(metrics::FONT_SM)
                                                            .color(if proc_item.cpu == "-" {
                                                                palette.text_muted
                                                            } else {
                                                                palette.text_primary
                                                            }),
                                                    )
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                        bind_interact(resp, false);
                                    });
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tm_mem", shell_id, row_idx)),
                                            &table_hover_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(10.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&proc_item.mem)
                                                            .monospace()
                                                            .size(metrics::FONT_SM)
                                                            .color(if proc_item.mem == "-" {
                                                                palette.text_muted
                                                            } else {
                                                                palette.text_primary
                                                            }),
                                                    )
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                        bind_interact(resp, false);
                                    });
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tm_detail", shell_id, row_idx)),
                                            &table_hover_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        ui.add_space(8.0);
                                        let detail_txt = if proc_item.detail.is_empty() {
                                            "-"
                                        } else {
                                            proc_item.detail.as_str()
                                        };
                                        let lbl = ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(detail_txt)
                                                        .monospace()
                                                        .size(metrics::FONT_SM)
                                                        .color(if proc_item.detail.is_empty() {
                                                            palette.text_muted
                                                        } else {
                                                            palette.text_primary
                                                        }),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            )
                                            .on_hover_text(detail_txt);
                                        bind_interact(resp, lbl.hovered());
                                    });
                                    let mut row_kill = false;
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tm_op", shell_id, row_idx)),
                                            &table_hover_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        ui.add_space(6.0);
                                        let btn = danger_button(ui, &palette, "结束");
                                        if btn.clicked() {
                                            row_kill = true;
                                        }
                                        bind_interact(resp, btn.hovered());
                                    });
                                    if row_kill {
                                        request_kill_confirm =
                                            Some((proc_item.pid.clone(), proc_item.name.clone()));
                                        next_selected_pid = Some(Some(proc_item.pid.clone()));
                                    }
                                });
                            });
                        set_table_hovered_row(ui, &table_hover_id, next_hovered_row);

                        if filtered.is_empty() {
                            if loading_now {
                                ui.add_space(24.0);
                                ui.horizontal(|ui| {
                                    let pad = ((ui.available_width() - 220.0) * 0.5).max(16.0);
                                    ui.add_space(pad);
                                    ui.spinner();
                                    ui.label(
                                        RichText::new("正在采集远端进程列表...")
                                            .size(metrics::FONT_SM)
                                            .color(palette.text_muted),
                                    );
                                    if secondary_button(ui, &palette, "取消").clicked() {
                                        cancel_list_empty = true;
                                    }
                                });
                            } else if rows.is_empty() {
                                wb_empty_table_hint(
                                    ui,
                                    &palette,
                                    "暂无进程数据 — 点击上方「刷新进程」获取目标主机进程列表",
                                );
                            } else {
                                wb_empty_table_hint(ui, &palette, "当前过滤条件下无匹配进程");
                            }
                        }
                    });
            },
        );

        // On-demand 84px bottom process detail strip ONLY when a row is selected.
        if let Some(sel) = selected_proc {
            hline(ui, &palette);
            ui.allocate_ui_with_layout(
                Vec2::new(pane_w, detail_strip_h - 1.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::Frame::NONE
                        .fill(palette.bg_surface)
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_min_width((pane_w - 20.0).max(120.0));
                            ui.set_min_height((detail_strip_h - 13.0).max(60.0));
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}  (PID {} / PPID {})",
                                        sel.name, sel.pid, sel.ppid
                                    ))
                                    .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                    .color(palette.text_primary),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "用户: {}  CPU: {}  内存: {}",
                                        sel.user, sel.cpu, sel.mem
                                    ))
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                        if ghost_button(ui, &palette, "×", false)
                                            .on_hover_text("收起进程详情")
                                            .clicked()
                                        {
                                            next_selected_pid = Some(None);
                                        }
                                        if ui
                                            .add_enabled_ui(!sel.detail.is_empty(), |ui| {
                                                secondary_button(ui, &palette, "复制命令行")
                                            })
                                            .inner
                                            .clicked()
                                        {
                                            copy_text_req =
                                                Some((sel.detail.clone(), "已复制命令行"));
                                        }
                                        if secondary_button(ui, &palette, "复制 PID").clicked() {
                                            copy_text_req = Some((sel.pid.clone(), "已复制 PID"));
                                        }
                                        if secondary_button(ui, &palette, "筛选子进程").clicked()
                                        {
                                            filter_children_pid = Some(sel.pid.clone());
                                        }
                                    },
                                );
                            });

                            egui::Frame::NONE
                                .fill(palette.code_bg)
                                .stroke(Stroke::new(metrics::STROKE_UI, palette.divider))
                                .corner_radius(CornerRadius::same(metrics::RADIUS_INSET))
                                .inner_margin(Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    let cmd_h = (ui.available_height() - 2.0).max(32.0);
                                    egui::ScrollArea::vertical()
                                        .id_salt(("tm_detail_cmd", shell_id))
                                        .max_height(cmd_h)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            let cmd_text = if sel.detail.is_empty() {
                                                "(无命令行信息)"
                                            } else {
                                                sel.detail.as_str()
                                            };
                                            let mut ro_cmd = cmd_text;
                                            ui.add(
                                                egui::TextEdit::multiline(&mut ro_cmd)
                                                    .font(egui::TextStyle::Monospace)
                                                    .text_color(if sel.detail.is_empty() {
                                                        palette.text_muted
                                                    } else {
                                                        palette.code_fg
                                                    })
                                                    .frame(false)
                                                    .desired_width(f32::INFINITY)
                                                    .desired_rows(2),
                                            );
                                        });
                                });
                        });
                },
            );
        }

        if cancel_list_empty {
            let st = state
                .workbench_store
                .get_or_default::<TaskManagerState>(shell_id);
            st.pending_list = None;
            st.list_started_at = None;
        }
        if let Some((col, asc)) = next_sort {
            let st = state
                .workbench_store
                .get_or_default::<TaskManagerState>(shell_id);
            st.sort_col = col;
            st.sort_asc = asc;
        }
        if let Some(sel) = next_selected_pid {
            state
                .workbench_store
                .get_or_default::<TaskManagerState>(shell_id)
                .selected_pid = sel;
        }
        if let Some(pid) = filter_children_pid {
            state
                .workbench_store
                .get_or_default::<TaskManagerState>(shell_id)
                .filter_text = format!("ppid:{pid}");
        }
        if let Some(confirm) = request_kill_confirm {
            state
                .workbench_store
                .get_or_default::<TaskManagerState>(shell_id)
                .pending_kill = Some(confirm);
        }
        if let Some((txt, msg)) = copy_text_req {
            copy_to_clipboard(ui.ctx(), &txt);
            state.toast_info(msg);
        }
    }

    if do_refresh {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        let mod_name = st.module_name.clone();
        let params = build_module_params("list", json!({}));
        st.list_started_at = Some(Instant::now());
        st.pending_list = Some(backend.invoke_module(shell_id, mod_name, params));
    }

    if let Some(pid) = kill_pid {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        let mod_name = st.module_name.clone();
        let params = build_module_params("kill", json!({ "pid": pid }));
        st.kill_started_at = Some(Instant::now());
        st.pending_kill_rpc = Some(backend.invoke_module(shell_id, mod_name, params));
    }
}
