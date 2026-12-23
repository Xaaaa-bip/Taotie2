//! Window 1 MainActivity full-bleed dense target table.

use std::cmp::Ordering;

use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui};
use egui_extras::{Column, TableBuilder};

use crate::backend::PublicShellProfile;
use crate::ui::components::{paint_table_header_bg, target_status_dot, BadgeTone};
use crate::ui::pages::{
    get_table_hovered_row, paint_table_cell_bg, save_page_state, set_table_hovered_row,
    sort_header_button, take_page_state, truncated_text,
};
use crate::ui::state::{DesktopAppState, TargetConnState, UiEvent, WorkbenchTab};
use crate::ui::theme::Palette;

const STATE_KEY: &str = "page:home";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TargetSortCol {
    Status,
    #[default]
    Remark,
    Url,
    Runtime,
    Profile,
    Proxy,
    Latency,
}

#[derive(Default)]
struct HomePageState {
    sort_col: TargetSortCol,
    sort_asc: bool,
    initialized: bool,
}

pub fn render(ui: &mut Ui, state: &mut DesktopAppState) {
    let mut page = take_page_state::<HomePageState>(state, STATE_KEY);
    if !page.initialized {
        page.initialized = true;
        page.sort_asc = true;
    }

    let palette = state.palette();
    let total_count = state.shells.len();
    let q = state.global_search.trim().to_ascii_lowercase();

    let mut rows: Vec<(PublicShellProfile, TargetConnState)> = state
        .shells
        .iter()
        .filter_map(|s| {
            let conn = state.shell_states.get(&s.id).cloned().unwrap_or_default();
            let proxy_txt = format_proxy(s);
            let query_ok = q.is_empty()
                || s.remark.to_ascii_lowercase().contains(&q)
                || s.url.to_ascii_lowercase().contains(&q)
                || s.runtime.as_str().contains(&q)
                || s.payload.to_ascii_lowercase().contains(&q)
                || s.cryption.to_ascii_lowercase().contains(&q)
                || s.c2_profile.to_ascii_lowercase().contains(&q)
                || proxy_txt.to_ascii_lowercase().contains(&q);
            if query_ok {
                Some((s.clone(), conn))
            } else {
                None
            }
        })
        .collect();

    sort_rows(&mut rows, page.sort_col, page.sort_asc);

    if state.selected_shell_id.is_none()
        || !rows
            .iter()
            .any(|(s, _)| Some(s.id.as_str()) == state.selected_shell_id.as_deref())
    {
        state.selected_shell_id = rows.first().map(|(s, _)| s.id.clone());
    }

    let selected_id = state.selected_shell_id.clone();

    if !ui.ctx().wants_keyboard_input() && !rows.is_empty() {
        if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
            let next_idx = selected_id
                .as_deref()
                .and_then(|sid| rows.iter().position(|(s, _)| s.id == sid))
                .map(|i| (i + 1).min(rows.len() - 1))
                .unwrap_or(0);
            state.selected_shell_id = Some(rows[next_idx].0.id.clone());
        } else if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
            let prev_idx = selected_id
                .as_deref()
                .and_then(|sid| rows.iter().position(|(s, _)| s.id == sid))
                .map(|i| i.saturating_sub(1))
                .unwrap_or(0);
            state.selected_shell_id = Some(rows[prev_idx].0.id.clone());
        } else if let Some(ref sid) = state.selected_shell_id {
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                state.emit_event(UiEvent::OpenWorkbench {
                    shell_id: sid.clone(),
                    tab: None,
                });
            } else if ui.input(|i| i.key_pressed(egui::Key::F2)) {
                state.emit_event(UiEvent::OpenEditShellModal(sid.clone()));
            } else if ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                state.emit_event(UiEvent::ConfirmDeleteShell(sid.clone()));
            }
        }
    }

    render_full_bleed_table(ui, &palette, state, &mut page, &rows, total_count);
    save_page_state(state, STATE_KEY, page);
}

fn render_full_bleed_table(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut HomePageState,
    rows: &[(PublicShellProfile, TargetConnState)],
    total_count: usize,
) {
    let mut clicked_select: Option<String> = None;
    let mut double_clicked_open: Option<(String, Option<WorkbenchTab>)> = None;
    let mut action_test: Option<String> = None;
    let mut action_edit: Option<String> = None;
    let mut action_delete: Option<String> = None;
    let mut action_close_session: Option<String> = None;
    let mut action_copy_text: Option<String> = None;
    let mut action_new_shell = false;
    let mut action_import = false;
    let mut action_refresh = false;

    let avail_h = ui.available_height().max(180.0);
    let prev_hover = get_table_hovered_row(ui, "home_targets_main_table");
    let mut next_hover: Option<usize> = None;

    let table_fill = palette.bg_surface;
    Frame::NONE
        .fill(table_fill)
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(avail_h);

            let scroll_max = (avail_h - 32.0).max(80.0);
            let min_tbl_w = ui.available_width().max(840.0);
            egui::ScrollArea::horizontal()
                .id_salt("home_targets_table_hscroll")
                .max_height(avail_h)
                .auto_shrink([false, true])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
                    ui.set_min_width(min_tbl_w);
                    ui.spacing_mut().item_spacing.x = 0.0;
                    TableBuilder::new(ui)
                        .id_salt("home_targets_main_table")
                        .striped(false)
                        .resizable(true)
                        .cell_layout(Layout::left_to_right(Align::Center))
                        .max_scroll_height(scroll_max)
                        .column(Column::initial(76.0).at_least(68.0))
                        .column(Column::initial(196.0).at_least(140.0))
                        .column(Column::remainder().at_least(240.0))
                        .column(Column::initial(100.0).at_least(84.0))
                        .column(Column::initial(140.0).at_least(100.0))
                        .column(Column::initial(118.0).at_least(92.0))
                        .column(Column::initial(76.0).at_least(64.0))
                        .header(30.0, |mut header| {
                            let cols = [
                                ("状态", Some(TargetSortCol::Status), false),
                                ("备注", Some(TargetSortCol::Remark), false),
                                ("URL", Some(TargetSortCol::Url), false),
                                ("运行时", Some(TargetSortCol::Runtime), false),
                                ("流量配置", Some(TargetSortCol::Profile), false),
                                ("代理", Some(TargetSortCol::Proxy), false),
                                ("延迟", Some(TargetSortCol::Latency), true),
                            ];
                            for (title, sort_opt, right_align) in cols {
                                header.col(|ui| {
                                    paint_table_header_bg(ui, palette);
                                    if right_align {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.add_space(10.0);
                                                if let Some(sc) = sort_opt {
                                                    if sort_header_button(
                                                        ui,
                                                        palette,
                                                        title,
                                                        sc,
                                                        page.sort_col,
                                                        page.sort_asc,
                                                    ) {
                                                        if page.sort_col == sc {
                                                            page.sort_asc = !page.sort_asc;
                                                        } else {
                                                            page.sort_col = sc;
                                                            page.sort_asc = true;
                                                        }
                                                    }
                                                }
                                            },
                                        );
                                    } else {
                                        ui.add_space(6.0);
                                        if let Some(sc) = sort_opt {
                                            if sort_header_button(
                                                ui,
                                                palette,
                                                title,
                                                sc,
                                                page.sort_col,
                                                page.sort_asc,
                                            ) {
                                                if page.sort_col == sc {
                                                    page.sort_asc = !page.sort_asc;
                                                } else {
                                                    page.sort_col = sc;
                                                    page.sort_asc = true;
                                                }
                                            }
                                        }
                                    }
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(28.0, rows.len(), |mut row| {
                                let row_idx = row.index();
                                let (shell, conn) = &rows[row_idx];
                                let is_sel =
                                    state.selected_shell_id.as_deref() == Some(shell.id.as_str());
                                let is_hov = prev_hover == Some(row_idx);
                                let win_open = state.is_target_window_open(&shell.id);
                                row.set_selected(false);

                                let sid = shell.id.clone();
                                let url_val = shell.url.clone();
                                let summary_line = format!(
                                    "{}\t{}\t{}\t{}",
                                    non_empty(&shell.remark, "-"),
                                    shell.url,
                                    shell.runtime.as_str(),
                                    non_empty(&shell.c2_profile, "-")
                                );

                                let mut bind_row_events = |resp: egui::Response| {
                                    if resp.hovered() {
                                        next_hover = Some(row_idx);
                                    }
                                    if resp.clicked() || resp.secondary_clicked() {
                                        clicked_select = Some(sid.clone());
                                    }
                                    if resp.double_clicked() {
                                        double_clicked_open = Some((sid.clone(), None));
                                    }
                                    resp.context_menu(|ui| {
                                        ui.set_min_width(184.0);
                                        if ui
                                            .button(if win_open {
                                                "聚焦目标窗口 (Enter)"
                                            } else {
                                                "打开工作台 (Enter)"
                                            })
                                            .clicked()
                                        {
                                            double_clicked_open = Some((sid.clone(), None));
                                            ui.close_menu();
                                        }
                                        ui.menu_button("直达模块", |ui| {
                                            for tab in [
                                                WorkbenchTab::BaseInfo,
                                                WorkbenchTab::CmdExec,
                                                WorkbenchTab::InteractiveShell,
                                                WorkbenchTab::FileManager,
                                                WorkbenchTab::Database,
                                                WorkbenchTab::Repeater,
                                            ] {
                                                if ui.button(tab.label()).clicked() {
                                                    double_clicked_open =
                                                        Some((sid.clone(), Some(tab)));
                                                    ui.close_menu();
                                                }
                                            }
                                        });
                                        if ui.button("测试连接").clicked() {
                                            action_test = Some(sid.clone());
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                        if ui.button("编辑目标 (F2)").clicked() {
                                            action_edit = Some(sid.clone());
                                            ui.close_menu();
                                        }
                                        ui.menu_button("复制", |ui| {
                                            if ui.button("仅复制 URL").clicked() {
                                                action_copy_text = Some(url_val.clone());
                                                ui.close_menu();
                                            }
                                            if ui.button("复制选中行").clicked() {
                                                action_copy_text = Some(summary_line.clone());
                                                ui.close_menu();
                                            }
                                        });
                                        if win_open && ui.button("关闭目标窗口").clicked() {
                                            action_close_session = Some(sid.clone());
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                        if ui.button("新建目标 (Ctrl+N)").clicked() {
                                            action_new_shell = true;
                                            ui.close_menu();
                                        }
                                        if ui.button("导入配置...").clicked() {
                                            action_import = true;
                                            ui.close_menu();
                                        }
                                        if ui.button("刷新列表 (F5)").clicked() {
                                            action_refresh = true;
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                        if ui
                                            .button(
                                                RichText::new("删除目标 (Del)")
                                                    .color(BadgeTone::Danger.colors(palette).1),
                                            )
                                            .clicked()
                                        {
                                            action_delete = Some(sid.clone());
                                            ui.close_menu();
                                        }
                                    });
                                };

                                // 1. 状态
                                row.col(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    paint_table_cell_bg(
                                        ui, palette, row_idx, is_sel, is_hov, true, false,
                                    );
                                    let cell_resp = ui.interact(
                                        ui.max_rect(),
                                        ui.id().with(("home_cell", sid.as_str(), 0u8)),
                                        Sense::click(),
                                    );
                                    ui.add_space(6.0);
                                    target_status_dot(ui, palette, conn, 4.0);
                                    let status_lbl = match conn {
                                        TargetConnState::Online { .. } => "在线",
                                        TargetConnState::Testing => "检测中",
                                        TargetConnState::Offline { .. } => "离线",
                                        TargetConnState::Unknown => "未检测",
                                    };
                                    truncated_text(ui, palette, status_lbl, false, is_sel);
                                    bind_row_events(cell_resp);
                                });

                                // 2. 备注
                                row.col(|ui| {
                                    paint_table_cell_bg(
                                        ui, palette, row_idx, is_sel, is_hov, false, false,
                                    );
                                    let cell_resp = ui.interact(
                                        ui.max_rect(),
                                        ui.id().with(("home_cell", sid.as_str(), 1u8)),
                                        Sense::click(),
                                    );
                                    let remark_str = non_empty(&shell.remark, "-");
                                    let lbl =
                                        truncated_text(ui, palette, remark_str, false, is_sel);
                                    if remark_str != "-" {
                                        lbl.on_hover_text(remark_str);
                                    }
                                    bind_row_events(cell_resp);
                                });

                                // 3. URL
                                row.col(|ui| {
                                    paint_table_cell_bg(
                                        ui, palette, row_idx, is_sel, is_hov, false, false,
                                    );
                                    let cell_resp = ui.interact(
                                        ui.max_rect(),
                                        ui.id().with(("home_cell", sid.as_str(), 2u8)),
                                        Sense::click(),
                                    );
                                    let lbl = truncated_text(ui, palette, &shell.url, true, is_sel);
                                    lbl.on_hover_text(&shell.url);
                                    bind_row_events(cell_resp);
                                });

                                // 4. 运行时 (载荷与加密链由流量配置决定)
                                row.col(|ui| {
                                    paint_table_cell_bg(
                                        ui, palette, row_idx, is_sel, is_hov, false, false,
                                    );
                                    let cell_resp = ui.interact(
                                        ui.max_rect(),
                                        ui.id().with(("home_cell", sid.as_str(), 3u8)),
                                        Sense::click(),
                                    );
                                    let rt = shell.runtime.as_str();
                                    let lbl = truncated_text(ui, palette, rt, true, is_sel);
                                    lbl.on_hover_text(rt);
                                    bind_row_events(cell_resp);
                                });

                                // 6. 流量配置
                                row.col(|ui| {
                                    paint_table_cell_bg(
                                        ui, palette, row_idx, is_sel, is_hov, false, false,
                                    );
                                    let cell_resp = ui.interact(
                                        ui.max_rect(),
                                        ui.id().with(("home_cell", sid.as_str(), 4u8)),
                                        Sense::click(),
                                    );
                                    let prof = non_empty(&shell.c2_profile, "默认直连");
                                    let lbl = truncated_text(ui, palette, prof, false, is_sel);
                                    if prof != "默认直连" {
                                        lbl.on_hover_text(prof);
                                    }
                                    bind_row_events(cell_resp);
                                });

                                // 7. 代理
                                row.col(|ui| {
                                    paint_table_cell_bg(
                                        ui, palette, row_idx, is_sel, is_hov, false, false,
                                    );
                                    let cell_resp = ui.interact(
                                        ui.max_rect(),
                                        ui.id().with(("home_cell", sid.as_str(), 5u8)),
                                        Sense::click(),
                                    );
                                    let px = format_proxy(shell);
                                    let lbl = truncated_text(ui, palette, &px, false, is_sel);
                                    if px != "直连" {
                                        lbl.on_hover_text(&px);
                                    }
                                    bind_row_events(cell_resp);
                                });

                                // 8. 延迟
                                row.col(|ui| {
                                    paint_table_cell_bg(
                                        ui, palette, row_idx, is_sel, is_hov, false, true,
                                    );
                                    let cell_resp = ui.interact(
                                        ui.max_rect(),
                                        ui.id().with(("home_cell", sid.as_str(), 7u8)),
                                        Sense::click(),
                                    );
                                    let lat = match conn {
                                        TargetConnState::Online {
                                            latency_ms: Some(ms),
                                            ..
                                        } => format!("{ms} ms"),
                                        TargetConnState::Online {
                                            latency_ms: None, ..
                                        } => "-".to_string(),
                                        TargetConnState::Testing => "...".to_string(),
                                        TargetConnState::Offline { .. } => "超时".to_string(),
                                        TargetConnState::Unknown => "-".to_string(),
                                    };
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.add_space(10.0);
                                        let lbl = truncated_text(ui, palette, &lat, true, is_sel);
                                        if let TargetConnState::Offline { error, .. } = conn {
                                            lbl.on_hover_text(error);
                                        }
                                    });
                                    bind_row_events(cell_resp);
                                });
                            });
                        });
                });

            if rows.is_empty() {
                ui.add_space(28.0);
                ui.vertical_centered(|ui| {
                    if state.pending_shells.is_some() && total_count == 0 {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                RichText::new("正在读取本地目标库...")
                                    .size(12.5)
                                    .color(palette.text_muted),
                            );
                        });
                    } else if total_count == 0 {
                        ui.label(
                            RichText::new("暂无目标配置，右键表格或点击顶部「+ 新建」添加目标")
                                .size(12.5)
                                .color(palette.text_muted),
                        );
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("未匹配到符合条件的目标")
                                    .size(12.5)
                                    .color(palette.text_muted),
                            );
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("清空筛选").size(12.0).color(palette.accent),
                                    )
                                    .fill(palette.bg_elevated)
                                    .stroke(Stroke::new(1.0_f32, palette.border))
                                    .corner_radius(CornerRadius::same(3)),
                                )
                                .clicked()
                            {
                                state.global_search.clear();
                            }
                        });
                    }
                });
            }

            let empty_rect = ui.available_rect_before_wrap();
            if empty_rect.height() > 2.0 && empty_rect.width() > 2.0 {
                let empty_ctx = ui.allocate_rect(empty_rect, Sense::click());
                empty_ctx.context_menu(|ui| {
                    ui.set_min_width(172.0);
                    if ui.button("新建目标 (Ctrl+N)").clicked() {
                        action_new_shell = true;
                        ui.close_menu();
                    }
                    if ui.button("导入目标配置...").clicked() {
                        action_import = true;
                        ui.close_menu();
                    }
                    if ui.button("刷新列表 (F5)").clicked() {
                        action_refresh = true;
                        ui.close_menu();
                    }
                });
            }
        });

    set_table_hovered_row(ui, "home_targets_main_table", next_hover);

    if let Some(id) = clicked_select {
        state.selected_shell_id = Some(id);
    }
    if let Some((id, tab)) = double_clicked_open {
        state.selected_shell_id = Some(id.clone());
        state.emit_event(UiEvent::OpenWorkbench { shell_id: id, tab });
    }
    if let Some(id) = action_test {
        state.emit_event(UiEvent::TestShell(id));
    }
    if let Some(id) = action_edit {
        state.emit_event(UiEvent::OpenEditShellModal(id));
    }
    if let Some(id) = action_delete {
        state.emit_event(UiEvent::ConfirmDeleteShell(id));
    }
    if let Some(id) = action_close_session {
        state.emit_event(UiEvent::CloseShellSession(id));
    }
    if let Some(txt) = action_copy_text {
        state.emit_event(UiEvent::CopyText(txt));
    }
    if action_new_shell {
        state.emit_event(UiEvent::OpenCreateShellModal);
    }
    if action_import {
        state.emit_event(UiEvent::ImportShellsJson);
    }
    if action_refresh {
        state.emit_event(UiEvent::RefreshShells);
        state.emit_event(UiEvent::RefreshHealth);
    }
}

fn non_empty<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    if s.trim().is_empty() {
        fallback
    } else {
        s.trim()
    }
}

fn format_proxy(shell: &PublicShellProfile) -> String {
    let kind = shell.proxy.kind.trim();
    if kind.is_empty()
        || kind.eq_ignore_ascii_case("off")
        || kind.eq_ignore_ascii_case("no_proxy")
        || kind.eq_ignore_ascii_case("none")
    {
        "直连".to_string()
    } else if shell.proxy.host.trim().is_empty() {
        kind.to_string()
    } else {
        format!("{kind}://{}:{}", shell.proxy.host.trim(), shell.proxy.port)
    }
}

fn conn_rank(c: &TargetConnState) -> u8 {
    match c {
        TargetConnState::Online { .. } => 0,
        TargetConnState::Testing => 1,
        TargetConnState::Unknown => 2,
        TargetConnState::Offline { .. } => 3,
    }
}

fn conn_latency(c: &TargetConnState) -> u64 {
    match c {
        TargetConnState::Online {
            latency_ms: Some(ms),
            ..
        } => *ms,
        TargetConnState::Online {
            latency_ms: None, ..
        } => u64::MAX - 1,
        _ => u64::MAX,
    }
}

fn sort_rows(rows: &mut [(PublicShellProfile, TargetConnState)], col: TargetSortCol, asc: bool) {
    rows.sort_by(|(a_s, a_c), (b_s, b_c)| {
        let ord: Ordering = match col {
            TargetSortCol::Status => conn_rank(a_c).cmp(&conn_rank(b_c)),
            TargetSortCol::Remark => a_s
                .remark
                .to_ascii_lowercase()
                .cmp(&b_s.remark.to_ascii_lowercase()),
            TargetSortCol::Url => a_s
                .url
                .to_ascii_lowercase()
                .cmp(&b_s.url.to_ascii_lowercase()),
            TargetSortCol::Runtime => a_s.runtime.as_str().cmp(b_s.runtime.as_str()),
            TargetSortCol::Profile => a_s
                .c2_profile
                .to_ascii_lowercase()
                .cmp(&b_s.c2_profile.to_ascii_lowercase()),
            TargetSortCol::Proxy => format_proxy(a_s).cmp(&format_proxy(b_s)),
            TargetSortCol::Latency => conn_latency(a_c).cmp(&conn_latency(b_c)),
        };
        if asc {
            ord
        } else {
            ord.reverse()
        }
    });
}
