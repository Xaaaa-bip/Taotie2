//! Global (non-target) pages for `apps/ws-desktop`.

pub mod about;
pub mod audit_tasks;
pub mod generator;
pub mod home;
pub mod mcp;
pub mod plugins;
pub mod profiles;
pub mod settings;

use egui::text::LayoutJob;
use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};

use crate::backend::{TaskState, TaskStatus};
pub(super) use crate::ui::components::{
    build_syntax_layout_job, detect_code_lang, hline, paint_table_cell_bg, set_table_hovered_row,
    sort_header_button, table_hovered_row as get_table_hovered_row, vline, CodeLang,
};
use crate::ui::components::{copy_to_clipboard, status_badge, toolbar_strip, BadgeTone};
use crate::ui::state::{DesktopAppState, PageKind, UiEvent};
use crate::ui::theme::{self, metrics, Palette};

/// Render an authenticated central-workspace global page.
pub fn render(ui: &mut Ui, page: PageKind, state: &mut DesktopAppState) {
    match page {
        PageKind::Home => home::render(ui, state),
        PageKind::Generator => generator::render(ui, state),
        PageKind::Profiles => profiles::render(ui, state),
        PageKind::Mcp => mcp::render(ui, state),
        PageKind::Plugins => plugins::render(ui, state),
        PageKind::AuditTasks => audit_tasks::render(ui, state),
        PageKind::Settings => settings::render(ui, state),
        PageKind::About => about::render(ui, state),
    }
}

pub(super) fn take_page_state<T: Default + Send + 'static>(
    state: &mut DesktopAppState,
    key: &str,
) -> T {
    std::mem::take(state.pages_store.get_or_default::<T>(key))
}

pub(super) fn save_page_state<T: Default + Send + 'static>(
    state: &mut DesktopAppState,
    key: &str,
    val: T,
) {
    *state.pages_store.get_or_default::<T>(key) = val;
}

pub(super) fn copy_with_toast(state: &mut DesktopAppState, text: impl Into<String>) {
    state.emit_event(UiEvent::CopyText(text.into()));
}

/// Flat desktop page toolbar strip (`bg_surface`) anchored by a `1px` bottom hairline.
pub(super) fn compact_toolbar(ui: &mut Ui, palette: &Palette, add_contents: impl FnOnce(&mut Ui)) {
    toolbar_strip(ui, palette, metrics::TOOLBAR_H, add_contents);
}

/// Renders left and right controls on one line when wide enough, or cleanly stacked
/// on two wrapped rows when narrow (e.g., when a side drawer is open) to avoid overlap.
pub(super) fn responsive_bar(
    ui: &mut Ui,
    wide_threshold: f32,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui),
) {
    if ui.available_width() >= wide_threshold {
        ui.horizontal(|ui| {
            left(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.horizontal(right);
            });
        });
    } else {
        ui.vertical(|ui| {
            ui.horizontal_wrapped(left);
            ui.horizontal_wrapped(right);
        });
    }
}

/// Flush bottom detail strip anchored by a crisp `1px` top structural hairline.
pub(super) fn bottom_detail_bar(
    ui: &mut Ui,
    palette: &Palette,
    add_contents: impl FnOnce(&mut Ui),
) {
    hline(ui, palette);
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, add_contents);
}

fn truncated_rich_text(palette: &Palette, text: &str, monospace: bool) -> RichText {
    let rt = RichText::new(text).color(palette.text_primary);
    if monospace {
        rt.font(egui::FontId::monospace(metrics::FONT_MD))
    } else {
        rt.size(metrics::FONT_MD)
    }
}

/// Truncated cell label leaving click handling to a full-cell interaction rect underneath.
pub(super) fn truncated_text(
    ui: &mut Ui,
    palette: &Palette,
    text: &str,
    monospace: bool,
    _selected: bool,
) -> egui::Response {
    let rt = truncated_rich_text(palette, text, monospace);
    ui.add(egui::Label::new(rt).truncate())
}

/// Detect standard `Ctrl+F` / `Cmd+F` search focus shortcut inside standalone tool windows.
pub(super) fn ctrl_f_pressed(ui: &Ui) -> bool {
    ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F))
}

/// Filter input with fixed right-side `18px` clear slot and optional programmatic focus request.
pub(super) fn search_input_focusable(
    ui: &mut Ui,
    query: &mut String,
    width: f32,
    hint: &str,
    request_focus: bool,
) -> bool {
    const CLEAR_SLOT_W: f32 = 18.0;
    const GAP_W: f32 = 2.0;

    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP_W;
        let input_w = (width - CLEAR_SLOT_W - GAP_W).max(84.0);
        let resp = ui.add_sized(
            [input_w, metrics::CONTROL_H],
            egui::TextEdit::singleline(query).hint_text(hint),
        );
        if request_focus {
            resp.request_focus();
        }
        if resp.changed() {
            changed = true;
        }
        let (slot_rect, slot_resp) = ui.allocate_exact_size(
            egui::vec2(CLEAR_SLOT_W, metrics::CONTROL_H),
            if query.is_empty() {
                egui::Sense::hover()
            } else {
                egui::Sense::click()
            },
        );
        if !query.is_empty() {
            if ui.is_rect_visible(slot_rect) {
                let palette = theme::palette(if ui.visuals().dark_mode {
                    theme::ThemeMode::Dark
                } else {
                    theme::ThemeMode::Light
                });
                if slot_resp.hovered() {
                    ui.painter().rect_filled(
                        slot_rect.shrink(1.0),
                        CornerRadius::same(metrics::RADIUS_CTRL),
                        palette.bg_hover,
                    );
                }
                let fg = if slot_resp.hovered() {
                    palette.text_primary
                } else {
                    palette.text_muted
                };
                ui.painter().text(
                    slot_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "×",
                    egui::FontId::proportional(metrics::FONT_MD),
                    fg,
                );
            }
            if slot_resp.on_hover_text("清除筛选").clicked() {
                query.clear();
                changed = true;
            }
        }
    });
    changed
}

/// Filter input with inline clear `×` button.
pub(super) fn search_input_with_clear(
    ui: &mut Ui,
    query: &mut String,
    width: f32,
    hint: &str,
) -> bool {
    search_input_focusable(ui, query, width, hint, false)
}

/// Smartly middle-truncate long filesystem paths keeping drive/root prefix and tail filename.
pub(super) fn middle_truncate_path(path: &str, max_chars: usize) -> String {
    let total = path.chars().count();
    if total <= max_chars || max_chars < 12 {
        return path.to_string();
    }
    let keep_head = (max_chars / 3).clamp(6, 22);
    let keep_tail = max_chars.saturating_sub(keep_head + 3);
    let head: String = path.chars().take(keep_head).collect();
    let tail: String = path.chars().skip(total.saturating_sub(keep_tail)).collect();
    format!("{head}...{tail}")
}

/// Desktop-style flat tab strip button delegating to `components::underline_tab`.
pub(super) fn desktop_tab_button(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    active: bool,
) -> egui::Response {
    crate::ui::components::underline_tab(ui, palette, label, active)
}

/// Container frame for data tables (`bg_surface`, `1px` border, inset radius).
pub(super) fn bordered_table_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_INSET))
}

pub(super) struct CodeAreaSpec<'a> {
    pub id_salt: &'a str,
    pub title: &'a str,
    pub editable: bool,
    pub show_copy: bool,
    pub max_height: f32,
    pub lang: CodeLang,
    pub wrap: bool,
}

/// Line-numbered, syntax-highlighted code/YAML viewer & editor adapted to dark/light `Palette`.
/// Uses a non-wrapping `LayoutJob` (`wrap = false`) or visual-row-synced wrapping (`wrap = true`).
pub(super) fn numbered_code_area(
    ui: &mut Ui,
    palette: &Palette,
    spec: CodeAreaSpec<'_>,
    text: &mut String,
    right_extra: impl FnOnce(&mut Ui),
) -> bool {
    let mut changed = false;
    let mono_size = egui::TextStyle::Monospace.resolve(ui.style()).size;
    let mono_font = egui::FontId::monospace(mono_size);
    let char_w = (mono_size * 0.65).max(7.0);
    let viewport_w = ui.available_width();
    let line_count = text.split('\n').count().max(1);
    let max_chars = text
        .split('\n')
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0);
    let line_digits = line_count.to_string().len().max(2);
    let gutter_w = (line_digits as f32 * char_w + 16.0).max(34.0);
    let min_editor_w = (viewport_w - gutter_w - 32.0).max(220.0);
    let unwrapped_w = (max_chars as f32 * char_w + 48.0).max(min_editor_w);
    let wrap_width = if spec.wrap {
        (min_editor_w - 8.0).max(160.0)
    } else {
        f32::INFINITY
    };

    let gutter_text = if spec.wrap {
        let mut out = Vec::new();
        for (idx, line) in text.split('\n').enumerate() {
            let line_no = idx + 1;
            let mut ljob = LayoutJob::simple(
                line.to_owned(),
                mono_font.clone(),
                palette.code_fg,
                wrap_width,
            );
            ljob.wrap.max_width = wrap_width;
            let rows = ui.fonts(|f| f.layout_job(ljob)).rows.len().max(1);
            out.push(format!("{line_no:>line_digits$}"));
            for _ in 1..rows {
                out.push(" ".repeat(line_digits));
            }
        }
        out.join("\n")
    } else {
        (1..=line_count)
            .map(|n| format!("{n:>line_digits$}"))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let mut gutter_job = LayoutJob::simple(
        gutter_text,
        mono_font.clone(),
        palette.text_muted,
        f32::INFINITY,
    );
    gutter_job.wrap.max_width = f32::INFINITY;

    let pal_copy = *palette;
    let lang = spec.lang;
    let mut layouter = move |ui: &Ui, buf: &str, _wrap_width: f32| {
        let job = build_syntax_layout_job(buf, lang, mono_font.clone(), &pal_copy, wrap_width);
        ui.fonts(|f| f.layout_job(job))
    };

    Frame::NONE
        .fill(palette.code_bg)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .show(ui, |ui| {
            if !spec.title.is_empty() || spec.show_copy {
                Frame::NONE
                    .fill(palette.bg_elevated)
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if !spec.title.is_empty() {
                                ui.label(
                                    RichText::new(spec.title)
                                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.text_primary),
                                );
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if spec.show_copy && ui.small_button("复制").clicked() {
                                    copy_to_clipboard(ui.ctx(), text);
                                }
                                right_extra(ui);
                            });
                        });
                    });
                hline(ui, palette);
            }

            let scroll = if spec.wrap {
                egui::ScrollArea::vertical()
            } else {
                egui::ScrollArea::both()
            };
            let editor_w = if spec.wrap { wrap_width } else { unwrapped_w };
            scroll
                .id_salt(spec.id_salt)
                .max_height(spec.max_height)
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal_top(|ui| {
                        let start_y = ui.cursor().min.y;
                        let gutter_alloc = ui.allocate_ui_with_layout(
                            egui::vec2(gutter_w, 0.0),
                            Layout::top_down(Align::RIGHT),
                            |ui| {
                                ui.add_space(2.0);
                                ui.add(egui::Label::new(gutter_job).selectable(false));
                            },
                        );
                        ui.add_space(8.0);
                        let sep_x = gutter_alloc.response.rect.right() + 4.0;
                        let ed_resp = if spec.editable {
                            let r = ui.add(
                                egui::TextEdit::multiline(text)
                                    .layouter(&mut layouter)
                                    .text_color(palette.code_fg)
                                    .code_editor()
                                    .font(egui::TextStyle::Monospace)
                                    .frame(false)
                                    .desired_width(editor_w)
                                    .desired_rows(12),
                            );
                            if r.changed() {
                                changed = true;
                            }
                            r
                        } else {
                            let mut read_buf = text.as_str();
                            ui.add(
                                egui::TextEdit::multiline(&mut read_buf)
                                    .layouter(&mut layouter)
                                    .text_color(palette.code_fg)
                                    .font(egui::TextStyle::Monospace)
                                    .frame(false)
                                    .desired_width(editor_w),
                            )
                        };
                        if !spec.wrap {
                            ui.add_space(24.0);
                        }
                        let bottom_y = gutter_alloc
                            .response
                            .rect
                            .bottom()
                            .max(ed_resp.rect.bottom());
                        ui.painter().line_segment(
                            [egui::pos2(sep_x, start_y), egui::pos2(sep_x, bottom_y)],
                            Stroke::new(metrics::STROKE_UI, palette.divider),
                        );
                    });
                    ui.add_space(6.0);
                });
        });

    changed
}

pub(super) fn task_progress_fraction(task: &TaskStatus) -> Option<f32> {
    match task.progress_total {
        Some(total) if total > 0 => {
            Some((task.progress_done as f32 / total as f32).clamp(0.0, 1.0))
        }
        _ => match task.state {
            TaskState::Done => Some(1.0),
            _ => None,
        },
    }
}

pub(super) fn task_state_label(st: TaskState) -> &'static str {
    match st {
        TaskState::Queued => "排队中",
        TaskState::Running => "运行中",
        TaskState::Done => "已完成",
        TaskState::Failed => "失败",
        TaskState::Cancelled => "已取消",
    }
}

pub(super) fn task_state_tone(st: TaskState) -> BadgeTone {
    match st {
        TaskState::Queued => BadgeTone::Neutral,
        TaskState::Running => BadgeTone::Info,
        TaskState::Done => BadgeTone::Success,
        TaskState::Failed => BadgeTone::Danger,
        TaskState::Cancelled => BadgeTone::Warning,
    }
}

pub(super) fn task_state_badge(ui: &mut Ui, palette: &Palette, st: TaskState) {
    status_badge(ui, palette, task_state_label(st), task_state_tone(st));
}

pub(super) fn format_audit_ts(ts: &str) -> String {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts.trim()) {
        dt.with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    } else {
        ts.trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::BackendHandle;
    use crate::ui::theme::ThemeMode;

    #[test]
    fn task_progress_fraction_computes_bounds() {
        let mut t = TaskStatus {
            id: "t1".into(),
            kind: "scan".into(),
            shell_id: None,
            state: TaskState::Running,
            created_at_ms: 0,
            finished_at_ms: None,
            progress_done: 5,
            progress_total: Some(10),
            message: String::new(),
            pages: 1,
            total_chars: 0,
            error: None,
            preview: None,
        };
        assert_eq!(task_progress_fraction(&t), Some(0.5));

        t.progress_done = 25;
        assert_eq!(task_progress_fraction(&t), Some(1.0));

        t.progress_total = None;
        assert_eq!(task_progress_fraction(&t), None);

        t.state = TaskState::Done;
        assert_eq!(task_progress_fraction(&t), Some(1.0));
    }

    #[test]
    fn headless_render_all_global_pages_dark_and_light_without_panic() {
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let sample = backend
            .sample_c2_profiles()
            .into_iter()
            .next()
            .expect("sample c2 profile");
        let saved = backend
            .save_c2_profile(sample.name.clone(), sample.body)
            .wait_blocking()
            .expect("save sample c2 profile");
        assert!(saved.valid);

        let mut state = DesktopAppState::new(backend);
        state.health = Some(state.backend.health().wait_blocking().expect("health"));
        state.c2_profiles = state
            .backend
            .list_available_c2_profiles()
            .wait_blocking()
            .expect("list c2 profiles");

        let ctx = egui::Context::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };

        let pages = [
            PageKind::Home,
            PageKind::Generator,
            PageKind::Profiles,
            PageKind::Mcp,
            PageKind::Plugins,
            PageKind::AuditTasks,
            PageKind::Settings,
            PageKind::About,
        ];

        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            state.theme = theme;
            crate::ui::theme::apply_theme(&ctx, theme);
            for page in pages {
                for _ in 0..3 {
                    let _ = ctx.run(raw_input.clone(), |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            render(ui, page, &mut state);
                        });
                    });
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
        }
    }

    #[test]
    fn headless_narrow_home_and_non_wrapping_code_area_align() {
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut state = DesktopAppState::new(backend);
        state.theme = ThemeMode::Light;

        let ctx = egui::Context::default();
        crate::ui::theme::apply_theme(&ctx, ThemeMode::Light);

        let narrow_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 720.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(narrow_input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, PageKind::Home, &mut state);
            });
        });

        let long_line = "Object cls = Class.forName(\"java.net.URLClassLoader\").getConstructor(java.net.URL[].class, ClassLoader.class).newInstance();";
        let mut sample = format!("<%\n{long_line}\n{long_line}\n%>");
        let mut measured_rows = 0usize;
        let _ = ctx.run(narrow_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(300.0);
                let pal = state.palette();
                numbered_code_area(
                    ui,
                    &pal,
                    CodeAreaSpec {
                        id_salt: "test_nowrap",
                        title: "test",
                        editable: true,
                        show_copy: false,
                        max_height: 180.0,
                        lang: CodeLang::CStyle,
                        wrap: false,
                    },
                    &mut sample,
                    |_| {},
                );
                let mono = egui::TextStyle::Monospace.resolve(ui.style());
                let mut job =
                    egui::text::LayoutJob::simple(sample.clone(), mono, pal.code_fg, f32::INFINITY);
                job.wrap.max_width = f32::INFINITY;
                let galley = ui.fonts(|f| f.layout_job(job));
                measured_rows = galley.rows.len();
            });
        });
        assert_eq!(measured_rows, 4, "long lines must not soft-wrap");
    }

    #[test]
    fn online_unknown_latency_never_displays_zero_ms_in_home() {
        use crate::backend::{
            BasicInfo, ChunkConfig, ProxyConfig, PublicShellProfile, RuntimeKind, ServerMode,
            ShellAuth, ShellProfile, TextEncoding, Timeouts,
        };
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut state = DesktopAppState::new(backend);
        let profile = ShellProfile {
            id: "s1".into(),
            url: "http://127.0.0.1:8080/wsnext_test.jsp".into(),
            runtime: RuntimeKind::Java,
            server_mode: ServerMode::Mini,
            payload: "wsnext".into(),
            cryption: "xor".into(),
            encoding: TextEncoding::Auto,
            auth: ShellAuth::default(),
            headers: Vec::new(),
            req_left: String::new(),
            req_right: String::new(),
            c2_profile: String::new(),
            proxy: ProxyConfig::default(),
            timeouts: Timeouts::default(),
            chunk: ChunkConfig::default(),
            err_retry_num: 0,
            remark: "local tomcat".into(),
            note: String::new(),
            env: Default::default(),
            extras: serde_json::Value::Null,
        };
        state
            .shells
            .push(PublicShellProfile::from_profile(&profile));
        state.selected_shell_id = Some("s1".into());
        state.mark_shell_online(
            "s1",
            Some(BasicInfo {
                os: "Windows 11".into(),
                user: "nox".into(),
                arch: "64".into(),
                hostname: "HOST1".into(),
            }),
            None,
        );

        let ctx = egui::Context::default();
        crate::ui::theme::apply_theme(&ctx, ThemeMode::Dark);
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };

        let mut texts_unknown = Vec::new();
        let out = ctx.run(raw_input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, PageKind::Home, &mut state);
            });
        });
        for clipped in out.shapes {
            if let egui::epaint::Shape::Text(t) = clipped.shape {
                texts_unknown.push(t.galley.text().to_string());
            }
        }
        assert!(
            !texts_unknown.iter().any(|s| s.contains("0 ms")),
            "unknown latency must never show 0 ms; got {:?}",
            texts_unknown
        );

        state.mark_shell_online("s1", None, Some(42));
        let mut texts_measured = Vec::new();
        let out2 = ctx.run(raw_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, PageKind::Home, &mut state);
            });
        });
        for clipped in out2.shapes {
            if let egui::epaint::Shape::Text(t) = clipped.shape {
                texts_measured.push(t.galley.text().to_string());
            }
        }
        assert!(
            texts_measured.iter().any(|s| s.contains("42 ms")),
            "measured latency 42 ms must render in home; got {:?}",
            texts_measured
        );

        state.mark_shell_online(
            "s1",
            Some(BasicInfo {
                os: String::new(),
                user: String::new(),
                arch: String::new(),
                hostname: String::new(),
            }),
            Some(88),
        );
        let mut texts_empty_info = Vec::new();
        let raw_input3 = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let out3 = ctx.run(raw_input3, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, PageKind::Home, &mut state);
            });
        });
        for clipped in out3.shapes {
            if let egui::epaint::Shape::Text(t) = clipped.shape {
                texts_empty_info.push(t.galley.text().to_string());
            }
        }
        assert!(
            !texts_empty_info.iter().any(|s| s.contains("- / - / - / -")),
            "empty BasicInfo must never render placeholder dashes; got {:?}",
            texts_empty_info
        );
        assert!(
            !texts_empty_info
                .iter()
                .any(|s| s == "进入工作台" || s == "工作台快捷入口"),
            "main table must not show SaaS bottom preview/shortcut card; got {:?}",
            texts_empty_info
        );
        assert!(
            texts_empty_info.iter().any(|s| s == "local tomcat"),
            "full-bleed table must render real target remark; got {:?}",
            texts_empty_info
        );
    }

    #[test]
    fn path_truncation_and_syntax_highlight_work_in_dark_and_light() {
        let long = r"C:\Users\nox\.gemini\antigravity-cli\brain\13e23658-6443-4709-81bb-42cfb8578e21\scratch\demo_appdata\ws-next\data.db";
        let short = middle_truncate_path(long, 48);
        assert!(short.chars().count() <= 48);
        assert!(short.contains("..."));
        assert!(short.ends_with("data.db"));

        let cjk = "C:\\测试目录\\很长很长的子目录名\\工作区数据\\ws-next\\data.db";
        let short_cjk = middle_truncate_path(cjk, 26);
        assert!(short_cjk.chars().count() <= 26);
        assert!(short_cjk.ends_with("data.db"));

        assert_eq!(detect_code_lang("server.jsp"), CodeLang::CStyle);
        assert_eq!(detect_code_lang("default.yaml"), CodeLang::Yaml);
        assert_eq!(detect_code_lang("schema.json"), CodeLang::Json);

        let font = egui::FontId::new(metrics::FONT_SM, egui::FontFamily::Monospace);
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let pal = crate::ui::theme::palette(mode);
            let j1 = build_syntax_layout_job(
                "<%@ page %><% String x = \"ok\"; // comment %>",
                CodeLang::CStyle,
                font.clone(),
                &pal,
                f32::INFINITY,
            );
            assert!(j1.sections.len() >= 3);
            let j2 = build_syntax_layout_job(
                "name: demo\nrequest:\n  requestBody: \"@@@CHANNEL\"",
                CodeLang::Yaml,
                font.clone(),
                &pal,
                f32::INFINITY,
            );
            assert!(j2.sections.len() >= 4);
            let j3 = build_syntax_layout_job(
                "{\"method\": \"tools/call\", \"count\": 2, \"ok\": true}",
                CodeLang::Json,
                font.clone(),
                &pal,
                f32::INFINITY,
            );
            assert!(j3.sections.len() >= 5);
        }
    }
}
