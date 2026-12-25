//! MCP tool catalog, read-only policy switch, schema inspector, and standalone CLI configuration.

use std::collections::BTreeSet;

use egui::{Align, Frame, Layout, Margin, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};

use crate::backend::{McpMetadataSnapshot, McpToolInfo, PendingResult};
use crate::ui::components::{
    error_banner, flat_section_header, paint_table_header_bg, secondary_button, status_badge,
    underline_tab, BadgeTone,
};
use crate::ui::pages::{
    bottom_detail_bar, compact_toolbar, copy_with_toast, ctrl_f_pressed, desktop_tab_button,
    get_table_hovered_row, hline, numbered_code_area, paint_table_cell_bg, responsive_bar,
    save_page_state, search_input_focusable, set_table_hovered_row, take_page_state,
    truncated_text, CodeAreaSpec, CodeLang,
};
use crate::ui::state::DesktopAppState;
use crate::ui::theme::{self, metrics, Palette};
use crate::ui::workbench::common::{
    split_two_panes_resizable, split_vertical_panes_resizable, SplitPaneSpec,
};

const STATE_KEY: &str = "page:mcp";
const SETTING_MCP_READ_ONLY: &str = "mcp.read_only";
const TOPBAR_WRAP_BREAKPOINT: f32 = 740.0;
const SPLIT_BREAKPOINT: f32 = 820.0;
const DEFAULT_BIND_HOST: &str = "127.0.0.1";
const DEFAULT_BIND_PORT: u16 = 9123;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum McpSubTab {
    #[default]
    Tools,
    Config,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum InspectorCodeTab {
    #[default]
    Schema,
    CallExample,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum McpConfigCodeTab {
    #[default]
    ClientJson,
    StreamableHttp,
    Yaml,
}

struct McpPageState {
    initialized: bool,
    sub_tab: McpSubTab,
    inspector_tab: InspectorCodeTab,
    config_tab: McpConfigCodeTab,
    snapshot: Option<McpMetadataSnapshot>,
    error_message: Option<String>,

    search_text: String,
    category_filter: String,
    mode_filter: String,
    selected_tool_name: Option<String>,

    bind_host: String,
    bind_port: u16,

    pending_meta: Option<PendingResult<McpMetadataSnapshot>>,
    pending_policy: Option<PendingResult<()>>,
}

impl Default for McpPageState {
    fn default() -> Self {
        Self {
            initialized: false,
            sub_tab: McpSubTab::Tools,
            inspector_tab: InspectorCodeTab::Schema,
            config_tab: McpConfigCodeTab::ClientJson,
            snapshot: None,
            error_message: None,
            search_text: String::new(),
            category_filter: String::new(),
            mode_filter: String::new(),
            selected_tool_name: None,
            bind_host: DEFAULT_BIND_HOST.to_string(),
            bind_port: DEFAULT_BIND_PORT,
            pending_meta: None,
            pending_policy: None,
        }
    }
}

fn use_side_by_side_layout(avail_w: f32) -> bool {
    avail_w >= SPLIT_BREAKPOINT
}

fn extract_required_params(schema: &serde_json::Value) -> Vec<String> {
    schema
        .get("required")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn effective_bind_host(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        DEFAULT_BIND_HOST
    } else {
        trimmed
    }
}

fn build_mcp_cli_command(db_path: &str, host: &str, port: u16, read_only: bool) -> String {
    let host = effective_bind_host(host);
    let ro_flag = if read_only { " --read-only" } else { "" };
    format!("ws-cli mcp --db \"{db_path}\" --bind {host} --port {port}{ro_flag}")
}

fn build_streamable_http_json(host: &str, port: u16) -> String {
    let host = effective_bind_host(host);
    serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "genshin-impact-http": {
                "type": "streamable-http",
                "url": format!("http://{host}:{port}/mcp"),
                "headers": {
                    "Authorization": "Bearer <your-mcp-token>"
                }
            }
        }
    }))
    .unwrap_or_default()
}

fn apply_bind_to_client_json(template: &str, host: &str, port: u16) -> String {
    let host = effective_bind_host(host);
    let host_quoted = serde_json::to_string(host).unwrap_or_else(|_| "\"127.0.0.1\"".to_string());
    template
        .replace("\"127.0.0.1\"", &host_quoted)
        .replace("\"9123\"", &format!("\"{port}\""))
}

fn apply_bind_to_yaml(template: &str, host: &str, port: u16) -> String {
    let host = effective_bind_host(host);
    template
        .replace("bind: \"127.0.0.1\"", &format!("bind: \"{host}\""))
        .replace("port: 9123", &format!("port: {port}"))
}

pub fn render(ui: &mut Ui, state: &mut DesktopAppState) {
    let mut page = take_page_state::<McpPageState>(state, STATE_KEY);

    if !page.initialized {
        page.initialized = true;
        page.pending_meta = Some(state.backend.mcp_metadata());
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_meta) {
        match res {
            Ok(snap) => {
                if page.selected_tool_name.is_none() {
                    page.selected_tool_name = snap.tools.first().map(|t| t.name.clone());
                }
                page.snapshot = Some(snap);
                page.error_message = None;
            }
            Err(e) => {
                page.error_message = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_policy) {
        match res {
            Ok(()) => {
                state.toast_success("MCP 安全策略已保存");
                page.pending_meta = Some(state.backend.mcp_metadata());
            }
            Err(e) => {
                state.toast_error(format!("保存 MCP 策略失败: {e}"));
            }
        }
    }

    let palette = state.palette();
    let match_cnt = page.snapshot.as_ref().map_or(0, |snap| {
        let q = page.search_text.trim().to_ascii_lowercase();
        snap.tools
            .iter()
            .filter(|t| {
                (q.is_empty()
                    || t.name.to_ascii_lowercase().contains(&q)
                    || t.description.to_ascii_lowercase().contains(&q)
                    || t.source.to_ascii_lowercase().contains(&q))
                    && (page.category_filter.is_empty() || t.category == page.category_filter)
                    && (page.mode_filter.is_empty() || t.access_mode == page.mode_filter)
            })
            .count()
    });
    let show_tool_count = page.sub_tab == McpSubTab::Tools;
    let focus_search = ctrl_f_pressed(ui) && show_tool_count;

    // Top compact toolbar
    compact_toolbar(ui, &palette, |ui| {
        responsive_bar(
            ui,
            TOPBAR_WRAP_BREAKPOINT,
            |ui| {
                if desktop_tab_button(
                    ui,
                    &palette,
                    "MCP 工具列表",
                    page.sub_tab == McpSubTab::Tools,
                )
                .clicked()
                {
                    page.sub_tab = McpSubTab::Tools;
                }
                if desktop_tab_button(
                    ui,
                    &palette,
                    "独立服务配置",
                    page.sub_tab == McpSubTab::Config,
                )
                .clicked()
                {
                    page.sub_tab = McpSubTab::Config;
                }

                if page.sub_tab == McpSubTab::Tools {
                    ui.separator();
                    search_input_focusable(
                        ui,
                        &mut page.search_text,
                        190.0,
                        "过滤工具名 / 描述",
                        focus_search,
                    );

                    if let Some(ref snap) = page.snapshot {
                        let mut categories = BTreeSet::new();
                        for t in &snap.tools {
                            categories.insert(t.category.clone());
                        }
                        egui::ComboBox::from_id_salt("mcp_cat_filter")
                            .selected_text(if page.category_filter.is_empty() {
                                "全部分类".to_string()
                            } else {
                                page.category_filter.clone()
                            })
                            .width(98.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut page.category_filter,
                                    String::new(),
                                    "全部分类",
                                );
                                for cat in categories {
                                    ui.selectable_value(
                                        &mut page.category_filter,
                                        cat.clone(),
                                        cat,
                                    );
                                }
                            });
                    }

                    egui::ComboBox::from_id_salt("mcp_mode_filter")
                        .selected_text(match page.mode_filter.as_str() {
                            "read_only" => "只读工具",
                            "mutating" => "读写工具",
                            _ => "全部权限",
                        })
                        .width(88.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut page.mode_filter, String::new(), "全部权限");
                            ui.selectable_value(
                                &mut page.mode_filter,
                                "read_only".to_string(),
                                "只读工具",
                            );
                            ui.selectable_value(
                                &mut page.mode_filter,
                                "mutating".to_string(),
                                "读写工具",
                            );
                        });
                }
            },
            |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if secondary_button(ui, &palette, "刷新").clicked() && page.pending_meta.is_none()
                {
                    page.pending_meta = Some(state.backend.mcp_metadata());
                }
                if let Some(ref snap) = page.snapshot {
                    let mut read_only = snap.read_only;
                    if ui
                        .add_enabled(
                            page.pending_policy.is_none(),
                            egui::Checkbox::new(&mut read_only, "只读保护"),
                        )
                        .changed()
                    {
                        page.pending_policy = Some(state.backend.set_setting(
                            SETTING_MCP_READ_ONLY,
                            if read_only { "true" } else { "false" },
                        ));
                    }
                }
            },
        );
    });

    if let Some(err) = page.error_message.clone() {
        Frame::NONE
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                if error_banner(ui, &palette, &err) {
                    page.error_message = None;
                }
            });
    }

    let has_footer = page.snapshot.is_some();
    let footer_h = if has_footer {
        25.0 + ui.spacing().item_spacing.y
    } else {
        0.0
    };
    let body_w = ui.available_width().max(240.0);
    let body_h = (ui.available_height() - footer_h).max(160.0);

    ui.allocate_ui_with_layout(
        egui::vec2(body_w, body_h),
        Layout::top_down(Align::Min),
        |ui| {
            ui.set_min_width(body_w);
            ui.set_min_height(body_h);
            match page.sub_tab {
                McpSubTab::Tools => render_tools_view(ui, &palette, state, &mut page),
                McpSubTab::Config => render_config_view(ui, &palette, state, &mut page),
            }
        },
    );

    if let Some(ref snap) = page.snapshot {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            bottom_detail_bar(ui, &palette, |ui| {
                let bar_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(bar_w, 14.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_size(egui::vec2(bar_w, 14.0));
                        let total_cnt = snap.tools.len();
                        let count_text = if show_tool_count && match_cnt != total_cnt {
                            format!("共 {match_cnt} / {total_cnt} 个工具")
                        } else {
                            format!("共 {total_cnt} 个工具")
                        };
                        ui.label(
                            RichText::new(count_text)
                                .size(metrics::FONT_XS)
                                .color(palette.text_muted),
                        );
                        ui.label(
                            RichText::new("·")
                                .size(metrics::FONT_XS)
                                .color(palette.text_muted),
                        );
                        ui.label(
                            RichText::new(format!("协议 {}", snap.protocol_version))
                                .size(metrics::FONT_XS)
                                .color(palette.text_muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (policy_lbl, policy_color) = if snap.read_only {
                                ("策略: 只读保护", palette.success)
                            } else {
                                ("策略: 允许读写", palette.warning)
                            };
                            ui.label(
                                RichText::new(policy_lbl)
                                    .size(metrics::FONT_XS)
                                    .color(policy_color),
                            );
                        });
                    },
                );
            });
        });
    }

    save_page_state(state, STATE_KEY, page);
}

fn render_tools_view(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut McpPageState,
) {
    let Some(snap) = page.snapshot.clone() else {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new("正在加载 MCP 工具清单...")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            });
        });
        return;
    };

    let q = page.search_text.trim().to_ascii_lowercase();
    let filtered: Vec<McpToolInfo> = snap
        .tools
        .iter()
        .filter(|t| {
            let ok_q = q.is_empty()
                || t.name.to_ascii_lowercase().contains(&q)
                || t.description.to_ascii_lowercase().contains(&q)
                || localize_mcp_tool_desc(&t.name, &t.description)
                    .to_ascii_lowercase()
                    .contains(&q)
                || t.source.to_ascii_lowercase().contains(&q);
            let ok_c = page.category_filter.is_empty() || t.category == page.category_filter;
            let ok_m = page.mode_filter.is_empty() || t.access_mode == page.mode_filter;
            ok_q && ok_c && ok_m
        })
        .cloned()
        .collect();

    if page.selected_tool_name.is_none()
        || !filtered
            .iter()
            .any(|t| Some(t.name.as_str()) == page.selected_tool_name.as_deref())
    {
        page.selected_tool_name = filtered.first().map(|t| t.name.clone());
    }

    // Keyboard Up/Down selection when no input widget has focus.
    if !filtered.is_empty() && !ui.ctx().wants_keyboard_input() {
        let step = ui.input(|i| {
            if i.key_pressed(egui::Key::ArrowDown) {
                1_isize
            } else if i.key_pressed(egui::Key::ArrowUp) {
                -1_isize
            } else {
                0_isize
            }
        });
        if step != 0 {
            let cur_idx = page
                .selected_tool_name
                .as_deref()
                .and_then(|name| filtered.iter().position(|t| t.name == name))
                .unwrap_or(0);
            let next_idx =
                (cur_idx as isize + step).clamp(0, (filtered.len() - 1) as isize) as usize;
            page.selected_tool_name = Some(filtered[next_idx].name.clone());
        }
    }

    struct ToolsSplitCtx<'a> {
        state: &'a mut DesktopAppState,
        page: &'a mut McpPageState,
        filtered: &'a [McpToolInfo],
        read_only: bool,
    }

    let mut split_ctx = ToolsSplitCtx {
        state,
        page,
        filtered: &filtered,
        read_only: snap.read_only,
    };

    if use_side_by_side_layout(ui.available_width()) {
        split_two_panes_resizable(
            ui,
            palette,
            SplitPaneSpec::new(egui::Id::new("mcp_tools_hsplit"), 0.56, 260.0, 300.0),
            &mut split_ctx,
            |ui, ctx, _h| {
                render_tools_table_pane(ui, palette, ctx.page, ctx.filtered, ctx.read_only);
            },
            |ui, ctx, _h| {
                render_tool_inspector_pane(
                    ui,
                    palette,
                    ctx.state,
                    ctx.page,
                    ctx.filtered,
                    ctx.read_only,
                );
            },
        );
    } else {
        split_vertical_panes_resizable(
            ui,
            palette,
            SplitPaneSpec::new(egui::Id::new("mcp_tools_vsplit"), 0.45, 140.0, 180.0),
            &mut split_ctx,
            |ui, ctx, _w| {
                render_tools_table_pane(ui, palette, ctx.page, ctx.filtered, ctx.read_only);
            },
            |ui, ctx, _w| {
                render_tool_inspector_pane(
                    ui,
                    palette,
                    ctx.state,
                    ctx.page,
                    ctx.filtered,
                    ctx.read_only,
                );
            },
        );
    }
}

fn render_tools_table_pane(
    ui: &mut Ui,
    palette: &Palette,
    page: &mut McpPageState,
    filtered: &[McpToolInfo],
    read_only: bool,
) {
    if filtered.is_empty() {
        Frame::NONE
            .inner_margin(Margin::symmetric(12, 12))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("未匹配到符合条件的 MCP 工具，请调整筛选条件。")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            });
        return;
    }

    let avail_h = ui.available_height().max(120.0);
    let scroll_max = (avail_h - metrics::TABLE_HEADER_H - 1.0).max(80.0);
    let prev_hover = get_table_hovered_row(ui, "mcp_tools_table");
    let mut next_hover: Option<usize> = None;

    ui.scope(|ui| {
        ui.set_min_height(avail_h);
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.x = 0.0;

        TableBuilder::new(ui)
            .id_salt("mcp_tools_table")
            .striped(false)
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .max_scroll_height(scroll_max)
            .column(Column::initial(144.0).at_least(105.0))
            .column(Column::initial(96.0).at_least(76.0))
            .column(Column::exact(58.0))
            .column(Column::remainder().at_least(100.0))
            .header(metrics::TABLE_HEADER_H, |mut header| {
                for heading in ["工具名称", "分类", "权限", "说明"] {
                    header.col(|ui| {
                        paint_table_header_bg(ui, palette);
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(heading)
                                .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.text_primary),
                        );
                    });
                }
            })
            .body(|body| {
                body.rows(metrics::TABLE_ROW_H, filtered.len(), |mut row| {
                    let row_idx = row.index();
                    let tool = &filtered[row_idx];
                    let is_sel = page.selected_tool_name.as_deref() == Some(tool.name.as_str());
                    let is_hov = prev_hover == Some(row_idx);
                    let blocked_by_ro = read_only && tool.access_mode != "read_only";
                    row.set_selected(false);

                    let mut select_row = false;

                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, true, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("mcp_c0", &tool.name)),
                            Sense::click(),
                        );
                        ui.add_space(6.0);
                        if blocked_by_ro {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&tool.name)
                                        .font(egui::FontId::monospace(metrics::FONT_MD))
                                        .color(palette.text_muted),
                                )
                                .truncate(),
                            );
                        } else {
                            truncated_text(ui, palette, &tool.name, true, is_sel);
                        }
                        if bg.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("mcp_c1", &tool.name)),
                            Sense::click(),
                        );
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&tool.category)
                                    .font(egui::FontId::monospace(metrics::FONT_SM))
                                    .color(palette.text_muted),
                            )
                            .truncate(),
                        );
                        if bg.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("mcp_c2", &tool.name)),
                            Sense::click(),
                        );
                        ui.add_space(6.0);
                        let (lbl, dot_color, text_color) = if tool.access_mode == "read_only" {
                            ("只读", palette.success, palette.success)
                        } else if blocked_by_ro {
                            ("读写", palette.text_disabled, palette.text_muted)
                        } else {
                            ("读写", palette.warning, palette.warning)
                        };
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::vec2(8.0, 14.0), Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 2.5, dot_color);
                        ui.add_space(4.0);
                        let mut lbl_resp =
                            ui.label(RichText::new(lbl).size(metrics::FONT_SM).color(text_color));
                        if blocked_by_ro {
                            lbl_resp = lbl_resp.on_hover_text("已开启只读保护：该读写工具将被拦截");
                        }
                        if bg.hovered() || lbl_resp.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, true);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("mcp_c3", &tool.name)),
                            Sense::click(),
                        );
                        ui.add_space(6.0);
                        let desc = localize_mcp_tool_desc(&tool.name, &tool.description);
                        let desc_resp = if blocked_by_ro {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(desc)
                                        .size(metrics::FONT_MD)
                                        .color(palette.text_muted),
                                )
                                .truncate(),
                            )
                        } else {
                            truncated_text(ui, palette, desc, false, is_sel)
                        };
                        desc_resp.on_hover_text(desc);
                        if bg.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });

                    if select_row {
                        page.selected_tool_name = Some(tool.name.clone());
                    }
                });
            });
    });

    set_table_hovered_row(ui, "mcp_tools_table", next_hover);
}

fn render_tool_inspector_pane(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut McpPageState,
    filtered: &[McpToolInfo],
    read_only: bool,
) {
    Frame::NONE
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            let Some(tool) = filtered
                .iter()
                .find(|t| page.selected_tool_name.as_deref() == Some(t.name.as_str()))
                .or_else(|| filtered.first())
            else {
                ui.add_space(12.0);
                ui.label(
                    RichText::new("选择左侧工具查看参数 Schema 与 JSON-RPC 调用示例。")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
                return;
            };

            let blocked_by_ro = read_only && tool.access_mode != "read_only";
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(
                    RichText::new(&tool.name)
                        .font(egui::FontId::monospace(metrics::FONT_LG))
                        .color(palette.text_primary),
                );
                let (lbl, tone) = if tool.access_mode == "read_only" {
                    ("只读", BadgeTone::Success)
                } else {
                    ("读写", BadgeTone::Warning)
                };
                status_badge(ui, palette, lbl, tone);
                if blocked_by_ro {
                    status_badge(ui, palette, "只读已拦截", BadgeTone::Neutral);
                }
                let meta = if tool.long_running {
                    format!("{} · {} · 长任务", tool.category, tool.source)
                } else {
                    format!("{} · {}", tool.category, tool.source)
                };
                ui.label(
                    RichText::new(meta)
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            });

            let localized_desc = localize_mcp_tool_desc(&tool.name, &tool.description);
            if !localized_desc.trim().is_empty() {
                ui.add_space(3.0);
                ui.label(
                    RichText::new(localized_desc)
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            }

            ui.add_space(4.0);
            let req = extract_required_params(&tool.input_schema);
            let req_line = if req.is_empty() {
                "必填: 无".to_string()
            } else {
                format!("必填: {}", req.join(", "))
            };
            ui.add(
                egui::Label::new(
                    RichText::new(&req_line)
                        .font(egui::FontId::monospace(metrics::FONT_SM))
                        .color(palette.text_muted),
                )
                .truncate(),
            )
            .on_hover_text(&req_line);

            ui.add_space(6.0);

            let (mut code, id_salt) = match page.inspector_tab {
                InspectorCodeTab::Schema => (
                    serde_json::to_string_pretty(&tool.input_schema)
                        .unwrap_or_else(|_| tool.input_schema.to_string()),
                    "mcp_schema_block",
                ),
                InspectorCodeTab::CallExample => (build_mcp_call_example(tool), "mcp_call_block"),
            };

            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), metrics::TAB_H_SUB),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if underline_tab(
                        ui,
                        palette,
                        "参数 Schema",
                        page.inspector_tab == InspectorCodeTab::Schema,
                    )
                    .clicked()
                    {
                        page.inspector_tab = InspectorCodeTab::Schema;
                    }
                    if underline_tab(
                        ui,
                        palette,
                        "JSON-RPC 示例",
                        page.inspector_tab == InspectorCodeTab::CallExample,
                    )
                    .clicked()
                    {
                        page.inspector_tab = InspectorCodeTab::CallExample;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button(ui, palette, "复制").clicked() {
                            copy_with_toast(state, code.clone());
                        }
                    });
                },
            );
            hline(ui, palette);
            ui.add_space(4.0);

            let code_h = (ui.available_height() - 6.0).max(120.0);
            numbered_code_area(
                ui,
                palette,
                CodeAreaSpec {
                    id_salt,
                    title: "",
                    editable: false,
                    show_copy: false,
                    max_height: code_h,
                    lang: CodeLang::Json,
                    wrap: false,
                },
                &mut code,
                |_| {},
            );
        });
}

fn render_config_view(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut McpPageState,
) {
    let Some(snap) = page.snapshot.clone() else {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new("正在加载服务配置...")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            });
        });
        return;
    };

    struct ConfigSplitCtx<'a> {
        state: &'a mut DesktopAppState,
        page: &'a mut McpPageState,
        snap: &'a McpMetadataSnapshot,
    }

    let mut split_ctx = ConfigSplitCtx {
        state,
        page,
        snap: &snap,
    };

    if use_side_by_side_layout(ui.available_width()) {
        split_two_panes_resizable(
            ui,
            palette,
            SplitPaneSpec::new(egui::Id::new("mcp_config_hsplit"), 0.42, 260.0, 320.0),
            &mut split_ctx,
            |ui, ctx, _h| {
                render_config_left_pane(ui, palette, ctx.state, ctx.page, ctx.snap);
            },
            |ui, ctx, _h| {
                render_config_right_pane(ui, palette, ctx.state, ctx.page, ctx.snap);
            },
        );
    } else {
        split_vertical_panes_resizable(
            ui,
            palette,
            SplitPaneSpec::new(egui::Id::new("mcp_config_vsplit"), 0.45, 190.0, 180.0),
            &mut split_ctx,
            |ui, ctx, _w| {
                render_config_left_pane(ui, palette, ctx.state, ctx.page, ctx.snap);
            },
            |ui, ctx, _w| {
                render_config_right_pane(ui, palette, ctx.state, ctx.page, ctx.snap);
            },
        );
    }
}

fn render_config_left_pane(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut McpPageState,
    snap: &McpMetadataSnapshot,
) {
    Frame::NONE
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("mcp_config_left_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    flat_section_header(ui, palette, "运行形态与监听配置");
                    ui.add_space(6.0);

                    ui.horizontal_wrapped(|ui| {
                        status_badge(ui, palette, "独立 CLI", BadgeTone::Info);
                        ui.label(
                            RichText::new(&snap.desktop_port_disabled_note)
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    });

                    ui.add_space(10.0);

                    let input_w = (ui.available_width() - 92.0).clamp(120.0, 220.0);
                    egui::Grid::new("mcp_config_bind_grid")
                        .num_columns(2)
                        .striped(false)
                        .spacing([10.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("监听地址")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                            ui.add_sized(
                                [input_w, metrics::CONTROL_H],
                                egui::TextEdit::singleline(&mut page.bind_host)
                                    .vertical_align(Align::Center)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text(DEFAULT_BIND_HOST),
                            );
                            ui.end_row();

                            ui.label(
                                RichText::new("监听端口")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::DragValue::new(&mut page.bind_port)
                                        .range(1..=65535)
                                        .speed(1),
                                );
                                if (page.bind_host.trim() != DEFAULT_BIND_HOST
                                    || page.bind_port != DEFAULT_BIND_PORT)
                                    && secondary_button(ui, palette, "重置").clicked()
                                {
                                    page.bind_host = DEFAULT_BIND_HOST.to_string();
                                    page.bind_port = DEFAULT_BIND_PORT;
                                }
                            });
                            ui.end_row();

                            ui.label(
                                RichText::new("安全策略")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                            if snap.read_only {
                                status_badge(ui, palette, "只读保护", BadgeTone::Success);
                            } else {
                                status_badge(ui, palette, "读写模式", BadgeTone::Warning);
                            }
                            ui.end_row();
                        });

                    ui.add_space(12.0);
                    let db_path = state.backend.db_path().display().to_string();
                    let mut cli_cmd = build_mcp_cli_command(
                        &db_path,
                        &page.bind_host,
                        page.bind_port,
                        snap.read_only,
                    );

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("启动命令")
                                .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.text_primary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if secondary_button(ui, palette, "复制").clicked() {
                                copy_with_toast(state, cli_cmd.clone());
                            }
                        });
                    });
                    ui.add_space(4.0);

                    numbered_code_area(
                        ui,
                        palette,
                        CodeAreaSpec {
                            id_salt: "mcp_cli_cmd",
                            title: "",
                            editable: false,
                            show_copy: false,
                            max_height: 88.0,
                            lang: CodeLang::Plain,
                            wrap: true,
                        },
                        &mut cli_cmd,
                        |_| {},
                    );
                });
        });
}

fn render_config_right_pane(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut McpPageState,
    snap: &McpMetadataSnapshot,
) {
    Frame::NONE
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            let (mut code, lang, id_salt) = match page.config_tab {
                McpConfigCodeTab::ClientJson => (
                    apply_bind_to_client_json(
                        &snap.config_example_json,
                        &page.bind_host,
                        page.bind_port,
                    ),
                    CodeLang::Json,
                    "mcp_json_example",
                ),
                McpConfigCodeTab::StreamableHttp => (
                    build_streamable_http_json(&page.bind_host, page.bind_port),
                    CodeLang::Json,
                    "mcp_http_example",
                ),
                McpConfigCodeTab::Yaml => (
                    apply_bind_to_yaml(&snap.config_example_yaml, &page.bind_host, page.bind_port),
                    CodeLang::Yaml,
                    "mcp_yaml_example",
                ),
            };

            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), metrics::TAB_H_SUB),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if underline_tab(
                        ui,
                        palette,
                        "客户端 JSON",
                        page.config_tab == McpConfigCodeTab::ClientJson,
                    )
                    .clicked()
                    {
                        page.config_tab = McpConfigCodeTab::ClientJson;
                    }
                    if underline_tab(
                        ui,
                        palette,
                        "Streamable HTTP",
                        page.config_tab == McpConfigCodeTab::StreamableHttp,
                    )
                    .clicked()
                    {
                        page.config_tab = McpConfigCodeTab::StreamableHttp;
                    }
                    if underline_tab(
                        ui,
                        palette,
                        "YAML",
                        page.config_tab == McpConfigCodeTab::Yaml,
                    )
                    .clicked()
                    {
                        page.config_tab = McpConfigCodeTab::Yaml;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button(ui, palette, "复制").clicked() {
                            copy_with_toast(state, code.clone());
                        }
                    });
                },
            );
            hline(ui, palette);
            ui.add_space(4.0);

            let code_h = (ui.available_height() - 6.0).max(140.0);
            numbered_code_area(
                ui,
                palette,
                CodeAreaSpec {
                    id_salt,
                    title: "",
                    editable: false,
                    show_copy: false,
                    max_height: code_h,
                    lang,
                    wrap: false,
                },
                &mut code,
                |_| {},
            );
        });
}

fn localize_mcp_tool_desc<'a>(name: &str, raw: &'a str) -> &'a str {
    if !raw.is_ascii() {
        return raw;
    }
    match name {
        "diag.echo" => "原样回显输入参数（不与目标交互）",
        "diag.sleep" => "休眠指定毫秒并上报进度（可取消）",
        "sys.info" => "获取目标主机基础环境信息",
        "sys.cmd" => "在目标主机上执行系统命令",
        "net.netstat" => "查询目标主机网络连接列表",
        "file.list" => "列出目标目录下的文件与子目录",
        "file.read" => "读取远程文件内容（Base64）",
        "file.write" => "写入远程文件内容（Base64）",
        "file.mkdir" => "在目标主机创建目录",
        "file.delete" => "删除目标主机上的远程文件",
        "file.upload_b64" => "将 Base64 内容上传至远程路径",
        "module.invoke" => "传入 JSON 载荷调用运行时模块",
        "db.query" => "通过运行时数据库模块执行查询",
        "util.codec" => "使用已注册流量编解码器本地编解码数据",
        "java.info" => "获取 Java 运行时基础环境信息",
        "java.module" => "传入 JSON 参数调用 Java 运行时模块方法",
        "dotnet.info" => "获取 .NET 运行时基础环境信息",
        "dotnet.module" => "传入 JSON 参数调用 .NET 运行时模块方法",
        "nodejs.info" => "获取 Node.js 运行时基础环境信息",
        "nodejs.module" => "传入 JSON 参数调用 Node.js 运行时模块方法",
        "network.port_scan" => "通过 tcp_proxy 模块顺序扫描目标 TCP 端口",
        "network.tcp_probe" => "通过 tcp_proxy 模块探测单个主机端口连通性",
        "post.screen_capture" => "截取目标桌面画面并返回 PNG（Base64）",
        "post.port_scan" => "从目标主机发起 TCP 端口扫描",
        "post.socks5" => "管理目标主机上的无认证 SOCKS5 代理（启停/状态）",
        "post.bof_run" => "在目标 JVM 进程中执行 x64 BOF（COFF .o）模块",
        "post.reflective_dll" => "在目标 JVM 进程内存中映射 PE64 DLL 并可选调用导出函数",
        _ => raw,
    }
}

fn build_mcp_call_example(tool: &McpToolInfo) -> String {
    let mut args = serde_json::Map::new();
    if let Some(props) = tool
        .input_schema
        .get("properties")
        .and_then(|v| v.as_object())
    {
        for (k, v) in props {
            let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("string");
            let sample = match ty {
                "integer" | "number" => serde_json::json!(0),
                "boolean" => serde_json::json!(false),
                "object" => serde_json::json!({}),
                "array" => serde_json::json!([]),
                _ => serde_json::json!(format!("<{k}>")),
            };
            args.insert(k.clone(), sample);
        }
    }
    serde_json::to_string_pretty(&serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": tool.name,
            "arguments": args
        }
    }))
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_jsonrpc_call_example_from_schema() {
        let tool = McpToolInfo {
            name: "shell.cmd".to_string(),
            source: "core".to_string(),
            category: "shells".to_string(),
            access_mode: "mutating".to_string(),
            long_running: false,
            description: "Execute command".to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "shell_id": { "type": "string" },
                    "command": { "type": "string" },
                    "timeout": { "type": "integer" }
                }
            }),
        };
        let s = build_mcp_call_example(&tool);
        let parsed: serde_json::Value = serde_json::from_str(&s).expect("valid json");
        assert_eq!(parsed["method"], "tools/call");
        assert_eq!(parsed["params"]["name"], "shell.cmd");
        assert_eq!(parsed["params"]["arguments"]["shell_id"], "<shell_id>");
        assert_eq!(parsed["params"]["arguments"]["timeout"], 0);
    }

    #[test]
    fn extracts_required_params_and_formats_dynamic_bind_config() {
        let schema = serde_json::json!({
            "type": "object",
            "required": ["shell_id", "command"],
            "properties": {
                "shell_id": { "type": "string" },
                "command": { "type": "string" }
            }
        });
        assert_eq!(
            extract_required_params(&schema),
            vec!["shell_id".to_string(), "command".to_string()]
        );

        let cmd = build_mcp_cli_command("/tmp/data.db", "0.0.0.0", 9555, true);
        assert!(cmd.contains("--bind 0.0.0.0 --port 9555 --read-only"));

        let http = build_streamable_http_json("0.0.0.0", 9555);
        assert!(http.contains("http://0.0.0.0:9555/mcp"));
    }

    #[test]
    fn headless_mcp_renders_narrow_and_wide_across_tools_and_config_dark_and_light() {
        use crate::backend::BackendHandle;
        use crate::ui::theme::ThemeMode;

        assert!(!use_side_by_side_layout(760.0));
        assert!(use_side_by_side_layout(1024.0));

        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut state = DesktopAppState::new(backend);
        let snap = state
            .backend
            .mcp_metadata()
            .wait_blocking()
            .expect("mcp metadata");

        {
            let page = state.pages_store.get_or_default::<McpPageState>(STATE_KEY);
            page.initialized = true;
            page.selected_tool_name = snap.tools.first().map(|t| t.name.clone());
            page.snapshot = Some(snap);
        }

        let ctx = egui::Context::default();
        let viewports = [egui::vec2(760.0, 640.0), egui::vec2(1024.0, 720.0)];

        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            state.theme = theme;
            crate::ui::theme::apply_theme(&ctx, theme);
            for size in viewports {
                let raw_input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };

                // Tools tab (Schema + CallExample)
                for insp_tab in [InspectorCodeTab::Schema, InspectorCodeTab::CallExample] {
                    {
                        let page = state.pages_store.get_or_default::<McpPageState>(STATE_KEY);
                        page.sub_tab = McpSubTab::Tools;
                        page.inspector_tab = insp_tab;
                    }
                    for _ in 0..2 {
                        let _ = ctx.run(raw_input.clone(), |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                render(ui, &mut state);
                            });
                        });
                    }
                }

                // Config tab (ClientJson + StreamableHttp + Yaml)
                for cfg_tab in [
                    McpConfigCodeTab::ClientJson,
                    McpConfigCodeTab::StreamableHttp,
                    McpConfigCodeTab::Yaml,
                ] {
                    {
                        let page = state.pages_store.get_or_default::<McpPageState>(STATE_KEY);
                        page.sub_tab = McpSubTab::Config;
                        page.config_tab = cfg_tab;
                    }
                    for _ in 0..2 {
                        let _ = ctx.run(raw_input.clone(), |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                render(ui, &mut state);
                            });
                        });
                    }
                }
            }
        }
    }
}
