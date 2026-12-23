//! MCP tool catalog, read-only policy switch, schema inspector, and standalone CLI configuration.

use std::collections::BTreeSet;

use egui::{Align, Layout, RichText, Ui};
use egui_extras::{Column, TableBuilder};

use crate::backend::{McpMetadataSnapshot, McpToolInfo, PendingResult};
use crate::ui::components::{
    elevated_frame, error_banner, paint_table_header_bg, secondary_button, status_badge, BadgeTone,
};
use crate::ui::pages::{
    bordered_table_frame, bottom_detail_bar, compact_toolbar, copy_with_toast, ctrl_f_pressed,
    desktop_tab_button, get_table_hovered_row, hline, numbered_code_area, paint_table_cell_bg,
    responsive_bar, save_page_state, search_input_focusable, set_table_hovered_row,
    take_page_state, truncated_text, CodeAreaSpec, CodeLang,
};
use crate::ui::state::DesktopAppState;
use crate::ui::theme::Palette;

const STATE_KEY: &str = "page:mcp";
const SETTING_MCP_READ_ONLY: &str = "mcp.read_only";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum McpSubTab {
    #[default]
    Tools,
    Config,
}

#[derive(Default)]
struct McpPageState {
    initialized: bool,
    sub_tab: McpSubTab,
    snapshot: Option<McpMetadataSnapshot>,
    error_message: Option<String>,

    search_text: String,
    category_filter: String,
    mode_filter: String,
    selected_tool_name: Option<String>,

    pending_meta: Option<PendingResult<McpMetadataSnapshot>>,
    pending_policy: Option<PendingResult<()>>,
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
            880.0,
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
                        210.0,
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
                            .width(102.0)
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
                        .width(92.0)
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
                if secondary_button(ui, &palette, "刷新").clicked() && page.pending_meta.is_none()
                {
                    page.pending_meta = Some(state.backend.mcp_metadata());
                }
                if let Some(ref snap) = page.snapshot {
                    ui.label(
                        RichText::new(format!("协议 {}", snap.protocol_version))
                            .size(12.0)
                            .color(palette.text_muted),
                    );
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
                    if show_tool_count {
                        ui.label(
                            RichText::new(format!("共 {match_cnt} 个工具"))
                                .size(12.0)
                                .color(palette.text_muted),
                        );
                    }
                }
            },
        );
    });

    ui.add_space(6.0);

    if let Some(err) = page.error_message.clone() {
        if error_banner(ui, &palette, &err) {
            page.error_message = None;
        }
        ui.add_space(4.0);
    }

    match page.sub_tab {
        McpSubTab::Tools => render_tools_view(ui, &palette, &mut page),
        McpSubTab::Config => render_config_view(ui, &palette, state, &page),
    }

    save_page_state(state, STATE_KEY, page);
}

fn render_tools_view(ui: &mut Ui, palette: &Palette, page: &mut McpPageState) {
    let Some(snap) = page.snapshot.clone() else {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("正在加载 MCP 工具清单...");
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

    let avail_h = ui.available_height().max(320.0);
    let detail_reserve = if filtered.is_empty() { 8.0 } else { 268.0 };
    let raw_body_h = (avail_h - detail_reserve - 32.0).max(112.0);
    let visible_rows = (raw_body_h / 28.0).floor().max(4.0);
    let scroll_max = visible_rows * 28.0;
    let table_h = scroll_max + 32.0;
    let prev_hover = get_table_hovered_row(ui, "mcp_tools_table");
    let mut next_hover: Option<usize> = None;

    bordered_table_frame(palette).show(ui, |ui| {
        ui.set_min_height(table_h);
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.x = 0.0;

        TableBuilder::new(ui)
            .id_salt("mcp_tools_table")
            .striped(false)
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .max_scroll_height(scroll_max)
            .column(Column::initial(180.0).at_least(125.0))
            .column(Column::initial(100.0).at_least(76.0))
            .column(Column::initial(92.0).at_least(70.0))
            .column(Column::initial(78.0).at_least(66.0))
            .column(Column::initial(64.0).at_least(52.0))
            .column(Column::remainder().at_least(200.0))
            .header(30.0, |mut header| {
                for h in ["工具名称", "来源", "分类", "权限", "长任务", "说明"] {
                    header.col(|ui| {
                        paint_table_header_bg(ui, palette);
                        ui.add_space(4.0);
                        ui.strong(h);
                    });
                }
            })
            .body(|body| {
                body.rows(28.0, filtered.len(), |mut row| {
                    let row_idx = row.index();
                    let tool = &filtered[row_idx];
                    let is_sel = page.selected_tool_name.as_deref() == Some(tool.name.as_str());
                    let is_hov = prev_hover == Some(row_idx);
                    row.set_selected(false);

                    let mut select_row = false;

                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, true, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("mcp_c0", &tool.name)),
                            egui::Sense::click(),
                        );
                        ui.add_space(4.0);
                        truncated_text(ui, palette, &tool.name, true, is_sel);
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
                            egui::Sense::click(),
                        );
                        truncated_text(ui, palette, &tool.source, true, is_sel);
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
                            egui::Sense::click(),
                        );
                        ui.label(
                            RichText::new(&tool.category)
                                .size(12.0)
                                .monospace()
                                .color(palette.text_muted),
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
                            ui.id().with(("mcp_c3", &tool.name)),
                            egui::Sense::click(),
                        );
                        let (lbl, tone) = if tool.access_mode == "read_only" {
                            ("只读", BadgeTone::Success)
                        } else {
                            ("读写", BadgeTone::Warning)
                        };
                        status_badge(ui, palette, lbl, tone);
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
                            ui.id().with(("mcp_c4", &tool.name)),
                            egui::Sense::click(),
                        );
                        let lr = if tool.long_running { "是" } else { "否" };
                        truncated_text(ui, palette, lr, false, is_sel);
                        if bg.hovered() {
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
                            ui.id().with(("mcp_c5", &tool.name)),
                            egui::Sense::click(),
                        );
                        truncated_text(ui, palette, &tool.description, false, is_sel)
                            .on_hover_text(&tool.description);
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

    if filtered.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("未匹配到符合条件的 MCP 工具，请调整筛选条件。")
                .size(12.0)
                .color(palette.text_muted),
        );
    }

    ui.add_space(6.0);

    if let Some(tool) = filtered
        .iter()
        .find(|t| page.selected_tool_name.as_deref() == Some(t.name.as_str()))
        .or_else(|| filtered.first())
    {
        bottom_detail_bar(ui, palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(&tool.name)
                        .size(13.5)
                        .strong()
                        .monospace()
                        .color(palette.text_primary),
                );
                let (lbl, tone) = if tool.access_mode == "read_only" {
                    ("只读", BadgeTone::Success)
                } else {
                    ("读写", BadgeTone::Warning)
                };
                status_badge(ui, palette, lbl, tone);
                ui.label(
                    RichText::new(&tool.description)
                        .size(12.0)
                        .color(palette.text_muted),
                );
            });
            ui.add_space(6.0);

            let mut schema_pretty = serde_json::to_string_pretty(&tool.input_schema)
                .unwrap_or_else(|_| tool.input_schema.to_string());
            let mut call_sample = build_mcp_call_example(tool);
            let block_h = (ui.available_height() - 40.0).clamp(135.0, 220.0);

            if ui.available_width() >= 760.0 {
                ui.columns(2, |cols| {
                    numbered_code_area(
                        &mut cols[0],
                        palette,
                        CodeAreaSpec {
                            id_salt: "mcp_schema_block",
                            title: "参数 Schema",
                            editable: false,
                            show_copy: true,
                            max_height: block_h,
                            lang: CodeLang::Json,
                            wrap: false,
                        },
                        &mut schema_pretty,
                        |_| {},
                    );
                    numbered_code_area(
                        &mut cols[1],
                        palette,
                        CodeAreaSpec {
                            id_salt: "mcp_call_block",
                            title: "tools/call 请求格式",
                            editable: false,
                            show_copy: true,
                            max_height: block_h,
                            lang: CodeLang::Json,
                            wrap: false,
                        },
                        &mut call_sample,
                        |_| {},
                    );
                });
            } else {
                numbered_code_area(
                    ui,
                    palette,
                    CodeAreaSpec {
                        id_salt: "mcp_schema_block",
                        title: "参数 Schema",
                        editable: false,
                        show_copy: true,
                        max_height: 140.0,
                        lang: CodeLang::Json,
                        wrap: false,
                    },
                    &mut schema_pretty,
                    |_| {},
                );
                ui.add_space(6.0);
                numbered_code_area(
                    ui,
                    palette,
                    CodeAreaSpec {
                        id_salt: "mcp_call_block",
                        title: "tools/call 请求格式",
                        editable: false,
                        show_copy: true,
                        max_height: 140.0,
                        lang: CodeLang::Json,
                        wrap: false,
                    },
                    &mut call_sample,
                    |_| {},
                );
            }
            ui.add_space(2.0);
        });
    }
}

fn render_config_view(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &McpPageState,
) {
    let Some(ref snap) = page.snapshot else {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("正在加载服务配置...");
            });
        });
        return;
    };

    let db_path = state.backend.db_path().display().to_string();
    let ro_flag = if snap.read_only { " --read-only" } else { "" };
    let mut cli_cmd =
        format!("ws-cli mcp --db \"{db_path}\" --bind 127.0.0.1 --port 9123{ro_flag}");
    let mut streamable_json = serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "ws-next-http": {
                "type": "streamable-http",
                "url": "http://127.0.0.1:9123/mcp",
                "headers": {
                    "Authorization": "Bearer <your-mcp-token>"
                }
            }
        }
    }))
    .unwrap_or_default();
    let mut cfg_json = snap.config_example_json.clone();
    let mut cfg_yaml = snap.config_example_yaml.clone();

    egui::ScrollArea::vertical()
        .id_salt("mcp_config_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            elevated_frame(palette).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    status_badge(ui, palette, "运行说明", BadgeTone::Info);
                    ui.label(
                        RichText::new(&snap.desktop_port_disabled_note)
                            .size(12.5)
                            .color(palette.text_primary),
                    );
                });
            });
            ui.add_space(8.0);

            numbered_code_area(
                ui,
                palette,
                CodeAreaSpec {
                    id_salt: "mcp_cli_cmd",
                    title: "独立启动 ws-cli mcp 命令",
                    editable: false,
                    show_copy: true,
                    max_height: 64.0,
                    lang: CodeLang::Plain,
                    wrap: true,
                },
                &mut cli_cmd,
                |_| {},
            );
            ui.add_space(6.0);
            if secondary_button(ui, palette, "复制启动命令").clicked() {
                copy_with_toast(state, cli_cmd);
            }

            ui.add_space(8.0);
            hline(ui, palette);
            ui.add_space(8.0);

            numbered_code_area(
                ui,
                palette,
                CodeAreaSpec {
                    id_salt: "mcp_json_example",
                    title: "客户端 JSON 配置",
                    editable: false,
                    show_copy: true,
                    max_height: 165.0,
                    lang: CodeLang::Json,
                    wrap: false,
                },
                &mut cfg_json,
                |_| {},
            );
            ui.add_space(8.0);
            numbered_code_area(
                ui,
                palette,
                CodeAreaSpec {
                    id_salt: "mcp_http_example",
                    title: "Streamable HTTP 接入配置（/mcp）",
                    editable: false,
                    show_copy: true,
                    max_height: 160.0,
                    lang: CodeLang::Json,
                    wrap: false,
                },
                &mut streamable_json,
                |_| {},
            );
            ui.add_space(8.0);
            numbered_code_area(
                ui,
                palette,
                CodeAreaSpec {
                    id_salt: "mcp_yaml_example",
                    title: "YAML 服务配置",
                    editable: false,
                    show_copy: true,
                    max_height: 150.0,
                    lang: CodeLang::Yaml,
                    wrap: false,
                },
                &mut cfg_yaml,
                |_| {},
            );
        });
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
}
