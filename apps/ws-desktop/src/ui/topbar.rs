//! Window 1 desktop MenuBar (`目标/工具/视图/配置/帮助`) + single slim `32px` quick strip.

use egui::{Align, Frame, Layout, Margin, RichText, Stroke, Vec2};

use crate::ui::components::{icon_text_button, primary_button, secondary_button, vline, IconKind};
use crate::ui::state::{DesktopAppState, TasksDrawerTab, ToolWindowKind, UiEvent};

fn menu_btn(label: &str, shortcut: Option<&str>) -> egui::Button<'static> {
    let mut btn = egui::Button::new(label);
    if let Some(sc) = shortcut {
        btn = btn.shortcut_text(sc);
    }
    btn
}

pub fn render(ctx: &egui::Context, state: &mut DesktopAppState) {
    let palette = state.palette();
    let selected_id = state.selected_shell_id.clone();
    let selected_url = selected_id
        .as_deref()
        .and_then(|id| state.find_shell(id))
        .map(|s| s.url.clone());

    // 1. Classic 26px desktop menu bar
    egui::TopBottomPanel::top("desktop_menu_bar")
        .exact_height(26.0)
        .frame(
            Frame::NONE
                .fill(palette.bg_base)
                .inner_margin(Margin::symmetric(8, 2)),
        )
        .show(ctx, |ui| {
            let bottom = ui.max_rect().expand2(Vec2::new(8.0, 2.0));
            ui.painter().line_segment(
                [bottom.left_bottom(), bottom.right_bottom()],
                Stroke::new(1.0_f32, palette.divider),
            );

            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 22.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    egui::menu::bar(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        ui.menu_button(
                            RichText::new("目标").size(12.5).color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(210.0);
                                if ui.add(menu_btn("新建目标...", Some("Ctrl+N"))).clicked() {
                                    state.emit_event(UiEvent::OpenCreateShellModal);
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        menu_btn("打开工作台", Some("Enter")),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::OpenWorkbench {
                                            shell_id: id,
                                            tab: None,
                                        });
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        egui::Button::new("测试连接"),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::OpenTestShellModal(id));
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        menu_btn("编辑目标...", Some("F2")),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::OpenEditShellModal(id));
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_url.is_some(),
                                        egui::Button::new("复制地址"),
                                    )
                                    .clicked()
                                {
                                    if let Some(url) = selected_url.clone() {
                                        state.emit_event(UiEvent::CopyText(url));
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        egui::Button::new("断开会话"),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::CloseShellSession(id));
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        menu_btn("删除目标...", Some("Del")),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::ConfirmDeleteShell(id));
                                    }
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("导入目标配置...").clicked() {
                                    state.emit_event(UiEvent::ImportShellsJson);
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        !state.shells.is_empty(),
                                        egui::Button::new("导出目标配置..."),
                                    )
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::ExportShellsJson);
                                    ui.close_menu();
                                }
                                if ui.add(menu_btn("刷新列表", Some("F5"))).clicked() {
                                    state.emit_event(UiEvent::RefreshShells);
                                    state.emit_event(UiEvent::RefreshTasks);
                                    state.emit_event(UiEvent::RefreshHealth);
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("退出").clicked() {
                                    ui.close_menu();
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            },
                        );

                        ui.menu_button(
                            RichText::new("工具").size(12.5).color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(210.0);
                                if ui.button(ToolWindowKind::Generator.title()).clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::Generator));
                                    ui.close_menu();
                                }
                                if ui.button(ToolWindowKind::Profiles.title()).clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::Profiles));
                                    ui.close_menu();
                                }
                                if ui.button(ToolWindowKind::Mcp.title()).clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::Mcp));
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button(ToolWindowKind::AuditTasks.title()).clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::AuditTasks));
                                    ui.close_menu();
                                }
                                if ui
                                    .add(menu_btn(
                                        ToolWindowKind::Tasks.title(),
                                        Some("Ctrl+Shift+T"),
                                    ))
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::OpenTasksDrawer {
                                        tab: TasksDrawerTab::Tasks,
                                    });
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui
                                    .add_enabled(
                                        !state.shells.is_empty(),
                                        egui::Button::new("批量测活"),
                                    )
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::BatchTestAllShells);
                                    ui.close_menu();
                                }
                            },
                        );

                        ui.menu_button(
                            RichText::new("视图").size(12.5).color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(196.0);
                                let log_label = if state.log_panel_open {
                                    "收起运行日志"
                                } else {
                                    "展开运行日志"
                                };
                                if ui.add(menu_btn(log_label, Some("Ctrl+L"))).clicked() {
                                    state.log_panel_open = !state.log_panel_open;
                                    ui.close_menu();
                                }
                                if ui.button("清空运行日志").clicked() {
                                    state.logs.clear();
                                    state.toast_info("已清空运行日志");
                                    ui.close_menu();
                                }
                                if ui.add(menu_btn("聚焦过滤框", Some("Ctrl+F"))).clicked() {
                                    state.emit_event(UiEvent::FocusSearch);
                                    ui.close_menu();
                                }
                                ui.separator();
                                let next_theme = state.theme.toggle();
                                if ui
                                    .button(format!("切换为{}主题", next_theme.label()))
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::SetTheme(next_theme));
                                    ui.close_menu();
                                }
                            },
                        );

                        ui.menu_button(
                            RichText::new("配置").size(12.5).color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(176.0);
                                if ui.button("系统设置...").clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::Settings));
                                    ui.close_menu();
                                }
                            },
                        );

                        ui.menu_button(
                            RichText::new("帮助").size(12.5).color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(176.0);
                                if ui.button("快捷键说明").clicked() {
                                    state.emit_event(UiEvent::OpenShortcutsModal);
                                    ui.close_menu();
                                }
                                if ui.button("关于 ws-next").clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::About));
                                    ui.close_menu();
                                }
                            },
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let total = state
                            .health
                            .as_ref()
                            .map(|h| h.shells_count)
                            .unwrap_or(state.shells.len());
                        let online = state.online_shell_count();
                        ui.label(
                            RichText::new(format!("本地库 · 目标 {total} · 在线 {online}"))
                                .size(11.5)
                                .color(palette.text_muted),
                        );
                    });
                },
            );
        });

    // 2. Single slim 32px desktop quick action strip (NO 3rd toolbar, NO SaaS sidebar toggle)
    egui::TopBottomPanel::top("desktop_command_bar")
        .exact_height(32.0)
        .frame(
            Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(Margin::symmetric(8, 4)),
        )
        .show(ctx, |ui| {
            let bottom = ui.max_rect().expand2(Vec2::new(8.0, 4.0));
            ui.painter().line_segment(
                [bottom.left_bottom(), bottom.right_bottom()],
                Stroke::new(1.0_f32, palette.border),
            );

            let compact = ui.available_width() < 1020.0;
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 24.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = if compact { 4.0 } else { 5.0 };
                    ui.style_mut().spacing.button_padding = Vec2::new(7.0, 2.0);

                    if primary_button(ui, &palette, "+ 新建")
                        .on_hover_text("新建目标配置 (Ctrl+N)")
                        .clicked()
                    {
                        state.emit_event(UiEvent::OpenCreateShellModal);
                    }

                    if icon_text_button(
                        ui,
                        &palette,
                        IconKind::Code,
                        "生成",
                        state.is_tool_window_open(ToolWindowKind::Generator),
                    )
                    .on_hover_text("打开载荷生成窗口")
                    .clicked()
                    {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Generator));
                    }

                    if icon_text_button(
                        ui,
                        &palette,
                        IconKind::Shield,
                        "流量配置",
                        state.is_tool_window_open(ToolWindowKind::Profiles),
                    )
                    .on_hover_text("管理 C2Profile 流量配置")
                    .clicked()
                    {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Profiles));
                    }

                    if icon_text_button(
                        ui,
                        &palette,
                        IconKind::Plugin,
                        "MCP",
                        state.is_tool_window_open(ToolWindowKind::Mcp),
                    )
                    .on_hover_text("管理 MCP 工具与只读策略")
                    .clicked()
                    {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Mcp));
                    }

                    if icon_text_button(
                        ui,
                        &palette,
                        IconKind::Audit,
                        "审计",
                        state.is_tool_window_open(ToolWindowKind::AuditTasks),
                    )
                    .on_hover_text("打开审计与任务中心")
                    .clicked()
                    {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::AuditTasks));
                    }

                    vline(ui, &palette);

                    ui.add_enabled_ui(selected_id.is_some(), |ui| {
                        if secondary_button(ui, &palette, "测试")
                            .on_hover_text("测试选中目标连通性")
                            .clicked()
                        {
                            if let Some(ref sid) = selected_id {
                                state.emit_event(UiEvent::TestShell(sid.clone()));
                            }
                        }
                    });

                    ui.add_enabled_ui(!state.shells.is_empty(), |ui| {
                        if secondary_button(ui, &palette, "批量测活")
                            .on_hover_text("批量测试全部目标连通性")
                            .clicked()
                        {
                            state.emit_event(UiEvent::BatchTestAllShells);
                        }
                    });

                    if icon_text_button(
                        ui,
                        &palette,
                        IconKind::Settings,
                        "设置",
                        state.is_tool_window_open(ToolWindowKind::Settings),
                    )
                    .on_hover_text("打开系统设置")
                    .clicked()
                    {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Settings));
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let next_theme = state.theme.toggle();
                        let theme_icon = if state.theme.is_dark() {
                            IconKind::Moon
                        } else {
                            IconKind::Sun
                        };
                        if icon_text_button(ui, &palette, theme_icon, state.theme.label(), false)
                            .on_hover_text(format!("切换为{}主题", next_theme.label()))
                            .clicked()
                        {
                            state.emit_event(UiEvent::SetTheme(next_theme));
                        }

                        if secondary_button(ui, &palette, "刷新")
                            .on_hover_text("刷新目标列表 (F5)")
                            .clicked()
                        {
                            state.emit_event(UiEvent::RefreshShells);
                            state.emit_event(UiEvent::RefreshTasks);
                            state.emit_event(UiEvent::RefreshHealth);
                        }

                        if !state.global_search.is_empty()
                            && ui
                                .add_sized(Vec2::new(22.0, 22.0), egui::Button::new("×"))
                                .on_hover_text("清空过滤")
                                .clicked()
                        {
                            state.global_search.clear();
                        }

                        let search_w = ui.available_width().clamp(110.0, 200.0);
                        let search_edit = ui.add_sized(
                            Vec2::new(search_w, 22.0),
                            egui::TextEdit::singleline(&mut state.global_search)
                                .hint_text("过滤目标 (Ctrl+F)..."),
                        );
                        if state.focus_search_requested {
                            search_edit.request_focus();
                            state.focus_search_requested = false;
                        }
                        if (search_edit.lost_focus() || search_edit.has_focus())
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            let q = state.global_search.trim().to_ascii_lowercase();
                            if !q.is_empty() {
                                if let Some(shell) = state.shells.iter().find(|s| {
                                    s.remark.to_ascii_lowercase().contains(&q)
                                        || s.url.to_ascii_lowercase().contains(&q)
                                        || s.runtime.as_str().contains(&q)
                                }) {
                                    state.emit_event(UiEvent::OpenWorkbench {
                                        shell_id: shell.id.clone(),
                                        tab: None,
                                    });
                                }
                            }
                        }
                    });
                },
            );
        });
}
