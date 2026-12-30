//! MCP tool catalog, read-only policy switch, schema inspector, and standalone CLI
//! configuration (cpui port of the egui page, layout preserved).

use std::collections::BTreeSet;

use cpui::{TableColumn, Ui};

use crate::backend::{
    BackendHandle, McpClientConfigResult, McpMetadataSnapshot, McpToolInfo, PendingResult,
};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::state::{DesktopAppState, UiEvent};
use crate::ui::next::theme::{metrics, Palette};

const STATE_KEY: &str = "mcp_page_state";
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
    ClaudeCode,
    Codex,
    ClientJson,
    StreamableHttp,
    Yaml,
}

#[derive(Default)]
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
    bind_synced: bool,
    show_token: bool,

    pending_meta: Option<PendingResult<McpMetadataSnapshot>>,
    pending_policy: Option<PendingResult<McpMetadataSnapshot>>,
    pending_control: Option<PendingResult<McpMetadataSnapshot>>,
    pending_token: Option<PendingResult<McpMetadataSnapshot>>,
    pending_generate: Option<PendingResult<McpMetadataSnapshot>>,
    pending_tool_toggle: Option<PendingResult<McpMetadataSnapshot>>,
    pending_tool_toggle_request: Option<(String, bool)>,
    pending_claude_config: Option<PendingResult<McpClientConfigResult>>,
    pending_codex_config: Option<PendingResult<McpClientConfigResult>>,
}

impl McpPageState {
    fn apply_snapshot(&mut self, snap: McpMetadataSnapshot, sync_bind: bool) {
        if sync_bind || !self.bind_synced {
            self.bind_host = snap.bind_host.clone();
            self.bind_port = snap.bind_port;
            self.bind_synced = true;
        }
        if self
            .selected_tool_name
            .as_deref()
            .is_none_or(|name| !snap.tools.iter().any(|t| t.name == name))
        {
            self.selected_tool_name = snap.tools.first().map(|t| t.name.clone());
        }
        self.snapshot = Some(snap);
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

fn build_mcp_cli_command(
    db_path: &str,
    host: &str,
    port: u16,
    token: &str,
    read_only: bool,
) -> String {
    let host = effective_bind_host(host);
    let ro_flag = if read_only { " --read-only" } else { "" };
    format!(
        "Taotie2-cli mcp --db \"{db_path}\" --bind {host} --port {port} --token \"{token}\"{ro_flag}"
    )
}

fn build_client_http_json(host: &str, port: u16, token: &str) -> String {
    let host = effective_bind_host(host);
    let token = if token.trim().is_empty() {
        "<your-mcp-token>"
    } else {
        token.trim()
    };
    serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "genshin-impact": {
                "type": "streamable-http",
                "url": format!("http://{host}:{port}/mcp"),
                "headers": {
                    "Authorization": format!("Bearer {token}")
                }
            }
        }
    }))
    .unwrap_or_default()
}

fn build_stdio_config_json(
    db_path: &str,
    host: &str,
    port: u16,
    token: &str,
    read_only: bool,
) -> String {
    let host = effective_bind_host(host);
    let token = if token.trim().is_empty() {
        "<your-mcp-token>"
    } else {
        token.trim()
    };
    let mut args = vec![
        "mcp".to_string(),
        "--db".to_string(),
        db_path.to_string(),
        "--bind".to_string(),
        host.to_string(),
        "--port".to_string(),
        port.to_string(),
        "--token".to_string(),
        token.to_string(),
    ];
    if read_only {
        args.push("--read-only".to_string());
    }
    serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "genshin-impact-stdio": {
                "command": "Taotie2-cli",
                "args": args
            }
        }
    }))
    .unwrap_or_default()
}

fn build_claude_entry_json(host: &str, port: u16, token: &str) -> String {
    let host = effective_bind_host(host);
    let token = if token.trim().is_empty() {
        "<your-mcp-token>"
    } else {
        token.trim()
    };
    serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "genshin-impact": {
                "type": "http",
                "url": format!("http://{host}:{port}/mcp"),
                "headers": {
                    "Authorization": format!("Bearer {token}")
                }
            }
        }
    }))
    .unwrap_or_default()
}

fn build_codex_entry_toml(host: &str, port: u16, token: &str) -> String {
    let host = effective_bind_host(host);
    let token = if token.trim().is_empty() {
        "<your-mcp-token>"
    } else {
        token.trim()
    };
    format!(
        "[mcp_servers.genshin-impact]\nurl = \"http://{host}:{port}/mcp\"\n\n[mcp_servers.genshin-impact.http_headers]\nAuthorization = \"Bearer {token}\"\n"
    )
}

fn apply_bind_to_yaml(template: &str, host: &str, port: u16) -> String {
    let host = effective_bind_host(host);
    template
        .replace("bind: \"127.0.0.1\"", &format!("bind: \"{host}\""))
        .replace("port: 9123", &format!("port: {port}"))
}

pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let mut page = take_page_state(state);

    if !page.initialized {
        page.initialized = true;
        page.pending_meta = Some(backend.mcp_metadata());
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_meta) {
        match res {
            Ok(snap) => {
                page.apply_snapshot(snap, false);
                page.error_message = None;
            }
            Err(e) => {
                page.error_message = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_policy) {
        match res {
            Ok(snap) => {
                let was_running = snap.running;
                page.apply_snapshot(snap, false);
                page.error_message = None;
                state.toast_success(if was_running {
                    "MCP 安全策略已保存并重启服务"
                } else {
                    "MCP 安全策略已保存"
                });
            }
            Err(e) => {
                page.error_message = Some(format!("保存 MCP 策略失败: {e}"));
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_control) {
        match res {
            Ok(snap) => {
                let running = snap.running;
                let endpoint = snap.endpoint_url.clone();
                page.apply_snapshot(snap, true);
                page.error_message = None;
                if running {
                    state.toast_success(format!("MCP 服务已启动: {endpoint}"));
                } else {
                    state.toast_success("MCP 服务已停止");
                }
            }
            Err(e) => {
                page.error_message = Some(format!("MCP 服务操作失败: {e}"));
                page.pending_meta = Some(backend.mcp_metadata());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_token) {
        match res {
            Ok(snap) => {
                let running = snap.running;
                page.apply_snapshot(snap, false);
                page.error_message = None;
                state.toast_success(if running {
                    "访问令牌已重新生成并重启服务"
                } else {
                    "访问令牌已重新生成"
                });
            }
            Err(e) => {
                page.error_message = Some(format!("重新生成令牌失败: {e}"));
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_generate) {
        match res {
            Ok(snap) => {
                let path = snap.config_path.clone();
                let json = snap.config_example_json.clone();
                page.apply_snapshot(snap, true);
                page.error_message = None;
                state.emit_event(UiEvent::CopyText(json));
                state.toast_success(format!("MCP 客户端配置已生成: {path}"));
            }
            Err(e) => {
                page.error_message = Some(format!("生成 MCP 配置失败: {e}"));
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_tool_toggle) {
        match res {
            Ok(snap) => {
                page.apply_snapshot(snap, false);
                page.error_message = None;
            }
            Err(e) => {
                page.error_message = Some(format!("更新工具加载状态失败: {e}"));
                page.pending_meta = Some(backend.mcp_metadata());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_claude_config) {
        match res {
            Ok(done) => {
                page.error_message = None;
                state.toast_success(format!(
                    "已写入 Claude Code 配置: {}（直接运行 claude 即可连接）",
                    done.path
                ));
                page.pending_meta = Some(backend.mcp_metadata());
            }
            Err(e) => {
                page.error_message = Some(format!("写入 Claude Code 配置失败: {e}"));
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_codex_config) {
        match res {
            Ok(done) => {
                page.error_message = None;
                state.toast_success(format!(
                    "已写入 Codex 配置: {}（直接运行 codex 即可连接）",
                    done.path
                ));
                page.pending_meta = Some(backend.mcp_metadata());
            }
            Err(e) => {
                page.error_message = Some(format!("写入 Codex 配置失败: {e}"));
            }
        }
    }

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

    // Toolbar: sub tabs + search/filters on the left, refresh/policy on the right.
    let mut do_refresh = false;
    let mut do_policy: Option<bool> = None;

    components::toolbar_strip(ui, &palette, |ui| {
        ui.row().fill().items_center().px(14).children(|ui| {
            let tools_btn = ui.button("MCP 工具列表");
            let tools_btn = if page.sub_tab == McpSubTab::Tools {
                tools_btn.primary()
            } else {
                tools_btn.ghost()
            };
            if tools_btn.small().clicked() {
                page.sub_tab = McpSubTab::Tools;
            }
            let cfg_btn = ui.button("独立服务配置");
            let cfg_btn = if page.sub_tab == McpSubTab::Config {
                cfg_btn.primary()
            } else {
                cfg_btn.ghost()
            };
            if cfg_btn.small().clicked() {
                page.sub_tab = McpSubTab::Config;
            }

            if page.sub_tab == McpSubTab::Tools {
                components::vline(ui);
                ui.text_input(&mut page.search_text)
                    .w(190.0)
                    .placeholder("过滤工具名 / 描述");

                if page.snapshot.is_some() {
                    let mut cats: BTreeSet<String> = BTreeSet::new();
                    if let Some(snap) = &page.snapshot {
                        for t in &snap.tools {
                            cats.insert(t.category.clone());
                        }
                    }
                    let mut options: Vec<(String, String)> = vec![("".into(), "全部分类".into())];
                    for cat in cats {
                        options.push((cat.clone(), cat));
                    }
                    ui.combobox(&mut page.category_filter, &options).w(98.0);
                }

                let modes: Vec<(String, String)> = vec![
                    ("".into(), "全部权限".into()),
                    ("read_only".into(), "只读工具".into()),
                    ("mutating".into(), "读写工具".into()),
                ];
                ui.combobox(&mut page.mode_filter, &modes).w(88.0);
            }

            ui.spacer();

            if ui.button("刷新").outline().small().clicked() && page.pending_meta.is_none() {
                do_refresh = true;
            }
            if let Some(snap) = &page.snapshot {
                if snap.running {
                    components::status_badge(ui, "运行中", BadgeTone::Success);
                } else {
                    components::status_badge(ui, "未启动", BadgeTone::Neutral);
                }
                let mut read_only = snap.read_only;
                if ui
                    .checkbox(&mut read_only, "只读保护")
                    .disabled(page.pending_policy.is_some() || page.pending_control.is_some())
                    .changed()
                {
                    do_policy = Some(read_only);
                }
            }
        });
    });

    if do_refresh {
        page.pending_meta = Some(backend.mcp_metadata());
    }
    if let Some(read_only) = do_policy {
        page.pending_policy = Some(backend.mcp_set_read_only(read_only));
    }

    if let Some(err) = page.error_message.clone() {
        ui.row().w_fill().items_center().px(12).gap(8).children(|ui| {
            ui.text(err.as_str()).text_sm().text_color(palette.danger);
            ui.spacer();
            if ui.button("关闭").outline().small().clicked() {
                page.error_message = None;
            }
        });
    }

    // Body.
    ui.column().fill().children(|ui| match page.sub_tab {
        McpSubTab::Tools => render_tools_view(ui, &palette, state, &mut page),
        McpSubTab::Config => render_config_view(ui, &palette, state, &mut page),
    });

    // Footer status bar.
    if let Some(snap) = &page.snapshot {
        ui.column()
            .w_fill()
            .h(25.0)
            .bg(palette.bg_surface)
            .bordered()
            .children(|ui| {
                ui.row().fill().items_center().px(14).children(|ui| {
                    let total_cnt = snap.tools.len();
                    let count_text = if show_tool_count && match_cnt != total_cnt {
                        format!("共 {match_cnt} / {total_cnt} 个工具")
                    } else {
                        format!("共 {total_cnt} 个工具")
                    };
                    ui.text(count_text).text_sm().muted();
                    ui.text("·").text_sm().muted();
                    ui.text(format!("协议 {}", snap.protocol_version))
                        .text_sm()
                        .muted();
                    ui.spacer();
                    let (svc_lbl, svc_color) = if snap.running {
                        ("MCP: 运行中", palette.success)
                    } else {
                        ("MCP: 未启动", palette.text_muted)
                    };
                    ui.text("·").text_sm().muted();
                    ui.text(svc_lbl).text_sm().text_color(svc_color);
                    let (policy_lbl, policy_color) = if snap.read_only {
                        ("策略: 只读保护", palette.success)
                    } else {
                        ("策略: 允许读写", palette.warning)
                    };
                    ui.text(policy_lbl).text_sm().text_color(policy_color);
                });
            });
    }

    save_page_state(state, page);
}

fn render_tools_view(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut McpPageState,
) {
    let Some(snap) = page.snapshot.clone() else {
        ui.row()
            .fill()
            .items_center()
            .justify_center()
            .py(40)
            .children(|ui| {
                ui.spinner();
                ui.text("正在加载 MCP 工具清单...").text_sm().muted();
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

    let side_by_side = use_side_by_side_layout(ui.available_width());

    if side_by_side {
        let total = ui.available_width();
        let left_w = (total * 0.56).max(300.0);
        ui.row().fill().children(|ui| {
            ui.column().w(left_w).h_fill().children(|ui| {
                render_tools_table_pane(ui, palette, &filtered, &snap, page);
            });
            components::vline(ui);
            ui.column().fill().h_fill().children(|ui| {
                render_tool_inspector_pane(ui, palette, state, page, &filtered, &snap);
            });
        });
    } else {
        // cpui exposes no available-height query; use a fixed top pane height.
        let top_h = 240.0_f32;
        ui.column().fill().children(|ui| {
            ui.column().w_fill().h(top_h).children(|ui| {
                render_tools_table_pane(ui, palette, &filtered, &snap, page);
            });
            components::hline(ui, palette);
            ui.column().w_fill().fill().children(|ui| {
                render_tool_inspector_pane(ui, palette, state, page, &filtered, &snap);
            });
        });
    }

    if let Some((tool, enabled)) = page.pending_tool_toggle_request.take() {
        page.pending_tool_toggle = Some(state.backend.mcp_set_tool_enabled(tool, enabled));
    }
}

fn render_tools_table_pane(
    ui: &mut Ui<'_>,
    palette: &Palette,
    filtered: &[McpToolInfo],
    snap: &McpMetadataSnapshot,
    page: &mut McpPageState,
) {
    if filtered.is_empty() {
        ui.column().fill().p(12).children(|ui| {
            ui.text("未匹配到符合条件的 MCP 工具，请调整筛选条件。")
                .text_sm()
                .muted();
        });
        return;
    }

    let disabled_tools = snap.disabled_tools.clone();
    let read_only = snap.read_only;
    let toggle_busy = page.pending_tool_toggle.is_some();
    // Colors copied up front: the table row closure must not touch `ui` or the
    // theme while the table holds the mutable ui borrow.
    let color_success = palette.success;
    let color_warning = palette.warning;
    let color_muted = palette.text_muted;

    let columns = [
        TableColumn::new("加载").w(46.0),
        TableColumn::new("工具名称").w(144.0).resizable(),
        TableColumn::new("分类").w(96.0),
        TableColumn::new("权限").w(62.0),
        TableColumn::new("说明").w_fill(),
    ];

    let mut selected_row = filtered
        .iter()
        .position(|t| page.selected_tool_name.as_deref() == Some(t.name.as_str()));
    let mut toggle_request: Option<(String, bool)> = None;

    ui.table(&columns, filtered.len())
        .row_height(metrics::TABLE_ROW_H)
        .h_fill()
        .selected(&mut selected_row)
        .show(|row, idx| {
            let tool = &filtered[idx];
            let blocked_by_ro = read_only && tool.access_mode != "read_only";
            let tool_disabled = disabled_tools.iter().any(|n| n == &tool.name);

            row.cell(|ui| {
                let mut enabled = !tool_disabled;
                if ui
                    .checkbox(&mut enabled, "")
                    .disabled(toggle_busy)
                    .changed()
                {
                    toggle_request = Some((tool.name.clone(), enabled));
                }
            });

            row.text(tool.name.as_str())
                .mono()
                .text_sm()
                .when(blocked_by_ro || tool_disabled, |t| t.muted());

            row.text(tool.category.as_str()).mono().text_sm().muted();

            let (lbl, color) = if tool.access_mode == "read_only" {
                ("只读", color_success)
            } else if blocked_by_ro {
                ("读写", color_muted)
            } else {
                ("读写", color_warning)
            };
            row.text(lbl).text_sm().text_color(color);

            let desc = localize_mcp_tool_desc(&tool.name, &tool.description);
            row.text(desc)
                .text_sm()
                .when(blocked_by_ro || tool_disabled, |t| t.muted());
        });

    if let Some(i) = selected_row {
        page.selected_tool_name = Some(filtered[i].name.clone());
    }
    if let Some((tool, enabled)) = toggle_request.take() {
        page.pending_tool_toggle_request = Some((tool, enabled));
    }
}

fn render_tool_inspector_pane(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut McpPageState,
    filtered: &[McpToolInfo],
    snap: &McpMetadataSnapshot,
) {
    let read_only = snap.read_only;

    ui.column().fill().px(12).py(8).children(|ui| {
        let Some(tool) = filtered
            .iter()
            .find(|t| page.selected_tool_name.as_deref() == Some(t.name.as_str()))
            .or_else(|| filtered.first())
        else {
            ui.text("选择左侧工具查看参数 Schema 与 JSON-RPC 调用示例。")
                .text_sm()
                .muted();
            return;
        };

        let blocked_by_ro = read_only && tool.access_mode != "read_only";
        let tool_disabled = snap.disabled_tools.iter().any(|n| n == &tool.name);

        ui.row().fill().items_center().gap(8).children(|ui| {
            ui.text(tool.name.as_str())
                .mono()
                .font_semibold()
                .text_color(palette.text_primary);
            let (lbl, tone) = if tool.access_mode == "read_only" {
                ("只读", BadgeTone::Success)
            } else {
                ("读写", BadgeTone::Warning)
            };
            components::status_badge(ui, lbl, tone);
            if tool_disabled {
                components::status_badge(ui, "已禁用", BadgeTone::Neutral);
            } else if blocked_by_ro {
                components::status_badge(ui, "只读已拦截", BadgeTone::Neutral);
            }
            let meta = if tool.long_running {
                format!("{} · {} · 长任务", tool.category, tool.source)
            } else {
                format!("{} · {}", tool.category, tool.source)
            };
            ui.text(meta).text_sm().muted();
        });

        let localized_desc = localize_mcp_tool_desc(&tool.name, &tool.description);
        if !localized_desc.trim().is_empty() {
            ui.text(localized_desc).text_sm().muted();
        }

        let req = extract_required_params(&tool.input_schema);
        let req_line = if req.is_empty() {
            "必填: 无".to_string()
        } else {
            format!("必填: {}", req.join(", "))
        };
        ui.text(req_line.as_str()).mono().text_sm().muted();

        ui.column().h(6).w_fill();

        let mut do_copy_code = false;
        let (code, _id) = match page.inspector_tab {
            InspectorCodeTab::Schema => (
                serde_json::to_string_pretty(&tool.input_schema)
                    .unwrap_or_else(|_| tool.input_schema.to_string()),
                "mcp_schema_block",
            ),
            InspectorCodeTab::CallExample => (build_mcp_call_example(tool), "mcp_call_block"),
        };

        // Tab strip: Schema / Call example + copy on the right.
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            let a = ui.button("参数 Schema");
            let a = if page.inspector_tab == InspectorCodeTab::Schema {
                a.primary()
            } else {
                a.ghost()
            };
            if a.small().clicked() {
                page.inspector_tab = InspectorCodeTab::Schema;
            }
            let b = ui.button("JSON-RPC 示例");
            let b = if page.inspector_tab == InspectorCodeTab::CallExample {
                b.primary()
            } else {
                b.ghost()
            };
            if b.small().clicked() {
                page.inspector_tab = InspectorCodeTab::CallExample;
            }
            ui.spacer();
            if ui.button("复制").outline().small().clicked() {
                do_copy_code = true;
            }
        });
        components::hline(ui, palette);
        ui.column().h(4).w_fill();

        code_block(ui, palette, _id, &code, CodeLang::Json);
        let _ = do_copy_code;
        if do_copy_code {
            state.emit_event(UiEvent::CopyText(code.clone()));
        }
    });
}

fn render_config_view(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut McpPageState,
) {
    let Some(snap) = page.snapshot.clone() else {
        ui.row()
            .fill()
            .items_center()
            .justify_center()
            .py(40)
            .children(|ui| {
                ui.spinner();
                ui.text("正在加载服务配置...").text_sm().muted();
            });
        return;
    };

    let side_by_side = use_side_by_side_layout(ui.available_width());

    if side_by_side {
        let total = ui.available_width();
        let left_w = (total * 0.42).max(260.0);
        ui.row().fill().children(|ui| {
            ui.column().w(left_w).h_fill().children(|ui| {
                render_config_left_pane(ui, palette, state, page, &snap);
            });
            components::vline(ui);
            ui.column().fill().h_fill().children(|ui| {
                render_config_right_pane(ui, palette, state, page, &snap);
            });
        });
    } else {
        // Fixed top pane height (no available-height query in cpui).
        let top_h = 260.0_f32;
        ui.column().fill().children(|ui| {
            ui.column().w_fill().h(top_h).children(|ui| {
                render_config_left_pane(ui, palette, state, page, &snap);
            });
            components::hline(ui, palette);
            ui.column().w_fill().fill().children(|ui| {
                render_config_right_pane(ui, palette, state, page, &snap);
            });
        });
    }
}

fn render_config_left_pane(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut McpPageState,
    snap: &McpMetadataSnapshot,
) {
    let backend = state.backend.clone();

    let mut do_stop = false;
    let mut do_start = false;
    let mut do_copy_token = false;
    let mut do_regenerate_token = false;
    let mut do_claude_config = false;
    let mut do_codex_config = false;
    let mut do_copy_cli = false;
    let mut do_reset_bind = false;

    ui.column().fill().px(12).py(10).children(|ui| {
        ui.scroll().fill().children(|ui| {
            ui.column().fill().gap(2).children(|ui| {
                flat_section_header(ui, "MCP 服务");
                ui.column().h(6).w_fill();

                let busy = page.pending_control.is_some()
                    || page.pending_policy.is_some()
                    || page.pending_token.is_some();

                ui.row().fill().items_center().gap(8).children(|ui| {
                    if snap.running {
                        components::status_badge(ui, "运行中", BadgeTone::Success);
                        ui.text(snap.endpoint_url.as_str())
                            .mono()
                            .text_sm()
                            .text_color(palette.accent_text)
                            .truncate()
                            .w_fill();
                    } else {
                        components::status_badge(ui, "已停止", BadgeTone::Neutral);
                        ui.text("点击下方「启动服务」在桌面端内开启 MCP")
                            .text_sm()
                            .muted();
                    }
                });
                if let Some(err) = &snap.last_error {
                    ui.text(format!("上次启动失败: {err}"))
                        .text_sm()
                        .text_color(palette.danger)
                        .truncate()
                        .w_fill();
                }

                ui.column().h(8).w_fill();
                ui.row().fill().items_center().gap(6).children(|ui| {
                    if snap.running {
                        if ui
                            .button("停止服务")
                            .outline()
                            .small()
                            .disabled(busy)
                            .clicked()
                        {
                            do_stop = true;
                        }
                    } else if ui
                        .button("启动服务")
                        .primary()
                        .small()
                        .disabled(busy)
                        .clicked()
                    {
                        do_start = true;
                    }
                    if page.pending_control.is_some() {
                        ui.spinner();
                        ui.text(if snap.running {
                            "正在停止..."
                        } else {
                            "正在启动..."
                        })
                        .text_sm()
                        .muted();
                    }
                    ui.text(if snap.running {
                        "停止后可修改监听地址与端口"
                    } else {
                        "启动后会自动记住配置，下次打开客户端自动恢复"
                    })
                    .text_sm()
                    .muted()
                    .truncate()
                    .w_fill();
                });

                ui.column().h(10).w_fill();

                // Bind host / port / policy.
                ui.form().children(|ui| {
                    ui.field("监听地址").children(|ui| {
                        ui.text_input(&mut page.bind_host)
                            .mono()
                            .w_fill()
                            .placeholder(DEFAULT_BIND_HOST)
                            .disabled(snap.running);
                    });

                    ui.field("监听端口").children(|ui| {
                        ui.row().fill().items_center().gap(6).children(|ui| {
                            if ui
                                .number_input(&mut page.bind_port, 1..=65535)
                                .step(1)
                                .w(90.0)
                                .disabled(snap.running)
                                .changed()
                            {
                                // Port edited in place.
                            }
                            if !snap.running
                                && (page.bind_host.trim() != DEFAULT_BIND_HOST
                                    || page.bind_port != DEFAULT_BIND_PORT)
                                && ui.button("默认").outline().small().clicked()
                            {
                                do_reset_bind = true;
                            }
                        });
                    });

                    ui.field("安全策略").children(|ui| {
                        ui.row().fill().items_center().gap(6).children(|ui| {
                            if snap.read_only {
                                components::status_badge(ui, "只读保护", BadgeTone::Success);
                            } else {
                                components::status_badge(ui, "读写模式", BadgeTone::Warning);
                            }
                            ui.text("在顶部勾选/取消「只读保护」").text_sm().muted();
                        });
                    });
                });

                ui.column().h(10).w_fill();
                ui.text("访问令牌")
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.text_primary);
                ui.column().h(4).w_fill();

                let token_display = if page.show_token {
                    snap.token.clone()
                } else {
                    "•".repeat(snap.token.chars().count().min(32))
                };
                ui.text_input(&mut token_display.clone())
                    .mono()
                    .w_fill()
                    .disabled(true);

                ui.column().h(4).w_fill();
                ui.row().fill().items_center().gap(6).children(|ui| {
                    let label = if page.show_token {
                        "隐藏令牌"
                    } else {
                        "显示令牌"
                    };
                    if ui.button(label).outline().small().clicked() {
                        page.show_token = !page.show_token;
                    }
                    if ui.button("复制令牌").outline().small().clicked() {
                        do_copy_token = true;
                    }
                    if ui
                        .button("重新生成")
                        .outline()
                        .small()
                        .disabled(busy)
                        .clicked()
                    {
                        do_regenerate_token = true;
                    }
                    if page.pending_token.is_some() {
                        ui.spinner();
                    }
                });

                ui.column().h(12).w_fill();
                ui.text("AI 客户端一键配置")
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.text_primary);
                ui.column().h(4).w_fill();
                let client_busy =
                    page.pending_claude_config.is_some() || page.pending_codex_config.is_some();
                ui.row().fill().items_center().gap(6).children(|ui| {
                    if ui
                        .button("写入 Claude Code 配置")
                        .outline()
                        .small()
                        .disabled(client_busy)
                        .clicked()
                    {
                        do_claude_config = true;
                    }
                    if ui
                        .button("写入 Codex 配置")
                        .outline()
                        .small()
                        .disabled(client_busy)
                        .clicked()
                    {
                        do_codex_config = true;
                    }
                    if client_busy {
                        ui.spinner();
                    }
                });
                ui.text(format!(
                    "Claude Code: {}  ·  Codex: {}",
                    if snap.claude_config_path.is_empty() {
                        "~/.claude.json"
                    } else {
                        &snap.claude_config_path
                    },
                    if snap.codex_config_path.is_empty() {
                        "~/.codex/config.toml"
                    } else {
                        &snap.codex_config_path
                    }
                ))
                .text_sm()
                .muted()
                .truncate()
                .w_fill();

                ui.column().h(10).w_fill();
                ui.row().fill().items_center().gap(6).children(|ui| {
                    ui.text("配置保存路径").text_sm().muted();
                    ui.text(snap.config_path.as_str())
                        .mono()
                        .text_sm()
                        .text_color(palette.accent_text)
                        .truncate()
                        .w_fill();
                });

                ui.column().h(12).w_fill();
                let db_path = state.backend.db_path().display().to_string();
                let cli_cmd = build_mcp_cli_command(
                    &db_path,
                    &page.bind_host,
                    page.bind_port,
                    &snap.token,
                    snap.read_only,
                );

                ui.row().fill().items_center().children(|ui| {
                    ui.text("独立 CLI 启动命令")
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.text_primary);
                    ui.spacer();
                    if ui.button("复制").outline().small().clicked() {
                        do_copy_cli = true;
                    }
                });
                ui.column().h(4).w_fill();
                code_block_wrapped(ui, palette, &cli_cmd);
            });
        });
    });

    if do_stop {
        page.pending_control = Some(backend.mcp_stop());
    }
    if do_start {
        page.pending_control =
            Some(backend.mcp_start(page.bind_host.clone(), page.bind_port, snap.read_only));
    }
    if do_copy_token {
        state.emit_event(UiEvent::CopyText(snap.token.clone()));
    }
    if do_regenerate_token {
        page.pending_token = Some(backend.mcp_regenerate_token());
    }
    if do_claude_config {
        page.pending_claude_config = Some(backend.mcp_generate_claude_config(
            page.bind_host.clone(),
            page.bind_port,
            snap.read_only,
        ));
    }
    if do_codex_config {
        page.pending_codex_config = Some(backend.mcp_generate_codex_config(
            page.bind_host.clone(),
            page.bind_port,
            snap.read_only,
        ));
    }
    if do_copy_cli {
        state.emit_event(UiEvent::CopyText(cli_cmd_value(page, snap, &state.backend)));
    }
    if do_reset_bind {
        page.bind_host = DEFAULT_BIND_HOST.to_string();
        page.bind_port = DEFAULT_BIND_PORT;
    }
}

/// Recompute the CLI command at action time (used by the copy button handler).
fn cli_cmd_value(
    page: &McpPageState,
    snap: &McpMetadataSnapshot,
    backend: &BackendHandle,
) -> String {
    let db_path = backend.db_path().display().to_string();
    build_mcp_cli_command(
        &db_path,
        &page.bind_host,
        page.bind_port,
        &snap.token,
        snap.read_only,
    )
}

fn render_config_right_pane(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut McpPageState,
    snap: &McpMetadataSnapshot,
) {
    let db_path = state.backend.db_path().display().to_string();
    let token = snap.token.as_str();

    let mut do_copy_code = false;
    let mut do_generate = false;

    ui.column().fill().px(12).py(8).children(|ui| {
        let (code, _id) = match page.config_tab {
            McpConfigCodeTab::ClaudeCode => (
                build_claude_entry_json(&page.bind_host, page.bind_port, token),
                "mcp_claude_example",
            ),
            McpConfigCodeTab::Codex => (
                build_codex_entry_toml(&page.bind_host, page.bind_port, token),
                "mcp_codex_example",
            ),
            McpConfigCodeTab::ClientJson => (
                build_client_http_json(&page.bind_host, page.bind_port, token),
                "mcp_json_example",
            ),
            McpConfigCodeTab::StreamableHttp => (
                build_stdio_config_json(
                    &db_path,
                    &page.bind_host,
                    page.bind_port,
                    token,
                    snap.read_only,
                ),
                "mcp_stdio_example",
            ),
            McpConfigCodeTab::Yaml => (
                apply_bind_to_yaml(&snap.config_example_yaml, &page.bind_host, page.bind_port),
                "mcp_yaml_example",
            ),
        };

        // Tab strip.
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            let tabs: [(McpConfigCodeTab, &str); 5] = [
                (McpConfigCodeTab::ClaudeCode, "Claude Code"),
                (McpConfigCodeTab::Codex, "Codex"),
                (McpConfigCodeTab::ClientJson, "客户端 JSON"),
                (McpConfigCodeTab::StreamableHttp, "stdio 配置"),
                (McpConfigCodeTab::Yaml, "YAML 配置"),
            ];
            for (tab, label) in tabs {
                let btn = ui.button(label);
                let btn = if page.config_tab == tab {
                    btn.primary()
                } else {
                    btn.ghost()
                };
                if btn.small().clicked() {
                    page.config_tab = tab;
                }
            }
            ui.spacer();
            if page.pending_generate.is_some() {
                ui.spinner();
            }
            if ui.button("复制").outline().small().clicked() {
                do_copy_code = true;
            }
            if ui
                .button("一键生成配置")
                .primary()
                .small()
                .disabled(page.pending_generate.is_some())
                .clicked()
            {
                do_generate = true;
            }
        });
        components::hline(ui, palette);
        ui.column().h(4).w_fill();

        let code_lang = match page.config_tab {
            McpConfigCodeTab::Codex => CodeLang::CStyle,
            McpConfigCodeTab::Yaml => CodeLang::Yaml,
            _ => CodeLang::Json,
        };
        code_block(ui, palette, _id, &code, code_lang);
    });

    if do_copy_code {
        let code = match page.config_tab {
            McpConfigCodeTab::ClaudeCode => {
                build_claude_entry_json(&page.bind_host, page.bind_port, token)
            }
            McpConfigCodeTab::Codex => {
                build_codex_entry_toml(&page.bind_host, page.bind_port, token)
            }
            McpConfigCodeTab::ClientJson => {
                build_client_http_json(&page.bind_host, page.bind_port, token)
            }
            McpConfigCodeTab::StreamableHttp => build_stdio_config_json(
                &db_path,
                &page.bind_host,
                page.bind_port,
                token,
                snap.read_only,
            ),
            McpConfigCodeTab::Yaml => {
                apply_bind_to_yaml(&snap.config_example_yaml, &page.bind_host, page.bind_port)
            }
        };
        state.emit_event(UiEvent::CopyText(code));
    }
    if do_generate {
        page.pending_generate = Some(state.backend.mcp_generate_config(
            page.bind_host.clone(),
            page.bind_port,
            snap.read_only,
        ));
    }
}

fn take_page_state(state: &mut DesktopAppState) -> McpPageState {
    std::mem::take(state.pages_store.get_or_default::<McpPageState>(STATE_KEY))
}

fn save_page_state(state: &mut DesktopAppState, page: McpPageState) {
    *state.pages_store.get_or_default::<McpPageState>(STATE_KEY) = page;
}

/// Read-only syntax-highlighted code block.
fn code_block(ui: &mut Ui<'_>, palette: &Palette, id_salt: &str, code: &str, lang: CodeLang) {
    let mut text = code.to_string();
    ui.column()
        .fill()
        .bg(palette.terminal_bg)
        .border(1.0, palette.border)
        .rounded(4.0)
        .children(|ui| {
            code_editor::render(
                ui,
                palette,
                id_salt,
                &mut text,
                lang,
                false,
                true,
                true,
                "",
            );
        });
}

/// Like [`code_block`] but wraps long single-line commands.
fn code_block_wrapped(ui: &mut Ui<'_>, palette: &Palette, code: &str) {
    ui.column()
        .w_fill()
        .bg(palette.terminal_bg)
        .border(1.0, palette.border)
        .rounded(4.0)
        .p(8)
        .children(|ui| {
            ui.text(code)
                .mono()
                .text_sm()
                .text_color(palette.text_primary);
        });
}

fn flat_section_header(ui: &mut Ui<'_>, title: &str) {
    ui.text(title).text_sm().font_semibold();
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
        "netcore.info" => "获取 .NET Core 运行时基础环境信息",
        "netcore.module" => "传入 JSON 参数调用 .NET Core 运行时模块方法",
        "nodejs.info" => "获取 Node.js 运行时基础环境信息",
        "nodejs.module" => "传入 JSON 参数调用 Node.js 运行时模块方法",
        "network.port_scan" => "通过 tcp_proxy 模块顺序扫描目标 TCP 端口",
        "network.tcp_probe" => "通过 tcp_proxy 模块探测单个主机端口连通性",
        "post.screen_capture" => "截取目标桌面画面并返回 PNG（Base64）",
        "post.port_scan" => "从目标主机发起 TCP 端口扫描",
        "post.socks5" => "管理目标主机上的无认证 SOCKS5 代理（启停/状态）",
        "post.bof_run" => "在目标 JVM 进程中执行 x64 BOF（COFF .o）模块",
        "post.reflective_dll" => "在目标 JVM 进程内存中映射 PE64 DLL 并可选调用导出函数",
        "oa.config.decrypt" => "通过目标 shell 扫描并解密 OA 配置中的 AES 加密内容",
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
    fn cli_command_uses_standalone_binary_name() {
        let cmd = build_mcp_cli_command("./data.db", "127.0.0.1", 9123, "tok", true);
        assert!(cmd.starts_with("Taotie2-cli mcp"));
        assert!(cmd.contains("--read-only"));
    }

    #[test]
    fn stdio_config_uses_standalone_binary_name() {
        let json = build_stdio_config_json("./data.db", "127.0.0.1", 9123, "tok", false);
        assert!(json.contains("\"command\": \"Taotie2-cli\""));
        assert!(json.contains("\"mcp\""));
    }
}
