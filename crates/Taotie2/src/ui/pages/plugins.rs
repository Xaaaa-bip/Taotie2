//! Plugin manager page: built-in runtime families (from `ws_family`) and hot-reloadable
//! external plugins (sidecar / native) with enable/disable, reload and tool invocation.

use egui::{Frame, Margin, RichText, Ui};
use serde_json::Value;

use crate::backend::{ExternalPluginsSnapshot, PendingResult};
use crate::ui::components::{hline, primary_button, secondary_button, status_badge, BadgeTone};
use crate::ui::pages::{compact_toolbar, save_page_state, take_page_state};
use crate::ui::state::DesktopAppState;
use crate::ui::theme::metrics;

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

pub fn render(ui: &mut Ui, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let mut page = take_page_state::<PluginsPageState>(state, STATE_KEY);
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

    compact_toolbar(ui, &palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("插件管理")
                    .font(crate::ui::theme::semibold_font_for(ui, metrics::FONT_LG))
                    .color(palette.text_primary),
            );
            if let Some(snap) = &page.snapshot {
                status_badge(
                    ui,
                    &palette,
                    &format!("generation {}", snap.generation),
                    BadgeTone::Info,
                );
                status_badge(
                    ui,
                    &palette,
                    &format!("外部插件 {}", snap.plugins.len()),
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
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, &palette, "刷新").clicked() {
                    do_refresh = true;
                }
                if secondary_button(ui, &palette, "重载").clicked() {
                    do_reload = true;
                }
                if secondary_button(ui, &palette, "打开插件目录").clicked() {
                    do_open_dir = true;
                }
            });
        });
    });

    Frame::NONE
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            if let Some(err) = &page.error {
                ui.label(
                    RichText::new(err)
                        .size(metrics::FONT_SM)
                        .color(palette.danger),
                );
                ui.add_space(4.0);
            }
            if let Some(note) = &page.notice {
                ui.label(
                    RichText::new(note)
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
                ui.add_space(4.0);
            }

            // Built-in runtime families (payload / cryption / runtime modules / tools).
            crate::ui::components::flat_section_header(ui, &palette, "内置运行时族（payload / 加密 / 模块 / 工具）");
            for fam in ws_family::builtin_families() {
                let tools: Vec<&str> = fam.available_tools().iter().map(|t| t.title).collect();
                let containers: Vec<&str> = fam.payload_exts();
                ui.horizontal_wrapped(|ui| {
                    status_badge(ui, &palette, fam.short_name(), BadgeTone::Info);
                    ui.label(
                        RichText::new(format!(
                            "容器: {} · 模块: {} · 加密链: {} · 工具: {}",
                            containers.join("/"),
                            fam.runtime_modules.len(),
                            fam.cryptions.join("/"),
                            tools.join("、"),
                        ))
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                    );
                });
            }
            ui.add_space(6.0);
            hline(ui, &palette);
            ui.add_space(6.0);

            // External plugins list.
            crate::ui::components::flat_section_header(ui, &palette, "外部插件（热加载）");
            let dir = page
                .snapshot
                .as_ref()
                .map(|s| s.dir.clone())
                .unwrap_or_default();
            if !dir.is_empty() {
                ui.label(
                    RichText::new(format!("目录: {dir}"))
                        .monospace()
                        .size(metrics::FONT_XS)
                        .color(palette.text_muted),
                );
            }
            let plugins = page
                .snapshot
                .as_ref()
                .map(|s| s.plugins.clone())
                .unwrap_or_default();
            if plugins.is_empty() {
                ui.label(
                    RichText::new("尚未发现外部插件。将插件目录（含 plugin.toml 与入口 sidecar/native）放入上方目录后会自动热加载。")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            }
            for plugin in &plugins {
                Frame::NONE
                    .inner_margin(Margin::symmetric(0, 4))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let tone = match plugin.status.as_str() {
                                "loaded" => BadgeTone::Success,
                                "disabled" => BadgeTone::Neutral,
                                _ => BadgeTone::Danger,
                            };
                            status_badge(ui, &palette, &plugin.status, tone);
                            ui.label(
                                RichText::new(format!("{} · {}", plugin.name, plugin.id))
                                    .font(crate::ui::theme::semibold_font_for(ui, metrics::FONT_SM))
                                    .color(palette.text_primary),
                            );
                            ui.label(
                                RichText::new(format!(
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
                                .size(metrics::FONT_XS)
                                .color(palette.text_muted),
                            );
                            if plugin.status != "error" {
                                let label = if plugin.enabled { "禁用" } else { "启用" };
                                if secondary_button(ui, &palette, label).clicked() {
                                    toggle = Some((plugin.id.clone(), !plugin.enabled));
                                }
                            }
                        });
                        if let Some(err) = &plugin.error {
                            ui.label(
                                RichText::new(err)
                                    .size(metrics::FONT_XS)
                                    .color(palette.danger),
                            );
                        }
                        if !plugin.source_dir.is_empty() {
                            ui.label(
                                RichText::new(&plugin.source_dir)
                                    .monospace()
                                    .size(metrics::FONT_XS)
                                    .color(palette.text_muted),
                            );
                        }
                    });
            }
            ui.add_space(6.0);
            hline(ui, &palette);
            ui.add_space(6.0);

            // External tools + invoke panel.
            crate::ui::components::flat_section_header(ui, &palette, "外部工具调用");
            let tools = page
                .snapshot
                .as_ref()
                .map(|s| s.tools.clone())
                .unwrap_or_default();
            if tools.is_empty() {
                ui.label(
                    RichText::new("当前没有可用外部工具（插件未启用或 manifest 未声明 [[tools]]）。")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    for t in &tools {
                        let selected = page.selected_tool.as_deref() == Some(t.id.as_str());
                        if ui
                            .selectable_label(
                                selected,
                                RichText::new(format!("{} ({})", t.name, t.id))
                                    .size(metrics::FONT_SM),
                            )
                            .clicked()
                        {
                            page.selected_tool = Some(t.id.clone());
                        }
                    }
                });
                if let Some(sel) = page.selected_tool.clone() {
                    if let Some(tool) = tools.iter().find(|t| t.id == sel) {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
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
                            .monospace()
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                        );
                        if !tool.description.is_empty() {
                            ui.label(
                                RichText::new(&tool.description)
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        }
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("参数 JSON")
                                .size(metrics::FONT_XS)
                                .color(palette.text_muted),
                        );
                        ui.add(
                            egui::TextEdit::multiline(&mut page.invoke_args)
                                .desired_rows(5)
                                .desired_width(f32::INFINITY)
                                .font(egui::FontId::monospace(metrics::FONT_SM)),
                        );
                        ui.add_space(4.0);
                        if primary_button(ui, &palette, "调用").clicked() {
                            do_invoke = true;
                        }
                    }
                }
            }
            if !page.invoke_result.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("返回结果")
                        .size(metrics::FONT_XS)
                        .color(palette.text_muted),
                );
                Frame::NONE
                    .fill(palette.bg_elevated)
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(&page.invoke_result)
                                .monospace()
                                .size(metrics::FONT_XS)
                                .color(palette.text_primary),
                        );
                    });
            }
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

    save_page_state(state, STATE_KEY, page);
}
