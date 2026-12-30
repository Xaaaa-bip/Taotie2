//! Memory credential scanner panel (cpui port).

use super::*;
use cpui::{Key, Shortcut};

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

pub fn render_memory_spider(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::MemorySpider);
    let runtime_lower = state
        .find_shell(shell_id)
        .map(|s| format!("{:?}", s.runtime).to_ascii_lowercase())
        .unwrap_or_default();
    let family = ws_family::family_for_runtime(&runtime_lower);
    let is_dotnet = family.is_some_and(|f| {
        matches!(
            f.id,
            ws_family::FamilyId::CSharp | ws_family::FamilyId::NetCore
        )
    });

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

    let hotkey = ui.shortcut_pressed(Shortcut::command(Key::Enter));

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<MemorySpiderState>(shell_id);
        let loading = st.pending.is_some();
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                ui.text("memoryspider · 内存凭据扫描")
                    .mono()
                    .text_sm()
                    .text_color(palette.text_primary);
                components::status_badge(
                    ui,
                    memory_spider_mode_label(&st.scope, is_dotnet),
                    BadgeTone::Accent,
                );
                ui.spacer();
                if loading {
                    if ui.button("取消").outline().small().clicked() {
                        do_cancel = true;
                    }
                    ui.spinner().size(12);
                }
                if ui
                    .button("开始扫描 (Ctrl+Enter)")
                    .primary()
                    .small()
                    .disabled(loading)
                    .clicked()
                {
                    do_run = true;
                }
            });
    });
    if hotkey && !do_cancel {
        let loading = state
            .workbench_store
            .get_or_default::<MemorySpiderState>(shell_id)
            .pending
            .is_some();
        if !loading {
            do_run = true;
        }
    }

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<MemorySpiderState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前扫描请求");
    }

    {
        let st = state
            .workbench_store
            .get_or_default::<MemorySpiderState>(shell_id);
        plugin_form_strip(ui, &palette, |ui| {
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                form_label(ui, &palette, "扫描模式:");
                let quick_btn = if st.scope == "all" {
                    ui.button("快速扫描").small().primary()
                } else {
                    ui.button("快速扫描").small().ghost()
                };
                if quick_btn.clicked() {
                    st.scope = "all".to_string();
                }
                let deep_label = if is_dotnet {
                    "深度扫描 (全内存)"
                } else {
                    "深度扫描 (堆转储)"
                };
                let deep_btn = if st.scope == "heap" {
                    ui.button(deep_label).small().primary()
                } else {
                    ui.button(deep_label).small().ghost()
                };
                if deep_btn.clicked() {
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
            ui.text(memory_spider_mode_desc(&st.scope, is_dotnet))
                .text_sm()
                .text_color(palette.text_muted);
        });
    }

    let console_h = (ui.window_size().1 - 200.0).clamp(200.0, 560.0);
    ui.column().fill().px(10).py(8).children(|ui| {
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
