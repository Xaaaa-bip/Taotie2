//! C# / .NET Framework / .NET Core tools page (info probe + module invoke).

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CSharpSubMode {
    Assembly,
    Module,
}

struct CSharpToolsState {
    sub_mode: CSharpSubMode,
    local_file_path: String,
    local_file_size: Option<u64>,
    module_name: String,
    method: String,
    command_args: String,
    extra_args_json: String,
    output: String,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending_plugin: Option<PendingResult<PluginExecuteResponse>>,
    pending_module: Option<PendingResult<Value>>,
}

impl Default for CSharpToolsState {
    fn default() -> Self {
        Self {
            sub_mode: CSharpSubMode::Assembly,
            local_file_path: String::new(),
            local_file_size: None,
            module_name: "info".to_string(),
            method: "basic".to_string(),
            command_args: String::new(),
            extra_args_json: "{}".to_string(),
            output: String::new(),
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending_plugin: None,
            pending_module: None,
        }
    }
}

pub fn render_csharp(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let refresh_req = take_tab_refresh(state, shell_id, WorkbenchTab::CSharpTools);
    let family = state
        .find_shell(shell_id)
        .and_then(|s| ws_family::family_for_runtime(&format!("{:?}", s.runtime)))
        .unwrap_or_else(|| ws_family::family(ws_family::FamilyId::CSharp));
    let info_plugin: &'static str = family.info_plugin_id();
    let module_plugin: &'static str = family.module_plugin_id();
    let modules: &[&str] = family.runtime_modules;
    let probe_label: &'static str = family.probe_label();

    let mut run_plugin: Option<(&'static str, Value, String)> = if refresh_req {
        Some((info_plugin, json!({}), info_plugin.to_string()))
    } else {
        None
    };
    let mut run_module: Option<(String, Value, String)> = None;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_plugin) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(resp) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&resp.result);
                    st.output = pretty_json(&resp.result);
                }
                Err(e) => {
                    let msg = format!(".NET 插件执行失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_module) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(val) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&val);
                    st.output = pretty_json(&val);
                }
                Err(e) => {
                    let msg = format!(".NET 模块执行失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }

    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let loading_now = {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.pending_plugin.is_some() || st.pending_module.is_some()
    };
    let ctrl_enter =
        !loading_now && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        let loading = st.pending_plugin.is_some() || st.pending_module.is_some();
        ui.horizontal(|ui| {
            if underline_tab(
                ui,
                &palette,
                "程序集执行",
                st.sub_mode == CSharpSubMode::Assembly,
            )
            .clicked()
            {
                st.sub_mode = CSharpSubMode::Assembly;
            }
            if underline_tab(
                ui,
                &palette,
                "模块调用",
                st.sub_mode == CSharpSubMode::Module,
            )
            .clicked()
            {
                st.sub_mode = CSharpSubMode::Module;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, probe_label))
                    .inner
                    .clicked()
                {
                    run_plugin = Some((info_plugin, json!({}), info_plugin.into()));
                }
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                }
            });
        });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.pending_plugin = None;
        st.pending_module = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 .NET 请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let split_spec = SplitPaneSpec::new(
        Id::new(("csharp_tools_split", shell_id)),
        0.34,
        240.0,
        260.0,
    );
    split_two_panes_resizable(
        ui,
        &palette,
        split_spec,
        state,
        |ui, state, avail_h| {
            render_left_config_pane(ui, &palette, ("cs_cfg_scroll", shell_id), avail_h, |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<CSharpToolsState>(shell_id);
                let loading = st.pending_plugin.is_some() || st.pending_module.is_some();

                match st.sub_mode {
                    CSharpSubMode::Assembly => {
                        ui.horizontal(|ui| {
                            if secondary_button(ui, &palette, "选择本地 .exe/.dll").clicked() {
                                if let Some(p) = rfd::FileDialog::new()
                                    .add_filter("PE Assembly", &["exe", "dll", "bin"])
                                    .pick_file()
                                {
                                    st.local_file_size =
                                        std::fs::metadata(&p).ok().map(|m| m.len());
                                    st.local_file_path = p.display().to_string();
                                }
                            }
                        });

                        render_compact_file_chip(
                            ui,
                            &palette,
                            &mut st.local_file_path,
                            &mut st.local_file_size,
                        );

                        let input_w = (ui.available_width() - 56.0).clamp(110.0, 320.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("参数:")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut st.command_args)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(input_w)
                                    .vertical_align(Align::Center)
                                    .hint_text("例如: -cmd \"whoami\""),
                            );
                        });

                        let exec_clicked = ui
                            .add_enabled_ui(!loading, |ui| {
                                primary_button(ui, &palette, "执行载荷")
                                    .on_hover_text("执行程序集载荷 (Ctrl+Enter)")
                            })
                            .inner
                            .clicked();
                        if exec_clicked || ctrl_enter {
                            let target_path = if !st.local_file_path.is_empty() {
                                Some(PathBuf::from(&st.local_file_path))
                            } else {
                                None
                            };
                            if let Some(path) = target_path {
                                match std::fs::read(&path) {
                                    Ok(bytes) => {
                                        st.local_file_size = Some(bytes.len() as u64);
                                        let b64 = base64::engine::general_purpose::STANDARD
                                            .encode(&bytes);
                                        let fname = path
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("assembly.dll");
                                        let meta = format!("{module_plugin} · peexec · {fname}");
                                        run_plugin = Some((
                                            module_plugin,
                                            json!({
                                                "module": "peexec",
                                                "method": "execute",
                                                "args": {
                                                    "name": fname,
                                                    "assemblyBytes": b64,
                                                    "args": st.command_args.trim(),
                                                }
                                            }),
                                            meta,
                                        ));
                                    }
                                    Err(e) => st.error = Some(format!("读取程序集失败: {e}")),
                                }
                            } else {
                                st.error = Some("请先选择本地程序集文件 (.exe/.dll)".to_string());
                            }
                        }
                    }
                    CSharpSubMode::Module => {
                        let input_w = (ui.available_width() - 88.0).clamp(110.0, 320.0);
                        egui::Grid::new(("cs_mod_grid", shell_id))
                            .num_columns(2)
                            .striped(false)
                            .min_col_width(72.0)
                            .spacing([8.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("模块名称:")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                egui::ComboBox::from_id_salt(("cs_mod", shell_id))
                                    .selected_text(&st.module_name)
                                    .width(input_w)
                                    .show_ui(ui, |ui| {
                                        for m in modules {
                                            ui.selectable_value(
                                                &mut st.module_name,
                                                (*m).to_string(),
                                                *m,
                                            );
                                        }
                                    });
                                ui.end_row();

                                ui.label(
                                    RichText::new("调用方法:")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut st.method)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(input_w)
                                        .vertical_align(Align::Center),
                                );
                                ui.end_row();
                            });

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("参数 JSON:")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ghost_button(ui, &palette, "JSON 格式化", false).clicked() {
                                    format_json_in_place(&mut st.extra_args_json, &mut st.error);
                                }
                            });
                        });

                        let editor_h = (avail_h - 190.0).clamp(120.0, 320.0);
                        let json_id = format!("cs_args_{shell_id}");
                        numbered_workbench_code_area_with_lang(
                            ui,
                            &palette,
                            &json_id,
                            &mut st.extra_args_json,
                            CodeLang::Json,
                            true,
                            editor_h,
                        );

                        let mut trigger_plugin = ctrl_enter;
                        let mut trigger_direct = false;
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled_ui(!loading, |ui| {
                                    primary_button(ui, &palette, &format!("调用 {module_plugin}"))
                                        .on_hover_text(format!("调用 {module_plugin} (Ctrl+Enter)"))
                                })
                                .inner
                                .clicked()
                            {
                                trigger_plugin = true;
                            }
                            if ui
                                .add_enabled_ui(!loading, |ui| {
                                    secondary_button(ui, &palette, "直接调用")
                                })
                                .inner
                                .clicked()
                            {
                                trigger_direct = true;
                            }
                        });
                        if trigger_plugin {
                            match parse_json_object(&st.extra_args_json) {
                                Ok(args_val) => {
                                    st.error = None;
                                    let mod_name = st.module_name.trim().to_string();
                                    let method = st.method.trim().to_string();
                                    let meta = format!("{module_plugin} · {mod_name}.{method}");
                                    run_plugin = Some((
                                        module_plugin,
                                        json!({
                                            "module": mod_name,
                                            "method": method,
                                            "args": args_val,
                                        }),
                                        meta,
                                    ));
                                }
                                Err(e) => st.error = Some(e),
                            }
                        } else if trigger_direct {
                            match parse_json_object(&st.extra_args_json) {
                                Ok(args_val) => {
                                    st.error = None;
                                    let mod_name = st.module_name.trim().to_string();
                                    let method = st.method.trim().to_string();
                                    let meta = format!("{mod_name}.{method}");
                                    run_module = Some((
                                        mod_name,
                                        build_module_params(&method, args_val),
                                        meta,
                                    ));
                                }
                                Err(e) => st.error = Some(e),
                            }
                        }
                    }
                }
            });
        },
        |ui, state, avail_h| {
            let (mut out, mut err, loading, tid, elapsed_ms, meta) = {
                let st = state
                    .workbench_store
                    .get_or_default::<CSharpToolsState>(shell_id);
                (
                    std::mem::take(&mut st.output),
                    st.error.take(),
                    st.pending_plugin.is_some() || st.pending_module.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                )
            };
            let id_salt = format!("cs_out_{shell_id}");
            render_right_output_pane(
                ui,
                &palette,
                state,
                &id_salt,
                ".NET 执行结果",
                loading,
                tid.as_deref(),
                elapsed_ms,
                meta.as_deref(),
                avail_h,
                &mut out,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<CSharpToolsState>(shell_id);
            st.output = out;
            st.error = err;
        },
    );

    if let Some((pid, params, meta)) = run_plugin {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.last_meta = Some(meta);
        st.started_at = Some(Instant::now());
        st.pending_plugin = Some(backend.execute_plugin(shell_id, pid, params));
    } else if let Some((module, params, meta)) = run_module {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.last_meta = Some(meta);
        st.started_at = Some(Instant::now());
        st.pending_module = Some(backend.invoke_module(shell_id, module, params));
    }
}
