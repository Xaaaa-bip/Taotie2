//! NetworkTab: Structured Netstat DataView + TCP Port Scan + TCP Port Probe.

use std::cmp::Ordering;
use std::time::Instant;

use egui::{CornerRadius, FontId, RichText, Stroke, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use serde_json::{json, Value};

use crate::backend::{PendingResult, PluginExecuteResponse};
use crate::ui::components::{
    code_block, copy_to_clipboard, error_banner, ghost_button, hline, primary_button,
    secondary_button, set_table_hovered_row, underline_tab, vline,
};
use crate::ui::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::theme::{self, metrics, Palette};
use crate::ui::workbench::common::{
    extract_task_id, format_endpoint, pretty_json, render_result_area_with_meta, take_tab_refresh,
    wb_empty_table_hint, wb_sortable_header_cell, wb_table_cell_bg_hover, workbench_table_frame,
    workbench_toolbar, ResultAreaSpec,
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
        // Linux netstat (`tcp 0 0 0.0.0.0:80 0.0.0.0:* LISTEN`) vs Windows (`TCP 0.0.0.0:80 0.0.0.0:0 LISTENING`)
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

    // Pattern 1: `127.0.0.1:80 open [http ...]` or `[::1]:8080 open http-proxy`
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

    // Pattern 2: `80/tcp open [http ...]`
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

    // Pattern 3: `127.0.0.1 80 open [http ...]`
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

    // Pattern 4: `80 open [http ...]`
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

fn filter_chip(ui: &mut Ui, palette: &Palette, text: &str, active: bool) -> egui::Response {
    let bold_font = theme::semibold_font_for(ui, metrics::FONT_SM);
    let regular_font = FontId::proportional(metrics::FONT_SM);
    let reserved_w = ui.fonts(|f| {
        f.layout_no_wrap(text.to_string(), bold_font.clone(), palette.text_primary)
            .size()
            .x
    });
    let desired = Vec2::new(reserved_w + 14.0, metrics::CONTROL_H);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let (fill, stroke, font, fg) = if active {
            (
                palette.bg_selected,
                Stroke::new(metrics::STROKE_UI, palette.accent),
                bold_font,
                palette.accent_text,
            )
        } else if resp.hovered() {
            (
                palette.bg_hover,
                Stroke::new(metrics::STROKE_UI, palette.border),
                regular_font,
                palette.text_primary,
            )
        } else {
            (
                egui::Color32::TRANSPARENT,
                Stroke::NONE,
                regular_font,
                palette.text_muted,
            )
        };
        if fill != egui::Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(metrics::RADIUS_CTRL), fill);
        }
        if stroke != Stroke::NONE {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, fg));
        ui.painter().galley(
            egui::pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            fg,
        );
    }
    resp
}

fn render_summary_strip(ui: &mut Ui, palette: &Palette, left_text: &str, right_text: Option<&str>) {
    hline(ui, palette);
    egui::Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(egui::Margin::symmetric(10, 0))
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            let strip_w = if avail_w.is_finite() && avail_w > 0.0 {
                avail_w
            } else {
                240.0
            };
            ui.allocate_ui_with_layout(
                Vec2::new(strip_w, 22.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(left_text)
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    );
                    if let Some(right) = right_text {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(right)
                                    .monospace()
                                    .size(metrics::FONT_XS)
                                    .color(palette.text_muted),
                            );
                        });
                    }
                },
            );
        });
}

fn safe_panel_width(ui: &Ui, min_w: f32) -> f32 {
    let w = ui.available_width();
    if w.is_finite() {
        w.max(min_w)
    } else {
        min_w.max(600.0)
    }
}

fn safe_avail_height(ui: &Ui, fallback: f32) -> f32 {
    let h = ui.available_height();
    if h.is_finite() {
        h
    } else {
        fallback
    }
}

fn netstat_state_color(palette: &Palette, state: &str) -> egui::Color32 {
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

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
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
    let focus_netstat_search = current_mode == NetSubMode::Netstat
        && ui.ctx().input_mut(|i| {
            i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::F,
            ))
        });

    // Single compound toolbar (TOOLBAR_H = 30px): sub-mode tabs + vline + active-mode parameters
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));

        ui.horizontal(|ui| {
            if underline_tab(ui, &palette, "网络连接", st.sub_mode == NetSubMode::Netstat).clicked()
            {
                st.sub_mode = NetSubMode::Netstat;
            }
            if underline_tab(
                ui,
                &palette,
                "端口扫描",
                st.sub_mode == NetSubMode::PortScan,
            )
            .clicked()
            {
                st.sub_mode = NetSubMode::PortScan;
            }
            if underline_tab(
                ui,
                &palette,
                "端口探测",
                st.sub_mode == NetSubMode::TcpProbe,
            )
            .clicked()
            {
                st.sub_mode = NetSubMode::TcpProbe;
            }

            ui.add_space(4.0);
            vline(ui, &palette);
            ui.add_space(4.0);

            match st.sub_mode {
                NetSubMode::Netstat => {
                    let loading = st.pending_netstat.is_some();
                    ui.label(
                        RichText::new("协议:")
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    );
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if filter_chip(ui, &palette, "ALL", st.netstat_proto == NetProtoFilter::All)
                            .clicked()
                        {
                            st.netstat_proto = NetProtoFilter::All;
                        }
                        if filter_chip(ui, &palette, "TCP", st.netstat_proto == NetProtoFilter::Tcp)
                            .clicked()
                        {
                            st.netstat_proto = NetProtoFilter::Tcp;
                        }
                        if filter_chip(ui, &palette, "UDP", st.netstat_proto == NetProtoFilter::Udp)
                            .clicked()
                        {
                            st.netstat_proto = NetProtoFilter::Udp;
                        }
                    });

                    vline(ui, &palette);

                    ui.label(
                        RichText::new("状态:")
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    );
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if filter_chip(ui, &palette, "ALL", st.netstat_state == NetStateFilter::All)
                            .clicked()
                        {
                            st.netstat_state = NetStateFilter::All;
                        }
                        if filter_chip(
                            ui,
                            &palette,
                            "LISTEN",
                            st.netstat_state == NetStateFilter::Listen,
                        )
                        .clicked()
                        {
                            st.netstat_state = NetStateFilter::Listen;
                        }
                        if filter_chip(
                            ui,
                            &palette,
                            "ESTAB",
                            st.netstat_state == NetStateFilter::Estab,
                        )
                        .clicked()
                        {
                            st.netstat_state = NetStateFilter::Estab;
                        }
                    });

                    vline(ui, &palette);

                    let right_reserve = if loading { 268.0 } else { 218.0 };
                    let search_w = (ui.available_width() - right_reserve).clamp(96.0, 168.0);
                    let filter_id = egui::Id::new(("netstat_filter_input", shell_id));
                    let filter_resp = ui.add(
                        egui::TextEdit::singleline(&mut st.netstat_filter)
                            .id(filter_id)
                            .desired_width(search_w)
                            .vertical_align(egui::Align::Center)
                            .hint_text("筛选 (Ctrl+F)"),
                    );
                    if focus_netstat_search {
                        filter_resp.request_focus();
                    }
                    if filter_resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        if !st.netstat_filter.is_empty() {
                            st.netstat_filter.clear();
                        } else {
                            filter_resp.surrender_focus();
                        }
                    }
                    if !st.netstat_filter.is_empty()
                        && ghost_button(ui, &palette, "×", false)
                            .on_hover_text("清除过滤")
                            .clicked()
                    {
                        st.netstat_filter.clear();
                    }
                    ui.checkbox(
                        &mut st.raw_netstat,
                        RichText::new("原始输出")
                            .size(metrics::FONT_SM)
                            .color(palette.text_primary),
                    )
                    .on_hover_text("切换原始 netstat 文本视图");

                    let has_netstat = !st.netstat_text.trim().is_empty();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui
                            .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, "刷新"))
                            .inner
                            .clicked()
                        {
                            do_netstat = true;
                        }
                        if loading {
                            if secondary_button(ui, &palette, "取消").clicked() {
                                cancel_netstat = true;
                            }
                            ui.spinner();
                        }
                        if ui
                            .add_enabled_ui(has_netstat, |ui| {
                                secondary_button(ui, &palette, "复制 TSV")
                            })
                            .inner
                            .clicked()
                        {
                            copy_tsv_req = true;
                        }
                    });
                }
                NetSubMode::PortScan => {
                    let loading = st.pending_scan.is_some();
                    ui.label(
                        RichText::new("主机")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    let host_resp = ui.add(
                        egui::TextEdit::singleline(&mut st.scan_host)
                            .desired_width(108.0)
                            .vertical_align(egui::Align::Center)
                            .hint_text("127.0.0.1"),
                    );
                    ui.label(
                        RichText::new("端口")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    let ports_resp = ui.add(
                        egui::TextEdit::singleline(&mut st.scan_ports)
                            .desired_width(138.0)
                            .vertical_align(egui::Align::Center)
                            .hint_text("80,443,8000-8010"),
                    );
                    egui::ComboBox::from_id_salt(("net_scan_presets", shell_id))
                        .selected_text(RichText::new("预设").size(metrics::FONT_SM))
                        .width(56.0)
                        .show_ui(ui, |ui| {
                            ui.set_min_width(215.0);
                            for &(label, ports) in PORT_SCAN_PRESETS {
                                let selected = st.scan_ports.trim() == ports;
                                if ui.selectable_label(selected, label).clicked() {
                                    st.scan_ports = ports.to_string();
                                }
                            }
                        });
                    let timeout_resp = ui.add(
                        egui::DragValue::new(&mut st.scan_timeout_ms)
                            .range(50..=10000)
                            .suffix(" ms"),
                    );
                    if filter_chip(ui, &palette, "仅开放", st.scan_only_open)
                        .on_hover_text("仅显示开放端口")
                        .clicked()
                    {
                        st.scan_only_open = !st.scan_only_open;
                    }
                    ui.checkbox(
                        &mut st.scan_raw_view,
                        RichText::new("原始输出")
                            .size(metrics::FONT_SM)
                            .color(palette.text_primary),
                    )
                    .on_hover_text("切换原始 JSON 结果视图");

                    let submit_on_enter = enter_pressed
                        && (host_resp.lost_focus()
                            || host_resp.has_focus()
                            || ports_resp.lost_focus()
                            || ports_resp.has_focus()
                            || timeout_resp.lost_focus()
                            || timeout_resp.has_focus());
                    let can_scan = !loading
                        && !st.scan_host.trim().is_empty()
                        && !st.scan_ports.trim().is_empty();
                    if submit_on_enter && can_scan {
                        do_scan = true;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui
                            .add_enabled_ui(can_scan, |ui| primary_button(ui, &palette, "开始扫描"))
                            .inner
                            .clicked()
                        {
                            do_scan = true;
                        }
                        if loading {
                            if secondary_button(ui, &palette, "取消").clicked() {
                                cancel_scan = true;
                            }
                            ui.spinner();
                        }
                    });
                }
                NetSubMode::TcpProbe => {
                    let loading = st.pending_probe.is_some();
                    ui.label(
                        RichText::new("主机")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    let host_resp = ui.add(
                        egui::TextEdit::singleline(&mut st.probe_host)
                            .desired_width(164.0)
                            .vertical_align(egui::Align::Center)
                            .hint_text("127.0.0.1"),
                    );
                    ui.label(
                        RichText::new("端口")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    let port_resp =
                        ui.add(egui::DragValue::new(&mut st.probe_port).range(1..=65535));
                    ui.label(
                        RichText::new("超时")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    let timeout_resp = ui.add(
                        egui::DragValue::new(&mut st.probe_timeout_ms)
                            .range(100..=30000)
                            .suffix(" ms"),
                    );

                    let submit_on_enter = enter_pressed
                        && (host_resp.lost_focus()
                            || host_resp.has_focus()
                            || port_resp.lost_focus()
                            || port_resp.has_focus()
                            || timeout_resp.lost_focus()
                            || timeout_resp.has_focus());
                    let can_probe = !loading && !st.probe_host.trim().is_empty();
                    if submit_on_enter && can_probe {
                        do_probe = true;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui
                            .add_enabled_ui(can_probe, |ui| {
                                primary_button(ui, &palette, "探测端口")
                            })
                            .inner
                            .clicked()
                        {
                            do_probe = true;
                        }
                        if loading {
                            if secondary_button(ui, &palette, "取消").clicked() {
                                cancel_probe = true;
                            }
                            ui.spinner();
                        }
                    });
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

    let mut probe_prefill_req: Option<(String, u16)> = None;
    let mut forward_prefill_req: Option<(String, u16)> = None;

    match sub_mode {
        NetSubMode::Netstat => {
            let err_copy = state
                .workbench_store
                .get::<NetworkState>(shell_id)
                .and_then(|s| s.netstat_error.clone());
            if let Some(err) = err_copy {
                if error_banner(ui, &palette, &err) {
                    state
                        .workbench_store
                        .get_or_default::<NetworkState>(shell_id)
                        .netstat_error = None;
                }
                hline(ui, &palette);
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
                selected_row,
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
                    copy_to_clipboard(ui.ctx(), &tsv);
                    state.toast_info("已复制 TSV 到剪贴板");
                } else if !raw_text.trim().is_empty() {
                    copy_to_clipboard(ui.ctx(), &raw_text);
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

            let mut sort_changed = false;
            if raw_text.trim().is_empty() {
                let footer_h = 23.0;
                let table_pane_h = (safe_avail_height(ui, 360.0) - footer_h).max(80.0);
                let panel_w = safe_panel_width(ui, 200.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(panel_w, table_pane_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_height(table_pane_h);
                        workbench_table_frame(&palette).show(ui, |ui| {
                            ui.set_min_height(table_pane_h);
                            ui.spacing_mut().item_spacing.x = 0.0;
                            TableBuilder::new(ui)
                                .id_salt(("netstat_empty_tbl", shell_id))
                                .striped(false)
                                .min_scrolled_height(metrics::TABLE_HEADER_H + 4.0)
                                .max_scroll_height(metrics::TABLE_HEADER_H + 4.0)
                                .column(Column::initial(86.0))
                                .column(Column::remainder().at_least(180.0))
                                .column(Column::remainder().at_least(180.0))
                                .column(Column::initial(136.0))
                                .header(metrics::TABLE_HEADER_H, |mut header| {
                                    for (label, col) in [
                                        ("协议", NetstatSortCol::Proto),
                                        ("本地地址", NetstatSortCol::Local),
                                        ("远端地址", NetstatSortCol::Remote),
                                        ("状态", NetstatSortCol::State),
                                    ] {
                                        header.col(|ui| {
                                            if wb_sortable_header_cell(
                                                ui, &palette, label, col, sort_col, sort_asc,
                                            ) {
                                                if sort_col == col {
                                                    sort_asc = !sort_asc;
                                                } else {
                                                    sort_col = col;
                                                    sort_asc = true;
                                                }
                                                sort_changed = true;
                                            }
                                        });
                                    }
                                })
                                .body(|_| {});
                            if loading_now {
                                ui.add_space(28.0);
                                ui.horizontal(|ui| {
                                    let pad = ((ui.available_width() - 220.0) * 0.5).max(16.0);
                                    ui.add_space(pad);
                                    ui.spinner();
                                    ui.label(
                                        RichText::new("正在采集远端网络连接...")
                                            .size(metrics::FONT_SM)
                                            .color(palette.text_muted),
                                    );
                                    if secondary_button(ui, &palette, "取消").clicked() {
                                        let st = state
                                            .workbench_store
                                            .get_or_default::<NetworkState>(shell_id);
                                        st.pending_netstat = None;
                                        st.netstat_started_at = None;
                                    }
                                });
                            } else {
                                wb_empty_table_hint(
                                    ui,
                                    &palette,
                                    "暂无网络连接数据 — 点击上方「刷新」采集监听端口与连接表",
                                );
                            }
                        });
                    },
                );
                render_summary_strip(ui, &palette, &summary_left, summary_right.as_deref());
            } else if !raw_mode && !parsed_rows.is_empty() {
                let footer_h = 23.0;
                let table_pane_h = (safe_avail_height(ui, 360.0) - footer_h).max(80.0);
                let panel_w = safe_panel_width(ui, 200.0);
                let tbl_h = if filtered_rows.is_empty() {
                    metrics::TABLE_HEADER_H + 4.0
                } else {
                    table_pane_h
                };
                let tbl_id = format!("netstat_tbl_{shell_id}");
                let mut next_selected_row: Option<usize> = None;
                let mut next_hovered: Option<usize> = None;
                let mut copy_cell_req: Option<String> = None;

                ui.allocate_ui_with_layout(
                    Vec2::new(panel_w, table_pane_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_height(table_pane_h);
                        workbench_table_frame(&palette).show(ui, |ui| {
                            ui.set_min_height(table_pane_h);
                            ui.spacing_mut().item_spacing.x = 0.0;
                            TableBuilder::new(ui)
                                .id_salt(("netstat_tbl", shell_id))
                                .striped(false)
                                .resizable(true)
                                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                                .min_scrolled_height(tbl_h)
                                .max_scroll_height(tbl_h)
                                .column(Column::initial(86.0))
                                .column(Column::remainder().at_least(180.0))
                                .column(Column::remainder().at_least(180.0))
                                .column(Column::initial(136.0))
                                .header(metrics::TABLE_HEADER_H, |mut header| {
                                    for (label, col) in [
                                        ("协议", NetstatSortCol::Proto),
                                        ("本地地址", NetstatSortCol::Local),
                                        ("远端地址", NetstatSortCol::Remote),
                                        ("状态", NetstatSortCol::State),
                                    ] {
                                        header.col(|ui| {
                                            if wb_sortable_header_cell(
                                                ui, &palette, label, col, sort_col, sort_asc,
                                            ) {
                                                if sort_col == col {
                                                    sort_asc = !sort_asc;
                                                } else {
                                                    sort_col = col;
                                                    sort_asc = true;
                                                }
                                                sort_changed = true;
                                            }
                                        });
                                    }
                                })
                                .body(|body| {
                                    body.rows(
                                        metrics::TABLE_ROW_H,
                                        filtered_rows.len(),
                                        |mut row| {
                                            let row_idx = row.index();
                                            let r = filtered_rows[row_idx];
                                            let is_sel = selected_row == Some(row_idx);
                                            let action_ep = extract_row_action_endpoint(r);

                                            let mut bind_row =
                                                |resp: egui::Response, lbl_hovered: bool| {
                                                    if resp.hovered() || lbl_hovered {
                                                        next_hovered = Some(row_idx);
                                                    }
                                                    if resp.clicked() {
                                                        next_selected_row = Some(row_idx);
                                                    }
                                                    resp.context_menu(|ui| {
                                                        if ui.button("复制行 (TSV)").clicked() {
                                                            copy_cell_req = Some(r.join("\t"));
                                                            ui.close_menu();
                                                        }
                                                        if ui.button("复制本地地址").clicked() {
                                                            copy_cell_req = Some(r[1].clone());
                                                            ui.close_menu();
                                                        }
                                                        if ui.button("复制远端地址").clicked() {
                                                            copy_cell_req = Some(r[2].clone());
                                                            ui.close_menu();
                                                        }
                                                        if let Some((host, port)) =
                                                            action_ep.as_ref()
                                                        {
                                                            ui.separator();
                                                            let ep_label =
                                                                format_endpoint(host, *port);
                                                            if ui
                                                                .button("探测此端口")
                                                                .on_hover_text(&ep_label)
                                                                .clicked()
                                                            {
                                                                probe_prefill_req =
                                                                    Some((host.clone(), *port));
                                                                ui.close_menu();
                                                            }
                                                            if ui
                                                                .button("一键转发此端口")
                                                                .on_hover_text(format!(
                                                                    "预填目标 {ep_label} 并切换到端口转发"
                                                                ))
                                                                .clicked()
                                                            {
                                                                forward_prefill_req =
                                                                    Some((host.clone(), *port));
                                                                ui.close_menu();
                                                            }
                                                        }
                                                    });
                                                };

                                            row.col(|ui| {
                                                let resp = wb_table_cell_bg_hover(
                                                    ui,
                                                    &palette,
                                                    egui::Id::new(("ns_p", shell_id, row_idx)),
                                                    &tbl_id,
                                                    is_sel,
                                                    true,
                                                    row_idx,
                                                );
                                                ui.add_space(8.0);
                                                let lbl = ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&r[0])
                                                            .monospace()
                                                            .size(metrics::FONT_SM),
                                                    )
                                                    .selectable(false),
                                                );
                                                bind_row(resp, lbl.hovered());
                                            });
                                            row.col(|ui| {
                                                let resp = wb_table_cell_bg_hover(
                                                    ui,
                                                    &palette,
                                                    egui::Id::new(("ns_l", shell_id, row_idx)),
                                                    &tbl_id,
                                                    is_sel,
                                                    false,
                                                    row_idx,
                                                );
                                                ui.add_space(8.0);
                                                let lbl = ui
                                                    .add(
                                                        egui::Label::new(
                                                            RichText::new(&r[1])
                                                                .monospace()
                                                                .size(metrics::FONT_SM),
                                                        )
                                                        .truncate()
                                                        .selectable(false),
                                                    )
                                                    .on_hover_text(&r[1]);
                                                bind_row(resp, lbl.hovered());
                                            });
                                            row.col(|ui| {
                                                let resp = wb_table_cell_bg_hover(
                                                    ui,
                                                    &palette,
                                                    egui::Id::new(("ns_r", shell_id, row_idx)),
                                                    &tbl_id,
                                                    is_sel,
                                                    false,
                                                    row_idx,
                                                );
                                                ui.add_space(8.0);
                                                let lbl = ui
                                                    .add(
                                                        egui::Label::new(
                                                            RichText::new(&r[2])
                                                                .monospace()
                                                                .size(metrics::FONT_SM),
                                                        )
                                                        .truncate()
                                                        .selectable(false),
                                                    )
                                                    .on_hover_text(&r[2]);
                                                bind_row(resp, lbl.hovered());
                                            });
                                            row.col(|ui| {
                                                let resp = wb_table_cell_bg_hover(
                                                    ui,
                                                    &palette,
                                                    egui::Id::new(("ns_s", shell_id, row_idx)),
                                                    &tbl_id,
                                                    is_sel,
                                                    false,
                                                    row_idx,
                                                );
                                                ui.add_space(8.0);
                                                let col = netstat_state_color(&palette, &r[3]);
                                                let lbl = ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&r[3])
                                                            .monospace()
                                                            .size(metrics::FONT_SM)
                                                            .color(col),
                                                    )
                                                    .selectable(false),
                                                );
                                                bind_row(resp, lbl.hovered());
                                            });
                                        },
                                    );
                                });
                            if filtered_rows.is_empty() {
                                wb_empty_table_hint(ui, &palette, "当前过滤条件下无匹配的网络连接");
                            }
                        });
                    },
                );
                set_table_hovered_row(ui, &tbl_id, next_hovered);
                render_summary_strip(ui, &palette, &summary_left, summary_right.as_deref());

                if let Some(sel) = next_selected_row {
                    state
                        .workbench_store
                        .get_or_default::<NetworkState>(shell_id)
                        .selected_row = Some(sel);
                }
                if let Some(txt) = copy_cell_req {
                    copy_to_clipboard(ui.ctx(), &txt);
                    state.toast_info("已复制到剪贴板");
                }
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
                let footer_h = 23.0;
                let table_pane_h = (safe_avail_height(ui, 360.0) - footer_h).max(80.0);
                let panel_w = safe_panel_width(ui, 200.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(panel_w, table_pane_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_height(table_pane_h);
                        code_block(
                            ui,
                            &palette,
                            &format!("netstat_{shell_id}"),
                            Some("网络连接列表"),
                            &filtered_text,
                            table_pane_h,
                        );
                    },
                );
                render_summary_strip(ui, &palette, &summary_left, summary_right.as_deref());
            }

            if sort_changed {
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
                selected_row,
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
                        max_height: (safe_avail_height(ui, 360.0) - 36.0).max(160.0),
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
                    if error_banner(ui, &palette, &err) {
                        state
                            .workbench_store
                            .get_or_default::<NetworkState>(shell_id)
                            .scan_error = None;
                    }
                    hline(ui, &palette);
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

                let footer_h = 23.0;
                let table_pane_h = (safe_avail_height(ui, 360.0) - footer_h).max(80.0);
                let panel_w = safe_panel_width(ui, 200.0);
                let tbl_h = if visible_rows.is_empty() {
                    metrics::TABLE_HEADER_H + 4.0
                } else {
                    table_pane_h
                };
                let tbl_id = format!("port_scan_tbl_{shell_id}");
                let mut next_selected_row: Option<usize> = None;
                let mut next_hovered: Option<usize> = None;
                let mut copy_req: Option<String> = None;
                let mut sort_changed = false;

                ui.allocate_ui_with_layout(
                    Vec2::new(panel_w, table_pane_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_height(table_pane_h);
                        workbench_table_frame(&palette).show(ui, |ui| {
                            ui.set_min_height(table_pane_h);
                            ui.spacing_mut().item_spacing.x = 0.0;
                            TableBuilder::new(ui)
                                .id_salt(("port_scan_tbl", shell_id))
                                .striped(false)
                                .resizable(true)
                                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                                .min_scrolled_height(tbl_h)
                                .max_scroll_height(tbl_h)
                                .column(Column::initial(176.0).at_least(120.0))
                                .column(Column::initial(88.0).at_least(68.0))
                                .column(Column::initial(110.0).at_least(80.0))
                                .column(Column::remainder().at_least(160.0))
                                .header(metrics::TABLE_HEADER_H, |mut header| {
                                    for (label, col) in [
                                        ("目标地址", PortScanSortCol::Host),
                                        ("端口", PortScanSortCol::Port),
                                        ("状态", PortScanSortCol::Status),
                                        ("服务/Banner", PortScanSortCol::Service),
                                    ] {
                                        header.col(|ui| {
                                            if wb_sortable_header_cell(
                                                ui, &palette, label, col, sort_col, sort_asc,
                                            ) {
                                                if sort_col == col {
                                                    sort_asc = !sort_asc;
                                                } else {
                                                    sort_col = col;
                                                    sort_asc = true;
                                                }
                                                sort_changed = true;
                                            }
                                        });
                                    }
                                })
                                .body(|body| {
                                    body.rows(
                                        metrics::TABLE_ROW_H,
                                        visible_rows.len(),
                                        |mut row| {
                                            let row_idx = row.index();
                                            let r = visible_rows[row_idx];
                                            let is_sel = selected_row == Some(row_idx);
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

                                            let mut bind_row =
                                                |resp: egui::Response, lbl_hovered: bool| {
                                                    if resp.hovered() || lbl_hovered {
                                                        next_hovered = Some(row_idx);
                                                    }
                                                    if resp.clicked() {
                                                        next_selected_row = Some(row_idx);
                                                    }
                                                    resp.context_menu(|ui| {
                                                        if ui.button("复制地址 (host:port)").clicked()
                                                        {
                                                            copy_req = Some(ep_str.clone());
                                                            ui.close_menu();
                                                        }
                                                        if ui.button("复制行 (TSV)").clicked() {
                                                            copy_req = Some(format!(
                                                                "{}\t{}\t{}\t{}",
                                                                resolved_host,
                                                                r.port,
                                                                r.status,
                                                                r.service
                                                            ));
                                                            ui.close_menu();
                                                        }
                                                        ui.separator();
                                                        if ui
                                                            .button("探测此端口")
                                                            .on_hover_text(&ep_str)
                                                            .clicked()
                                                        {
                                                            probe_prefill_req = Some((
                                                                resolved_host.clone(),
                                                                r.port,
                                                            ));
                                                            ui.close_menu();
                                                        }
                                                        if ui
                                                            .button("一键转发此端口")
                                                            .on_hover_text(format!(
                                                                "预填目标 {ep_str} 并切换到端口转发"
                                                            ))
                                                            .clicked()
                                                        {
                                                            forward_prefill_req = Some((
                                                                resolved_host.clone(),
                                                                r.port,
                                                            ));
                                                            ui.close_menu();
                                                        }
                                                    });
                                                };

                                            row.col(|ui| {
                                                let resp = wb_table_cell_bg_hover(
                                                    ui,
                                                    &palette,
                                                    egui::Id::new(("ps_h", shell_id, row_idx)),
                                                    &tbl_id,
                                                    is_sel,
                                                    true,
                                                    row_idx,
                                                );
                                                ui.add_space(8.0);
                                                let lbl = ui
                                                    .add(
                                                        egui::Label::new(
                                                            RichText::new(&resolved_host)
                                                                .monospace()
                                                                .size(metrics::FONT_SM),
                                                        )
                                                        .truncate()
                                                        .selectable(false),
                                                    )
                                                    .on_hover_text(&resolved_host);
                                                bind_row(resp, lbl.hovered());
                                            });
                                            row.col(|ui| {
                                                let resp = wb_table_cell_bg_hover(
                                                    ui,
                                                    &palette,
                                                    egui::Id::new(("ps_p", shell_id, row_idx)),
                                                    &tbl_id,
                                                    is_sel,
                                                    false,
                                                    row_idx,
                                                );
                                                ui.add_space(8.0);
                                                let lbl = ui.add(
                                                    egui::Label::new(
                                                        RichText::new(r.port.to_string())
                                                            .monospace()
                                                            .size(metrics::FONT_SM),
                                                    )
                                                    .selectable(false),
                                                );
                                                bind_row(resp, lbl.hovered());
                                            });
                                            row.col(|ui| {
                                                let resp = wb_table_cell_bg_hover(
                                                    ui,
                                                    &palette,
                                                    egui::Id::new(("ps_s", shell_id, row_idx)),
                                                    &tbl_id,
                                                    is_sel,
                                                    false,
                                                    row_idx,
                                                );
                                                ui.add_space(8.0);
                                                let st_col = if r.open {
                                                    palette.success
                                                } else if r.status.eq_ignore_ascii_case("filtered")
                                                    || r.status.eq_ignore_ascii_case("timeout")
                                                {
                                                    palette.warning
                                                } else {
                                                    palette.text_muted
                                                };
                                                let lbl = ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&r.status)
                                                            .monospace()
                                                            .size(metrics::FONT_SM)
                                                            .color(st_col),
                                                    )
                                                    .selectable(false),
                                                );
                                                bind_row(resp, lbl.hovered());
                                            });
                                            row.col(|ui| {
                                                let resp = wb_table_cell_bg_hover(
                                                    ui,
                                                    &palette,
                                                    egui::Id::new(("ps_svc", shell_id, row_idx)),
                                                    &tbl_id,
                                                    is_sel,
                                                    false,
                                                    row_idx,
                                                );
                                                ui.add_space(8.0);
                                                let (svc_txt, svc_col) = if r.service.is_empty() {
                                                    ("-", palette.text_muted)
                                                } else {
                                                    (r.service.as_str(), palette.text_primary)
                                                };
                                                let lbl = ui
                                                    .add(
                                                        egui::Label::new(
                                                            RichText::new(svc_txt)
                                                                .monospace()
                                                                .size(metrics::FONT_SM)
                                                                .color(svc_col),
                                                        )
                                                        .truncate()
                                                        .selectable(false),
                                                    )
                                                    .on_hover_text(svc_txt);
                                                bind_row(resp, lbl.hovered());
                                            });
                                        },
                                    );
                                });
                            if visible_rows.is_empty() {
                                if loading_now {
                                    ui.add_space(28.0);
                                    ui.horizontal(|ui| {
                                        let pad = ((ui.available_width() - 200.0) * 0.5).max(16.0);
                                        ui.add_space(pad);
                                        ui.spinner();
                                        ui.label(
                                            RichText::new("正在执行远端端口扫描...")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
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
                            }
                        });
                    },
                );
                set_table_hovered_row(ui, &tbl_id, next_hovered);

                let summary_left = format!(
                    "共 {} 条 · 开放 {} · 显示 {}",
                    parsed_scan_rows.len(),
                    open_total,
                    visible_rows.len()
                );
                let summary_right = elapsed_ms.map(|ms| format!("{ms} ms"));
                render_summary_strip(ui, &palette, &summary_left, summary_right.as_deref());

                if sort_changed {
                    let st = state
                        .workbench_store
                        .get_or_default::<NetworkState>(shell_id);
                    st.scan_sort_col = sort_col;
                    st.scan_sort_asc = sort_asc;
                }
                if let Some(sel) = next_selected_row {
                    state
                        .workbench_store
                        .get_or_default::<NetworkState>(shell_id)
                        .scan_selected_row = Some(sel);
                }
                if let Some(txt) = copy_req {
                    copy_to_clipboard(ui.ctx(), &txt);
                    state.toast_info("已复制到剪贴板");
                }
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
                    max_height: (safe_avail_height(ui, 360.0) - 36.0).max(160.0),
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
