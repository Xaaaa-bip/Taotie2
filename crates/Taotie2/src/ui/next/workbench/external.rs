//! Workbench "外部插件" tab: family-scoped external plugin tools (cpui port).

use std::time::Instant;

use cpui::Ui;
use serde_json::Value;

use crate::backend::{ExternalToolEntry, PendingResult};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::state::{DesktopAppState, WorkbenchTab};
use crate::ui::next::workbench::common::{
    render_result_area_with_meta, take_tab_refresh, workbench_toolbar, ResultAreaSpec,
};

#[derive(Default)]
struct ExternalToolsState {
    selected: Option<String>,
    args: String,
    result: String,
    error: Option<String>,
    pending: Option<PendingResult<Value>>,
    last_generation: u64,
    started_at: Option<Instant>,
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

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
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

    if state.external_plugins.tools.is_empty() && state.pending_external_plugins.is_none() {
        state.pending_external_plugins = Some(backend.external_plugins_list());
    }

    let mut do_invoke = false;
    let mut do_refresh_plugins = false;
    {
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
                    st.result =
                        serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string());
                    st.error = None;
                }
                Err(e) => {
                    st.error = Some(format!("外部插件调用失败: {e}"));
                    st.result.clear();
                }
            }
        }
    }
    let (loading, elapsed_ms, badge_generation) = {
        let st = state
            .workbench_store
            .get_or_default::<ExternalToolsState>(shell_id);
        (st.pending.is_some(), st.elapsed_ms, st.last_generation)
    };
    let _ = badge_generation;

    workbench_toolbar(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                ui.text("外部插件")
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.text_primary);
                components::status_badge(
                    ui,
                    format!("generation {generation}"),
                    BadgeTone::Accent,
                );
                components::status_badge(
                    ui,
                    format!("当前目标可用工具: {}", tools.len()),
                    BadgeTone::Neutral,
                );
                if let Some(ms) = elapsed_ms {
                    components::status_badge(ui, format!("上次耗时 {ms} ms"), BadgeTone::Neutral);
                }
                if loading {
                    ui.spinner().size(12);
                }
                ui.spacer();
                if ui.button("刷新插件").outline().small().clicked() {
                    do_refresh_plugins = true;
                }
            });
    });

    let win_h = ui.window_size().1;
    let selected_visible = {
        let st = state
            .workbench_store
            .get::<ExternalToolsState>(shell_id)
            .and_then(|s| s.selected.as_deref());
        st.is_some_and(|sel| tools.iter().any(|t| t.id == sel))
    };
    let extra_form_h = if selected_visible { 190.0 } else { 0.0 };
    let result_h = (win_h - 180.0 - extra_form_h).max(140.0);
    ui.column().fill().px(10).py(8).gap(8).children(|ui| {
        if tools.is_empty() {
            ui.text(
                "当前目标没有可用的外部插件工具。将插件放入插件目录（插件管理页可打开）后会自动热加载。",
            )
            .text_sm()
            .text_color(palette.text_muted);
        } else {
            let st = state
                .workbench_store
                .get_or_default::<ExternalToolsState>(shell_id);
            ui.row().w_fill().items_center().gap(4).children(|ui| {
                ui.text("工具:").text_sm().text_color(palette.text_muted);
                for t in &tools {
                    let selected = st.selected.as_deref() == Some(t.id.as_str());
                    let label = if t.name.is_empty() {
                        t.id.as_str()
                    } else {
                        t.name.as_str()
                    };
                    let btn = ui.button(format!("{label} ({})", t.id)).small();
                    let btn = if selected { btn.primary() } else { btn.ghost() };
                    if btn
                        .tooltip(format!(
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
                        ui.text(tool.description.as_str())
                            .text_sm()
                            .text_color(palette.text_muted);
                    }
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        ui.text("参数 JSON:").text_sm().text_color(palette.text_muted);
                        ui.spacer();
                        if ui.button("调用").primary().small().disabled(loading).clicked() {
                            do_invoke = true;
                        }
                    });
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
                                &format!("external_args_{shell_id}"),
                                &mut st.args,
                                CodeLang::Json,
                                true,
                                true,
                                true,
                                "{}",
                            );
                        });
                }
            }
        }
        let (mut out, mut err) = {
            let st = state
                .workbench_store
                .get_or_default::<ExternalToolsState>(shell_id);
            (
                if st.result.is_empty() {
                    "选择当前目标可用的外部插件工具并调用，返回结果会显示在这里。".to_string()
                } else {
                    st.result.clone()
                },
                st.error.clone(),
            )
        };
        render_result_area_with_meta(
            ui,
            state,
            ResultAreaSpec {
                id_salt: &format!("external_tools_out_{shell_id}"),
                title: "调用结果",
                loading,
                task_id: None,
                max_height: result_h,
            },
            elapsed_ms,
            None,
            &mut out,
            &mut err,
        );
        let st = state
            .workbench_store
            .get_or_default::<ExternalToolsState>(shell_id);
        if !st.result.is_empty() || out != "选择当前目标可用的外部插件工具并调用，返回结果会显示在这里。" {
            st.result = out;
        }
        st.error = err;
    });

    if do_invoke {
        let (tool_id, args_text) = {
            let st = state
                .workbench_store
                .get_or_default::<ExternalToolsState>(shell_id);
            (st.selected.clone(), st.args.trim().to_string())
        };
        if let Some(tool_id) = tool_id {
            let st = state
                .workbench_store
                .get_or_default::<ExternalToolsState>(shell_id);
            match serde_json::from_str::<Value>(&args_text) {
                Ok(args) => {
                    let context = serde_json::json!({
                        "source": "workbench",
                        "shell_id": shell_id,
                        "runtime": runtime_lower,
                    });
                    st.started_at = Some(Instant::now());
                    st.error = None;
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
