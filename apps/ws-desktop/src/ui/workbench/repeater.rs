//! RepeaterTab: JetBrains IDEA HTTP Client style (`34px` single URL bar, 50/50 flush
//! Request/Response split with `1px` hairline, and collapsible right-side History drawer).

use egui::{Frame, Key, Margin, RichText, Stroke, Ui, Vec2};

use crate::backend::{PendingResult, RepeaterHistoryEntry, RepeaterRequest, RepeaterResponse};
use crate::ui::components::{
    code_block, error_banner, flat_bar_frame, format_bytes, ghost_button,
    highlight_code_layout_job, hline, primary_button, secondary_button, status_badge,
    underline_tab, vline, BadgeTone,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::workbench::common::{
    copy_text_button, format_ms_datetime, take_tab_refresh, wb_bordered_panel_frame,
    wb_empty_table_hint, workbench_toolbar,
};

const HTTP_METHODS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum RespViewMode {
    #[default]
    Body,
    Headers,
    Compare,
}

struct RepeaterState {
    initialized: bool,
    method: String,
    url: String,
    headers_text: String,
    body_text: String,
    follow_redirects: bool,
    use_shell_proxy: bool,
    timeout_ms: u64,
    show_history: bool,
    resp_view: RespViewMode,
    response: Option<RepeaterResponse>,
    history: Vec<RepeaterHistoryEntry>,
    compare_a_id: Option<u64>,
    compare_b_id: Option<u64>,
    error: Option<String>,
    pending_send: Option<PendingResult<RepeaterResponse>>,
    pending_history: Option<PendingResult<Vec<RepeaterHistoryEntry>>>,
    pending_clear: Option<PendingResult<()>>,
}

impl Default for RepeaterState {
    fn default() -> Self {
        Self {
            initialized: false,
            method: "GET".to_string(),
            url: String::new(),
            headers_text: "User-Agent: ws-next-repeater/1.0\nAccept: */*".to_string(),
            body_text: String::new(),
            follow_redirects: true,
            use_shell_proxy: false,
            timeout_ms: 15_000,
            show_history: false,
            resp_view: RespViewMode::Body,
            response: None,
            history: Vec::new(),
            compare_a_id: None,
            compare_b_id: None,
            error: None,
            pending_send: None,
            pending_history: None,
            pending_clear: None,
        }
    }
}

pub fn parse_headers_lines(raw: &str) -> Vec<(String, String)> {
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return None;
            }
            let (k, v) = trimmed.split_once(':')?;
            let key = k.trim();
            if key.is_empty() {
                return None;
            }
            Some((key.to_string(), v.trim().to_string()))
        })
        .collect()
}

pub fn format_headers_lines(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn status_badge_tone(status: u16) -> BadgeTone {
    if (200..300).contains(&status) {
        BadgeTone::Success
    } else if (300..400).contains(&status) {
        BadgeTone::Info
    } else if (400..500).contains(&status) {
        BadgeTone::Warning
    } else {
        BadgeTone::Danger
    }
}

pub fn build_line_diff_summary(a: &str, b: &str) -> String {
    let lines_a: Vec<&str> = a.lines().collect();
    let lines_b: Vec<&str> = b.lines().collect();
    let max_len = lines_a.len().max(lines_b.len()).min(200);
    let mut out = Vec::new();
    let mut diff_count = 0usize;
    for i in 0..max_len {
        let la = lines_a.get(i).copied().unwrap_or("<EOF>");
        let lb = lines_b.get(i).copied().unwrap_or("<EOF>");
        if la != lb {
            diff_count += 1;
            out.push(format!("- L{}: {}", i + 1, la));
            out.push(format!("+ L{}: {}", i + 1, lb));
        }
    }
    if diff_count == 0 {
        "两条历史记录响应预览完全一致 (无差异)。".to_string()
    } else {
        format!("共发现 {diff_count} 处行差异:\n{}", out.join("\n"))
    }
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let default_url = state
        .find_shell(shell_id)
        .map(|s| s.url.clone())
        .unwrap_or_default();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Repeater);

    let mut do_send = false;
    let mut do_load_hist = force_refresh;
    let mut do_clear_hist = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            if st.url.is_empty() {
                st.url = default_url;
            }
            do_load_hist = true;
        }
    }

    let mut toast_ok: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut sync_online_ms: Option<u64> = None;
    {
        let st = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_send) {
            match res {
                Ok(resp) => {
                    if st.use_shell_proxy {
                        sync_online_ms = Some(resp.duration_ms);
                    }
                    st.error = None;
                    st.response = Some(resp);
                    do_load_hist = true;
                }
                Err(e) => {
                    let msg = format!("HTTP 重放失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                    do_load_hist = true;
                }
            }
        }
        if let Some(Ok(list)) = PendingResult::poll_slot(&mut st.pending_history) {
            st.history = list;
            if st.compare_b_id.is_none() && !st.history.is_empty() {
                st.compare_b_id = Some(st.history[0].id);
            }
            if st.compare_a_id.is_none() && st.history.len() > 1 {
                st.compare_a_id = Some(st.history[1].id);
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_clear) {
            match res {
                Ok(()) => {
                    st.history.clear();
                    st.compare_a_id = None;
                    st.compare_b_id = None;
                    toast_ok = Some("重放历史已清空".to_string());
                }
                Err(e) => toast_err = Some(format!("清空历史失败: {e}")),
            }
        }
    }

    if let Some(ms) = sync_online_ms {
        state.mark_shell_online(shell_id, None, Some(ms));
    }
    if let Some(ok) = toast_ok {
        state.toast_success(ok.clone());
        state.push_log(LogLevel::Info, format!("[{shell_id}] {ok}"));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    // 1. Single 34px Flush HTTP Request URL Bar
    let shell_url_copy = state.find_shell(shell_id).map(|s| s.url.clone());
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id);
        let sending = st.pending_send.is_some();

        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt(("rep_method", shell_id))
                .selected_text(&st.method)
                .width(84.0)
                .show_ui(ui, |ui| {
                    for m in HTTP_METHODS {
                        ui.selectable_value(&mut st.method, (*m).to_string(), *m);
                    }
                });

            let url_w = (ui.available_width() - 265.0).max(160.0);
            ui.add(
                egui::TextEdit::singleline(&mut st.url)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(url_w)
                    .hint_text("http://127.0.0.1:8080/..."),
            );

            ui.menu_button(RichText::new("选项").size(12.0), |ui| {
                ui.checkbox(&mut st.follow_redirects, "跟随重定向");
                ui.checkbox(&mut st.use_shell_proxy, "使用目标代理");
                ui.horizontal(|ui| {
                    ui.label(RichText::new("超时:").size(12.0).color(palette.text_muted));
                    ui.add(
                        egui::DragValue::new(&mut st.timeout_ms)
                            .range(1000..=120_000)
                            .speed(500),
                    );
                    ui.label(RichText::new("ms").size(12.0).color(palette.text_muted));
                });
                if let Some(u) = &shell_url_copy {
                    ui.separator();
                    if ui.button("填入当前目标地址").clicked() {
                        st.url = u.clone();
                        ui.close_menu();
                    }
                }
            });

            if ui
                .add_enabled_ui(!sending, |ui| primary_button(ui, &palette, "发送"))
                .inner
                .on_hover_text("Ctrl+Enter 发送请求")
                .clicked()
            {
                do_send = true;
            }
            if !sending && ui.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Enter)) {
                do_send = true;
            }
            if sending {
                ui.spinner();
            }

            let hist_lbl = format!("历史 ({})", st.history.len());
            if secondary_button(ui, &palette, &hist_lbl)
                .on_hover_text("展开/收起右侧重放历史抽屉")
                .clicked()
            {
                st.show_history = !st.show_history;
            }
        });
    });

    let err_copy = state
        .workbench_store
        .get::<RepeaterState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    // 2. Collapsible Right-Side History Drawer (only rendered when toggled on)
    let show_history = state
        .workbench_store
        .get_or_default::<RepeaterState>(shell_id)
        .show_history;
    if show_history {
        egui::SidePanel::right(egui::Id::new(("rep_hist_drawer", shell_id)))
            .default_width(250.0)
            .min_width(200.0)
            .max_width(360.0)
            .resizable(true)
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .fill(palette.bg_surface)
                    .inner_margin(Margin::ZERO),
            )
            .show_inside(ui, |ui| {
                let panel_rect = ui.max_rect();
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                flat_bar_frame(&palette)
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        ui.horizontal(|ui| {
                            let count = state
                                .workbench_store
                                .get::<RepeaterState>(shell_id)
                                .map(|s| s.history.len())
                                .unwrap_or(0);
                            ui.label(
                                RichText::new(format!("重放历史 ({count})"))
                                    .size(12.0)
                                    .strong()
                                    .color(palette.text_primary),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if secondary_button(ui, &palette, "清空").clicked() {
                                        do_clear_hist = true;
                                    }
                                    if secondary_button(ui, &palette, "刷新").clicked() {
                                        do_load_hist = true;
                                    }
                                },
                            );
                        });
                    });
                hline(ui, &palette);

                let hist = state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id)
                    .history
                    .clone();
                if hist.is_empty() {
                    Frame::NONE
                        .inner_margin(Margin::symmetric(12, 14))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("暂无重放历史记录")
                                    .size(12.0)
                                    .color(palette.text_muted),
                            );
                        });
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt(("rep_hist_scroll", shell_id))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for item in hist {
                                let status_str = item
                                    .status
                                    .map(|s| s.to_string())
                                    .unwrap_or_else(|| "ERR".to_string());
                                Frame::NONE
                                    .fill(palette.bg_surface)
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            status_badge(
                                                ui,
                                                &palette,
                                                &item.request.method,
                                                BadgeTone::Neutral,
                                            );
                                            status_badge(
                                                ui,
                                                &palette,
                                                &status_str,
                                                item.status
                                                    .map(status_badge_tone)
                                                    .unwrap_or(BadgeTone::Danger),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} ms · {}",
                                                    item.duration_ms,
                                                    format_ms_datetime(item.ts_ms)
                                                ))
                                                .size(11.0)
                                                .monospace()
                                                .color(palette.text_muted),
                                            );
                                        });
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&item.request.url)
                                                    .monospace()
                                                    .size(11.5),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&item.request.url);
                                        ui.horizontal(|ui| {
                                            if ghost_button(ui, &palette, "回填编辑", false)
                                                .clicked()
                                            {
                                                let st = state
                                                    .workbench_store
                                                    .get_or_default::<RepeaterState>(shell_id);
                                                st.method = item.request.method.clone();
                                                st.url = item.request.url.clone();
                                                st.headers_text =
                                                    format_headers_lines(&item.request.headers);
                                                st.body_text = item.request.body.clone();
                                                st.follow_redirects = item.request.follow_redirects;
                                                st.use_shell_proxy = item.request.use_shell_proxy;
                                            }
                                            if ghost_button(ui, &palette, "设为对比", false)
                                                .clicked()
                                            {
                                                let st = state
                                                    .workbench_store
                                                    .get_or_default::<RepeaterState>(shell_id);
                                                st.compare_b_id = Some(item.id);
                                                st.resp_view = RespViewMode::Compare;
                                            }
                                        });
                                    });
                                hline(ui, &palette);
                            }
                        });
                }

                let div_x = panel_rect.left() + 0.5;
                ui.painter().line_segment(
                    [
                        egui::pos2(div_x, panel_rect.top()),
                        egui::pos2(div_x, panel_rect.bottom()),
                    ],
                    Stroke::new(1.0_f32, palette.divider),
                );
            });
    }

    // 3. Spacious 50 / 50 Flush Left-Right Request & Response Split
    egui::CentralPanel::default()
        .frame(Frame::NONE.fill(palette.bg_base).inner_margin(Margin::ZERO))
        .show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let avail_h = ui.available_height().max(260.0);
            let total_w = ui.available_width().max(480.0);
            let left_w = ((total_w - 1.0) * 0.5).floor().max(220.0);

            ui.allocate_ui_with_layout(
                Vec2::new(total_w, avail_h),
                egui::Layout::left_to_right(egui::Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;

                    // Left 50%: Request Headers (Top) + Request Body (Bottom)
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, avail_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.push_id(("rep_req", shell_id), |ui| {
                                let hdr_h = ((avail_h - 60.0) * 0.38).max(96.0);
                                flat_bar_frame(&palette)
                                    .inner_margin(Margin::symmetric(12, 5))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.label(
                                            RichText::new("请求头")
                                                .size(12.0)
                                                .strong()
                                                .color(palette.text_primary),
                                        );
                                    });
                                hline(ui, &palette);
                                let st = state
                                    .workbench_store
                                    .get_or_default::<RepeaterState>(shell_id);
                                wb_bordered_panel_frame(&palette, palette.code_bg)
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .id_salt(("rep_hdr_scroll", shell_id))
                                            .min_scrolled_height(hdr_h)
                                            .max_height(hdr_h)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                ui.add_sized(
                                                    egui::vec2(ui.available_width(), hdr_h - 4.0),
                                                    egui::TextEdit::multiline(&mut st.headers_text)
                                                        .font(egui::TextStyle::Monospace)
                                                        .text_color(palette.code_fg)
                                                        .frame(false),
                                                );
                                            });
                                    });
                                hline(ui, &palette);

                                flat_bar_frame(&palette)
                                    .inner_margin(Margin::symmetric(12, 5))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.label(
                                            RichText::new("请求体")
                                                .size(12.0)
                                                .strong()
                                                .color(palette.text_primary),
                                        );
                                    });
                                hline(ui, &palette);
                                let body_h = (ui.available_height() - 16.0).max(100.0);
                                wb_bordered_panel_frame(&palette, palette.code_bg)
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .id_salt(("rep_body_scroll", shell_id))
                                            .min_scrolled_height(body_h)
                                            .max_height(body_h)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                let mut layouter =
                                                    |ui: &egui::Ui, s: &str, wrap_w: f32| {
                                                        let job = highlight_code_layout_job(
                                                            &palette, s, "auto", wrap_w, 12.0,
                                                        );
                                                        ui.fonts(|f| f.layout_job(job))
                                                    };
                                                ui.add_sized(
                                                    egui::vec2(ui.available_width(), body_h - 4.0),
                                                    egui::TextEdit::multiline(&mut st.body_text)
                                                        .font(egui::TextStyle::Monospace)
                                                        .text_color(palette.code_fg)
                                                        .frame(false)
                                                        .hint_text("可选请求体内容...")
                                                        .layouter(&mut layouter),
                                                );
                                            });
                                    });
                            });
                        },
                    );

                    vline(ui, &palette);

                    // Right 50%: Response Body / Headers / History Compare
                    let right_w = ui.available_width().max(220.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, avail_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.push_id(("rep_resp", shell_id), |ui| {
                                let (resp_opt, view_mode, history_clone, mut cmp_a, mut cmp_b) = {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<RepeaterState>(shell_id);
                                    (
                                        st.response.clone(),
                                        st.resp_view,
                                        st.history.clone(),
                                        st.compare_a_id,
                                        st.compare_b_id,
                                    )
                                };

                                flat_bar_frame(&palette)
                                    .inner_margin(Margin::symmetric(12, 5))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                        let st = state
                                            .workbench_store
                                            .get_or_default::<RepeaterState>(shell_id);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("响应")
                                                    .size(12.0)
                                                    .strong()
                                                    .color(palette.text_primary),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if underline_tab(
                                                        ui,
                                                        &palette,
                                                        "历史对比",
                                                        st.resp_view == RespViewMode::Compare,
                                                    )
                                                    .clicked()
                                                    {
                                                        st.resp_view = RespViewMode::Compare;
                                                    }
                                                    if underline_tab(
                                                        ui,
                                                        &palette,
                                                        "响应头",
                                                        st.resp_view == RespViewMode::Headers,
                                                    )
                                                    .clicked()
                                                    {
                                                        st.resp_view = RespViewMode::Headers;
                                                    }
                                                    if underline_tab(
                                                        ui,
                                                        &palette,
                                                        "响应体",
                                                        st.resp_view == RespViewMode::Body,
                                                    )
                                                    .clicked()
                                                    {
                                                        st.resp_view = RespViewMode::Body;
                                                    }
                                                },
                                            );
                                        });
                                    });
                                hline(ui, &palette);

                                if view_mode == RespViewMode::Compare {
                                    if history_clone.len() < 2 {
                                        Frame::NONE
                                            .inner_margin(Margin::symmetric(12, 16))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new("历史记录不足两条，无法对比。")
                                                        .size(12.5)
                                                        .color(palette.text_muted),
                                                );
                                            });
                                    } else {
                                        flat_bar_frame(&palette)
                                            .inner_margin(Margin::symmetric(12, 5))
                                            .show(ui, |ui| {
                                                ui.set_min_width(ui.available_width());
                                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label("基准:");
                                                    egui::ComboBox::from_id_salt(("rep_cmp_a", shell_id))
                                                        .selected_text(
                                                            cmp_a
                                                                .map(|id| format!("#{id}"))
                                                                .unwrap_or_else(|| "选择".into()),
                                                        )
                                                        .width(105.0)
                                                        .show_ui(ui, |ui| {
                                                            for h in &history_clone {
                                                                ui.selectable_value(
                                                                    &mut cmp_a,
                                                                    Some(h.id),
                                                                    format!(
                                                                        "#{} {} {}",
                                                                        h.id,
                                                                        h.request.method,
                                                                        h.status_text
                                                                    ),
                                                                );
                                                            }
                                                        });
                                                    ui.label("对比:");
                                                    egui::ComboBox::from_id_salt(("rep_cmp_b", shell_id))
                                                        .selected_text(
                                                            cmp_b
                                                                .map(|id| format!("#{id}"))
                                                                .unwrap_or_else(|| "选择".into()),
                                                        )
                                                        .width(105.0)
                                                        .show_ui(ui, |ui| {
                                                            for h in &history_clone {
                                                                ui.selectable_value(
                                                                    &mut cmp_b,
                                                                    Some(h.id),
                                                                    format!(
                                                                        "#{} {} {}",
                                                                        h.id,
                                                                        h.request.method,
                                                                        h.status_text
                                                                    ),
                                                                );
                                                            }
                                                        });
                                                });
                                            });
                                        hline(ui, &palette);
                                        let st = state
                                            .workbench_store
                                            .get_or_default::<RepeaterState>(shell_id);
                                        st.compare_a_id = cmp_a;
                                        st.compare_b_id = cmp_b;

                                        let item_a = cmp_a
                                            .and_then(|id| history_clone.iter().find(|h| h.id == id));
                                        let item_b = cmp_b
                                            .and_then(|id| history_clone.iter().find(|h| h.id == id));
                                        if let (Some(a), Some(b)) = (item_a, item_b) {
                                            Frame::NONE
                                                .inner_margin(Margin::symmetric(12, 6))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "#{} {} -> {} ({} ms) | #{} {} -> {} ({} ms)",
                                                            a.id,
                                                            a.request.method,
                                                            a.status
                                                                .map(|s| s.to_string())
                                                                .unwrap_or_else(|| "ERR".into()),
                                                            a.duration_ms,
                                                            b.id,
                                                            b.request.method,
                                                            b.status
                                                                .map(|s| s.to_string())
                                                                .unwrap_or_else(|| "ERR".into()),
                                                            b.duration_ms
                                                        ))
                                                        .size(11.5)
                                                        .monospace(),
                                                    );
                                                });
                                            hline(ui, &palette);
                                            let diff = build_line_diff_summary(
                                                &a.response_preview,
                                                &b.response_preview,
                                            );
                                            let diff_h = ui.available_height().max(150.0);
                                            code_block(
                                                ui,
                                                &palette,
                                                &format!("rep_diff_{shell_id}"),
                                                Some("行差异详情"),
                                                &diff,
                                                diff_h,
                                            );
                                        }
                                    }
                                } else if let Some(resp) = resp_opt {
                                    flat_bar_frame(&palette)
                                        .inner_margin(Margin::symmetric(12, 5))
                                        .show(ui, |ui| {
                                            ui.set_min_width(ui.available_width());
                                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                            ui.horizontal_wrapped(|ui| {
                                                status_badge(
                                                    ui,
                                                    &palette,
                                                    &format!("{} {}", resp.status, resp.status_text),
                                                    status_badge_tone(resp.status),
                                                );
                                                status_badge(
                                                    ui,
                                                    &palette,
                                                    &format!("{} ms", resp.duration_ms),
                                                    BadgeTone::Neutral,
                                                );
                                                status_badge(
                                                    ui,
                                                    &palette,
                                                    &format_bytes(resp.body_size as u64),
                                                    BadgeTone::Neutral,
                                                );
                                                if resp.is_json {
                                                    status_badge(
                                                        ui,
                                                        &palette,
                                                        "JSON",
                                                        BadgeTone::Success,
                                                    );
                                                }
                                                let text = if view_mode == RespViewMode::Headers {
                                                    format_headers_lines(&resp.headers)
                                                } else {
                                                    resp.body_text.clone()
                                                };
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        copy_text_button(
                                                            ui,
                                                            state,
                                                            &text,
                                                            "复制内容",
                                                        );
                                                    },
                                                );
                                            });
                                        });
                                    hline(ui, &palette);
                                    let text = if view_mode == RespViewMode::Headers {
                                        format_headers_lines(&resp.headers)
                                    } else {
                                        resp.body_text.clone()
                                    };
                                    let resp_h = (ui.available_height() - 16.0).max(170.0);
                                    let lang = if view_mode == RespViewMode::Body && resp.is_json {
                                        "json"
                                    } else {
                                        "auto"
                                    };
                                    wb_bordered_panel_frame(&palette, palette.code_bg)
                                        .inner_margin(Margin::symmetric(10, 6))
                                        .show(ui, |ui| {
                                            egui::ScrollArea::both()
                                                .id_salt(("rep_resp_txt", shell_id))
                                                .min_scrolled_height(resp_h)
                                                .max_height(resp_h)
                                                .auto_shrink([false, false])
                                                .show(ui, |ui| {
                                                    let mut buf = text.as_str();
                                                    let mut layouter =
                                                        |ui: &egui::Ui, s: &str, wrap_w: f32| {
                                                            let job = highlight_code_layout_job(
                                                                &palette, s, lang, wrap_w, 12.0,
                                                            );
                                                            ui.fonts(|f| f.layout_job(job))
                                                        };
                                                    ui.add(
                                                        egui::TextEdit::multiline(&mut buf)
                                                            .font(egui::TextStyle::Monospace)
                                                            .text_color(palette.code_fg)
                                                            .frame(false)
                                                            .desired_width(f32::INFINITY)
                                                            .layouter(&mut layouter),
                                                    );
                                                });
                                        });
                                } else {
                                    Frame::NONE
                                        .fill(palette.code_bg)
                                        .inner_margin(Margin::symmetric(12, 12))
                                        .show(ui, |ui| {
                                            ui.set_min_width(ui.available_width());
                                            ui.set_min_height(ui.available_height().max(180.0));
                                            wb_empty_table_hint(
                                                ui,
                                                &palette,
                                                "等待响应 — 点击上方「发送」（或 Ctrl+Enter）发起请求",
                                            );
                                        });
                                }
                            });
                        },
                    );
                },
            );
        });

    if do_send {
        let st = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id);
        let url = st.url.trim().to_string();
        if url.is_empty() {
            st.error = Some("请输入请求地址".to_string());
            state.toast_warning("请输入请求地址");
        } else {
            st.error = None;
            let req = RepeaterRequest {
                shell_id: Some(shell_id.to_string()),
                method: st.method.clone(),
                url,
                headers: parse_headers_lines(&st.headers_text),
                body: st.body_text.clone(),
                follow_redirects: st.follow_redirects,
                use_shell_proxy: st.use_shell_proxy,
                timeout_ms: st.timeout_ms,
            };
            st.pending_send = Some(backend.repeater_send(req));
        }
    }
    if do_load_hist {
        let st = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id);
        if st.pending_history.is_none() {
            st.pending_history = Some(backend.repeater_history(Some(shell_id.to_string())));
        }
    }
    if do_clear_hist {
        state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id)
            .pending_clear = Some(backend.repeater_clear_history(Some(shell_id.to_string())));
    }
}
