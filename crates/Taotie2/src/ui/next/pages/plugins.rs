//! Plugin manager page: built-in runtime families (from `ws_family`) and hot-reloadable
//! external plugins (sidecar / native) with enable/disable, reload and tool invocation.
//! (cpui port)

use cpui::Ui;
use serde_json::Value;

use crate::backend::{ExternalPluginsSnapshot, PendingResult};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::state::DesktopAppState;

const STATE_KEY: &str = "plugins_page_state";

#[derive(Default)]
struct PluginsPageState {
    snapshot: Option<ExternalPluginsSnapshot>,
    loading: bool,
    pending: Option<PendingResult<ExternalPluginsSnapshot>>,
    pending_toggle: Option<PendingResult<ExternalPluginsSnapshot>>,
    pending_reload: Option<PendingResult<ExternalPluginsSnapshot>>,
    pending_invoke: Option<PendingResult<Value>>,
    pending_open_dir: Option<PendingResult<String>>,
    error: Option<String>,
    notice: Option<String>,
    selected_tool: Option<String>,
    invoke_args: String,
    invoke_result: String,
}

/// Read the plugins page state out of the store, replacing it with the default until
/// saved back.
fn take_page_state(state: &mut DesktopAppState) -> PluginsPageState {
    std::mem::take(
        state
            .pages_store
            .get_or_default::<PluginsPageState>(STATE_KEY),
    )
}

fn save_page_state(state: &mut DesktopAppState, page: PluginsPageState) {
    *state
        .pages_store
        .get_or_default::<PluginsPageState>(STATE_KEY) = page;
}

pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let mut page = take_page_state(state);
    if page.invoke_args.trim().is_empty() {
        page.invoke_args = "{}".to_string();
    }
    if page.snapshot.is_none() && page.pending.is_none() && page.pending_toggle.is_none() {
        page.loading = true;
        page.pending = Some(backend.external_plugins_list());
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending) {
        page.loading = false;
        match res {
            Ok(snap) => {
                page.snapshot = Some(snap);
                page.error = None;
            }
            Err(e) => page.error = Some(format!("加载外部插件失败: {e}")),
        }
    }
    if let Some(res) = PendingResult::poll_slot(&mut page.pending_reload) {
        page.loading = false;
        match res {
            Ok(snap) => {
                let gen = snap.generation;
                page.snapshot = Some(snap);
                page.notice = Some(format!("已重新扫描插件目录（generation {gen}）"));
                page.error = None;
            }
            Err(e) => page.error = Some(format!("重载外部插件失败: {e}")),
        }
    }
    if let Some(res) = PendingResult::poll_slot(&mut page.pending_toggle) {
        match res {
            Ok(snap) => {
                page.snapshot = Some(snap);
                page.error = None;
            }
            Err(e) => page.error = Some(format!("更新插件状态失败: {e}")),
        }
    }
    if let Some(res) = PendingResult::poll_slot(&mut page.pending_invoke) {
        match res {
            Ok(v) => {
                page.invoke_result =
                    serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string());
                page.error = None;
            }
            Err(e) => {
                page.error = Some(format!("调用外部工具失败: {e}"));
                page.invoke_result.clear();
            }
        }
    }
    if let Some(res) = PendingResult::poll_slot(&mut page.pending_open_dir) {
        match res {
            Ok(dir) => page.notice = Some(format!("已定位插件目录: {dir}")),
            Err(e) => page.error = Some(format!("打开插件目录失败: {e}")),
        }
    }

    let mut do_refresh = false;
    let mut do_reload = false;
    let mut do_open_dir = false;
    let mut toggle: Option<(String, bool)> = None;
    let mut do_invoke = false;

    components::toolbar_strip(ui, &palette, |ui| {
        ui.row().fill().items_center().px(14).children(|ui| {
            ui.heading("插件管理");
            if let Some(snap) = &page.snapshot {
                components::status_badge(
                    ui,
                    format!("generation {}", snap.generation),
                    BadgeTone::Accent,
                );
                components::status_badge(
                    ui,
                    format!("外部插件 {}", snap.plugins.len()),
                    if snap.plugins.iter().any(|p| p.status == "error") {
                        BadgeTone::Warning
                    } else {
                        BadgeTone::Success
                    },
                );
            }
            if page.loading {
                ui.spinner();
            }
            ui.spacer();
            if ui.button("刷新").outline().small().clicked() {
                do_refresh = true;
            }
            if ui.button("重载").outline().small().clicked() {
                do_reload = true;
            }
            if ui.button("打开插件目录").outline().small().clicked() {
                do_open_dir = true;
            }
        });
    });

    ui.scroll().fill().children(|ui| {
        ui.column().fill().px(14).py(10).gap(4).children(|ui| {
            if let Some(err) = &page.error {
                ui.text(err.as_str()).text_sm().text_color(palette.danger);
            }
            if let Some(note) = &page.notice {
                ui.text(note.as_str()).text_sm().muted();
            }

            // Built-in runtime families (payload / cryption / runtime modules / tools).
            flat_section_header(ui, "内置运行时族（payload / 加密 / 模块 / 工具）");
            for fam in ws_family::builtin_families() {
                let tools: Vec<&str> = fam.available_tools().iter().map(|t| t.title).collect();
                let containers: Vec<&str> = fam.payload_exts();
                ui.row().fill().items_center().gap(6).children(|ui| {
                    components::status_badge(ui, fam.short_name(), BadgeTone::Accent);
                    ui.text(format!(
                        "容器: {} · 模块: {} · 加密链: {} · 工具: {}",
                        containers.join("/"),
                        fam.runtime_modules.len(),
                        fam.cryptions.join("/"),
                        tools.join("、"),
                    ))
                    .text_sm()
                    .muted()
                    .truncate()
                    .w_fill();
                });
            }
            ui.column().h(6).w_fill();
            components::hline(ui, &palette);
            ui.column().h(6).w_fill();

            // External plugins list.
            flat_section_header(ui, "外部插件（热加载）");
            let dir = page
                .snapshot
                .as_ref()
                .map(|s| s.dir.clone())
                .unwrap_or_default();
            if !dir.is_empty() {
                ui.text(format!("目录: {dir}")).mono().muted().truncate().w_fill();
            }
            let plugins = page
                .snapshot
                .as_ref()
                .map(|s| s.plugins.clone())
                .unwrap_or_default();
            if plugins.is_empty() {
                ui.text("尚未发现外部插件。将插件目录（含 plugin.toml 与入口 sidecar/native）放入上方目录后会自动热加载。")
                    .text_sm()
                    .muted();
            }
            for plugin in &plugins {
                ui.column().w_fill().py(4).gap(2).children(|ui| {
                    let tone = match plugin.status.as_str() {
                        "loaded" => BadgeTone::Success,
                        "disabled" => BadgeTone::Neutral,
                        _ => BadgeTone::Danger,
                    };
                    ui.row().fill().items_center().gap(6).children(|ui| {
                        components::status_badge(ui, plugin.status.as_str(), tone);
                        ui.text(format!("{} · {}", plugin.name, plugin.id))
                            .text_sm()
                            .font_semibold();
                        ui.text(format!(
                            "v{} · {} · families: {} · tools: {}",
                            plugin.version,
                            if plugin.kind.is_empty() { "-" } else { &plugin.kind },
                            if plugin.families.is_empty() {
                                "all".to_string()
                            } else {
                                plugin.families.join(",")
                            },
                            plugin.tool_count,
                        ))
                        .text_sm()
                        .muted()
                        .truncate()
                        .w_fill();
                        if plugin.status != "error" {
                            let label = if plugin.enabled { "禁用" } else { "启用" };
                            if ui.button(label).outline().small().clicked() {
                                toggle = Some((plugin.id.clone(), !plugin.enabled));
                            }
                        }
                    });
                    if let Some(err) = &plugin.error {
                        ui.text(err.as_str()).text_sm().text_color(palette.danger).truncate().w_fill();
                    }
                    if !plugin.source_dir.is_empty() {
                        ui.text(plugin.source_dir.as_str())
                            .mono()
                            .muted()
                            .truncate()
                            .w_fill();
                    }
                });
            }
            ui.column().h(6).w_fill();
            components::hline(ui, &palette);
            ui.column().h(6).w_fill();

            // External tools + invoke panel.
            flat_section_header(ui, "外部工具调用");
            let tools = page
                .snapshot
                .as_ref()
                .map(|s| s.tools.clone())
                .unwrap_or_default();
            if tools.is_empty() {
                ui.text("当前没有可用外部工具（插件未启用或 manifest 未声明 [[tools]]）。")
                    .text_sm()
                    .muted();
            } else {
                ui.row().w_fill().gap(6).children(|ui| {
                    for t in &tools {
                        let selected = page.selected_tool.as_deref() == Some(t.id.as_str());
                        let label = format!("{} ({})", t.name, t.id);
                        let btn = ui.button(label).small();
                        let btn = if selected { btn.primary() } else { btn.outline() };
                        if btn.clicked() {
                            page.selected_tool = Some(t.id.clone());
                        }
                    }
                });
                if let Some(sel) = page.selected_tool.clone() {
                    if let Some(tool) = tools.iter().find(|t| t.id == sel) {
                        ui.column().h(4).w_fill();
                        ui.text(format!(
                            "{} · {} · {} · {}",
                            tool.id,
                            tool.category,
                            tool.access_mode,
                            if tool.families.is_empty() {
                                "all".to_string()
                            } else {
                                tool.families.join(",")
                            }
                        ))
                        .mono()
                        .muted()
                        .truncate()
                        .w_fill();
                        if !tool.description.is_empty() {
                            ui.text(tool.description.as_str()).text_sm().muted();
                        }
                        ui.column().h(4).w_fill();
                        ui.text("参数 JSON").text_sm().muted();
                        ui.column()
                            .w_fill()
                            .h(112.0)
                            .bg(palette.code_bg)
                            .border(1.0, palette.border)
                            .rounded(2.0)
                            .children(|ui| {
                                code_editor::render(
                                    ui,
                                    &palette,
                                    "plugins_invoke_args",
                                    &mut page.invoke_args,
                                    CodeLang::Json,
                                    true,
                                    true,
                                    true,
                                    "{}",
                                );
                            });
                        ui.column().h(4).w_fill();
                        if ui.button("调用").primary().clicked() {
                            do_invoke = true;
                        }
                    }
                }
            }
            if !page.invoke_result.is_empty() {
                ui.column().h(6).w_fill();
                ui.text("返回结果").text_sm().muted();
                ui.card().children(|ui| {
                    ui.text(page.invoke_result.as_str())
                        .mono()
                        .muted()
                        .truncate()
                        .w_fill();
                });
            }
        });
    });

    if do_refresh {
        page.loading = true;
        page.notice = Some("已刷新外部插件列表".into());
        page.error = None;
        page.pending_reload = Some(backend.external_plugins_list());
    }
    if do_reload {
        page.loading = true;
        page.pending_reload = Some(backend.external_plugins_reload());
    }
    if do_open_dir {
        page.pending_open_dir = Some(backend.external_plugins_open_dir());
    }
    if let Some((id, enabled)) = toggle {
        page.pending_toggle = Some(backend.external_plugin_set_enabled(id, enabled));
    }
    if do_invoke {
        if let Some(tool_id) = page.selected_tool.clone() {
            match serde_json::from_str::<Value>(page.invoke_args.trim()) {
                Ok(args) => {
                    page.pending_invoke = Some(backend.external_tool_invoke(
                        tool_id,
                        args,
                        serde_json::json!({ "source": "desktop" }),
                    ));
                }
                Err(e) => page.error = Some(format!("参数 JSON 无效: {e}")),
            }
        }
    }

    save_page_state(state, page);
}

/// Flat section header (small semibold text) as the egui `flat_section_header` equivalent.
fn flat_section_header(ui: &mut Ui<'_>, title: &str) {
    ui.text(title).text_sm().font_semibold();
}
