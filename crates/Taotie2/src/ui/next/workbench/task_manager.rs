//! TaskManagerTab: remote host process list, sorting, filtering, safe kill
//! confirmation, and detail view (cpui port).

use std::cmp::Ordering;
use std::time::Instant;

use cpui::{Key, Shortcut, Sort, SortDirection, TableColumn, Ui};
use serde_json::{json, Value};

use crate::backend::{PendingResult, RuntimeKind};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::next::workbench::common::{
    build_module_params, pretty_json, take_tab_refresh, wb_empty_table_hint, workbench_toolbar,
};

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

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let runtime = state.find_shell(shell_id).map(|s| s.runtime);
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::TaskManager);

    let mut do_refresh = force_refresh;
    let mut kill_pid: Option<String> = None;

    let java_default = "taskmanager";

    let is_online = matches!(
        state.shell_states.get(shell_id),
        Some(crate::ui::next::state::TargetConnState::Online { .. })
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

    let focus_filter = ui.shortcut_pressed(Shortcut::command('f'));

    // Escape cancels inline kill confirmation.
    {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        if st.pending_kill.is_some() && ui.key_pressed(Key::Escape) {
            st.pending_kill = None;
        }
    }

    let mut copy_json_toast = false;
    let mut cancel_list = false;
    let mut filter_focused = false;
    workbench_toolbar(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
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

                ui.text("模块:")
                    .text_sm()
                    .text_color(palette.text_muted);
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
                let module_opts: Vec<(String, String)> = module_choices
                    .iter()
                    .map(|m| ((*m).to_string(), module_display_label(m).to_string()))
                    .collect();
                let prev_module = st.module_name.clone();
                let mut chosen_module = prev_module.clone();
                if !module_opts.iter().any(|(v, _)| *v == chosen_module) {
                    module_opts.first().map(|(v, _)| chosen_module = v.clone());
                }
                ui.select(&mut chosen_module, &module_opts)
                    .w(150.0)
                    .small();
                if chosen_module != prev_module {
                    st.module_name = chosen_module;
                    st.user_picked_module = true;
                    st.pending_kill = None;
                }

                ui.text("过滤:")
                    .text_sm()
                    .text_color(palette.text_muted);
                let filter_resp = ui
                    .text_input(&mut st.filter_text)
                    .w(236.0)
                    .small()
                    .placeholder("过滤 PID / 进程 / 用户 (Ctrl+F)...")
                    .response();
                if focus_filter {
                    ui.focus(&filter_resp);
                }
                filter_focused = filter_resp.focused();
                if !st.filter_text.is_empty() && ui.button("×").ghost().small().w(24.0).tooltip("清除过滤").clicked() {
                    st.filter_text.clear();
                }
                ui.checkbox(&mut st.raw_mode, "原始 JSON");
                ui.vertical_separator();
                let count_text = if query_lower.is_empty() {
                    format!("共 {} 个进程", st.processes.len())
                } else {
                    format!("{} / {} 个进程", matched_count, st.processes.len())
                };
                ui.text(count_text)
                    .text_sm()
                    .text_color(palette.text_muted);
                if !st.raw_output.is_empty()
                    && ui.button("复制 JSON").outline().small().clicked()
                {
                    ui.copy_text(st.raw_output.as_str());
                    copy_json_toast = true;
                }
                ui.spacer();
                if loading {
                    ui.spinner();
                    if ui.button("取消").outline().small().clicked() {
                        cancel_list = true;
                    }
                }
                if ui
                    .button("刷新进程")
                    .primary()
                    .small()
                    .disabled(loading)
                    .clicked()
                {
                    do_refresh = true;
                }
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

    // Keyboard Delete opens inline kill confirmation for selected row.
    if !filter_focused
        && ui.key_pressed(Key::Delete)
    {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        if !st.raw_mode {
            if let Some(proc_item) = st
                .selected_pid
                .as_deref()
                .and_then(|sel_pid| st.processes.iter().find(|r| r.pid == sel_pid))
            {
                st.pending_kill = Some((proc_item.pid.clone(), proc_item.name.clone()));
            }
        }
    }

    // Inline anti-misclick kill confirmation bar.
    let (pending_kill_view, killing_now) = {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        (st.pending_kill.clone(), st.pending_kill_rpc.is_some())
    };
    if let Some((confirm_pid, confirm_name)) = pending_kill_view.clone() {
        let mut cancel_confirm = false;
        ui.column()
            .w_fill()
            .bg(palette.danger_soft)
            .px(10)
            .py(3)
            .children(|ui| {
                ui.row().fill().items_center().gap(8).children(|ui| {
                    ui.text(format!(
                        "确认结束进程 {confirm_name} (PID {confirm_pid})？"
                    ))
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.danger);
                    ui.spacer();
                    if ui.button("取消").outline().small().clicked() {
                        cancel_confirm = true;
                    }
                    if ui
                        .button("确认结束")
                        .danger()
                        .small()
                        .disabled(killing_now)
                        .clicked()
                    {
                        kill_pid = Some(confirm_pid.clone());
                        cancel_confirm = true;
                    }
                });
            });
        components::hline(ui, &palette);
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
                .get_or_default::<TaskManagerState>(shell_id)
                .error = None;
        }
        components::hline(ui, &palette);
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
            wb_empty_table_hint(
                ui,
                &palette,
                "暂无原始 JSON 数据 — 点击上方「刷新进程」获取目标主机进程列表",
            );
        } else {
            let mut raw_buf = raw_out;
            ui.column()
                .fill()
                .bg(palette.code_bg)
                .border(1.0, palette.border)
                .rounded(2.0)
                .children(|ui| {
                    code_editor::render(
                        ui,
                        &palette,
                        &format!("tm_raw_{shell_id}"),
                        &mut raw_buf,
                        CodeLang::Json,
                        false,
                        false,
                        true,
                        "",
                    );
                });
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

        let (_, win_h) = ui.window_size();
        let chrome_h = 62.0 + 30.0 + if pending_kill_view.is_some() { 31.0 } else { 0.0 };
        let table_area_h = (win_h - chrome_h - detail_strip_h - 16.0).max(140.0);

        let mut next_selected_pid: Option<Option<String>> = None;
        let mut next_sort: Option<(TaskSortCol, bool)> = None;
        let mut copy_text_req: Option<(String, &'static str)> = None;
        let mut filter_children_pid: Option<String> = None;
        let mut request_kill_confirm: Option<(String, String)> = None;

        let mut selected_row: Option<usize> = selected_pid
            .as_deref()
            .and_then(|pid| filtered.iter().position(|r| r.pid == pid));

        if filtered.is_empty() {
            if loading_now {
                ui.row().w_fill().items_center().gap(8).px(16).py(18).children(|ui| {
                    ui.spinner();
                    ui.text("正在采集远端进程列表...")
                        .text_sm()
                        .text_color(palette.text_muted);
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
        } else {
            let columns = [
                TableColumn::new("PID").w(70.0).sortable(),
                TableColumn::new("PPID").w(70.0).sortable(),
                TableColumn::new("进程名").w(160.0).sortable(),
                TableColumn::new("用户").w(120.0).sortable(),
                TableColumn::new("CPU").w(64.0).sortable(),
                TableColumn::new("内存").w(84.0).sortable(),
                TableColumn::new("命令行").w_fill().sortable(),
                TableColumn::new("操作").w(68.0),
            ];
            let sort_index = match sort_col {
                TaskSortCol::Pid => 0,
                TaskSortCol::Ppid => 1,
                TaskSortCol::Name => 2,
                TaskSortCol::User => 3,
                TaskSortCol::Cpu => 4,
                TaskSortCol::Mem => 5,
                TaskSortCol::Detail => 6,
            };
            let mut sort: Option<Sort> = Some(if sort_asc {
                Sort::ascending(sort_index)
            } else {
                Sort::descending(sort_index)
            });

            let table = ui
                .table(&columns, filtered.len())
                .row_height(26.0)
                .h(table_area_h)
                .selected(&mut selected_row)
                .sort(&mut sort)
                .show(|row, i| {
                    let p = filtered[i];
                    let row_resp = row.response();
                    row.cell(|ui| {
                        ui.context_menu(&row_resp).children(|ui| {
                            if ui.menu_item("复制 PID").clicked() {
                                copy_text_req = Some((p.pid.clone(), "已复制 PID"));
                            }
                            if ui.menu_item("复制进程名").clicked() {
                                copy_text_req = Some((p.name.clone(), "已复制进程名"));
                            }
                            if !p.detail.is_empty() && ui.menu_item("复制命令行").clicked() {
                                copy_text_req = Some((p.detail.clone(), "已复制命令行"));
                            }
                            if ui.menu_item("筛选子进程").clicked() {
                                filter_children_pid = Some(p.pid.clone());
                            }
                            ui.menu_separator();
                            if ui.menu_item("结束进程").danger().clicked() {
                                request_kill_confirm = Some((p.pid.clone(), p.name.clone()));
                                next_selected_pid = Some(Some(p.pid.clone()));
                            }
                        });
                        ui.text(p.pid.as_str()).mono().text_sm();
                    });
                    row.text(p.ppid.as_str())
                        .mono()
                        .text_sm()
                        .muted();
                    row.text(p.name.as_str()).text_sm().truncate();
                    row.text(p.user.as_str())
                        .text_sm()
                        .muted()
                        .truncate();
                    let cpu_color = if p.cpu == "-" {
                        palette.text_muted
                    } else {
                        palette.text_primary
                    };
                    row.text(p.cpu.as_str())
                        .mono()
                        .text_sm()
                        .text_color(cpu_color);
                    let mem_color = if p.mem == "-" {
                        palette.text_muted
                    } else {
                        palette.text_primary
                    };
                    row.text(p.mem.as_str())
                        .mono()
                        .text_sm()
                        .text_color(mem_color);
                    let detail_txt = if p.detail.is_empty() {
                        "-"
                    } else {
                        p.detail.as_str()
                    };
                    row.text(detail_txt)
                        .mono()
                        .text_sm()
                        .truncate()
                        .tooltip(detail_txt.to_string());
                    row.cell(|ui| {
                        if ui.button("结束").danger().small().clicked() {
                            request_kill_confirm = Some((p.pid.clone(), p.name.clone()));
                            next_selected_pid = Some(Some(p.pid.clone()));
                        }
                    });
                });

            if table.sort_changed() {
                if let Some(s) = sort {
                    let col = match s.column {
                        0 => TaskSortCol::Pid,
                        1 => TaskSortCol::Ppid,
                        2 => TaskSortCol::Name,
                        3 => TaskSortCol::User,
                        4 => TaskSortCol::Cpu,
                        5 => TaskSortCol::Mem,
                        _ => TaskSortCol::Detail,
                    };
                    next_sort = Some((col, s.direction == SortDirection::Ascending));
                }
            }

            if selected_row != selected_pid.as_deref().and_then(|pid| filtered.iter().position(|r| r.pid == pid)) {
                if let Some(i) = selected_row {
                    if let Some(p) = filtered.get(i) {
                        next_selected_pid = Some(Some(p.pid.clone()));
                    }
                }
            }
        }

        if let Some(sel) = selected_proc {
            components::hline(ui, &palette);
            ui.column()
                .w_fill()
                .h(detail_strip_h - 1.0)
                .bg(palette.bg_surface)
                .px(10)
                .py(6)
                .gap(4)
                .children(|ui| {
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        ui.text(format!(
                            "{}  (PID {} / PPID {})",
                            sel.name, sel.pid, sel.ppid
                        ))
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.text_primary);
                        ui.text(format!(
                            "用户: {}  CPU: {}  内存: {}",
                            sel.user, sel.cpu, sel.mem
                        ))
                        .text_sm()
                        .text_color(palette.text_muted);
                        ui.spacer();
                        if ui
                            .button("×")
                            .ghost()
                            .small()
                            .w(22.0)
                            .tooltip("收起进程详情")
                            .clicked()
                        {
                            next_selected_pid = Some(None);
                        }
                        if ui
                            .button("复制命令行")
                            .outline()
                            .small()
                            .disabled(sel.detail.is_empty())
                            .clicked()
                        {
                            copy_text_req = Some((sel.detail.clone(), "已复制命令行"));
                        }
                        if ui.button("复制 PID").outline().small().clicked() {
                            copy_text_req = Some((sel.pid.clone(), "已复制 PID"));
                        }
                        if ui.button("筛选子进程").outline().small().clicked() {
                            filter_children_pid = Some(sel.pid.clone());
                        }
                    });
                    ui.column()
                        .w_fill()
                        .fill()
                        .bg(palette.code_bg)
                        .border(1.0, palette.divider)
                        .rounded(2.0)
                        .px(8)
                        .py(4)
                        .children(|ui| {
                            let cmd_text = if sel.detail.is_empty() {
                                "(无命令行信息)"
                            } else {
                                sel.detail.as_str()
                            };
                            ui.scroll().fill().children(|ui| {
                                ui.text(cmd_text)
                                    .mono()
                                    .text_sm()
                                    .text_color(if sel.detail.is_empty() {
                                        palette.text_muted
                                    } else {
                                        palette.code_fg
                                    })
                                    .selectable();
                            });
                        });
                });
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
            ui.copy_text(txt);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_process_list_json_and_text() {
        let val = json!([
            {"pid": 10, "ppid": 1, "name": "init", "user": "root", "cpu": 0.1, "mem": 2048, "cmd": "/sbin/init"},
            {"pid": 22, "name": "sshd", "user": "root", "cpu_percent": 1.5, "memPercent": 2.0}
        ]);
        let rows = parse_processes(&val);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].pid, "10");
        assert_eq!(rows[0].ppid, "1");
        assert_eq!(rows[0].mem, "2.0 KB");
        assert_eq!(rows[1].cpu, "1.5%");
        assert_eq!(rows[1].mem, "2.0%");

        let ps_aux = "USER PID %CPU %MEM VSZ RSS TTY STAT START TIME COMMAND\nroot 1 0.0 0.1 100 200 ? S 00:00 0:00 /sbin/init\n";
        let rows = parse_processes(&json!(ps_aux));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "init");
        assert_eq!(rows[0].detail, "/sbin/init");
    }

    #[test]
    fn filter_and_sort_helpers_work() {
        let rows = vec![
            ProcessRow {
                pid: "20".into(),
                ppid: "1".into(),
                name: "b".into(),
                user: "root".into(),
                cpu: "1.0%".into(),
                mem: "2 KB".into(),
                detail: "b --flag".into(),
            },
            ProcessRow {
                pid: "3".into(),
                ppid: "1".into(),
                name: "a".into(),
                user: "www".into(),
                cpu: "-".into(),
                mem: "-".into(),
                detail: String::new(),
            },
        ];
        assert!(matches_process_filter(&rows[0], "ppid:1"));
        assert!(!matches_process_filter(&rows[0], "ppid:2"));
        assert!(matches_process_filter(&rows[1], "www"));
        let mut sorted = rows.clone();
        sorted.sort_by(|a, b| compare_process_rows(a, b, TaskSortCol::Pid, true));
        assert_eq!(sorted[0].pid, "3");
        sorted.sort_by(|a, b| compare_process_rows(a, b, TaskSortCol::Cpu, false));
        assert_eq!(sorted[0].pid, "20");
    }
}
