//! Java runtime tools page: screenshot, AV scan and ClassLoader panels (cpui port).

use super::super::*;
use cpui::{Bitmap, FileDialog, Key, Shortcut};

const CL_PICK_DIALOG: &str = "postex_java_cl_pick";
const SHOT_SAVE_DIALOG: &str = "postex_java_shot_save";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JavaSubTab {
    Screen,
    AvScan,
    ClassLoader,
}

pub(crate) struct ScreenShot {
    pub(crate) width: u32,
    pub(crate) height: u32,
    png_b64: String,
    bitmap: Bitmap,
}

impl ScreenShot {
    pub(crate) fn from_png_b64(b64: &str) -> Option<Self> {
        let cleaned: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(cleaned.as_bytes())
            .ok()?;
        let bitmap = Bitmap::from_png(&bytes).ok()?;
        let (width, height) = bitmap.size();
        if width == 0 || height == 0 {
            return None;
        }
        Some(Self {
            width,
            height,
            png_b64: b64.trim().to_string(),
            bitmap,
        })
    }

    fn write_png_to(&self, path: &str) -> Result<String, String> {
        let cleaned: String = self
            .png_b64
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let bytes = match base64::engine::general_purpose::STANDARD.decode(cleaned.as_bytes()) {
            Ok(b) => b,
            Err(e) => return Err(format!("解码截图 PNG 失败: {e}")),
        };
        match std::fs::write(path, bytes) {
            Ok(()) => Ok(path.to_string()),
            Err(e) => Err(format!("写入截图失败: {e}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JavaAction {
    ScreenCapture,
    AvScan,
    ClassLoad,
    ClassRun,
}

struct JavaToolsState {
    sub_tab: JavaSubTab,
    console: String,
    raw: String,
    show_raw: bool,
    shot: Option<ScreenShot>,
    av_console: String,
    av_raw: String,
    av_show_raw: bool,
    av_last_meta: Option<String>,
    cl_path: String,
    cl_class_name: String,
    cl_method: String,
    cl_args_json: String,
    cl_console: String,
    cl_raw: String,
    cl_show_raw: bool,
    cl_last_meta: Option<String>,
    pending: Option<PendingResult<Value>>,
    pending_op: String,
    started_at: Option<Instant>,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
}

impl Default for JavaToolsState {
    fn default() -> Self {
        Self {
            sub_tab: JavaSubTab::Screen,
            console: String::new(),
            raw: String::new(),
            show_raw: false,
            shot: None,
            av_console: String::new(),
            av_raw: String::new(),
            av_show_raw: false,
            av_last_meta: None,
            cl_path: String::new(),
            cl_class_name: String::new(),
            cl_method: "run".to_string(),
            cl_args_json: "{}".to_string(),
            cl_console: String::new(),
            cl_raw: String::new(),
            cl_show_raw: false,
            cl_last_meta: None,
            pending: None,
            pending_op: String::new(),
            started_at: None,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
        }
    }
}

fn autofill_class_name_from_path(st: &mut JavaToolsState) {
    let path = st.cl_path.trim().to_string();
    if path.is_empty() {
        return;
    }
    if let Ok(bytes) = std::fs::read(&path) {
        if let Some(name) = super::super::class_name_from_class_bytes(&bytes) {
            st.cl_class_name = name;
            return;
        }
    }
    if st.cl_class_name.trim().is_empty() && path.to_ascii_lowercase().ends_with(".class") {
        if let Some(stem) = std::path::Path::new(&path).file_stem().and_then(|s| s.to_str()) {
            st.cl_class_name = stem.to_string();
        }
    }
}

fn read_classloader_file(path: &str) -> Result<(Vec<u8>, bool), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("请选择 .class 或 .jar 文件".to_string());
    }
    let bytes = std::fs::read(trimmed).map_err(|e| format!("读取文件失败: {e}"))?;
    if bytes.is_empty() {
        return Err("文件内容为空".to_string());
    }
    let is_jar = bytes.starts_with(b"PK\x03\x04");
    let is_class = bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]);
    if !is_jar && !is_class {
        return Err("不是有效的 .class（CAFEBABE）或 .jar（ZIP）文件".to_string());
    }
    Ok((bytes, is_jar))
}

fn classloader_file_badge(path: &str) -> Option<(String, BadgeTone)> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let meta = std::fs::metadata(trimmed).ok()?;
    if !meta.is_file() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (label, tone) = if lower.ends_with(".jar") {
        (format!("JAR · {}", format_bytes(meta.len())), BadgeTone::Accent)
    } else if lower.ends_with(".class") {
        (
            format!("CLASS · {}", format_bytes(meta.len())),
            BadgeTone::Accent,
        )
    } else {
        (
            format!("FILE · {}", format_bytes(meta.len())),
            BadgeTone::Neutral,
        )
    };
    Some((label, tone))
}

fn render_java_console(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    shell_id: &str,
    kind: &str,
    height: f32,
) {
    let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        match kind {
            "classloader" => (
                st.pending.is_some(),
                st.last_task_id.clone(),
                st.last_elapsed_ms,
                st.cl_last_meta.clone(),
                std::mem::take(&mut st.cl_console),
                std::mem::take(&mut st.cl_raw),
                st.cl_show_raw,
                st.error.take(),
            ),
            "avscan" => (
                st.pending.is_some(),
                st.last_task_id.clone(),
                st.last_elapsed_ms,
                st.av_last_meta.clone(),
                std::mem::take(&mut st.av_console),
                std::mem::take(&mut st.av_raw),
                st.av_show_raw,
                st.error.take(),
            ),
            _ => (
                st.pending.is_some(),
                st.last_task_id.clone(),
                st.last_elapsed_ms,
                st.last_meta.clone(),
                std::mem::take(&mut st.console),
                std::mem::take(&mut st.raw),
                st.show_raw,
                st.error.take(),
            ),
        }
    };
    render_console_pane(
        ui,
        palette,
        state,
        &format!("java_{kind}_out_{shell_id}"),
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
        .get_or_default::<JavaToolsState>(shell_id);
    match kind {
        "classloader" => {
            st.cl_console = console;
            st.cl_raw = raw;
            st.cl_show_raw = show_raw;
            st.error = err;
        }
        "avscan" => {
            st.av_console = console;
            st.av_raw = raw;
            st.av_show_raw = show_raw;
            st.error = err;
        }
        _ => {
            st.console = console;
            st.raw = raw;
            st.show_raw = show_raw;
            st.error = err;
        }
    }
}

pub fn render_java(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::JavaTools);
    let runtime_lower = state
        .find_shell(shell_id)
        .map(|s| format!("{:?}", s.runtime).to_ascii_lowercase())
        .unwrap_or_default();
    let family = ws_family::family_for_runtime(&runtime_lower);
    let is_java = family.map(|f| f.id) == Some(ws_family::FamilyId::Java);
    let has_screen = family.map(|f| f.supports_module("screen")).unwrap_or(true);
    let has_avscan = family.map(|f| f.supports_module("avscan")).unwrap_or(true);
    let has_classloader = is_java;

    // File dialog results (non-blocking).
    if let Some(path) = ui
        .file_dialog_result(CL_PICK_DIALOG)
        .and_then(|paths| paths.first().cloned())
    {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        st.cl_path = path.display().to_string();
        autofill_class_name_from_path(st);
    }
    if let Some(path) = ui
        .file_dialog_result(SHOT_SAVE_DIALOG)
        .and_then(|paths| paths.first().cloned())
    {
        let outcome = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id)
            .shot
            .as_ref()
            .map(|s| s.write_png_to(&path.display().to_string()));
        if let Some(res) = outcome {
            match res {
                Ok(p) => state.toast_info(format!("截图已保存: {p}")),
                Err(e) => state.toast_error(e),
            }
        }
    }

    {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        if st.sub_tab == JavaSubTab::ClassLoader && !has_classloader {
            st.sub_tab = if has_screen {
                JavaSubTab::Screen
            } else {
                JavaSubTab::AvScan
            };
        }
        if st.sub_tab == JavaSubTab::Screen && !has_screen {
            st.sub_tab = JavaSubTab::AvScan;
        }
        if st.sub_tab == JavaSubTab::AvScan && !has_avscan {
            st.sub_tab = if has_screen {
                JavaSubTab::Screen
            } else {
                JavaSubTab::ClassLoader
            };
        }
    }

    let mut action: Option<JavaAction> = None;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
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
                    let is_screen = op == "screen";
                    if let Some(b64) = v.get("imageBase64").and_then(Value::as_str) {
                        if let Some(shot) = ScreenShot::from_png_b64(b64) {
                            st.shot = Some(shot);
                        } else if is_screen {
                            st.shot = None;
                        }
                    } else if is_screen {
                        st.shot = None;
                    }
                    if op == "classloader.load" || op == "classloader.invoke" {
                        st.cl_raw = pretty_json(&v);
                        st.cl_console = format_console_result("classloader", &v);
                        st.cl_show_raw = false;
                    } else if op == "screen" {
                        st.raw = pretty_json(&v);
                        st.console = format_console_result("screen", &v);
                        st.show_raw = false;
                    } else if op == "avscan" {
                        st.av_raw = pretty_json(&v);
                        st.av_console = format_console_result("avscan", &v);
                        st.av_show_raw = false;
                    }
                }
                Err(e) => {
                    let prefix = if op.starts_with("classloader") {
                        "类加载调用失败"
                    } else if op == "screen" {
                        "屏幕截图失败"
                    } else {
                        "杀软识别失败"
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

    let hotkey = ui.shortcut_pressed(Shortcut::command(Key::Enter));
    if hotkey {
        let (loading, sub_tab) = {
            let st = state
                .workbench_store
                .get_or_default::<JavaToolsState>(shell_id);
            (st.pending.is_some(), st.sub_tab)
        };
        if !loading {
            action = Some(match sub_tab {
                JavaSubTab::Screen => JavaAction::ScreenCapture,
                JavaSubTab::AvScan => JavaAction::AvScan,
                JavaSubTab::ClassLoader => {
                    if has_classloader {
                        JavaAction::ClassRun
                    } else if has_screen {
                        JavaAction::ScreenCapture
                    } else {
                        JavaAction::AvScan
                    }
                }
            });
        }
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        let loading = st.pending.is_some();
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let mut tabs: Vec<(JavaSubTab, &str)> = Vec::new();
                if has_screen {
                    tabs.push((JavaSubTab::Screen, "屏幕截图"));
                }
                if has_avscan {
                    tabs.push((JavaSubTab::AvScan, "杀软识别"));
                }
                if has_classloader {
                    tabs.push((JavaSubTab::ClassLoader, "ClassLoader 类加载"));
                }
                for (tab, label) in tabs {
                    let active = st.sub_tab == tab;
                    let btn = if active {
                        ui.button(label).small().primary()
                    } else {
                        ui.button(label).small().ghost()
                    };
                    if btn.clicked() {
                        st.sub_tab = tab;
                    }
                }
                ui.spacer();
                if loading {
                    if ui.button("取消").outline().small().clicked() {
                        do_cancel = true;
                    }
                    ui.spinner().size(12);
                } else {
                    match st.sub_tab {
                        JavaSubTab::Screen => {
                            if ui.button("截取屏幕").primary().small().clicked() {
                                action = Some(JavaAction::ScreenCapture);
                            }
                        }
                        JavaSubTab::AvScan => {
                            if ui.button("开始扫描 (Ctrl+Enter)").primary().small().clicked() {
                                action = Some(JavaAction::AvScan);
                            }
                        }
                        JavaSubTab::ClassLoader => {
                            if ui.button("执行 (Run)").primary().small().clicked() {
                                action = Some(JavaAction::ClassRun);
                            }
                            if ui.button("加载 (Load)").outline().small().clicked() {
                                action = Some(JavaAction::ClassLoad);
                            }
                        }
                    }
                }
            });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前请求");
    }

    let sub_tab = state
        .workbench_store
        .get_or_default::<JavaToolsState>(shell_id)
        .sub_tab;
    let win_h = ui.window_size().1;
    let console_h = (win_h - 240.0).clamp(180.0, 520.0);
    match sub_tab {
        JavaSubTab::Screen => {
            ui.column().fill().px(10).py(8).gap(6).children(|ui| {
                let (has_shot, has_raw, show_raw, has_console) = {
                    let st = state
                        .workbench_store
                        .get_or_default::<JavaToolsState>(shell_id);
                    (
                        st.shot.is_some(),
                        !st.raw.is_empty(),
                        st.show_raw,
                        !st.console.trim().is_empty(),
                    )
                };
                if show_raw && has_raw {
                    render_java_console(ui, &palette, state, shell_id, "module", console_h);
                    return;
                }
                if let Some(err) = state
                    .workbench_store
                    .get_or_default::<JavaToolsState>(shell_id)
                    .error
                    .clone()
                {
                    let mut close = false;
                    ui.row().w_fill().items_center().px(8).py(4).gap(8).children(|ui| {
                        ui.text(err.as_str()).text_sm().text_color(palette.danger);
                        ui.spacer();
                        if ui.button("关闭").outline().small().clicked() {
                            close = true;
                        }
                    });
                    if close {
                        state
                            .workbench_store
                            .get_or_default::<JavaToolsState>(shell_id)
                            .error = None;
                    }
                }
                if !has_shot {
                    if has_console || has_raw {
                        render_java_console(ui, &palette, state, shell_id, "module", console_h);
                        return;
                    }
                    ui.column().fill().center().gap(6).children(|ui| {
                        ui.text("点击右上角「截取屏幕」获取目标桌面截图")
                            .text_sm()
                            .text_color(palette.text_primary);
                        ui.text("目标进程需运行在带桌面会话的用户下（非 Session 0 / headless 服务）")
                            .text_sm()
                            .text_color(palette.text_muted);
                    });
                    return;
                }
                let (dims, width, height) = {
                    let st = state
                        .workbench_store
                        .get_or_default::<JavaToolsState>(shell_id);
                    if let Some(shot) = st.shot.as_ref() {
                        (
                            format!("{}x{}", shot.width, shot.height),
                            shot.width,
                            shot.height,
                        )
                    } else {
                        (String::new(), 1, 1)
                    }
                };
                let mut want_save = false;
                let mut toggle_raw = false;
                render_title_bar(
                    ui,
                    &palette,
                    "screen · 屏幕截图",
                    Some((dims.as_str(), BadgeTone::Accent)),
                    |ui| {
                        if ui.button("保存 PNG").outline().small().clicked() {
                            want_save = true;
                        }
                        if has_raw && ui.button("原始 JSON").outline().small().clicked() {
                            toggle_raw = true;
                        }
                    },
                );
                components::hline(ui, &palette);
                if want_save {
                    ui.show_file_dialog(
                        SHOT_SAVE_DIALOG,
                        FileDialog::save_file().file_name("screenshot.png"),
                    );
                }
                let avail_w = ui.available_width().max(64.0);
                let box_h = ui.window_size().1.max(240.0) * 0.6;
                let scale = (avail_w / width as f32)
                    .min(box_h / height as f32)
                    .max(0.05);
                let (dw, dh) = (
                    (width as f32 * scale).max(1.0),
                    (height as f32 * scale).max(1.0),
                );
                {
                    let st = state
                        .workbench_store
                        .get_or_default::<JavaToolsState>(shell_id);
                    if let Some(shot) = st.shot.as_ref() {
                        ui.column().w_fill().center().children(|ui| {
                            let _ = ui.image(&shot.bitmap).size(dw, dh);
                        });
                    }
                }
                if toggle_raw {
                    state
                        .workbench_store
                        .get_or_default::<JavaToolsState>(shell_id)
                        .show_raw = true;
                }
            });
        }
        JavaSubTab::AvScan => {
            plugin_form_strip(ui, &palette, |ui| {
                ui.text(
                    "说明: 枚举目标系统进程（Windows tasklist / Linux /proc），按内置杀软与 EDR 特征库匹配，识别 360、火绒、腾讯管家、Defender、奇安信、深信服、CrowdStrike 等安全软件；点击右上角「开始扫描」。",
                )
                .text_sm()
                .text_color(palette.text_muted);
            });
            ui.column().fill().px(10).py(8).children(|ui| {
                render_java_console(ui, &palette, state, shell_id, "avscan", console_h);
            });
        }
        JavaSubTab::ClassLoader => {
            {
                let st = state
                    .workbench_store
                    .get_or_default::<JavaToolsState>(shell_id);
                if st.cl_class_name.trim().is_empty()
                    && st.cl_path.trim().to_ascii_lowercase().ends_with(".class")
                {
                    autofill_class_name_from_path(st);
                }
                plugin_form_strip(ui, &palette, |ui| {
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        form_label(ui, &palette, "Class / Jar 文件:");
                        form_input(ui, &mut st.cl_path, 330.0, "选择或输入 .class / .jar 路径");
                        if ui.button("选择文件").outline().small().clicked() {
                            ui.show_file_dialog(
                                CL_PICK_DIALOG,
                                FileDialog::open_file().filter("Java Class / Jar", &["class", "jar"]),
                            );
                        }
                        if st.cl_path.trim().is_empty() {
                            components::status_badge(ui, "未选择文件", BadgeTone::Neutral);
                        } else if let Some((label, tone)) = classloader_file_badge(&st.cl_path) {
                            components::status_badge(ui, &label, tone);
                        }
                    });
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        form_label(ui, &palette, "类名:");
                        form_input(
                            ui,
                            &mut st.cl_class_name,
                            260.0,
                            "选择 .class 后自动识别，如 demo.Greeter",
                        );
                        form_label(ui, &palette, "方法:");
                        form_input(ui, &mut st.cl_method, 130.0, "run");
                        ui.text("静态/实例方法均可；无参、Map、String 或顺序参数")
                            .text_sm()
                            .text_color(palette.text_muted);
                    });
                    ui.text(
                        "说明: 加载任意 .class / .jar 到目标 JVM（独立 ClassLoader）并调用指定方法；执行期间捕获 System.out / System.err 作为控制台回显。",
                    )
                    .text_sm()
                    .text_color(palette.text_muted);
                });
            }
            let args_h = ((win_h - 280.0) * 0.26).clamp(90.0, 180.0);
            let cl_console_h = (win_h - args_h - 240.0).clamp(150.0, 460.0);
            ui.column().fill().px(10).py(8).gap(8).children(|ui| {
                let mut args_json = state
                    .workbench_store
                    .get_or_default::<JavaToolsState>(shell_id)
                    .cl_args_json
                    .clone();
                let mut example_clicked = false;
                render_code_editor_panel(
                    ui,
                    &palette,
                    &format!("cl_args_{shell_id}"),
                    "args (JSON)",
                    None,
                    args_h,
                    &mut args_json,
                    "{\n  \"arg\": \"hello\"\n}",
                    CodeLang::Json,
                    |ui| {
                        if ui.button("填入示例").outline().small().clicked() {
                            example_clicked = true;
                        }
                    },
                );
                if example_clicked {
                    args_json = "{\n  \"arg\": \"hello\"\n}".to_string();
                }
                state
                    .workbench_store
                    .get_or_default::<JavaToolsState>(shell_id)
                    .cl_args_json = args_json;
                render_java_console(
                    ui,
                    &palette,
                    state,
                    shell_id,
                    "classloader",
                    cl_console_h,
                );
            });
        }
    }

    let Some(act) = action else {
        return;
    };
    let st = state
        .workbench_store
        .get_or_default::<JavaToolsState>(shell_id);
    if st.pending.is_some() {
        return;
    }
    match act {
        JavaAction::AvScan => {
            st.error = None;
            st.av_last_meta = Some("avscan.scan".to_string());
            st.pending_op = "avscan".to_string();
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "avscan",
                build_module_params("scan", json!({})),
            ));
        }
        JavaAction::ScreenCapture => {
            st.error = None;
            st.last_meta = Some("screen.capture".to_string());
            st.pending_op = "screen".to_string();
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "screen",
                build_module_params("capture", json!({})),
            ));
        }
        JavaAction::ClassLoad => match read_classloader_file(&st.cl_path) {
            Ok((bytes, is_jar)) => {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                let method = if is_jar { "loadJar" } else { "define" };
                let mut args = json!({ "loaderId": "default" });
                if is_jar {
                    args["jarBase64"] = Value::String(b64);
                } else {
                    args["classBase64"] = Value::String(b64);
                    let class_name = st.cl_class_name.trim();
                    if !class_name.is_empty() {
                        args["className"] = Value::String(class_name.to_string());
                    }
                }
                st.error = None;
                st.cl_last_meta = Some(format!("classloader.{method}"));
                st.pending_op = "classloader.load".to_string();
                st.started_at = Some(Instant::now());
                st.pending = Some(backend.invoke_module(
                    shell_id,
                    "classloader",
                    build_module_params(method, args),
                ));
            }
            Err(e) => st.error = Some(e),
        },
        JavaAction::ClassRun => {
            let class_name = st.cl_class_name.trim().to_string();
            if class_name.is_empty() {
                st.error = Some("请填写类名（选择 .class 文件后会自动识别）".to_string());
                return;
            }
            let call_args = match parse_json_object(&st.cl_args_json) {
                Ok(Value::Object(map)) => map,
                Ok(_) => {
                    st.error = Some("args 必须是 JSON 对象".to_string());
                    return;
                }
                Err(e) => {
                    st.error = Some(e);
                    return;
                }
            };
            let file = if st.cl_path.trim().is_empty() {
                Ok(None)
            } else {
                read_classloader_file(&st.cl_path).map(Some)
            };
            let (bytes, is_jar) = match file {
                Ok(Some(v)) => v,
                Ok(None) => (Vec::new(), false),
                Err(e) => {
                    st.error = Some(e);
                    return;
                }
            };
            let method = {
                let m = st.cl_method.trim();
                if m.is_empty() {
                    "run"
                } else {
                    m
                }
            };
            let mut args = json!({
                "loaderId": "default",
                "className": class_name,
                "method": method,
                "args": Value::Object(call_args),
            });
            if !bytes.is_empty() {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                if is_jar {
                    args["jarBase64"] = Value::String(b64);
                } else {
                    args["classBase64"] = Value::String(b64);
                }
            }
            st.error = None;
            st.cl_last_meta = Some(format!("classloader · {class_name}.{method}"));
            st.pending_op = "classloader.invoke".to_string();
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "classloader",
                build_module_params("invoke", args),
            ));
        }
    }
}
