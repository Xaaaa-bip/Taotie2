//! NetworkTab: structured Netstat DataView + TCP Port Scan + TCP Port Probe
//! (cpui port).

use std::cmp::Ordering;
use std::time::Instant;

use cpui::{Key, Shortcut, Sort, SortDirection, TableColumn, Ui};
use serde_json::{json, Value};

use crate::backend::{PendingResult, PluginExecuteResponse};
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::next::theme::Palette;
use crate::ui::next::workbench::common::{
    extract_task_id, format_endpoint, pretty_json, render_result_area_with_meta, take_tab_refresh,
    wb_empty_table_hint, workbench_toolbar, ResultAreaSpec,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum NetSubMode {
    #[default]
    Netstat,
    PortScan,
    TcpProbe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum NetProtoFilter {
    #[default]
    All,
    Tcp,
    Udp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum NetStateFilter {
    #[default]
    All,
    Listen,
    Estab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum NetstatSortCol {
    Proto,
    #[default]
    Local,
    Remote,
    State,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PortScanSortCol {
    Host,
    #[default]
    Port,
    Status,
    Service,
}

/// Structured row parsed from `network.port_scan` JSON or text output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortScanRow {
    pub host: String,
    pub port: u16,
    pub open: bool,
    pub status: String,
    pub service: String,
}

const PORT_SCAN_PRESETS: &[(&str, &str)] = &[
    (
        "Top 20",
        "21,22,23,25,53,80,110,135,139,143,443,445,1433,1521,3306,3389,5432,6379,8080,8443",
    ),
    ("Web (80,443,8080,8443)", "80,443,8080,8443"),
    (
        "DB (3306,5432,6379,1433,27017)",
        "3306,5432,6379,1433,27017",
    ),
    ("Remote (22,3389,445,5985)", "22,3389,445,5985"),
];

struct NetworkState {
    initialized: bool,
    sub_mode: NetSubMode,
    // Netstat state
    netstat_text: String,
    netstat_filter: String,
    netstat_proto: NetProtoFilter,
    netstat_state: NetStateFilter,
    netstat_sort_col: NetstatSortCol,
    netstat_sort_asc: bool,
    selected_row: Option<usize>,
    raw_netstat: bool,
    netstat_error: Option<String>,
    netstat_started_at: Option<Instant>,
    netstat_elapsed_ms: Option<u64>,
    pending_netstat: Option<PendingResult<String>>,
    // PortScan state (isolated from TcpProbe)
    scan_host: String,
    scan_ports: String,
    scan_timeout_ms: u64,
    scan_only_open: bool,
    scan_raw_view: bool,
    scan_sort_col: PortScanSortCol,
    scan_sort_asc: bool,
    scan_selected_row: Option<usize>,
    scan_output: String,
    scan_error: Option<String>,
    scan_task_id: Option<String>,
    scan_started_at: Option<Instant>,
    scan_elapsed_ms: Option<u64>,
    pending_scan: Option<PendingResult<PluginExecuteResponse>>,
    // TcpProbe state (isolated from PortScan)
    probe_host: String,
    probe_port: u16,
    probe_timeout_ms: u64,
    probe_output: String,
    probe_error: Option<String>,
    probe_task_id: Option<String>,
    probe_started_at: Option<Instant>,
    probe_elapsed_ms: Option<u64>,
    pending_probe: Option<PendingResult<PluginExecuteResponse>>,
}

impl Default for NetworkState {
    fn default() -> Self {
        Self {
            initialized: false,
            sub_mode: NetSubMode::Netstat,
            netstat_text: String::new(),
            netstat_filter: String::new(),
            netstat_proto: NetProtoFilter::All,
            netstat_state: NetStateFilter::All,
            netstat_sort_col: NetstatSortCol::Local,
            netstat_sort_asc: true,
            selected_row: None,
            raw_netstat: false,
            netstat_error: None,
            netstat_started_at: None,
            netstat_elapsed_ms: None,
            pending_netstat: None,
            scan_host: "127.0.0.1".to_string(),
            scan_ports: "21,22,80,443,3306,6379,8080-8090".to_string(),
            scan_timeout_ms: 500,
            scan_only_open: true,
            scan_raw_view: false,
            scan_sort_col: PortScanSortCol::Port,
            scan_sort_asc: true,
            scan_selected_row: None,
            scan_output: String::new(),
            scan_error: None,
            scan_task_id: None,
            scan_started_at: None,
            scan_elapsed_ms: None,
            pending_scan: None,
            probe_host: "127.0.0.1".to_string(),
            probe_port: 80,
            probe_timeout_ms: 3000,
            probe_output: String::new(),
            probe_error: None,
            probe_task_id: None,
            probe_started_at: None,
            probe_elapsed_ms: None,
            pending_probe: None,
        }
    }
}

/// Parse Windows `netstat` / Linux `ss` / `netstat` text lines into `[Proto, Local, Remote, State]`.
pub fn parse_netstat_rows(raw: &str) -> Vec<[String; 4]> {
    let mut rows = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 3 {
            continue;
        }
        let proto = cols[0].to_ascii_uppercase();
        if !matches!(
            proto.as_str(),
            "TCP" | "TCP6" | "TCPV6" | "UDP" | "UDP6" | "UDPV6" | "RAW"
        ) {
            continue;
        }
        if proto.starts_with("UDP") {
            let (local, remote, status) =
                if cols.len() >= 5 && cols[1].chars().all(|c| c.is_ascii_digit()) {
                    (cols[3], cols[4], cols.get(5).copied().unwrap_or("-"))
                } else {
                    (cols[1], cols[2], cols.get(3).copied().unwrap_or("-"))
                };
            rows.push([
                cols[0].to_string(),
                local.to_string(),
                remote.to_string(),
                status.to_string(),
            ]);
            continue;
        }
        if cols.len() >= 6
            && cols[1].chars().all(|c| c.is_ascii_digit())
            && cols[2].chars().all(|c| c.is_ascii_digit())
        {
            rows.push([
                cols[0].to_string(),
                cols[3].to_string(),
                cols[4].to_string(),
                cols[5].to_string(),
            ]);
        } else if cols.len() >= 4 {
            rows.push([
                cols[0].to_string(),
                cols[1].to_string(),
                cols[2].to_string(),
                cols[3].to_string(),
            ]);
        }
    }
    rows
}

/// Extract numeric port from an endpoint such as `0.0.0.0:8080`, `[::]:443`, `:::22`, or `127.0.0.1:80`.
pub fn extract_endpoint_port(endpoint: &str) -> Option<u16> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let end_bracket = rest.find(']')?;
        let after = rest[end_bracket + 1..].strip_prefix(':')?;
        return after.trim().parse::<u16>().ok();
    }
    let (_, port_part) = trimmed.rsplit_once(':')?;
    port_part.trim().parse::<u16>().ok()
}

fn cmp_endpoint_by_port_dir(a: &str, b: &str, ascending: bool) -> Ordering {
    match (extract_endpoint_port(a), extract_endpoint_port(b)) {
        (Some(pa), Some(pb)) => {
            let ord = pa.cmp(&pb).then_with(|| a.cmp(b));
            if ascending {
                ord
            } else {
                ord.reverse()
            }
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => {
            let ord = a.cmp(b);
            if ascending {
                ord
            } else {
                ord.reverse()
            }
        }
    }
}

/// Compare two netstat endpoints numerically by port number (`80` < `443` < `3306` < `8080`, wildcards last).
pub fn cmp_endpoint_by_port(a: &str, b: &str) -> Ordering {
    cmp_endpoint_by_port_dir(a, b, true)
}

fn normalize_action_host(raw_host: &str) -> String {
    let mut host = raw_host.trim().trim_matches(['[', ']']).to_string();
    if let Some(v4) = host.strip_prefix("::ffff:") {
        host = v4.to_string();
    } else if let Some(v4) = host.strip_prefix("::FFFF:") {
        host = v4.to_string();
    }
    if host.is_empty() || matches!(host.as_str(), "0.0.0.0" | "::" | "*" | "::0") {
        "127.0.0.1".to_string()
    } else {
        host
    }
}

fn extract_endpoint_host_port(endpoint: &str) -> Option<(String, u16)> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (host_part, port_part) = if let Some(rest) = trimmed.strip_prefix('[') {
        let end_bracket = rest.find(']')?;
        let host = &rest[..end_bracket];
        let port = rest[end_bracket + 1..].strip_prefix(':')?;
        (host, port)
    } else {
        trimmed.rsplit_once(':')?
    };
    let port = port_part.trim().parse::<u16>().ok()?;
    if port == 0 {
        return None;
    }
    Some((normalize_action_host(host_part), port))
}

fn is_listen_state(state: &str) -> bool {
    let up = state.trim().to_ascii_uppercase();
    up == "LISTEN" || up == "LISTENING"
}

fn is_estab_state(state: &str) -> bool {
    let up = state.trim().to_ascii_uppercase();
    up == "ESTABLISHED" || up == "ESTAB"
}

fn extract_row_action_endpoint(row: &[String; 4]) -> Option<(String, u16)> {
    if is_listen_state(&row[3]) {
        extract_endpoint_host_port(&row[1]).or_else(|| extract_endpoint_host_port(&row[2]))
    } else {
        extract_endpoint_host_port(&row[2]).or_else(|| extract_endpoint_host_port(&row[1]))
    }
}

fn status_is_open(status: &str) -> bool {
    matches!(
        status.trim().to_ascii_lowercase().as_str(),
        "open" | "opened" | "open|filtered" | "up" | "listening" | "listen" | "reachable" | "true"
    ) || status.trim() == "开放"
}

fn is_port_scan_status_token(tok: &str) -> bool {
    matches!(
        tok.trim().to_ascii_lowercase().as_str(),
        "open"
            | "opened"
            | "closed"
            | "filtered"
            | "unfiltered"
            | "open|filtered"
            | "closed|filtered"
            | "timeout"
            | "refused"
            | "unreachable"
            | "up"
            | "down"
            | "listening"
            | "listen"
            | "reachable"
    ) || matches!(tok.trim(), "开放" | "关闭" | "超时")
}

fn sanitize_single_line(text: &str) -> String {
    text.replace(['\r', '\n', '\t'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_u16_value(v: &Value) -> Option<u16> {
    if let Some(n) = v.as_u64() {
        u16::try_from(n).ok().filter(|&p| p > 0)
    } else if let Some(s) = v.as_str() {
        s.trim().parse::<u16>().ok().filter(|&p| p > 0)
    } else {
        None
    }
}

fn extract_json_host(obj: &serde_json::Map<String, Value>) -> Option<String> {
    for key in ["host", "target", "ip", "address"] {
        if let Some(s) = obj.get(key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn parse_scan_json_item(
    item: &Value,
    default_host: &str,
    default_open: bool,
) -> Option<PortScanRow> {
    if let Some(port) = parse_u16_value(item) {
        let status = if default_open { "open" } else { "closed" }.to_string();
        return Some(PortScanRow {
            host: default_host.to_string(),
            port,
            open: default_open,
            status,
            service: String::new(),
        });
    }
    let obj = item.as_object()?;
    let mut host = extract_json_host(obj).unwrap_or_else(|| default_host.to_string());
    let mut port = obj.get("port").and_then(parse_u16_value);

    if port.is_none() {
        let addr_opt = obj
            .get("addr")
            .or_else(|| obj.get("endpoint"))
            .and_then(Value::as_str)
            .and_then(parse_raw_host_port);
        if let Some((h, p)) = addr_opt {
            if host.is_empty() {
                host = h;
            }
            port = Some(p);
        }
    }
    let port = port?;

    let status_raw = obj
        .get("status")
        .or_else(|| obj.get("state"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let open_flag = obj.get("open").and_then(Value::as_bool);

    let (open, status) = match (open_flag, status_raw) {
        (Some(o), Some(s)) => (o, s.to_string()),
        (Some(o), None) => (o, if o { "open" } else { "closed" }.to_string()),
        (None, Some(s)) => (status_is_open(s), s.to_string()),
        (None, None) => (
            default_open,
            if default_open { "open" } else { "closed" }.to_string(),
        ),
    };

    let service_raw = obj
        .get("service")
        .or_else(|| obj.get("proto"))
        .or_else(|| obj.get("protocol"))
        .and_then(Value::as_str)
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty());
    let banner_raw = obj
        .get("banner")
        .or_else(|| obj.get("info"))
        .or_else(|| obj.get("detail"))
        .and_then(Value::as_str)
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty());

    let service = match (service_raw, banner_raw) {
        (Some(s), Some(b)) if b.to_ascii_lowercase().starts_with(&s.to_ascii_lowercase()) => b,
        (Some(s), Some(b)) => format!("{s} · {b}"),
        (Some(s), None) => s,
        (None, Some(b)) => b,
        (None, None) => String::new(),
    };

    Some(PortScanRow {
        host,
        port,
        open,
        status,
        service,
    })
}

fn parse_scan_json_value(val: &Value, default_host: &str, out: &mut Vec<PortScanRow>) {
    match val {
        Value::Array(items) => {
            for item in items {
                if let Some(row) = parse_scan_json_item(item, default_host, true) {
                    out.push(row);
                }
            }
        }
        Value::Object(obj) => {
            let host = extract_json_host(obj).unwrap_or_else(|| default_host.to_string());
            let mut matched_structured = false;

            if let Some(arr) = obj.get("results").and_then(Value::as_array) {
                matched_structured = true;
                for item in arr {
                    if let Some(row) = parse_scan_json_item(item, &host, true) {
                        out.push(row);
                    }
                }
            } else if obj.get("open_ports").is_some() || obj.get("closed_ports").is_some() {
                matched_structured = true;
                if let Some(arr) = obj.get("open_ports").and_then(Value::as_array) {
                    for item in arr {
                        if let Some(row) = parse_scan_json_item(item, &host, true) {
                            out.push(row);
                        }
                    }
                }
                if let Some(arr) = obj.get("closed_ports").and_then(Value::as_array) {
                    for item in arr {
                        if let Some(row) = parse_scan_json_item(item, &host, false) {
                            out.push(row);
                        }
                    }
                }
            } else if let Some(arr) = obj.get("ports").and_then(Value::as_array) {
                matched_structured = true;
                for item in arr {
                    if let Some(row) = parse_scan_json_item(item, &host, true) {
                        out.push(row);
                    }
                }
            } else if let Some(arr) = obj
                .get("items")
                .or_else(|| obj.get("scanned"))
                .and_then(Value::as_array)
            {
                matched_structured = true;
                for item in arr {
                    if let Some(row) = parse_scan_json_item(item, &host, true) {
                        out.push(row);
                    }
                }
            }

            if let (false, Some(nested)) = (
                matched_structured,
                obj.get("data").or_else(|| obj.get("result")),
            ) {
                parse_scan_json_value(nested, &host, out);
            }
            if out.is_empty() {
                for key in ["output", "stdout", "raw", "text"] {
                    if let Some(text) = obj.get(key).and_then(Value::as_str) {
                        parse_scan_text_lines(text, &host, out);
                        if !out.is_empty() {
                            break;
                        }
                    }
                }
            }
            if out.is_empty() && obj.contains_key("port") {
                if let Some(row) = parse_scan_json_item(val, &host, true) {
                    out.push(row);
                }
            }
        }
        Value::String(text) => {
            parse_scan_text_lines(text, default_host, out);
        }
        _ => {}
    }
}

fn parse_raw_host_port(token: &str) -> Option<(String, u16)> {
    let trimmed = token.trim();
    let (host, port_str) = if let Some(rest) = trimmed.strip_prefix('[') {
        let end_bracket = rest.find(']')?;
        let h = rest[..end_bracket].trim();
        let p = rest[end_bracket + 1..].strip_prefix(':')?;
        (h, p)
    } else {
        trimmed.rsplit_once(':')?
    };
    let port = port_str.trim().parse::<u16>().ok()?;
    if host.is_empty() || port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

fn parse_scan_text_line(trimmed: &str, current_host: &str) -> Option<PortScanRow> {
    let cols: Vec<&str> = trimmed.split_whitespace().collect();
    if cols.len() < 2 {
        return None;
    }

    if let Some((host, port)) = parse_raw_host_port(cols[0]) {
        if is_port_scan_status_token(cols[1]) {
            let status = cols[1].to_string();
            let service = if cols.len() > 2 {
                cols[2..].join(" ")
            } else {
                String::new()
            };
            return Some(PortScanRow {
                host,
                port,
                open: status_is_open(&status),
                status,
                service,
            });
        }
    }

    if let Some((port_part, proto_part)) = cols[0].split_once('/') {
        let proto_ok = matches!(
            proto_part.to_ascii_lowercase().as_str(),
            "tcp" | "udp" | "sctp"
        );
        let port = port_part.parse::<u16>().ok().filter(|&p| p > 0);
        if let (true, Some(port), true) = (proto_ok, port, is_port_scan_status_token(cols[1])) {
            let status = cols[1].to_string();
            let service = if cols.len() > 2 {
                cols[2..].join(" ")
            } else {
                String::new()
            };
            return Some(PortScanRow {
                host: current_host.to_string(),
                port,
                open: status_is_open(&status),
                status,
                service,
            });
        }
    }

    if cols.len() >= 3 {
        let port = cols[1].parse::<u16>().ok().filter(|&p| p > 0);
        if let (Some(port), true) = (port, is_port_scan_status_token(cols[2])) {
            let status = cols[2].to_string();
            let service = if cols.len() > 3 {
                cols[3..].join(" ")
            } else {
                String::new()
            };
            return Some(PortScanRow {
                host: cols[0].to_string(),
                port,
                open: status_is_open(&status),
                status,
                service,
            });
        }
    }

    let port = cols[0].parse::<u16>().ok().filter(|&p| p > 0);
    if let (Some(port), true) = (port, is_port_scan_status_token(cols[1])) {
        let status = cols[1].to_string();
        let service = if cols.len() > 2 {
            cols[2..].join(" ")
        } else {
            String::new()
        };
        return Some(PortScanRow {
            host: current_host.to_string(),
            port,
            open: status_is_open(&status),
            status,
            service,
        });
    }

    None
}

fn parse_scan_text_lines(raw: &str, default_host: &str, out: &mut Vec<PortScanRow>) {
    let mut current_host = default_host.to_string();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("Nmap scan report for ")
            .or_else(|| trimmed.strip_prefix("Host:"))
            .or_else(|| trimmed.strip_prefix("Target:"))
        {
            let h = rest
                .trim()
                .trim_matches(['(', ')'])
                .split_whitespace()
                .next()
                .unwrap_or("");
            if !h.is_empty() {
                current_host = h.to_string();
            }
            continue;
        }
        if let Some(row) = parse_scan_text_line(trimmed, &current_host) {
            out.push(row);
        }
    }
}

/// Parse port scan JSON (`open_ports` / `ports` / `results` / arrays) or common text lines
/// (`127.0.0.1:80 open`, `80/tcp open http`) into structured [`PortScanRow`] items.
pub fn parse_port_scan_rows(raw: &str) -> Vec<PortScanRow> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        parse_scan_json_value(&val, "", &mut rows);
        return rows;
    }
    parse_scan_text_lines(trimmed, "", &mut rows);
    rows
}

fn render_summary_strip(
    ui: &mut Ui<'_>,
    palette: &Palette,
    left_text: &str,
    right_text: Option<&str>,
) {
    components::hline(ui, palette);
    ui.column()
        .w_fill()
        .h(22.0)
        .bg(palette.bg_surface)
        .px(10)
        .children(|ui| {
            ui.row().fill().items_center().children(|ui| {
                ui.text(left_text)
                    .text_sm()
                    .text_color(palette.text_muted);
                ui.spacer();
                if let Some(right) = right_text {
                    ui.text(right)
                        .mono()
                        .text_sm()
                        .text_color(palette.text_muted);
                }
            });
        });
}

fn netstat_state_color(palette: &Palette, state: &str) -> cpui::Color {
    let up = state.trim().to_ascii_uppercase();
    if up == "LISTEN" || up == "LISTENING" {
        palette.accent_text
    } else if up == "ESTABLISHED" || up == "ESTAB" {
        palette.success
    } else if up == "TIME_WAIT" || up == "CLOSE_WAIT" {
        palette.warning
    } else {
        palette.text_muted
    }
}

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Network);

    let mut do_netstat = force_refresh;
    let mut do_scan = false;
    let mut do_probe = false;
    let mut cancel_netstat = false;
    let mut cancel_scan = false;
    let mut cancel_probe = false;
    let mut copy_tsv_req = false;

    let is_online = matches!(
        state.shell_states.get(shell_id),
        Some(TargetConnState::Online { .. })
    );

    {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            if is_online {
                do_netstat = true;
            }
        }
    }

    let mut toast_errs: Vec<String> = Vec::new();
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;
    {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_netstat) {
            let ms = st
                .netstat_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(text) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.netstat_elapsed_ms = ms;
                    st.netstat_text = text;
                    st.netstat_error = None;
                }
                Err(e) => {
                    let msg = format!("获取网络状态失败: {e}");
                    st.netstat_error = Some(msg.clone());
                    toast_errs.push(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_scan) {
            let ms = st
                .scan_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(resp) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.scan_elapsed_ms = ms;
                    st.scan_error = None;
                    st.scan_task_id = extract_task_id(&resp.result);
                    st.scan_output = pretty_json(&resp.result);
                    st.scan_selected_row = None;
                }
                Err(e) => {
                    let msg = format!("端口扫描执行失败: {e}");
                    st.scan_error = Some(msg.clone());
                    toast_errs.push(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_probe) {
            let ms = st
                .probe_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(resp) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.probe_elapsed_ms = ms;
                    st.probe_error = None;
                    st.probe_task_id = extract_task_id(&resp.result);
                    st.probe_output = pretty_json(&resp.result);
                }
                Err(e) => {
                    let msg = format!("端口探测执行失败: {e}");
                    st.probe_error = Some(msg.clone());
                    toast_errs.push(msg);
                }
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    for err in toast_errs {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let current_mode = state
        .workbench_store
        .get_or_default::<NetworkState>(shell_id)
        .sub_mode;
    let focus_netstat_search =
        current_mode == NetSubMode::Netstat && ui.shortcut_pressed(Shortcut::command('f'));

    // Single compound toolbar: sub-mode tabs + active-mode parameters.
    workbench_toolbar(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);

                for (mode, label) in [
                    (NetSubMode::Netstat, "网络连接"),
                    (NetSubMode::PortScan, "端口扫描"),
                    (NetSubMode::TcpProbe, "端口探测"),
                ] {
                    let active = st.sub_mode == mode;
                    let btn = ui.button(label).small();
                    let btn = if active { btn.primary() } else { btn.ghost() };
                    if btn.clicked() {
                        st.sub_mode = mode;
                    }
                }
                ui.vertical_separator();

                match st.sub_mode {
                    NetSubMode::Netstat => {
                        let loading = st.pending_netstat.is_some();
                        ui.text("协议:")
                            .text_sm()
                            .text_color(palette.text_muted);
                        for (proto, label) in [
                            (NetProtoFilter::All, "ALL"),
                            (NetProtoFilter::Tcp, "TCP"),
                            (NetProtoFilter::Udp, "UDP"),
                        ] {
                            let active = st.netstat_proto == proto;
                            let btn = ui.button(label).small();
                            let btn = if active { btn.primary() } else { btn.ghost() };
                            if btn.clicked() {
                                st.netstat_proto = proto;
                            }
                        }
                        ui.vertical_separator();
                        ui.text("状态:")
                            .text_sm()
                            .text_color(palette.text_muted);
                        for (state_filter, label) in [
                            (NetStateFilter::All, "ALL"),
                            (NetStateFilter::Listen, "LISTEN"),
                            (NetStateFilter::Estab, "ESTAB"),
                        ] {
                            let active = st.netstat_state == state_filter;
                            let btn = ui.button(label).small();
                            let btn = if active { btn.primary() } else { btn.ghost() };
                            if btn.clicked() {
                                st.netstat_state = state_filter;
                            }
                        }
                        ui.vertical_separator();
                        let search_resp = ui
                            .text_input(&mut st.netstat_filter)
                            .w(150.0)
                            .small()
                            .placeholder("筛选 (Ctrl+F)")
                            .response();
                        if focus_netstat_search {
                            ui.focus(&search_resp);
                        }
                        if search_resp.focused()
                            && ui.key_pressed(Key::Escape)
                            && !st.netstat_filter.is_empty()
                        {
                            st.netstat_filter.clear();
                        }
                        if !st.netstat_filter.is_empty()
                            && ui
                                .button("×")
                                .ghost()
                                .small()
                                .w(24.0)
                                .tooltip("清除过滤")
                                .clicked()
                        {
                            st.netstat_filter.clear();
                        }
                        ui.checkbox(&mut st.raw_netstat, "原始输出")
                            .tooltip("切换原始 netstat 文本视图");

                        let has_netstat = !st.netstat_text.trim().is_empty();
                        ui.spacer();
                        if loading {
                            ui.spinner();
                            if ui.button("取消").outline().small().clicked() {
                                cancel_netstat = true;
                            }
                        }
                        if ui
                            .button("复制 TSV")
                            .outline()
                            .small()
                            .disabled(!has_netstat)
                            .clicked()
                        {
                            copy_tsv_req = true;
                        }
                        if ui
                            .button("刷新")
                            .primary()
                            .small()
                            .disabled(loading)
                            .clicked()
                        {
                            do_netstat = true;
                        }
                    }
                    NetSubMode::PortScan => {
                        let loading = st.pending_scan.is_some();
                        ui.text("主机")
                            .text_sm()
                            .text_color(palette.text_muted);
                        let host_resp = ui
                            .text_input(&mut st.scan_host)
                            .small()
                            .w(108.0)
                            .placeholder("127.0.0.1")
                            .response();
                        ui.text("端口")
                            .text_sm()
                            .text_color(palette.text_muted);
                        let ports_resp = ui
                            .text_input(&mut st.scan_ports)
                            .small()
                            .w(138.0)
                            .placeholder("80,443,8000-8010")
                            .response();
                        let preset_resp = ui.button("预设 ▼").outline().small().response();
                        ui.popover(&preset_resp).children(|ui| {
                            ui.column().w(220.0).gap(2).children(|ui| {
                                for &(label, ports) in PORT_SCAN_PRESETS {
                                    let selected = st.scan_ports.trim() == ports;
                                    if ui.menu_item(label).checked(selected).clicked() {
                                        st.scan_ports = ports.to_string();
                                    }
                                }
                            });
                        });
                        ui.number_input(&mut st.scan_timeout_ms, 50..=10_000)
                            .step(50)
                            .w(96.0);
                        ui.text("ms")
                            .text_sm()
                            .text_color(palette.text_muted);
                        let only_btn = ui.button("仅开放").small();
                        let only_btn = if st.scan_only_open {
                            only_btn.primary()
                        } else {
                            only_btn.ghost()
                        };
                        if only_btn.tooltip("仅显示开放端口").clicked() {
                            st.scan_only_open = !st.scan_only_open;
                        }
                        ui.checkbox(&mut st.scan_raw_view, "原始输出")
                            .tooltip("切换原始 JSON 结果视图");

                        let can_scan = !loading
                            && !st.scan_host.trim().is_empty()
                            && !st.scan_ports.trim().is_empty();
                        if can_scan && (host_resp.submitted() || ports_resp.submitted()) {
                            do_scan = true;
                        }
                        ui.spacer();
                        if loading {
                            ui.spinner();
                            if ui.button("取消").outline().small().clicked() {
                                cancel_scan = true;
                            }
                        }
                        if ui
                            .button("开始扫描")
                            .primary()
                            .small()
                            .disabled(!can_scan)
                            .clicked()
                        {
                            do_scan = true;
                        }
                    }
                    NetSubMode::TcpProbe => {
                        let loading = st.pending_probe.is_some();
                        ui.text("主机")
                            .text_sm()
                            .text_color(palette.text_muted);
                        let host_resp = ui
                            .text_input(&mut st.probe_host)
                            .small()
                            .w(164.0)
                            .placeholder("127.0.0.1")
                            .response();
                        ui.text("端口")
                            .text_sm()
                            .text_color(palette.text_muted);
                        ui.number_input(&mut st.probe_port, 1..=65535).w(80.0);
                        ui.text("超时")
                            .text_sm()
                            .text_color(palette.text_muted);
                        ui.number_input(&mut st.probe_timeout_ms, 100..=30_000)
                            .step(100)
                            .w(96.0);
                        ui.text("ms")
                            .text_sm()
                            .text_color(palette.text_muted);

                        let can_probe = !loading && !st.probe_host.trim().is_empty();
                        if can_probe && host_resp.submitted() {
                            do_probe = true;
                        }
                        ui.spacer();
                        if loading {
                            ui.spinner();
                            if ui.button("取消").outline().small().clicked() {
                                cancel_probe = true;
                            }
                        }
                        if ui
                            .button("探测端口")
                            .primary()
                            .small()
                            .disabled(!can_probe)
                            .clicked()
                        {
                            do_probe = true;
                        }
                    }
                }
            });
    });

    if cancel_netstat {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        st.pending_netstat = None;
        st.netstat_started_at = None;
    }
    if cancel_scan {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        st.pending_scan = None;
        st.scan_started_at = None;
    }
    if cancel_probe {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        st.pending_probe = None;
        st.probe_started_at = None;
    }

    let sub_mode = state
        .workbench_store
        .get_or_default::<NetworkState>(shell_id)
        .sub_mode;

    let (_, win_h) = ui.window_size();
    let body_h = (win_h - 62.0 - 30.0 - 40.0).max(160.0);

    let mut probe_prefill_req: Option<(String, u16)> = None;
    let mut forward_prefill_req: Option<(String, u16)> = None;

    match sub_mode {
        NetSubMode::Netstat => {
            let err_copy = state
                .workbench_store
                .get::<NetworkState>(shell_id)
                .and_then(|s| s.netstat_error.clone());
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
                        .get_or_default::<NetworkState>(shell_id)
                        .netstat_error = None;
                }
                components::hline(ui, &palette);
            }

            let (
                raw_text,
                filter_str,
                proto_filter,
                state_filter,
                mut sort_col,
                mut sort_asc,
                raw_mode,
                loading_now,
                selected_state,
                elapsed_ms,
            ) = {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                (
                    st.netstat_text.clone(),
                    st.netstat_filter.trim().to_ascii_lowercase(),
                    st.netstat_proto,
                    st.netstat_state,
                    st.netstat_sort_col,
                    st.netstat_sort_asc,
                    st.raw_netstat,
                    st.pending_netstat.is_some(),
                    st.selected_row,
                    st.netstat_elapsed_ms,
                )
            };

            let parsed_rows = parse_netstat_rows(&raw_text);
            let mut filtered_rows: Vec<&[String; 4]> = parsed_rows
                .iter()
                .filter(|r| {
                    let proto_up = r[0].to_ascii_uppercase();
                    let proto_ok = match proto_filter {
                        NetProtoFilter::All => true,
                        NetProtoFilter::Tcp => proto_up.starts_with("TCP"),
                        NetProtoFilter::Udp => proto_up.starts_with("UDP"),
                    };
                    let state_ok = match state_filter {
                        NetStateFilter::All => true,
                        NetStateFilter::Listen => is_listen_state(&r[3]),
                        NetStateFilter::Estab => is_estab_state(&r[3]),
                    };
                    let kw_ok = filter_str.is_empty()
                        || r.iter()
                            .any(|c| c.to_ascii_lowercase().contains(&filter_str));
                    proto_ok && state_ok && kw_ok
                })
                .collect();

            filtered_rows.sort_by(|a, b| match sort_col {
                NetstatSortCol::Proto => {
                    let ord = a[0]
                        .to_ascii_uppercase()
                        .cmp(&b[0].to_ascii_uppercase())
                        .then_with(|| cmp_endpoint_by_port(&a[1], &b[1]));
                    if sort_asc {
                        ord
                    } else {
                        ord.reverse()
                    }
                }
                NetstatSortCol::Local => cmp_endpoint_by_port_dir(&a[1], &b[1], sort_asc),
                NetstatSortCol::Remote => cmp_endpoint_by_port_dir(&a[2], &b[2], sort_asc),
                NetstatSortCol::State => {
                    let ord = a[3]
                        .to_ascii_uppercase()
                        .cmp(&b[3].to_ascii_uppercase())
                        .then_with(|| cmp_endpoint_by_port(&a[1], &b[1]));
                    if sort_asc {
                        ord
                    } else {
                        ord.reverse()
                    }
                }
            });

            if copy_tsv_req {
                if !raw_mode && !parsed_rows.is_empty() {
                    let mut tsv = String::from("协议\t本地地址\t远端地址\t状态");
                    for r in &filtered_rows {
                        tsv.push('\n');
                        tsv.push_str(&r[0]);
                        tsv.push('\t');
                        tsv.push_str(&r[1]);
                        tsv.push('\t');
                        tsv.push_str(&r[2]);
                        tsv.push('\t');
                        tsv.push_str(&r[3]);
                    }
                    ui.copy_text(tsv);
                    state.toast_info("已复制 TSV 到剪贴板");
                } else if !raw_text.trim().is_empty() {
                    ui.copy_text(raw_text.clone());
                    state.toast_info("已复制到剪贴板");
                }
            }

            let listen_cnt = filtered_rows
                .iter()
                .filter(|r| is_listen_state(&r[3]))
                .count();
            let estab_cnt = filtered_rows
                .iter()
                .filter(|r| is_estab_state(&r[3]))
                .count();
            let summary_left = if filtered_rows.len() == parsed_rows.len() {
                format!(
                    "共 {} 条 · LISTEN {} · ESTAB {}",
                    filtered_rows.len(),
                    listen_cnt,
                    estab_cnt
                )
            } else {
                format!(
                    "共 {} 条（筛选自 {}） · LISTEN {} · ESTAB {}",
                    filtered_rows.len(),
                    parsed_rows.len(),
                    listen_cnt,
                    estab_cnt
                )
            };
            let summary_right = elapsed_ms.map(|ms| format!("{ms} ms"));

            let mut sort_update: Option<(NetstatSortCol, bool)> = None;
            if raw_text.trim().is_empty() {
                if loading_now {
                    ui.row().w_fill().items_center().gap(8).px(16).py(18).children(|ui| {
                        ui.spinner();
                        ui.text("正在采集远端网络连接...")
                            .text_sm()
                            .text_color(palette.text_muted);
                    });
                } else {
                    wb_empty_table_hint(
                        ui,
                        &palette,
                        "暂无网络连接数据 — 点击上方「刷新」采集监听端口与连接表",
                    );
                }
                render_summary_strip(ui, &palette, &summary_left, summary_right.as_deref());
            } else if !raw_mode && !parsed_rows.is_empty() {
                let mut selected_row = selected_state;
                if filtered_rows.is_empty() {
                    wb_empty_table_hint(ui, &palette, "当前过滤条件下无匹配的网络连接");
                } else {
                    let columns = [
                        TableColumn::new("协议").w(86.0).sortable(),
                        TableColumn::new("本地地址").w_fill().sortable(),
                        TableColumn::new("远端地址").w_fill().sortable(),
                        TableColumn::new("状态").w(136.0).sortable(),
                    ];
                    let sort_index = match sort_col {
                        NetstatSortCol::Proto => 0,
                        NetstatSortCol::Local => 1,
                        NetstatSortCol::Remote => 2,
                        NetstatSortCol::State => 3,
                    };
                    let mut sort: Option<Sort> = Some(if sort_asc {
                        Sort::ascending(sort_index)
                    } else {
                        Sort::descending(sort_index)
                    });
                    let mut copy_cell_req: Option<String> = None;
                    let mut next_selected: Option<usize> = None;
                    let table = ui
                        .table(&columns, filtered_rows.len())
                        .row_height(26.0)
                        .h((body_h - 40.0).max(120.0))
                        .selected(&mut selected_row)
                        .sort(&mut sort)
                        .show(|row, i| {
                            let r = filtered_rows[i];
                            let row_resp = row.response();
                            let action_ep = extract_row_action_endpoint(r);
                            row.cell(|ui| {
                                ui.context_menu(&row_resp).children(|ui| {
                                    if ui.menu_item("复制行 (TSV)").clicked() {
                                        copy_cell_req = Some(r.join("\t"));
                                    }
                                    if ui.menu_item("复制本地地址").clicked() {
                                        copy_cell_req = Some(r[1].clone());
                                    }
                                    if ui.menu_item("复制远端地址").clicked() {
                                        copy_cell_req = Some(r[2].clone());
                                    }
                                    if let Some((host, port)) = action_ep {
                                        ui.menu_separator();
                                        let ep_label = format_endpoint(&host, port);
                                        if ui
                                            .menu_item("探测此端口")
                                            .description(ep_label.as_str())
                                            .clicked()
                                        {
                                            probe_prefill_req = Some((host.clone(), port));
                                        }
                                        if ui
                                            .menu_item("一键转发此端口")
                                            .description(format!(
                                                "预填目标 {ep_label} 并切换到端口转发"
                                            ))
                                            .clicked()
                                        {
                                            forward_prefill_req = Some((host.clone(), port));
                                        }
                                    }
                                });
                                ui.text(r[0].as_str()).mono().text_sm();
                            });
                            row.text(r[1].as_str())
                                .mono()
                                .text_sm()
                                .truncate()
                                .tooltip(r[1].clone());
                            row.text(r[2].as_str())
                                .mono()
                                .text_sm()
                                .truncate()
                                .tooltip(r[2].clone());
                            let st_color = netstat_state_color(&palette, &r[3]);
                            row.text(r[3].as_str())
                                .mono()
                                .text_sm()
                                .text_color(st_color);
                        });
                    if table.sort_changed() {
                        if let Some(s) = sort {
                            let col = match s.column {
                                0 => NetstatSortCol::Proto,
                                1 => NetstatSortCol::Local,
                                2 => NetstatSortCol::Remote,
                                _ => NetstatSortCol::State,
                            };
                            sort_update = Some((
                                col,
                                s.direction == SortDirection::Ascending,
                            ));
                        }
                    }
                    if selected_row != selected_state {
                        if let Some(i) = selected_row {
                            next_selected = Some(i);
                        }
                    }
                    if let Some(sel) = next_selected {
                        state
                            .workbench_store
                            .get_or_default::<NetworkState>(shell_id)
                            .selected_row = Some(sel);
                    }
                    if let Some(txt) = copy_cell_req {
                        ui.copy_text(txt);
                        state.toast_info("已复制到剪贴板");
                    }
                }
                render_summary_strip(ui, &palette, &summary_left, summary_right.as_deref());
            } else {
                let filtered_text = if filter_str.is_empty() {
                    raw_text
                } else {
                    raw_text
                        .lines()
                        .filter(|l| l.to_ascii_lowercase().contains(&filter_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                let mut buf = filtered_text;
                ui.column()
                    .w_fill()
                    .h((body_h - 40.0).max(120.0))
                    .bg(palette.code_bg)
                    .border(1.0, palette.border)
                    .rounded(2.0)
                    .p(8)
                    .children(|ui| {
                        ui.textarea(&mut buf)
                            .mono()
                            .unframed()
                            .read_only()
                            .no_wrap()
                            .h_fill()
                            .w_fill();
                    });
                render_summary_strip(ui, &palette, &summary_left, summary_right.as_deref());
            }

            if let Some((col, asc)) = sort_update {
                sort_col = col;
                sort_asc = asc;
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                st.netstat_sort_col = sort_col;
                st.netstat_sort_asc = sort_asc;
            }
        }
        NetSubMode::PortScan => {
            let (
                scan_host_fallback,
                scan_only_open,
                scan_raw_view,
                mut sort_col,
                mut sort_asc,
                selected_state,
                loading_now,
                elapsed_ms,
                task_id,
                raw_output_snapshot,
                err_snapshot,
            ) = {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                (
                    st.scan_host.trim().to_string(),
                    st.scan_only_open,
                    st.scan_raw_view,
                    st.scan_sort_col,
                    st.scan_sort_asc,
                    st.scan_selected_row,
                    st.pending_scan.is_some(),
                    st.scan_elapsed_ms,
                    st.scan_task_id.clone(),
                    st.scan_output.clone(),
                    st.scan_error.clone(),
                )
            };

            let parsed_scan_rows = parse_port_scan_rows(&raw_output_snapshot);
            let show_raw_fallback = scan_raw_view
                || (!raw_output_snapshot.trim().is_empty() && parsed_scan_rows.is_empty());

            if show_raw_fallback {
                let (mut out, mut err) = {
                    let st = state
                        .workbench_store
                        .get_or_default::<NetworkState>(shell_id);
                    (std::mem::take(&mut st.scan_output), st.scan_error.take())
                };
                let id_salt = format!("port_scan_out_{shell_id}");
                let extra_meta = if !parsed_scan_rows.is_empty() {
                    Some(format!("{} 条端口记录", parsed_scan_rows.len()))
                } else {
                    None
                };
                render_result_area_with_meta(
                    ui,
                    state,
                    ResultAreaSpec {
                        id_salt: &id_salt,
                        title: "端口扫描结果（原始 JSON）",
                        loading: loading_now,
                        task_id: task_id.as_deref(),
                        max_height: (body_h - 40.0).max(160.0),
                    },
                    elapsed_ms,
                    extra_meta.as_deref(),
                    &mut out,
                    &mut err,
                );
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                st.scan_output = out;
                st.scan_error = err;
            } else {
                if let Some(err) = err_snapshot {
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
                            .get_or_default::<NetworkState>(shell_id)
                            .scan_error = None;
                    }
                    components::hline(ui, &palette);
                }

                let open_total = parsed_scan_rows.iter().filter(|r| r.open).count();
                let mut visible_rows: Vec<&PortScanRow> = parsed_scan_rows
                    .iter()
                    .filter(|r| !scan_only_open || r.open)
                    .collect();

                visible_rows.sort_by(|a, b| {
                    let ha = if a.host.is_empty() {
                        scan_host_fallback.as_str()
                    } else {
                        a.host.as_str()
                    };
                    let hb = if b.host.is_empty() {
                        scan_host_fallback.as_str()
                    } else {
                        b.host.as_str()
                    };
                    let ord = match sort_col {
                        PortScanSortCol::Host => ha.cmp(hb).then_with(|| a.port.cmp(&b.port)),
                        PortScanSortCol::Port => a.port.cmp(&b.port).then_with(|| ha.cmp(hb)),
                        PortScanSortCol::Status => (!a.open)
                            .cmp(&(!b.open))
                            .then_with(|| a.status.cmp(&b.status))
                            .then_with(|| a.port.cmp(&b.port)),
                        PortScanSortCol::Service => a
                            .service
                            .to_ascii_lowercase()
                            .cmp(&b.service.to_ascii_lowercase())
                            .then_with(|| a.port.cmp(&b.port)),
                    };
                    if sort_asc {
                        ord
                    } else {
                        ord.reverse()
                    }
                });

                let mut sort_update: Option<(PortScanSortCol, bool)> = None;
                let mut copy_req: Option<String> = None;
                if visible_rows.is_empty() {
                    if loading_now {
                        ui.row().w_fill().items_center().gap(8).px(16).py(18).children(|ui| {
                            ui.spinner();
                            ui.text("正在执行远端端口扫描...")
                                .text_sm()
                                .text_color(palette.text_muted);
                        });
                    } else if parsed_scan_rows.is_empty() {
                        wb_empty_table_hint(
                            ui,
                            &palette,
                            "暂无扫描结果 — 输入主机与端口范围，按 Enter 或点击「开始扫描」",
                        );
                    } else {
                        wb_empty_table_hint(
                            ui,
                            &palette,
                            "未发现开放端口 — 关闭上方「仅开放」可查看全部扫描结果",
                        );
                    }
                } else {
                    let columns = [
                        TableColumn::new("目标地址").w(176.0).sortable(),
                        TableColumn::new("端口").w(88.0).sortable(),
                        TableColumn::new("状态").w(110.0).sortable(),
                        TableColumn::new("服务/Banner").w_fill().sortable(),
                    ];
                    let sort_index = match sort_col {
                        PortScanSortCol::Host => 0,
                        PortScanSortCol::Port => 1,
                        PortScanSortCol::Status => 2,
                        PortScanSortCol::Service => 3,
                    };
                    let mut sort: Option<Sort> = Some(if sort_asc {
                        Sort::ascending(sort_index)
                    } else {
                        Sort::descending(sort_index)
                    });
                    let mut selected_row = selected_state;
                    let table = ui
                        .table(&columns, visible_rows.len())
                        .row_height(26.0)
                        .h((body_h - 40.0).max(120.0))
                        .selected(&mut selected_row)
                        .sort(&mut sort)
                        .show(|row, i| {
                            let r = visible_rows[i];
                            let resolved_host = if r.host.is_empty() {
                                if scan_host_fallback.is_empty() {
                                    "127.0.0.1".to_string()
                                } else {
                                    scan_host_fallback.clone()
                                }
                            } else {
                                r.host.clone()
                            };
                            let ep_str = format_endpoint(&resolved_host, r.port);
                            let row_resp = row.response();
                            row.cell(|ui| {
                                ui.context_menu(&row_resp).children(|ui| {
                                    if ui.menu_item("复制地址 (host:port)").clicked() {
                                        copy_req = Some(ep_str.clone());
                                    }
                                    if ui.menu_item("复制行 (TSV)").clicked() {
                                        copy_req = Some(format!(
                                            "{}\t{}\t{}\t{}",
                                            resolved_host, r.port, r.status, r.service
                                        ));
                                    }
                                    ui.menu_separator();
                                    if ui
                                        .menu_item("探测此端口")
                                        .description(ep_str.as_str())
                                        .clicked()
                                    {
                                        probe_prefill_req =
                                            Some((resolved_host.clone(), r.port));
                                    }
                                    if ui
                                        .menu_item("一键转发此端口")
                                        .description(format!(
                                            "预填目标 {ep_str} 并切换到端口转发"
                                        ))
                                        .clicked()
                                    {
                                        forward_prefill_req =
                                            Some((resolved_host.clone(), r.port));
                                    }
                                });
                                ui.text(resolved_host.as_str())
                                    .mono()
                                    .text_sm()
                                    .truncate()
                                    .tooltip(resolved_host.clone());
                            });
                            row.text(r.port.to_string()).mono().text_sm();
                            let st_col = if r.open {
                                palette.success
                            } else if r.status.eq_ignore_ascii_case("filtered")
                                || r.status.eq_ignore_ascii_case("timeout")
                            {
                                palette.warning
                            } else {
                                palette.text_muted
                            };
                            row.text(r.status.as_str())
                                .mono()
                                .text_sm()
                                .text_color(st_col);
                            let (svc_txt, svc_col) = if r.service.is_empty() {
                                ("-", palette.text_muted)
                            } else {
                                (r.service.as_str(), palette.text_primary)
                            };
                            row.text(svc_txt)
                                .mono()
                                .text_sm()
                                .text_color(svc_col)
                                .truncate()
                                .tooltip(svc_txt.to_string());
                        });
                    if table.sort_changed() {
                        if let Some(s) = sort {
                            let col = match s.column {
                                0 => PortScanSortCol::Host,
                                1 => PortScanSortCol::Port,
                                2 => PortScanSortCol::Status,
                                _ => PortScanSortCol::Service,
                            };
                            sort_update = Some((
                                col,
                                s.direction == SortDirection::Ascending,
                            ));
                        }
                    }
                    if selected_row != selected_state {
                        if let Some(i) = selected_row {
                            state
                                .workbench_store
                                .get_or_default::<NetworkState>(shell_id)
                                .scan_selected_row = Some(i);
                        }
                    }
                }
                if let Some((col, asc)) = sort_update {
                    sort_col = col;
                    sort_asc = asc;
                    let st = state
                        .workbench_store
                        .get_or_default::<NetworkState>(shell_id);
                    st.scan_sort_col = sort_col;
                    st.scan_sort_asc = sort_asc;
                }
                if let Some(txt) = copy_req {
                    ui.copy_text(txt);
                    state.toast_info("已复制到剪贴板");
                }
                let summary_left = format!(
                    "共 {} 条 · 开放 {} · 显示 {}",
                    parsed_scan_rows.len(),
                    open_total,
                    visible_rows.len()
                );
                let summary_right = elapsed_ms.map(|ms| format!("{ms} ms"));
                render_summary_strip(ui, &palette, &summary_left, summary_right.as_deref());
            }
        }
        NetSubMode::TcpProbe => {
            let (mut out, mut err, loading, tid, elapsed_ms, target_meta) = {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                let meta = if !st.probe_host.trim().is_empty() {
                    Some(format_endpoint(st.probe_host.trim(), st.probe_port))
                } else {
                    None
                };
                (
                    std::mem::take(&mut st.probe_output),
                    st.probe_error.take(),
                    st.pending_probe.is_some(),
                    st.probe_task_id.clone(),
                    st.probe_elapsed_ms,
                    meta,
                )
            };
            let id_salt = format!("tcp_probe_out_{shell_id}");
            render_result_area_with_meta(
                ui,
                state,
                ResultAreaSpec {
                    id_salt: &id_salt,
                    title: "探测结果",
                    loading,
                    task_id: tid.as_deref(),
                    max_height: (body_h - 40.0).max(160.0),
                },
                elapsed_ms,
                target_meta.as_deref(),
                &mut out,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<NetworkState>(shell_id);
            st.probe_output = out;
            st.probe_error = err;
        }
    }

    if let Some((host, port)) = probe_prefill_req {
        let ep = format_endpoint(&host, port);
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        st.probe_host = host;
        st.probe_port = port;
        st.sub_mode = NetSubMode::TcpProbe;
        state.toast_info(format!("已带入探测目标 {ep}"));
    }
    if let Some((host, port)) = forward_prefill_req {
        super::port_forward::prefill_target_and_switch(state, shell_id, &host, port);
    }

    if do_netstat {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        if st.pending_netstat.is_none() {
            st.netstat_started_at = Some(Instant::now());
            st.pending_netstat = Some(backend.shell_netstat(shell_id));
        }
    }
    if do_scan {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        if st.pending_scan.is_none() {
            st.scan_started_at = Some(Instant::now());
            st.pending_scan = Some(backend.execute_plugin(
                shell_id,
                "network.port_scan",
                json!({
                    "host": st.scan_host.trim(),
                    "ports": st.scan_ports.trim(),
                    "timeout_ms": st.scan_timeout_ms,
                }),
            ));
        }
    }
    if do_probe {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        if st.pending_probe.is_none() {
            st.probe_started_at = Some(Instant::now());
            st.pending_probe = Some(backend.execute_plugin(
                shell_id,
                "network.tcp_probe",
                json!({
                    "host": st.probe_host.trim(),
                    "port": st.probe_port,
                    "timeout_ms": st.probe_timeout_ms,
                }),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_port_scan_rows_handles_json_and_text_formats() {
        let json_open_ports = r#"{"host":"10.0.0.8","open_ports":[80,443,3306]}"#;
        let rows = parse_port_scan_rows(json_open_ports);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].host, "10.0.0.8");
        assert_eq!(rows[0].port, 80);
        assert!(rows[0].open);
        assert_eq!(rows[2].port, 3306);

        let json_results = r#"{
            "target": "192.168.1.5",
            "results": [
                {"port": 22, "open": true, "service": "ssh", "banner": "OpenSSH_8.9"},
                {"port": 8080, "status": "closed"}
            ]
        }"#;
        let rows = parse_port_scan_rows(json_results);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].host, "192.168.1.5");
        assert_eq!(rows[0].port, 22);
        assert!(rows[0].open);
        assert_eq!(rows[0].service, "ssh · OpenSSH_8.9");
        assert_eq!(rows[1].port, 8080);
        assert!(!rows[1].open);
        assert_eq!(rows[1].status, "closed");

        let json_array = r#"[{"host":"127.0.0.1","port":6379,"status":"open","service":"redis"}]"#;
        let rows = parse_port_scan_rows(json_array);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].port, 6379);
        assert_eq!(rows[0].service, "redis");

        let text_lines = "\
127.0.0.1:80 open http
127.0.0.1:443 closed
80/tcp open http
3306/tcp filtered mysql
[::1]:8080 open http-proxy
";
        let rows = parse_port_scan_rows(text_lines);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].host, "127.0.0.1");
        assert_eq!(rows[0].port, 80);
        assert!(rows[0].open);
        assert_eq!(rows[0].service, "http");
        assert!(!rows[1].open);
        assert_eq!(rows[2].port, 80);
        assert_eq!(rows[2].service, "http");
        assert_eq!(rows[3].port, 3306);
        assert!(!rows[3].open);
        assert_eq!(rows[3].status, "filtered");
        assert_eq!(rows[4].host, "::1");
        assert_eq!(rows[4].port, 8080);
        assert!(rows[4].open);

        assert!(parse_port_scan_rows(r#"{"status":"queued","task_id":"t1"}"#).is_empty());
    }

    #[test]
    fn netstat_endpoint_numeric_port_sorting() {
        assert_eq!(extract_endpoint_port("0.0.0.0:80"), Some(80));
        assert_eq!(extract_endpoint_port("[::]:443"), Some(443));
        assert_eq!(extract_endpoint_port(":::22"), Some(22));
        assert_eq!(extract_endpoint_port("127.0.0.1:3306"), Some(3306));
        assert_eq!(extract_endpoint_port("0.0.0.0:*"), None);

        let mut endpoints = vec![
            "0.0.0.0:8080",
            "0.0.0.0:3306",
            "0.0.0.0:*",
            "0.0.0.0:80",
            "[::]:443",
        ];
        endpoints.sort_by(|a, b| cmp_endpoint_by_port(a, b));
        assert_eq!(
            endpoints,
            vec![
                "0.0.0.0:80",
                "[::]:443",
                "0.0.0.0:3306",
                "0.0.0.0:8080",
                "0.0.0.0:*",
            ]
        );
    }

    #[test]
    fn action_endpoint_extraction_normalizes_wildcards() {
        let listen_row = [
            "TCP".into(),
            "0.0.0.0:3306".into(),
            "0.0.0.0:0".into(),
            "LISTENING".into(),
        ];
        assert_eq!(
            extract_row_action_endpoint(&listen_row),
            Some(("127.0.0.1".into(), 3306))
        );

        let ipv6_listen = [
            "tcp6".into(),
            "[::]:8080".into(),
            "[::]:*".into(),
            "LISTEN".into(),
        ];
        assert_eq!(
            extract_row_action_endpoint(&ipv6_listen),
            Some(("127.0.0.1".into(), 8080))
        );

        let estab_row = [
            "TCP".into(),
            "10.0.0.2:51234".into(),
            "10.0.0.5:6379".into(),
            "ESTABLISHED".into(),
        ];
        assert_eq!(
            extract_row_action_endpoint(&estab_row),
            Some(("10.0.0.5".into(), 6379))
        );
    }
}
