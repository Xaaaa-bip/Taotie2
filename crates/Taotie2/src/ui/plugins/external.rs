//! Workbench "外部插件" tab: family-scoped external plugin tools (sidecar / native),
//! driven by the hot-reloading [`ws_plugin::PluginHost`] snapshot in backend state.

use egui::{Frame, Margin, RichText, Ui};
use serde_json::Value;

use crate::backend::{ExternalToolEntry, PendingResult};
use crate::ui::components::{primary_button, secondary_button, status_badge, BadgeTone};
use crate::ui::state::{DesktopAppState, WorkbenchTab};
use crate::ui::theme::metrics;
use crate::ui::workbench::common::take_tab_refresh;
use crate::ui::workbench::post_ex::{form_label, plugin_form_strip, render_title_bar};

#[derive(Default)]
struct ExternalToolsState {
    selected: Option<String>,
    args: String,
    result: String,
    error: Option<String>,
    pending: Option<PendingResult<Value>>,
    last_generation: u64,
    started_at: Option<std::time::Instant>,
    elapsed_ms: Option<u64>,
}

fn runtime_lower_of(state: &DesktopAppState, shell_id: &str) -> String {
    state
        .find_shell(shell_id)
        .map(|s| format!("{:?}", s.runtime).to_ascii_lowercase())
        .unwrap_or_default()
}

/// External tools exposed to `runtime` (empty `families` = available to all families).
fn tools_for_runtime<'a>(
    tools: &'a [ExternalToolEntry],
    runtime_lower: &str,
) -> Vec<&'a ExternalToolEntry> {
    let fam = ws_family::family_for_runtime(runtime_lower);
    tools
        .iter()
        .filter(|t| {
            if t.families.is_empty() {
                return true;
            }
            match fam {
                Some(f) => t
                    .families
                    .iter()
                    .any(|name| ws_family::FamilyId::parse(name) == Some(f.id)),
                None => false,
            }
        })
        .collect()
}

/// Whether the active target's runtime family has any enabled external plugin tool.
pub fn available_for_target(state: &DesktopAppState, shell_id: &str) -> bool {
    let runtime_lower = runtime_lower_of(state, shell_id);
    !tools_for_runtime(&state.external_plugins.tools, &runtime_lower).is_empty()
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::ExternalTools);
    let runtime_lower = runtime_lower_of(state, shell_id);
    let generation = state.external_plugins.generation;
    let tools: Vec<ExternalToolEntry> =
        tools_for_runtime(&state.external_plugins.tools, &runtime_lower)
            .into_iter()
            .cloned()
            .collect();

    let mut do_invoke = false;
    let mut do_refresh_plugins = false;
    let st = state
        .workbench_store
        .get_or_default::<ExternalToolsState>(shell_id);
    if st.args.trim().is_empty() {
        st.args = "{}".to_string();
    }
    if st.last_generation != generation {
        if let Some(sel) = &st.selected {
            if !tools.iter().any(|t| &t.id == sel) {
                st.selected = None;
            }
        }
        st.last_generation = generation;
    }
    if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
        st.elapsed_ms = st
            .started_at
            .take()
            .map(|t| (t.elapsed().as_millis() as u64).max(1));
        match res {
            Ok(v) => {
                st.result = serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string());
                st.error = None;
            }
            Err(e) => {
                st.error = Some(format!("外部插件调用失败: {e}"));
                st.result.clear();
            }
        }
    }
    let loading = st.pending.is_some();

    let badge_text = format!("generation {generation}");
    render_title_bar(
        ui,
        &palette,
        "外部插件",
        Some((badge_text.as_str(), BadgeTone::Info)),
        |ui| {
            if secondary_button(ui, &palette, "刷新插件").clicked() {
                do_refresh_plugins = true;
            }
        },
    );

    plugin_form_strip(ui, &palette, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("当前目标可用工具: {}", tools.len()))
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
            if let Some(ms) = st.elapsed_ms {
                status_badge(
                    ui,
                    &palette,
                    &format!("上次耗时 {ms} ms"),
                    BadgeTone::Neutral,
                );
            }
            if loading {
                ui.spinner();
            }
        });
        if tools.is_empty() {
            ui.label(
                RichText::new(
                    "当前目标没有可用的外部插件工具。将插件放入插件目录（插件管理页可打开）后会自动热加载。",
                )
                .size(metrics::FONT_SM)
                .color(palette.text_muted),
            );
            return;
        }
        ui.horizontal_wrapped(|ui| {
            form_label(ui, &palette, "工具:");
            for t in &tools {
                let selected = st.selected.as_deref() == Some(t.id.as_str());
                let label = if t.name.is_empty() {
                    t.id.as_str()
                } else {
                    t.name.as_str()
                };
                if ui
                    .selectable_label(
                        selected,
                        RichText::new(format!("{label} ({})", t.id)).size(metrics::FONT_SM),
                    )
                    .on_hover_text(format!(
                        "{} · {} · plugin {}",
                        t.category, t.access_mode, t.plugin_id
                    ))
                    .clicked()
                {
                    st.selected = Some(t.id.clone());
                }
            }
        });
        if let Some(sel) = st.selected.clone() {
            if let Some(tool) = tools.iter().find(|t| t.id == sel) {
                if !tool.description.is_empty() {
                    ui.label(
                        RichText::new(&tool.description)
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    );
                }
                ui.horizontal(|ui| {
                    form_label(ui, &palette, "参数 JSON:");
                    ui.add(
                        egui::TextEdit::multiline(&mut st.args)
                            .desired_rows(4)
                            .desired_width(f32::INFINITY)
                            .font(egui::FontId::monospace(metrics::FONT_SM)),
                    );
                });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, "调用"))
                        .inner
                        .clicked()
                    {
                        do_invoke = true;
                    }
                });
            }
        }
    });

    if let Some(err) = &st.error {
        Frame::NONE
            .inner_margin(Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(err)
                        .size(metrics::FONT_SM)
                        .color(palette.danger),
                );
            });
    }

    let result_text = if st.result.is_empty() {
        "选择当前目标可用的外部插件工具并调用，返回结果会显示在这里。".to_string()
    } else {
        st.result.clone()
    };
    Frame::NONE
        .fill(palette.bg_elevated)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("external_tools_scroll", shell_id))
                .auto_shrink([false, false])
                .max_height((ui.available_height() - 4.0).max(120.0))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(result_text)
                            .monospace()
                            .size(metrics::FONT_SM)
                            .color(palette.text_primary),
                    );
                });
        });

    if do_invoke {
        if let Some(tool_id) = st.selected.clone() {
            match serde_json::from_str::<Value>(st.args.trim()) {
                Ok(args) => {
                    let context = serde_json::json!({
                        "source": "workbench",
                        "shell_id": shell_id,
                        "runtime": runtime_lower,
                    });
                    st.started_at = Some(std::time::Instant::now());
                    st.pending = Some(backend.external_tool_invoke(tool_id, args, context));
                }
                Err(e) => st.error = Some(format!("参数 JSON 无效: {e}")),
            }
        }
    }
    if do_refresh_plugins {
        state.pending_external_plugins = Some(backend.external_plugins_list());
    }
}
