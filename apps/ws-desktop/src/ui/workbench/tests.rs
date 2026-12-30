use serde_json::json;

use crate::backend::{AuditEntry, BackendHandle, FileEntry, PublicShellProfile, ShellProfile};
use crate::ui::state::{DesktopAppState, WorkbenchDomain, WorkbenchTab};
use crate::ui::theme::ThemeMode;
use crate::ui::workbench::audit::filter_audit_entries;
use crate::ui::workbench::common::{
    build_module_params, extract_task_id, format_endpoint, parse_host_port, parse_json_object,
    parse_kv_entries,
};
use crate::ui::workbench::database::extract_table;
use crate::ui::workbench::file_manager::{
    breadcrumb_segments, build_disk_tree, parent_remote_path,
};
use crate::ui::workbench::network::parse_netstat_rows;
use crate::ui::workbench::post_ex::{inspect_coff_header, inspect_pe_header};
use crate::ui::workbench::repeater::{build_line_diff_summary, parse_headers_lines};
use crate::ui::workbench::task_manager::parse_processes;
use crate::ui::workbench::{base_info, cmd_exec, file_manager, interactive_shell, render};

#[test]
fn parse_host_port_handles_ipv4_ipv6_and_default_host() {
    assert_eq!(
        parse_host_port("127.0.0.1:1080", false).unwrap(),
        ("127.0.0.1".to_string(), 1080)
    );
    assert_eq!(
        parse_host_port(":8080", true).unwrap(),
        ("127.0.0.1".to_string(), 8080)
    );
    assert!(parse_host_port(":8080", false).is_err());
    assert_eq!(
        parse_host_port("[::1]:9050", false).unwrap(),
        ("::1".to_string(), 9050)
    );
    assert!(parse_host_port("127.0.0.1:0", false).is_err());
    assert!(parse_host_port("127.0.0.1:abc", false).is_err());
}

#[test]
fn format_endpoint_brackets_ipv6() {
    assert_eq!(format_endpoint("::1", 1080), "[::1]:1080");
    assert_eq!(format_endpoint("", 0), "-");
    assert_eq!(format_endpoint("10.0.0.2", 3306), "10.0.0.2:3306");
}

#[test]
fn module_params_and_json_parsing_work() {
    let args = parse_json_object(r#"{"sql":"SELECT 1"}"#).unwrap();
    let built = build_module_params("query", args);
    assert_eq!(built["method"], "query");
    assert_eq!(built["args"]["sql"], "SELECT 1");
    assert!(parse_json_object("[1,2,3]").is_err());
}

#[test]
fn repeater_headers_and_diff_work() {
    let headers = parse_headers_lines("Host: example.com\n\nX-Test: a:b\nInvalidLine");
    assert_eq!(
        headers,
        vec![
            ("Host".to_string(), "example.com".to_string()),
            ("X-Test".to_string(), "a:b".to_string())
        ]
    );
    let diff_same = build_line_diff_summary("a\nb", "a\nb");
    assert!(diff_same.contains("无差异"));
    let diff_chg = build_line_diff_summary("a\nb", "a\nc");
    assert!(diff_chg.contains("- L2: b"));
    assert!(diff_chg.contains("+ L2: c"));
}

#[test]
fn audit_filter_matches_actor_action_result_and_detail() {
    let entries = vec![
        AuditEntry {
            id: 1,
            ts: "2026-12-21T00:00:00Z".into(),
            actor: "admin".into(),
            shell_id: Some("s1".into()),
            action: "shell.cmd".into(),
            params_digest: None,
            result_status: "ok".into(),
            detail: Some("whoami".into()),
        },
        AuditEntry {
            id: 2,
            ts: "2026-12-21T00:01:00Z".into(),
            actor: "op".into(),
            shell_id: Some("s1".into()),
            action: "file.delete".into(),
            params_digest: None,
            result_status: "error".into(),
            detail: Some("permission denied".into()),
        },
    ];
    assert_eq!(filter_audit_entries(&entries, "whoami").len(), 1);
    assert_eq!(filter_audit_entries(&entries, "error").len(), 1);
    assert_eq!(filter_audit_entries(&entries, "").len(), 2);
}

#[test]
fn coff_pe_header_and_task_id_detection() {
    assert_eq!(
        inspect_coff_header(&[0x64, 0x86, 0x00]),
        "COFF x64 (0x8664)"
    );
    assert_eq!(
        inspect_coff_header(&[0x4c, 0x01, 0x00]),
        "COFF x86 (0x014c)"
    );
    assert_eq!(inspect_pe_header(&[0x4d, 0x5a, 0x90]), "MZ/PE");
    assert_eq!(
        extract_task_id(&json!({ "task_id": "task-123" })),
        Some("task-123".to_string())
    );
    assert_eq!(extract_task_id(&json!({ "ok": true })), None);
}

#[test]
fn all_20_workbench_tabs_are_grouped_and_domain_mapped_without_duplication() {
    assert_eq!(WorkbenchTab::ALL.len(), 26);
    assert_eq!(WorkbenchDomain::ALL.len(), 5);
    let domain_count: usize = WorkbenchDomain::ALL.iter().map(|d| d.tabs().len()).sum();
    assert_eq!(domain_count, 26);
    let grouped_count: usize = WorkbenchTab::GROUPS
        .iter()
        .map(|(_, tabs)| tabs.len())
        .sum();
    assert_eq!(grouped_count, 26);
    let mut seen = std::collections::HashSet::new();
    for &t in WorkbenchTab::ALL {
        assert!(seen.insert(t), "duplicate tab in ALL: {:?}", t);
        let d = t.domain();
        assert!(
            d.tabs().contains(&t),
            "tab {:?} must belong to domain {:?}",
            t,
            d
        );
    }
}

#[test]
fn file_manager_disk_tree_and_netstat_parser_work() {
    let mut expanded = std::collections::BTreeSet::new();
    expanded.insert("/".to_string());
    expanded.insert("/var".to_string());
    let visited = vec!["/".to_string(), "/var/www/html".to_string()];
    let entries = vec![FileEntry {
        name: "bin".into(),
        path: "/bin".into(),
        is_dir: true,
        size: 0,
        ..Default::default()
    }];
    let nodes = build_disk_tree(&["/", "C:\\"], &visited, "/var/www", &entries, &expanded);
    assert!(nodes.iter().any(|n| n.full_path == "/bin" && n.depth == 1));
    assert!(nodes
        .iter()
        .any(|n| n.full_path == "/var/www" && n.depth == 2));

    let raw_win = "  TCP    0.0.0.0:8080           0.0.0.0:0              LISTENING\n  TCP    127.0.0.1:8080         127.0.0.1:51234        ESTABLISHED";
    let parsed_win = parse_netstat_rows(raw_win);
    assert_eq!(parsed_win.len(), 2);
    assert_eq!(
        parsed_win[0],
        ["TCP", "0.0.0.0:8080", "0.0.0.0:0", "LISTENING"]
    );
    assert_eq!(parsed_win[1][3], "ESTABLISHED");

    let raw_lnx = "tcp        0      0 0.0.0.0:22              0.0.0.0:*               LISTEN";
    let parsed_lnx = parse_netstat_rows(raw_lnx);
    assert_eq!(parsed_lnx.len(), 1);
    assert_eq!(parsed_lnx[0], ["tcp", "0.0.0.0:22", "0.0.0.0:*", "LISTEN"]);
}

#[test]
fn file_manager_path_navigation_helpers_work() {
    assert_eq!(parent_remote_path("/var/log/nginx"), "/var/log");
    assert_eq!(parent_remote_path("/var"), "/");
    assert_eq!(parent_remote_path(r"C:\Windows\System32"), r"C:\Windows");
    let segs = breadcrumb_segments("/var/www/html");
    assert_eq!(
        segs,
        vec![
            ("/".into(), "/".into()),
            ("var".into(), "/var".into()),
            ("www".into(), "/var/www".into()),
            ("html".into(), "/var/www/html".into()),
        ]
    );
}

#[test]
fn database_table_and_process_parsers_work() {
    let db = json!({
        "columns": ["id", "name"],
        "rows": [[1, "alice"], [2, "bob"]]
    });
    let (cols, rows) = extract_table(&db).unwrap();
    assert_eq!(cols, vec!["id", "name"]);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0], vec!["1", "alice"]);

    let procs = json!({
        "processes": [
            { "pid": 100, "ppid": 1, "name": "java", "user": "root", "cmd": "catalina.sh" }
        ]
    });
    let parsed = parse_processes(&procs);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].pid, "100");
    assert_eq!(parsed[0].name, "java");
}

#[test]
fn all_20_workbench_tabs_render_headless_without_panic() {
    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    let profile = ShellProfile {
        id: "smoke-shell-1".to_string(),
        url: "http://127.0.0.1:8080/wsnext_test.jsp".to_string(),
        payload: "wsnext".to_string(),
        cryption: "aes-gcm".to_string(),
        remark: "tomcat-local".to_string(),
        ..ShellProfile::default()
    };
    state
        .shells
        .push(PublicShellProfile::from_profile(&profile));

    let ctx = egui::Context::default();
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        state.theme = mode;
        for &tab in WorkbenchTab::ALL {
            let mut active = tab;
            for _frame in 0..2 {
                let _ = ctx.run(Default::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render(ui, "smoke-shell-1", &mut active, &mut state);
                    });
                });
                state.poll_backend();
            }
            assert_eq!(active, tab);
        }
    }
}

#[test]
fn singleline_enter_submits_cmd_exec_despite_surrender_focus() {
    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    let profile = ShellProfile {
        id: "enter-shell".to_string(),
        url: "http://127.0.0.1:8080/wsnext_test.jsp".to_string(),
        ..ShellProfile::default()
    };
    state
        .shells
        .push(PublicShellProfile::from_profile(&profile));

    let ctx = egui::Context::default();
    let input_id = egui::Id::new(("cmd_exec_input", "enter-shell"));

    // Frame 1: render once so TextEdit widget exists and gains focus
    let _ = ctx.run(Default::default(), |ctx| {
        ctx.memory_mut(|m| m.request_focus(input_id));
        egui::CentralPanel::default().show(ctx, |ui| {
            cmd_exec::render(ui, "enter-shell", &mut state);
        });
    });

    // Frame 2: type "whoami" and press Enter in the focused singleline TextEdit
    let raw = egui::RawInput {
        events: vec![
            egui::Event::Text("whoami".to_string()),
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..Default::default()
    };
    let _ = ctx.run(raw, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            cmd_exec::render(ui, "enter-shell", &mut state);
        });
    });

    // Poll backend error (in-memory backend is unauthenticated, so pending completes with error)
    // and verify a later frame confirms the command was submitted. Poll with a deadline so
    // loaded CI runners do not race the in-memory backend worker thread.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < deadline
        && !state
            .logs
            .iter()
            .any(|l| l.message.contains("命令执行失败"))
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                cmd_exec::render(ui, "enter-shell", &mut state);
            });
        });
    }
    assert!(
        state
            .logs
            .iter()
            .any(|l| l.message.contains("命令执行失败")),
        "expected Enter key on singleline TextEdit to trigger exec_cmd"
    );
}

fn collect_text_shapes(
    shape: &egui::epaint::Shape,
    clip: egui::Rect,
    out: &mut Vec<(String, egui::Rect)>,
) {
    match shape {
        egui::epaint::Shape::Text(t) => {
            out.push((
                t.galley.text().to_string(),
                t.visual_bounding_rect().intersect(clip),
            ));
        }
        egui::epaint::Shape::Vec(items) => {
            for s in items {
                collect_text_shapes(s, clip, out);
            }
        }
        _ => {}
    }
}

#[test]
fn cmd_exec_with_output_retains_visible_code_block() {
    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    let profile = ShellProfile {
        id: "cmd-vis-shell".to_string(),
        url: "http://127.0.0.1:8080/wsnext_test.jsp".to_string(),
        ..ShellProfile::default()
    };
    state
        .shells
        .push(PublicShellProfile::from_profile(&profile));
    cmd_exec::seed_output_for_test(
        &mut state,
        "cmd-vis-shell",
        "TOMCAT_CMD_OUTPUT_VISIBLE\nline2",
    );

    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1360.0, 860.0),
        )),
        ..Default::default()
    };
    let _ = ctx.run(raw.clone(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            cmd_exec::render(ui, "cmd-vis-shell", &mut state);
        });
    });
    let full = ctx.run(raw, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            cmd_exec::render(ui, "cmd-vis-shell", &mut state);
        });
    });

    let mut texts = Vec::new();
    for clipped in &full.shapes {
        collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
    }
    assert!(
        texts.iter().any(|(t, clip)| {
            t.contains("TOMCAT_CMD_OUTPUT_VISIBLE") && clip.top() < 300.0 && clip.bottom() <= 860.0
        }),
        "expected CmdExec output block to remain visible inside viewport; got {:?}",
        texts
            .iter()
            .filter(|(t, _)| t.contains("TOMCAT"))
            .collect::<Vec<_>>()
    );
    let pal = state.palette();
    let max_console_rect_h = full
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::epaint::Shape::Rect(r) if r.fill == pal.terminal_bg || r.fill == pal.code_bg => {
                Some(r.rect.height())
            }
            _ => None,
        })
        .fold(0.0_f32, f32::max);
    assert!(
        max_console_rect_h > 400.0,
        "expected CmdExec console output box to fill remaining height (>400px), got {max_console_rect_h}"
    );
    let ms_badge = texts
        .iter()
        .find(|(t, _)| t == "67 ms")
        .expect("duration badge must appear");
    let copy_btn = texts
        .iter()
        .find(|(t, _)| t == "复制输出")
        .expect("copy button must appear");
    assert!(
        ms_badge.1.max.x < copy_btn.1.min.x,
        "timing badge {:?} collided with copy button {:?}",
        ms_badge.1,
        copy_btn.1
    );
}

#[test]
fn interactive_shell_queues_initial_command_without_active_session() {
    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    let profile = ShellProfile {
        id: "term-queue-shell".to_string(),
        url: "http://127.0.0.1:8080/wsnext_test.jsp".to_string(),
        ..ShellProfile::default()
    };
    state
        .shells
        .push(PublicShellProfile::from_profile(&profile));

    let ctx = egui::Context::default();
    let screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1360.0, 860.0),
    ));
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: screen,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                interactive_shell::render(ui, "term-queue-shell", &mut state);
            });
        },
    );

    let _ = ctx.run(
        egui::RawInput {
            screen_rect: screen,
            events: vec![
                egui::Event::Text("echo HELLO".to_string()),
                egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                interactive_shell::render(ui, "term-queue-shell", &mut state);
            });
        },
    );

    let (queued, err, creating) =
        interactive_shell::pending_state_for_test(&state, "term-queue-shell");
    assert_eq!(queued.as_deref(), Some("echo HELLO"));
    assert!(
        err.is_none(),
        "expected no error banner when auto-creating session, got {err:?}"
    );
    assert!(
        creating,
        "expected terminal_create to start for queued command"
    );
}

#[test]
fn workbench_online_sync_renders_without_empty_at_sign() {
    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    let profile = ShellProfile {
        id: "sync-shell".to_string(),
        url: "http://127.0.0.1:8080/wsnext_test.jsp".to_string(),
        ..ShellProfile::default()
    };
    state
        .shells
        .push(PublicShellProfile::from_profile(&profile));
    state.mark_shell_online("sync-shell", None, Some(55));

    let ctx = egui::Context::default();
    let mut active = WorkbenchTab::CmdExec;
    let full = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1360.0, 860.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, "sync-shell", &mut active, &mut state);
            });
        },
    );

    let mut texts = Vec::new();
    for clipped in &full.shapes {
        collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
    }
    assert!(texts.iter().any(|(t, _)| t.contains("在线 55 ms")));
    assert!(!texts.iter().any(|(t, _)| t.contains("| @")));

    // Narrow 920px Window 2 without latency must render "在线" (never "0 ms") and keep the
    // status badge cleanly left of the right-hand "测试连接" button.
    let mut state_no_rtt = DesktopAppState::new(BackendHandle::new_in_memory().expect("backend"));
    let long_profile = ShellProfile {
        id: "narrow-shell".to_string(),
        remark: "very long tomcat target remark label".to_string(),
        url: "http://127.0.0.1:8080/very/long/context/path/wsnext_test.jsp".to_string(),
        ..ShellProfile::default()
    };
    state_no_rtt
        .shells
        .push(PublicShellProfile::from_profile(&long_profile));
    state_no_rtt.mark_shell_online("narrow-shell", None, None);

    let full_narrow = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(920.0, 600.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, "narrow-shell", &mut active, &mut state_no_rtt);
            });
        },
    );
    let mut narrow_texts = Vec::new();
    for clipped in &full_narrow.shapes {
        collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut narrow_texts);
    }
    assert!(!narrow_texts.iter().any(|(t, _)| t.contains("0 ms")));
    let badge = narrow_texts
        .iter()
        .find(|(t, _)| t == "在线")
        .expect("online badge must appear");
    let test_btn = narrow_texts
        .iter()
        .find(|(t, _)| t == "测试")
        .expect("test button must appear");
    assert!(
        badge.1.max.x < test_btn.1.min.x,
        "status badge {:?} collided with right button {:?}",
        badge.1,
        test_btn.1
    );
    for top_tab in [
        "基础信息",
        "命令执行",
        "交互终端",
        "文件管理",
        "数据库",
        "网络相关",
        "进程管理",
        "后渗透",
        "审计与笔记",
    ] {
        assert!(
            narrow_texts.iter().any(|(t, _)| t == top_tab),
            "expected top horizontal tab {top_tab} to render"
        );
    }
    for removed in ["核心工具", "网络与扩展", "高级模块", "+ 打开模块"] {
        assert!(
            !narrow_texts.iter().any(|(t, _)| t == removed),
            "IDEA rail / legacy chrome {removed} must be absent"
        );
    }
}

#[test]
fn parse_kv_entries_handles_json_and_kv_lines() {
    let from_json = parse_kv_entries(r#"{"os":{"name":"Linux","arch":"amd64"},"tags":["a","b"]}"#);
    assert!(from_json
        .iter()
        .any(|(k, v)| k == "os.name" && v == "Linux"));
    assert!(from_json.iter().any(|(k, v)| k == "tags" && v == "a, b"));

    let from_lines = parse_kv_entries("PATH=/usr/bin:/bin\nJAVA_HOME: /opt/jdk");
    assert_eq!(
        from_lines,
        vec![
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("JAVA_HOME".to_string(), "/opt/jdk".to_string())
        ]
    );
}

#[test]
fn base_info_and_file_manager_do_not_spin_on_unknown_target() {
    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    let profile = ShellProfile {
        id: "untested-shell".to_string(),
        url: "http://127.0.0.1:18080/oa/portal.jsp".to_string(),
        ..ShellProfile::default()
    };
    state
        .shells
        .push(PublicShellProfile::from_profile(&profile));

    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1360.0, 860.0),
        )),
        ..Default::default()
    };

    let bi_out = ctx.run(raw.clone(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            base_info::render(ui, "untested-shell", &mut state);
        });
    });
    let mut bi_texts = Vec::new();
    for clipped in &bi_out.shapes {
        collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut bi_texts);
    }
    assert!(bi_texts.iter().any(|(t, _)| t == "待探测"));
    assert!(!bi_texts.iter().any(|(t, _)| t == "探测中..."));
    assert!(bi_texts.iter().any(|(t, _)| t.contains("接口地址")));

    let fm_out = ctx.run(raw, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            file_manager::render(ui, "untested-shell", &mut state);
        });
    });
    let mut fm_texts = Vec::new();
    for clipped in &fm_out.shapes {
        collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut fm_texts);
    }
    assert!(fm_texts.iter().any(|(t, _)| t == "目录尚未加载"));
    assert!(!fm_texts.iter().any(|(t, _)| t == "正在读取远程目录..."));
}

#[test]
fn workbench_header_disconnect_only_when_online_and_shows_opened_tabs() {
    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    let profile = ShellProfile {
        id: "tab-check-shell".to_string(),
        remark: "测试节点".to_string(),
        url: "http://127.0.0.1:18080/portal.jsp".to_string(),
        ..ShellProfile::default()
    };
    state
        .shells
        .push(PublicShellProfile::from_profile(&profile));

    let ctx = egui::Context::default();
    let mut active = WorkbenchTab::BaseInfo;
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 800.0),
        )),
        ..Default::default()
    };

    let offline_out = ctx.run(raw.clone(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render(ui, "tab-check-shell", &mut active, &mut state);
        });
    });
    let mut offline_texts = Vec::new();
    for clipped in &offline_out.shapes {
        collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut offline_texts);
    }
    assert!(offline_texts.iter().any(|(t, _)| t == "关闭"));
    assert!(!offline_texts.iter().any(|(t, _)| t == "断开"));
    assert!(!offline_texts.iter().any(|(t, _)| t == "+ 打开模块"));
    assert!(!offline_texts.iter().any(|(t, _)| t == "工作台快捷入口"));

    state.mark_shell_online("tab-check-shell", None, Some(22));
    active = WorkbenchTab::Repeater;
    let net_out = ctx.run(raw.clone(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render(ui, "tab-check-shell", &mut active, &mut state);
        });
    });
    let mut net_texts = Vec::new();
    for clipped in &net_out.shapes {
        collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut net_texts);
    }
    assert!(net_texts.iter().any(|(t, _)| t == "断开"));
    assert!(net_texts.iter().any(|(t, _)| t == "网络相关"));
    assert!(net_texts.iter().any(|(t, _)| t == "HTTP 重放"));
    assert!(net_texts.iter().any(|(t, _)| t == "端口转发"));

    active = WorkbenchTab::BofLoader;
    let postex_out = ctx.run(raw, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render(ui, "tab-check-shell", &mut active, &mut state);
        });
    });
    let mut postex_texts = Vec::new();
    for clipped in &postex_out.shapes {
        collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut postex_texts);
    }
    assert!(postex_texts.iter().any(|(t, _)| t == "后渗透模块"));
    assert!(postex_texts.iter().any(|(t, _)| t == "BOF 加载"));
    assert!(postex_texts.iter().any(|(t, _)| t == "Shellcode 加载"));
}

#[test]
fn shellcode_args_assembly_and_format_helpers_work() {
    use crate::ui::workbench::post_ex::{build_shellcode_args, looks_like_shellcode_hex};

    assert!(looks_like_shellcode_hex("9090"));
    assert!(looks_like_shellcode_hex("0x90, 0x90"));
    assert!(looks_like_shellcode_hex("0x9090"));
    assert!(looks_like_shellcode_hex("fc 48 83 e4"));
    assert!(!looks_like_shellcode_hex("0x"));
    assert!(!looks_like_shellcode_hex("kJCQ"));
    assert!(!looks_like_shellcode_hex("909"));
    assert!(!looks_like_shellcode_hex(""));

    let hex_args = build_shellcode_args("spawn", "0x90, 0x90", "", "", 1234, 4500, true).unwrap();
    assert_eq!(hex_args["shellcodeHex"], "9090");
    assert!(hex_args.get("shellcodeBase64").is_none());
    assert_eq!(hex_args["type"], "spawn");
    assert_eq!(hex_args["excuteFile"], r"C:\Windows\System32\rundll32.exe");
    assert_eq!(hex_args["pid"], 0);
    assert_eq!(hex_args["readWaitTime"], 4500);
    assert_eq!(hex_args["terminate"], true);

    let b64_args =
        build_shellcode_args("pid", "kJ CQ\n", "", r"C:\custom.exe", 4242, 90_000, true).unwrap();
    assert_eq!(b64_args["shellcodeBase64"], "kJCQ");
    assert!(b64_args.get("shellcodeHex").is_none());
    assert_eq!(b64_args["type"], "pid");
    assert_eq!(b64_args["excuteFile"], "");
    assert_eq!(b64_args["pid"], 4242);
    assert_eq!(b64_args["readWaitTime"], 60_000);
    assert_eq!(b64_args["terminate"], false);

    let local_args = build_shellcode_args("local", "9090", "", "ignored.exe", 99, 0, true).unwrap();
    assert_eq!(local_args["type"], "local");
    assert_eq!(local_args["excuteFile"], "");
    assert_eq!(local_args["pid"], 0);
    assert_eq!(local_args["readWaitTime"], 0);
    assert_eq!(local_args["terminate"], false);

    let tmp = std::env::temp_dir().join(format!("ws_sc_test_{}.bin", std::process::id()));
    std::fs::write(&tmp, [0x90u8, 0x90, 0x90]).unwrap();
    let file_args =
        build_shellcode_args("local", "   ", tmp.to_str().unwrap(), "", 0, 500, false).unwrap();
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(file_args["shellcodeBase64"], "kJCQ");
    assert!(file_args.get("shellcodeHex").is_none());

    assert!(build_shellcode_args("pid", "9090", "", "", 0, 3000, false).is_err());
    assert!(build_shellcode_args("spawn", "", "", "", 0, 3000, false).is_err());
    assert!(build_shellcode_args("spawn", "909", "", "", 0, 3000, false).is_err());
    assert!(build_shellcode_args("badmode", "9090", "", "", 0, 3000, false).is_err());
}

/// Minimal PE image builder for input-kind detection tests.
fn tiny_pe(pe64: bool, dotnet: bool) -> Vec<u8> {
    let mut b = vec![0u8; 0x200];
    b[0] = b'M';
    b[1] = b'Z';
    b[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    b[0x80..0x84].copy_from_slice(b"PE\0\0");
    let opt = 0x80 + 24;
    let magic: u16 = if pe64 { 0x20b } else { 0x10b };
    b[opt..opt + 2].copy_from_slice(&magic.to_le_bytes());
    let dd = opt + if pe64 { 112 } else { 96 };
    let com_off = dd + 14 * 8;
    if dotnet {
        b[com_off..com_off + 4].copy_from_slice(&0x2008u32.to_le_bytes());
    }
    b
}

#[test]
fn shellcode_launch_args_detect_pe_dotnet_and_raw_inputs() {
    use crate::ui::workbench::post_ex::{
        build_shellcode_launch_args, detect_shellcode_input_kind, ShellcodeConvertOptions,
    };
    use base64::Engine;

    let raw = vec![0x90u8, 0x90];
    let pe64 = tiny_pe(true, false);
    let pe32 = tiny_pe(false, false);
    let net = tiny_pe(false, true);
    let converted = {
        let mut v = b"MZER".to_vec();
        v.extend_from_slice(&[0u8; 60]);
        v
    };
    assert_eq!(detect_shellcode_input_kind(&raw), "raw");
    assert_eq!(detect_shellcode_input_kind(&pe64), "pe");
    assert_eq!(detect_shellcode_input_kind(&pe32), "pe");
    assert_eq!(detect_shellcode_input_kind(&net), "dotnet");
    assert_eq!(detect_shellcode_input_kind(&converted), "raw");

    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);

    // auto: PE -> peBase64
    let pe_text = b64(&pe64);
    let args = build_shellcode_launch_args(
        "spawn",
        &pe_text,
        "",
        "",
        0,
        2000,
        false,
        &ShellcodeConvertOptions::default(),
    )
    .unwrap();
    assert_eq!(args["peBase64"], pe_text.as_str());
    assert!(args.get("shellcodeBase64").is_none());
    assert_eq!(args["type"], "spawn");

    // explicit raw override keeps it as shellcodeBase64
    let raw_opts = ShellcodeConvertOptions {
        input_kind: "raw",
        ..Default::default()
    };
    let args =
        build_shellcode_launch_args("local", &pe_text, "", "", 0, 0, false, &raw_opts).unwrap();
    assert_eq!(args["shellcodeBase64"], pe_text.as_str());
    assert!(args.get("peBase64").is_none());

    // auto: .NET passed as hex text with conversion options
    let net_hex: String = net.iter().map(|b| format!("{b:02x}")).collect();
    let net_opts = ShellcodeConvertOptions {
        input_kind: "auto",
        command_line: " -x 1 ",
        is64: true,
        bypass_amsi: true,
        bypass_etw: false,
    };
    let args =
        build_shellcode_launch_args("spawn", &net_hex, "", "", 0, 3000, false, &net_opts).unwrap();
    assert_eq!(args["assemblyBase64"], b64(&net).as_str());
    assert_eq!(args["commandLine"], "-x 1");
    assert_eq!(args["is64"], true);
    assert_eq!(args["bypassAmsi"], true);
    assert_eq!(args["bypassEtw"], false);
    assert_eq!(args["terminate"], false);

    // .NET from a local file with automatic detection
    let tmp = std::env::temp_dir().join(format!("ws_sc_net_{}.exe", std::process::id()));
    std::fs::write(&tmp, &net).unwrap();
    let args = build_shellcode_launch_args(
        "pid",
        "   ",
        tmp.to_str().unwrap(),
        "",
        4321,
        500,
        true,
        &net_opts,
    )
    .unwrap();
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(args["assemblyBase64"], b64(&net).as_str());
    assert_eq!(args["type"], "pid");
    assert_eq!(args["pid"], 4321);
    assert_eq!(args["terminate"], false);

    // invalid input kind text is still rejected
    let bad_opts = ShellcodeConvertOptions {
        input_kind: "elf",
        ..Default::default()
    };
    assert!(build_shellcode_launch_args("local", "9090", "", "", 0, 0, false, &bad_opts).is_err());
}

#[test]
fn shellcode_tab_renders_in_postex_hub_without_panic() {
    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    let profile = ShellProfile {
        id: "sc-tab-shell".to_string(),
        url: "http://127.0.0.1:8080/sc.jsp".to_string(),
        ..ShellProfile::default()
    };
    state
        .shells
        .push(PublicShellProfile::from_profile(&profile));

    let ctx = egui::Context::default();
    for theme in [ThemeMode::Dark, ThemeMode::Light] {
        state.theme = theme;
        let mut active = WorkbenchTab::ShellcodeLoader;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render(ui, "sc-tab-shell", &mut active, &mut state);
                });
            },
        );
        let mut texts = Vec::new();
        for clipped in &out.shapes {
            collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
        }
        assert!(texts.iter().any(|(t, _)| t == "Shellcode 加载"));
        assert!(texts.iter().any(|(t, _)| t == "ShellcodeLoader"));
        assert!(texts.iter().any(|(t, _)| t == "MemoryPE"));
        assert!(texts.iter().any(|(t, _)| t == "ExecuteAssembly"));
        assert!(texts.iter().any(|(t, _)| t == "注入进程文件:"));
        assert!(texts.iter().any(|(t, _)| t == "执行方式:"));
        assert!(texts.iter().any(|(t, _)| t == "readWait(ms):"));
        assert!(texts.iter().any(|(t, _)| t == "终止进程"));
        assert!(texts.iter().any(|(t, _)| t == "shellcodeHex"));
        assert!(texts.iter().any(|(t, _)| t == "console result"));
        assert!(texts.iter().any(|(t, _)| t == "加载 (Load)"));
        assert!(texts.iter().any(|(t, _)| t == "执行 (Run)"));
    }
}

#[test]
fn all_20_workbench_tabs_render_in_light_theme_without_panic() {
    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    state.theme = ThemeMode::Light;
    let profile = ShellProfile {
        id: "light-wb-shell".to_string(),
        url: "http://127.0.0.1:8080/light.jsp".to_string(),
        ..ShellProfile::default()
    };
    state
        .shells
        .push(PublicShellProfile::from_profile(&profile));

    let ctx = egui::Context::default();
    for tab in WorkbenchTab::ALL {
        let mut active = *tab;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render(ui, "light-wb-shell", &mut active, &mut state);
                });
            },
        );
    }
}

#[test]
fn numbered_code_area_counts_trailing_newline_and_resizable_splits_survive_small_viewport() {
    use crate::backend::{TunnelLogEntry, TunnelRecord};
    use crate::ui::components::CodeLang;
    use crate::ui::fonts;
    use crate::ui::theme::{self, metrics};
    use crate::ui::workbench::common::{
        count_code_lines, numbered_workbench_code_area_with_lang, render_result_area_with_meta,
        split_two_panes_resizable, split_vertical_panes_resizable, wb_sortable_header_cell,
        wb_tunnel_endpoint_summary, wb_tunnel_logs_panel, ResultAreaSpec, SplitPaneSpec,
        TunnelLogsPanelSpec,
    };
    use egui_extras::{Column, TableBuilder};

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum DemoCol {
        Name,
        Port,
    }

    assert_eq!(count_code_lines("a\nb\n"), 3);
    assert_eq!(count_code_lines(""), 1);
    assert_eq!(count_code_lines("only-one"), 1);
    assert_eq!(count_code_lines("\n"), 2);

    assert_eq!(
        wb_tunnel_endpoint_summary("local_forward", "127.0.0.1", 18080, "10.0.0.2", 3306),
        "127.0.0.1:18080 → 10.0.0.2:3306"
    );
    assert_eq!(
        wb_tunnel_endpoint_summary("socks5", "::1", 1080, "", 0),
        "[::1]:1080 → SOCKS5"
    );

    let tunnels = vec![TunnelRecord {
        id: "tun-abcdef1234567890".to_string(),
        shell_id: "split-shell".to_string(),
        kind: "local_forward".to_string(),
        listen_host: "127.0.0.1".to_string(),
        listen_port: 18080,
        target_host: "10.0.0.2".to_string(),
        target_port: 3306,
        status: "active".to_string(),
        created_at_ms: 1_700_000_000_000,
        bytes_tx: 512,
        bytes_rx: 1024,
        active_connections: 1,
        total_connections: 3,
        remark: "db".to_string(),
        last_error: None,
    }];
    let logs = vec![TunnelLogEntry {
        ts_ms: 1_700_000_001_000,
        tunnel_id: "tun-abcdef1234567890".to_string(),
        level: "info".to_string(),
        message: "accepted client connection".to_string(),
    }];

    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        state.theme = mode;
        let palette = theme::palette(mode);
        let ctx = egui::Context::default();
        let _ = fonts::configure_fonts(&ctx);
        theme::apply_theme(&ctx, mode);

        for (w, h) in [(240.0_f32, 180.0_f32), (1024.0_f32, 768.0_f32)] {
            let mut code = "a\nb\n".to_string();
            let mut result_out = "ok\nline2".to_string();
            let mut result_err: Option<String> = Some("示例告警".to_string());
            let mut logs_expanded = true;
            let mut filter_tid = String::new();
            let mut active_col = DemoCol::Name;
            let mut ascending = true;

            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w, h),
                )),
                ..Default::default()
            };

            let out = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    split_two_panes_resizable(
                        ui,
                        &palette,
                        SplitPaneSpec::new(
                            egui::Id::new(("test_h_split", w as i32)),
                            0.45,
                            220.0,
                            260.0,
                        ),
                        &mut state,
                        |ui, _state, avail_h| {
                            let _ = numbered_workbench_code_area_with_lang(
                                ui,
                                &palette,
                                "test_code_trailing_nl",
                                &mut code,
                                CodeLang::CStyle,
                                true,
                                (avail_h * 0.6).max(64.0),
                            );
                            TableBuilder::new(ui)
                                .id_salt(("test_sort_hdr", w as i32))
                                .column(Column::initial(80.0).at_least(36.0))
                                .column(Column::remainder().at_least(36.0))
                                .header(metrics::TABLE_HEADER_H, |mut header| {
                                    header.col(|ui| {
                                        if wb_sortable_header_cell(
                                            ui,
                                            &palette,
                                            "名称",
                                            DemoCol::Name,
                                            active_col,
                                            ascending,
                                        ) {
                                            active_col = DemoCol::Name;
                                            ascending = !ascending;
                                        }
                                    });
                                    header.col(|ui| {
                                        if wb_sortable_header_cell(
                                            ui,
                                            &palette,
                                            "端口",
                                            DemoCol::Port,
                                            active_col,
                                            ascending,
                                        ) {
                                            active_col = DemoCol::Port;
                                            ascending = !ascending;
                                        }
                                    });
                                })
                                .body(|_| {});
                        },
                        |ui, state, _avail_h| {
                            split_vertical_panes_resizable(
                                ui,
                                &palette,
                                SplitPaneSpec::new(
                                    egui::Id::new(("test_v_split", w as i32)),
                                    0.55,
                                    120.0,
                                    140.0,
                                ),
                                state,
                                |ui, state, top_h| {
                                    render_result_area_with_meta(
                                        ui,
                                        state,
                                        ResultAreaSpec {
                                            id_salt: "test_result_meta",
                                            title: "执行输出",
                                            loading: true,
                                            task_id: Some("task-1234567890abcdef"),
                                            max_height: top_h,
                                        },
                                        Some(42),
                                        Some("2 行"),
                                        &mut result_out,
                                        &mut result_err,
                                    );
                                },
                                |ui, _state, bottom_h| {
                                    let _ = wb_tunnel_logs_panel(
                                        ui,
                                        &palette,
                                        TunnelLogsPanelSpec {
                                            id_salt: "test_tun_logs",
                                            title: "隧道日志",
                                            all_filter_label: "全部隧道",
                                            empty_hint: "暂无日志",
                                            loading: false,
                                            max_height: bottom_h,
                                        },
                                        &mut logs_expanded,
                                        &mut filter_tid,
                                        &tunnels,
                                        &logs,
                                    );
                                },
                            );
                        },
                    );
                });
            });

            if w >= 1024.0 {
                let mut texts = Vec::new();
                for clipped in &out.shapes {
                    collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
                }
                assert!(
                    texts.iter().any(|(t, _)| t.contains(" 3")),
                    "gutter must render line 3 for trailing newline in {mode:?}"
                );
                assert!(
                    texts.iter().any(|(t, _)| t == "执行中..."),
                    "running state must render muted 执行中... in {mode:?}"
                );
                assert!(
                    !texts.iter().any(|(t, _)| t == "执行中"),
                    "redundant 执行中 badge must be removed in {mode:?}"
                );
                assert!(
                    texts.iter().any(|(t, _)| t == "42 ms"),
                    "elapsed_ms must render in result area header in {mode:?}"
                );
            }

            // Also verify collapsed logs bar & filtered tunnel ID survive without panic
            logs_expanded = false;
            filter_tid = "tun-abcdef1234567890".to_string();
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = wb_tunnel_logs_panel(
                        ui,
                        &palette,
                        TunnelLogsPanelSpec {
                            id_salt: "test_tun_logs_collapsed",
                            title: "隧道日志",
                            all_filter_label: "全部隧道",
                            empty_hint: "暂无日志",
                            loading: true,
                            max_height: 160.0,
                        },
                        &mut logs_expanded,
                        &mut filter_tid,
                        &tunnels,
                        &logs,
                    );
                });
            });
        }
    }
}

#[test]
fn post_ex_coff_and_pe_arch_tone_validation_and_process_cpu_mem_parsing() {
    use crate::ui::components::BadgeTone;
    use crate::ui::workbench::post_ex::{coff_inspect_tone, pe_inspect_tone};
    use crate::ui::workbench::task_manager::ProcessRow;

    // 1. COFF header semantic tone & target-arch mismatch suggestions
    assert_eq!(coff_inspect_tone(&[], "x64"), (BadgeTone::Danger, None));
    assert_eq!(
        coff_inspect_tone(&[0x00, 0x00, 0x01], "x64"),
        (BadgeTone::Danger, None)
    );
    assert_eq!(
        coff_inspect_tone(&[0x4d, 0x5a, 0x90], "x64"),
        (BadgeTone::Danger, None)
    );
    assert_eq!(
        coff_inspect_tone(&[0x64, 0x86, 0x00, 0x00], "x86"),
        (BadgeTone::Warning, Some("x64"))
    );
    assert_eq!(
        coff_inspect_tone(&[0x64, 0x86, 0x00, 0x00], "x64"),
        (BadgeTone::Success, None)
    );
    assert_eq!(
        coff_inspect_tone(&[0x4c, 0x01, 0x00, 0x00], "x64"),
        (BadgeTone::Warning, Some("x86"))
    );
    assert_eq!(
        coff_inspect_tone(&[0x4c, 0x01, 0x00, 0x00], "x86"),
        (BadgeTone::Success, None)
    );

    // 2. PE header semantic tone & target-arch mismatch suggestions
    let make_pe = |machine: u16| -> Vec<u8> {
        let mut buf = vec![0u8; 0x46];
        buf[0] = b'M';
        buf[1] = b'Z';
        buf[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        buf[0x40..0x44].copy_from_slice(b"PE\0\0");
        buf[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
        buf
    };
    let pe_x64 = make_pe(0x8664);
    let pe_x86 = make_pe(0x014c);
    let pe_other = make_pe(0xaa64);

    assert_eq!(pe_inspect_tone(&[], "x64"), (BadgeTone::Danger, None));
    assert_eq!(
        pe_inspect_tone(b"ELF\x00", "x64"),
        (BadgeTone::Danger, None)
    );
    assert_eq!(
        pe_inspect_tone(&[b'M', b'Z', 0x90], "x64"),
        (BadgeTone::Warning, None)
    );
    assert_eq!(
        pe_inspect_tone(&pe_other, "x64"),
        (BadgeTone::Warning, None)
    );
    assert_eq!(pe_inspect_tone(&pe_x64, "x64"), (BadgeTone::Success, None));
    assert_eq!(
        pe_inspect_tone(&pe_x64, "x86"),
        (BadgeTone::Warning, Some("x64"))
    );
    assert_eq!(pe_inspect_tone(&pe_x86, "x86"), (BadgeTone::Success, None));
    assert_eq!(
        pe_inspect_tone(&pe_x86, "x64"),
        (BadgeTone::Warning, Some("x86"))
    );

    // 3. ProcessRow CPU/MEM parsing from structured JSON rows and `ps aux` output
    let json_val = json!({
        "processes": [
            {
                "pid": 1204,
                "ppid": 1,
                "name": "java",
                "user": "www-data",
                "cpuPercent": 12.5,
                "workingSet": 52_428_800,
                "cmd": "/usr/bin/java -jar app.jar"
            },
            {
                "pid": 2048,
                "ppid": 1204,
                "name": "nginx",
                "user": "root",
                "cpu": "0.8%",
                "mem": "1.6%",
                "cmd": "nginx: worker process"
            }
        ]
    });
    let json_rows: Vec<ProcessRow> = parse_processes(&json_val);
    assert_eq!(json_rows.len(), 2);
    assert_eq!(json_rows[0].pid, "1204");
    assert_eq!(json_rows[0].cpu, "12.5%");
    assert_eq!(json_rows[0].mem, "50.0 MB");
    assert_eq!(json_rows[1].pid, "2048");
    assert_eq!(json_rows[1].cpu, "0.8%");
    assert_eq!(json_rows[1].mem, "1.6%");

    let ps_aux_val = json!({
        "stdout": concat!(
            "USER       PID %CPU %MEM    VSZ   RSS TTY      STAT START   TIME COMMAND\n",
            "root         1  0.3  1.2 169224 11840 ?        Ss   09:00   0:04 /sbin/init splash\n",
            "www-data  4321 15.7  4.5 912340 89412 ?        Sl   09:05   1:22 /usr/sbin/nginx -g daemon off;\n"
        )
    });
    let ps_rows: Vec<ProcessRow> = parse_processes(&ps_aux_val);
    assert_eq!(ps_rows.len(), 2);
    assert_eq!(ps_rows[0].pid, "1");
    assert_eq!(ps_rows[0].user, "root");
    assert_eq!(ps_rows[0].name, "init");
    assert_eq!(ps_rows[0].cpu, "0.3%");
    assert_eq!(ps_rows[0].mem, "1.2%");
    assert_eq!(ps_rows[1].pid, "4321");
    assert_eq!(ps_rows[1].user, "www-data");
    assert_eq!(ps_rows[1].name, "nginx");
    assert_eq!(ps_rows[1].cpu, "15.7%");
    assert_eq!(ps_rows[1].mem, "4.5%");
}

#[test]
fn network_port_scan_parser_port_sort_and_tunnel_endpoint_summary() {
    use std::cmp::Ordering;

    use crate::ui::workbench::common::wb_tunnel_endpoint_summary;
    use crate::ui::workbench::network::{cmp_endpoint_by_port, parse_port_scan_rows};

    // 1. Port scan parser for JSON (`open_ports` & `results`) and text formats
    let json_open = parse_port_scan_rows(r#"{"host":"10.0.0.8","open_ports":[80,443,3306]}"#);
    assert_eq!(json_open.len(), 3);
    assert_eq!(json_open[0].host, "10.0.0.8");
    assert_eq!(json_open[0].port, 80);
    assert!(json_open[0].open);
    assert_eq!(json_open[2].port, 3306);

    let json_results = parse_port_scan_rows(
        r#"{"target":"192.168.1.5","results":[{"port":22,"open":true,"service":"ssh","banner":"OpenSSH_9.0"},{"port":8080,"status":"closed"}]}"#,
    );
    assert_eq!(json_results.len(), 2);
    assert_eq!(json_results[0].host, "192.168.1.5");
    assert_eq!(json_results[0].port, 22);
    assert!(json_results[0].open);
    assert_eq!(json_results[0].service, "ssh · OpenSSH_9.0");
    assert_eq!(json_results[1].port, 8080);
    assert!(!json_results[1].open);
    assert_eq!(json_results[1].status, "closed");

    let text_rows = parse_port_scan_rows(
        "127.0.0.1:80 open http\n127.0.0.1:443 closed\n3306/tcp open mysql\n[::1]:8080 open http-proxy\n",
    );
    assert_eq!(text_rows.len(), 4);
    assert_eq!(text_rows[0].host, "127.0.0.1");
    assert_eq!(text_rows[0].port, 80);
    assert!(text_rows[0].open);
    assert_eq!(text_rows[0].service, "http");
    assert_eq!(text_rows[1].port, 443);
    assert!(!text_rows[1].open);
    assert_eq!(text_rows[2].port, 3306);
    assert!(text_rows[2].open);
    assert_eq!(text_rows[2].service, "mysql");
    assert_eq!(text_rows[3].host, "::1");
    assert_eq!(text_rows[3].port, 8080);
    assert!(text_rows[3].open);

    // 2. Numeric port sorting (`0.0.0.0:80` < `0.0.0.0:443` < `0.0.0.0:3306` < `0.0.0.0:8080`)
    assert_eq!(
        cmp_endpoint_by_port("0.0.0.0:80", "0.0.0.0:443"),
        Ordering::Less
    );
    assert_eq!(
        cmp_endpoint_by_port("0.0.0.0:443", "0.0.0.0:3306"),
        Ordering::Less
    );
    assert_eq!(
        cmp_endpoint_by_port("0.0.0.0:3306", "0.0.0.0:8080"),
        Ordering::Less
    );
    assert_eq!(
        cmp_endpoint_by_port("0.0.0.0:8080", "0.0.0.0:*"),
        Ordering::Less
    );
    let mut endpoints = vec![
        "0.0.0.0:8080",
        "0.0.0.0:443",
        "0.0.0.0:*",
        "0.0.0.0:3306",
        "0.0.0.0:80",
    ];
    endpoints.sort_by(|a, b| cmp_endpoint_by_port(a, b));
    assert_eq!(
        endpoints,
        vec![
            "0.0.0.0:80",
            "0.0.0.0:443",
            "0.0.0.0:3306",
            "0.0.0.0:8080",
            "0.0.0.0:*",
        ]
    );

    // 3. Tunnel endpoint summary for local forward, IPv6, and SOCKS5
    assert_eq!(
        wb_tunnel_endpoint_summary("local_forward", "127.0.0.1", 18080, "10.0.0.2", 3306),
        "127.0.0.1:18080 → 10.0.0.2:3306"
    );
    assert_eq!(
        wb_tunnel_endpoint_summary("local_forward", "::1", 1080, "fe80::1", 443),
        "[::1]:1080 → [fe80::1]:443"
    );
    assert_eq!(
        wb_tunnel_endpoint_summary("socks5", "127.0.0.1", 1080, "", 0),
        "127.0.0.1:1080 → SOCKS5"
    );
    assert_eq!(
        wb_tunnel_endpoint_summary("SOCKS5", "::1", 9050, "", 0),
        "[::1]:9050 → SOCKS5"
    );
}

#[test]
fn audit_multi_dim_filter_and_populated_data_renders_dark_light_narrow() {
    use std::time::Duration;

    use crate::backend::{BasicInfo, CreateTunnelInput, RuntimeKind, ServerMode};
    use crate::ui::fonts;
    use crate::ui::theme;
    use crate::ui::workbench::audit::{filter_audit_multi, AuditStatusFilter};
    use crate::ui::workbench::{
        audit, code_runner, database, network, port_forward, post_ex, repeater, runtime_tools,
        task_manager, tunnels,
    };

    // 1. Multi-dimensional audit filtering (keyword, actor, action_prefix, status)
    let entries = vec![
        AuditEntry {
            id: 1,
            ts: "2026-12-24T01:00:00Z".into(),
            actor: "admin".into(),
            shell_id: Some("s1".into()),
            action: "shell.cmd".into(),
            params_digest: None,
            result_status: "ok".into(),
            detail: Some("whoami".into()),
        },
        AuditEntry {
            id: 2,
            ts: "2026-12-24T01:01:00Z".into(),
            actor: "op".into(),
            shell_id: Some("s1".into()),
            action: "shell.test".into(),
            params_digest: None,
            result_status: "error".into(),
            detail: Some("timeout on 10.0.0.2".into()),
        },
        AuditEntry {
            id: 3,
            ts: "2026-12-24T01:02:00Z".into(),
            actor: "admin".into(),
            shell_id: Some("s1".into()),
            action: "file.upload".into(),
            params_digest: None,
            result_status: "success".into(),
            detail: Some("/var/www/app.war".into()),
        },
        AuditEntry {
            id: 4,
            ts: "2026-12-24T01:03:00Z".into(),
            actor: "op".into(),
            shell_id: Some("s1".into()),
            action: "file.delete".into(),
            params_digest: None,
            result_status: "failed".into(),
            detail: Some("permission denied".into()),
        },
    ];

    assert_eq!(
        filter_audit_multi(&entries, "", "", "", AuditStatusFilter::All).len(),
        4
    );
    let ok_ids: Vec<i64> = filter_audit_multi(&entries, "", "", "", AuditStatusFilter::Ok)
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(ok_ids, vec![1, 3]);
    let failed_ids: Vec<i64> = filter_audit_multi(&entries, "", "", "", AuditStatusFilter::Failed)
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(failed_ids, vec![2, 4]);

    let admin_ids: Vec<i64> = filter_audit_multi(&entries, "", "ADMIN", "", AuditStatusFilter::All)
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(admin_ids, vec![1, 3]);

    let shell_ids: Vec<i64> = filter_audit_multi(&entries, "", "", "shell", AuditStatusFilter::All)
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(shell_ids, vec![1, 2]);
    let file_ids: Vec<i64> = filter_audit_multi(&entries, "", "", "file", AuditStatusFilter::All)
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(file_ids, vec![3, 4]);

    let combined = filter_audit_multi(&entries, "app.war", "admin", "file", AuditStatusFilter::Ok);
    assert_eq!(combined.len(), 1);
    assert_eq!(combined[0].id, 3);

    let combined_fail = filter_audit_multi(
        &entries,
        "timeout",
        "op",
        "shell",
        AuditStatusFilter::Failed,
    );
    assert_eq!(combined_fail.len(), 1);
    assert_eq!(combined_fail[0].id, 2);

    let actor_mismatch = filter_audit_multi(
        &entries,
        "timeout",
        "admin",
        "shell",
        AuditStatusFilter::Failed,
    );
    assert!(actor_mismatch.is_empty());
    let prefix_mismatch =
        filter_audit_multi(&entries, "whoami", "admin", "file", AuditStatusFilter::Ok);
    assert!(prefix_mismatch.is_empty());

    // 2. Seed in-memory backend & app state with sample shell, audit rows, DB configs, and tunnels
    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let shell_id = "phase4-populated-shell";
    let mut profile = ShellProfile {
        id: shell_id.to_string(),
        url: "http://127.0.0.1:18080/app/shell.jsp".to_string(),
        runtime: RuntimeKind::Java,
        server_mode: ServerMode::Mini,
        payload: "json".to_string(),
        cryption: "xor".to_string(),
        remark: "phase4-prod-tomcat".to_string(),
        ..ShellProfile::default()
    };
    profile.auth.password = "pass".to_string();
    profile.auth.secret_key = "secret-1234".to_string();
    profile.auth.runtime_key = "rt-key".to_string();

    let saved_shell = backend
        .save_shell(profile)
        .wait_blocking()
        .expect("save sample shell");
    backend
        .save_note(shell_id, "Phase 4 populated audit/note record")
        .wait_blocking()
        .expect("save sample note");

    let sample_db_cfgs = json!([
        {
            "name": "主库 MySQL",
            "driver": "mysql",
            "host": "127.0.0.1",
            "port": 3306,
            "database": "app_prod",
            "username": "root",
            "password": "secret",
            "charset": "utf8mb4"
        },
        {
            "name": "报表 Postgres",
            "driver": "postgres",
            "host": "10.0.0.5",
            "port": 5432,
            "database": "analytics",
            "username": "readonly",
            "password": "",
            "charset": "utf8"
        }
    ])
    .to_string();
    backend
        .set_setting(format!("db.configs.{shell_id}"), sample_db_cfgs)
        .wait_blocking()
        .expect("seed database configs");

    let fwd_tunnel = backend
        .create_tunnel(CreateTunnelInput {
            shell_id: Some(shell_id.to_string()),
            kind: "local_forward".to_string(),
            listen_host: "127.0.0.1".to_string(),
            listen_port: 0,
            target_host: "10.0.0.2".to_string(),
            target_port: 3306,
            remark: "mysql-forward".to_string(),
            ..CreateTunnelInput::default()
        })
        .wait_blocking()
        .expect("seed local_forward tunnel");
    let socks_tunnel = backend
        .create_tunnel(CreateTunnelInput {
            shell_id: Some(shell_id.to_string()),
            kind: "socks5".to_string(),
            listen_host: "127.0.0.1".to_string(),
            listen_port: 0,
            target_host: String::new(),
            target_port: 0,
            remark: "socks5-pivot".to_string(),
            ..CreateTunnelInput::default()
        })
        .wait_blocking()
        .expect("seed socks5 tunnel");

    let seeded_audits = backend
        .list_audit_for_shell(shell_id, 50)
        .wait_blocking()
        .expect("verify seeded audit entries");
    assert!(seeded_audits.len() >= 4);

    let plugins = backend.list_plugins().wait_blocking().unwrap_or_default();
    let mut state = DesktopAppState::new(backend);
    state.shells.push(saved_shell);
    state.plugins = plugins;
    state.mark_shell_online(
        shell_id,
        Some(BasicInfo {
            os: "Linux 6.1".to_string(),
            user: "www-data".to_string(),
            arch: "amd64".to_string(),
            hostname: "app-node-1".to_string(),
        }),
        Some(18),
    );

    type PanelRenderFn = fn(&mut egui::Ui, &str, &mut DesktopAppState);
    let panels: [(&str, PanelRenderFn); 15] = [
        ("audit", audit::render),
        ("database", database::render),
        ("network", network::render),
        ("port_forward", port_forward::render),
        ("tunnels", tunnels::render),
        ("repeater", repeater::render),
        ("task_manager", task_manager::render),
        ("code_runner", code_runner::render),
        ("runtime_tools.java", runtime_tools::render_java),
        (
            "runtime_tools.jvm_process",
            runtime_tools::render_jvm_process,
        ),
        ("runtime_tools.csharp", runtime_tools::render_csharp),
        ("post_ex.bof", post_ex::render_bof),
        ("post_ex.reflective_dll", post_ex::render_reflective_dll),
        ("post_ex.memory_spider", post_ex::render_memory_spider),
        (
            "post_ex.memshell_injector",
            post_ex::render_memshell_injector,
        ),
    ];

    // Warmup frame triggers async in-memory loads (audit rows, DB configs, tunnels/logs, history)
    {
        let warmup_ctx = egui::Context::default();
        let _ = fonts::configure_fonts(&warmup_ctx);
        theme::apply_theme(&warmup_ctx, ThemeMode::Dark);
        let warmup_raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        for (_, render_fn) in panels {
            let _ = warmup_ctx.run(warmup_raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_fn(ui, shell_id, &mut state);
                });
            });
        }
        std::thread::sleep(Duration::from_millis(25));
        state.poll_backend();
    }

    // 3. Render all 10 Phase 4 modules at narrow 720x540 & standard 1280x800 in Dark/Light
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        state.theme = mode;
        let ctx = egui::Context::default();
        let _ = fonts::configure_fonts(&ctx);
        theme::apply_theme(&ctx, mode);

        for (w, h) in [(720.0_f32, 540.0_f32), (1280.0_f32, 800.0_f32)] {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w, h),
                )),
                ..Default::default()
            };
            for (name, render_fn) in panels {
                for _frame in 0..2 {
                    let out = ctx.run(raw.clone(), |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            render_fn(ui, shell_id, &mut state);
                        });
                    });
                    assert!(
                        !out.shapes.is_empty(),
                        "{name} rendered empty output at {w}x{h} in {mode:?}"
                    );
                    state.poll_backend();
                }
            }
        }
    }

    let _ = state.backend.delete_tunnel(fwd_tunnel.id).wait_blocking();
    let _ = state.backend.delete_tunnel(socks_tunnel.id).wait_blocking();
}

#[test]
fn tasks_drawer_empty_state_fills_full_height() {
    use crate::ui::{fonts, tasks_drawer, theme};

    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    assert!(state.tasks.is_empty());

    let ctx = egui::Context::default();
    let _ = fonts::configure_fonts(&ctx);
    theme::apply_theme(&ctx, ThemeMode::Dark);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 600.0),
        )),
        ..Default::default()
    };

    let mut last_texts = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    tasks_drawer::render_window_contents(ui, &mut state);
                });
        });
        last_texts.clear();
        for clipped in &out.shapes {
            collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut last_texts);
        }
    }

    let (_, hint_rect) = last_texts
        .iter()
        .find(|(t, _)| t.contains("暂无异步任务"))
        .expect("expected empty tasks hint in tasks drawer");
    assert!(
        (200.0..=440.0).contains(&hint_rect.center().y),
        "empty tasks hint should be vertically centered in 900x600 viewport, got y={}",
        hint_rect.center().y
    );
}

#[test]
fn split_vertical_panes_preserves_min_height_for_short_content() {
    use crate::ui::workbench::common::{split_vertical_panes_resizable, SplitPaneSpec};
    use crate::ui::{fonts, theme};

    let ctx = egui::Context::default();
    let _ = fonts::configure_fonts(&ctx);
    theme::apply_theme(&ctx, ThemeMode::Dark);
    let palette = theme::palette(ThemeMode::Dark);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 600.0),
        )),
        ..Default::default()
    };

    let mut dummy = ();
    let mut bottom_start_y: Option<f32> = None;
    let mut last_texts = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    split_vertical_panes_resizable(
                        ui,
                        &palette,
                        SplitPaneSpec::new(egui::Id::new("reg_vsplit_min_h"), 0.5, 240.0, 140.0),
                        &mut dummy,
                        |ui, _, _| {
                            ui.allocate_ui(egui::vec2(200.0, 40.0), |ui| {
                                ui.label("TOP_SHORT_LABEL");
                            });
                        },
                        |ui, _, _| {
                            bottom_start_y = Some(ui.cursor().top());
                            ui.label("BOTTOM_PANE_MARKER");
                        },
                    );
                });
        });
        last_texts.clear();
        for clipped in &out.shapes {
            collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut last_texts);
        }
    }

    let y = bottom_start_y.expect("bottom pane should render");
    assert!(
        y >= 240.0,
        "bottom pane must start at y >= 240.0 even when top content is 40px, got y={y}"
    );
    let (_, marker_rect) = last_texts
        .iter()
        .find(|(t, _)| t == "BOTTOM_PANE_MARKER")
        .expect("bottom pane marker label should be painted");
    assert!(
        marker_rect.min.y >= 240.0,
        "bottom pane marker rect should start below y >= 240.0, got {:?}",
        marker_rect
    );
}

#[test]
fn audit_tasks_detail_header_does_not_overlap_copy_button() {
    use std::time::Duration;

    use crate::backend::{RuntimeKind, ServerMode};
    use crate::ui::pages::audit_tasks;
    use crate::ui::{fonts, theme};

    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let shell_id = "audit-overlap-shell";
    let mut profile = ShellProfile {
        id: shell_id.to_string(),
        url: "http://127.0.0.1:18080/gateway/very/long/endpoint/shell.jsp".to_string(),
        runtime: RuntimeKind::Java,
        server_mode: ServerMode::Mini,
        payload: "json".to_string(),
        cryption: "xor".to_string(),
        remark: "prod-gateway-cluster-node-very-long-descriptive-remark-for-overlap-regression-01"
            .to_string(),
        ..ShellProfile::default()
    };
    profile.auth.password = "pass".to_string();
    profile.auth.secret_key = "secret-1234".to_string();
    profile.auth.runtime_key = "rt-key".to_string();

    let saved_shell = backend
        .save_shell(profile)
        .wait_blocking()
        .expect("save shell for audit");
    backend
        .save_note(
            shell_id,
            "long-audit-summary-abcdefghijklmnopqrstuvwxyz-0123456789-abcdefghijklmnopqrstuvwxyz",
        )
        .wait_blocking()
        .expect("save note for audit");

    let mut state = DesktopAppState::new(backend);
    state.shells.push(saved_shell);

    let ctx = egui::Context::default();
    let _ = fonts::configure_fonts(&ctx);
    theme::apply_theme(&ctx, ThemeMode::Dark);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1200.0, 760.0),
        )),
        ..Default::default()
    };

    let mut texts = Vec::new();
    for _ in 0..40 {
        let out = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    audit_tasks::render(ui, &mut state);
                });
        });
        state.poll_backend();
        texts.clear();
        for clipped in &out.shapes {
            collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
        }
        if texts.iter().any(|(t, _)| t == "复制 JSON") {
            let out2 = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        audit_tasks::render(ui, &mut state);
                    });
            });
            texts.clear();
            for clipped in &out2.shapes {
                collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let (_, copy_rect) = texts
        .iter()
        .find(|(t, _)| t == "复制 JSON")
        .expect("expected 复制 JSON button in audit detail header");

    for (label, rect) in &texts {
        if label == "复制 JSON" || rect.width() <= 0.0 || rect.height() <= 0.0 {
            continue;
        }
        let y_overlap = rect.min.y.max(copy_rect.min.y) < rect.max.y.min(copy_rect.max.y);
        if y_overlap {
            let x_overlap =
                rect.max.x > copy_rect.min.x + 1.0 && rect.min.x < copy_rect.max.x - 1.0;
            assert!(
                !x_overlap,
                "audit detail header item `{label}` ({rect:?}) overlaps 复制 JSON ({copy_rect:?})"
            );
        }
    }
}

#[test]
fn task_manager_header_spans_full_width_after_resize() {
    use crate::ui::workbench::task_manager;
    use crate::ui::{fonts, theme};

    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    let shell_id = "tm-resize-shell";

    let ctx = egui::Context::default();
    let _ = fonts::configure_fonts(&ctx);
    theme::apply_theme(&ctx, ThemeMode::Dark);

    let narrow_raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1100.0, 700.0),
        )),
        ..Default::default()
    };
    for _ in 0..2 {
        let _ = ctx.run(narrow_raw.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    task_manager::render(ui, shell_id, &mut state);
                });
        });
    }

    let wide_raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1240.0, 700.0),
        )),
        ..Default::default()
    };
    let mut wide_texts = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(wide_raw.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    task_manager::render(ui, shell_id, &mut state);
                });
        });
        wide_texts.clear();
        for clipped in &out.shapes {
            collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut wide_texts);
        }
    }

    let (_, op_rect) = wide_texts
        .iter()
        .find(|(t, r)| t == "操作" && r.min.y < 120.0)
        .expect("expected 操作 header text in task manager table");
    assert!(
        op_rect.min.x > 1100.0,
        "after resizing 1100->1240, 操作 header should shift right (x > 1100.0), got {:?}",
        op_rect
    );
}

#[test]
fn home_offline_latency_distinguishes_timeout_from_failure() {
    use crate::ui::pages::home;
    use crate::ui::{fonts, theme};

    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);

    let p_timeout = ShellProfile {
        id: "offline-timeout".to_string(),
        url: "http://10.0.0.11:8080/a.jsp".to_string(),
        remark: "node-timeout".to_string(),
        ..ShellProfile::default()
    };
    let p_failed = ShellProfile {
        id: "offline-failed".to_string(),
        url: "http://10.0.0.12:8080/b.jsp".to_string(),
        remark: "node-failed".to_string(),
        ..ShellProfile::default()
    };
    state
        .shells
        .push(PublicShellProfile::from_profile(&p_timeout));
    state
        .shells
        .push(PublicShellProfile::from_profile(&p_failed));
    state.mark_shell_offline("offline-timeout", "request timed out");
    state.mark_shell_offline(
        "offline-failed",
        "not found: c2 profile not found: default_aes",
    );

    let ctx = egui::Context::default();
    let _ = fonts::configure_fonts(&ctx);
    theme::apply_theme(&ctx, ThemeMode::Dark);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 760.0),
        )),
        ..Default::default()
    };

    let mut texts = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    home::render(ui, &mut state);
                });
        });
        texts.clear();
        for clipped in &out.shapes {
            collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
        }
    }

    assert!(
        texts.iter().any(|(t, _)| t == "超时"),
        "expected 超时 latency label for timed-out offline shell"
    );
    assert!(
        texts.iter().any(|(t, _)| t == "失败"),
        "expected 失败 latency label for non-timeout offline shell error"
    );
}

#[test]
fn two_target_windows_isolate_split_pane_ids() {
    use crate::ui::workbench::common::split_two_panes;
    use crate::ui::{fonts, theme};

    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);

    let ctx = egui::Context::default();
    let _ = fonts::configure_fonts(&ctx);
    theme::apply_theme(&ctx, ThemeMode::Dark);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1200.0, 700.0),
        )),
        ..Default::default()
    };

    let mut id_s1: Option<egui::Id> = None;
    let mut id_s2: Option<egui::Id> = None;
    let mut texts = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    ui.allocate_ui(egui::vec2(1200.0, 320.0), |ui| {
                        ui.push_id(("wb_viewport", "s1"), |ui| {
                            id_s1 = Some(ui.make_persistent_id("wb_split_two_panes"));
                            split_two_panes(
                                ui,
                                &mut state,
                                |ui, _, _| {
                                    ui.label("S1_LEFT");
                                },
                                |ui, _, _| {
                                    ui.label("S1_RIGHT");
                                },
                            );
                        });
                    });
                    ui.allocate_ui(egui::vec2(1200.0, 320.0), |ui| {
                        ui.push_id(("wb_viewport", "s2"), |ui| {
                            id_s2 = Some(ui.make_persistent_id("wb_split_two_panes"));
                            split_two_panes(
                                ui,
                                &mut state,
                                |ui, _, _| {
                                    ui.label("S2_LEFT");
                                },
                                |ui, _, _| {
                                    ui.label("S2_RIGHT");
                                },
                            );
                        });
                    });
                });
        });
        texts.clear();
        for clipped in &out.shapes {
            collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
        }
    }

    assert_ne!(
        id_s1.expect("s1 split id"),
        id_s2.expect("s2 split id"),
        "distinct wb_viewport scopes must yield distinct split_two_panes IDs"
    );
    for marker in ["S1_LEFT", "S1_RIGHT", "S2_LEFT", "S2_RIGHT"] {
        assert!(
            texts.iter().any(|(t, _)| t == marker),
            "expected `{marker}` to render cleanly without ID clash"
        );
    }
}

fn collect_text_shapes_with_clip(
    shape: &egui::epaint::Shape,
    clip: egui::Rect,
    out: &mut Vec<(String, egui::Rect, egui::Rect)>,
) {
    match shape {
        egui::epaint::Shape::Text(t) => {
            out.push((t.galley.text().to_string(), t.visual_bounding_rect(), clip));
        }
        egui::epaint::Shape::Vec(items) => {
            for s in items {
                collect_text_shapes_with_clip(s, clip, out);
            }
        }
        _ => {}
    }
}

#[test]
fn audit_tasks_six_rows_render_fully_unclipped() {
    use std::time::Duration;

    use crate::backend::{RuntimeKind, ServerMode};
    use crate::ui::pages::audit_tasks;
    use crate::ui::{fonts, theme};

    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let shell_id = "audit-six-rows-shell";
    let mut profile = ShellProfile {
        id: shell_id.to_string(),
        url: "http://127.0.0.1:18080/six_rows.jsp".to_string(),
        runtime: RuntimeKind::Java,
        server_mode: ServerMode::Mini,
        payload: "json".to_string(),
        cryption: "xor".to_string(),
        remark: "six-rows-regression".to_string(),
        ..ShellProfile::default()
    };
    profile.auth.password = "pass".to_string();
    profile.auth.secret_key = "secret-1234".to_string();
    profile.auth.runtime_key = "rt-key".to_string();

    // Seed 6 audit records (IDs 1..=6) with distinct actions (shell.create, shell.update, shell.note).
    let saved_shell = backend
        .save_shell(profile.clone())
        .wait_blocking()
        .expect("save initial shell (audit id 1)");
    profile.remark = "six-rows-regression-updated".to_string();
    let _ = backend
        .save_shell(profile)
        .wait_blocking()
        .expect("update shell (audit id 2)");
    for idx in 3..=6 {
        backend
            .save_note(shell_id, format!("audit-note-{idx}"))
            .wait_blocking()
            .unwrap_or_else(|e| panic!("save note {idx} failed: {e}"));
    }

    let seeded = backend
        .list_audit(20)
        .wait_blocking()
        .expect("list seeded audit entries");
    assert_eq!(seeded.len(), 6, "expected exactly 6 seeded audit records");

    let mut state = DesktopAppState::new(backend);
    state.shells.push(saved_shell);

    let ctx = egui::Context::default();
    let _ = fonts::configure_fonts(&ctx);
    theme::apply_theme(&ctx, ThemeMode::Dark);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1080.0, 720.0),
        )),
        ..Default::default()
    };

    let mut loaded = false;
    let mut entries_with_clip = Vec::new();
    for _ in 0..40 {
        let out = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    audit_tasks::render(ui, &mut state);
                });
        });
        state.poll_backend();
        entries_with_clip.clear();
        for clipped in &out.shapes {
            collect_text_shapes_with_clip(
                &clipped.shape,
                clipped.clip_rect,
                &mut entries_with_clip,
            );
        }
        if entries_with_clip.iter().any(|(t, _, _)| t == "共 6 条") {
            // Run 2 settle frames once all 6 records are loaded.
            for _ in 0..2 {
                let out_settle = ctx.run(raw.clone(), |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            audit_tasks::render(ui, &mut state);
                        });
                });
                entries_with_clip.clear();
                for clipped in &out_settle.shapes {
                    collect_text_shapes_with_clip(
                        &clipped.shape,
                        clipped.clip_rect,
                        &mut entries_with_clip,
                    );
                }
            }
            loaded = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    assert!(loaded, "audit_tasks should load all 6 seeded audit records");

    let detail_header_y = entries_with_clip
        .iter()
        .find(|(t, _, _)| t == "复制 JSON")
        .map(|(_, r, _)| r.min.y)
        .expect("expected 复制 JSON detail header below audit table");

    let mut row_min_ys = Vec::new();
    for id_str in ["6", "5", "4", "3", "2", "1"] {
        let (_, raw_rect, clip_rect) = entries_with_clip
            .iter()
            .find(|(t, r, _)| t == id_str && r.min.x < 70.0 && r.min.y < detail_header_y)
            .unwrap_or_else(|| {
                panic!("expected audit table row ID `{id_str}` to render above detail pane")
            });
        let visible = raw_rect.intersect(*clip_rect);
        assert!(
            visible.height() >= 8.0,
            "audit row ID `{id_str}` should have visible text height >= 8.0, got {} (raw={raw_rect:?}, clip={clip_rect:?})",
            visible.height()
        );
        assert!(
            raw_rect.max.y <= clip_rect.max.y + 0.5,
            "audit row ID `{id_str}` must not be clipped at bottom (raw={raw_rect:?}, clip={clip_rect:?})"
        );
        row_min_ys.push((id_str, raw_rect.min.y));
    }

    assert!(
        row_min_ys[5].1 > row_min_ys[0].1,
        "expected row ID `1` to render below row ID `6` in descending audit table, got {row_min_ys:?}"
    );
}

#[test]
fn about_page_renders_without_text_overlap() {
    use crate::ui::pages::about;
    use crate::ui::{fonts, theme};

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut state = DesktopAppState::new(backend);
        state.theme = mode;

        let ctx = egui::Context::default();
        let _ = fonts::configure_fonts(&ctx);
        theme::apply_theme(&ctx, mode);

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(580.0, 260.0),
            )),
            ..Default::default()
        };

        let mut texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        about::render(ui, &mut state);
                    });
            });
            texts.clear();
            for clipped in &out.shapes {
                collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
            }
        }

        let (shortcut_idx, (_, shortcut_rect)) = texts
            .iter()
            .enumerate()
            .find(|(_, (t, _))| t == "快捷键 (?)")
            .unwrap_or_else(|| panic!("expected `快捷键 (?)` in about page ({mode:?})"));

        assert!(
            shortcut_rect.width() > 0.0 && shortcut_rect.height() > 0.0,
            "shortcut button rect must be non-empty in {mode:?}: {shortcut_rect:?}"
        );

        for (idx, (other_text, other_rect)) in texts.iter().enumerate() {
            if idx == shortcut_idx || other_rect.width() <= 0.0 || other_rect.height() <= 0.0 {
                continue;
            }
            assert!(
                !shortcut_rect.intersects(*other_rect),
                "about page ({mode:?}): `快捷键 (?)` ({shortcut_rect:?}) intersects `{other_text}` ({other_rect:?})"
            );
        }
    }
}

#[test]
fn tasks_drawer_resize_keeps_action_column_visible_and_hint_centered() {
    use crate::ui::{fonts, tasks_drawer, theme};

    let backend = BackendHandle::new_in_memory().expect("in-memory backend");
    let mut state = DesktopAppState::new(backend);
    assert!(state.tasks.is_empty());

    let ctx = egui::Context::default();
    let _ = fonts::configure_fonts(&ctx);
    theme::apply_theme(&ctx, ThemeMode::Dark);

    // Frame 1: render wide (1024x560) so TableBuilder caches wide column widths.
    let wide_raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1024.0, 560.0),
        )),
        ..Default::default()
    };
    let _ = ctx.run(wide_raw, |ctx| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                tasks_drawer::render_window_contents(ui, &mut state);
            });
    });

    // Frames 2 & 3: resize to 800x480 and ensure columns refit without horizontal overflow.
    let narrow_raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 480.0),
        )),
        ..Default::default()
    };
    let mut texts_with_clip = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(narrow_raw.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    tasks_drawer::render_window_contents(ui, &mut state);
                });
        });
        texts_with_clip.clear();
        for clipped in &out.shapes {
            collect_text_shapes_with_clip(&clipped.shape, clipped.clip_rect, &mut texts_with_clip);
        }
    }

    let (_, op_raw_rect, op_clip_rect) = texts_with_clip
        .iter()
        .find(|(t, _, _)| t == "操作")
        .expect("expected 操作 header text in tasks drawer after resize to 800x480");
    let op_visible = op_raw_rect.intersect(*op_clip_rect);
    assert!(
        op_visible.width() > 0.0 && op_visible.height() > 0.0,
        "操作 header should remain visible after resize to 800x480 (raw={op_raw_rect:?}, clip={op_clip_rect:?})"
    );
    assert!(
        op_raw_rect.max.x <= 800.0,
        "操作 header must stay within 800px viewport (not pushed off-screen), got {op_raw_rect:?}"
    );

    let (_, hint_raw_rect, hint_clip_rect) = texts_with_clip
        .iter()
        .find(|(t, _, _)| t.contains("暂无异步任务"))
        .expect("expected 暂无异步任务 empty hint in tasks drawer");
    let hint_visible = hint_raw_rect.intersect(*hint_clip_rect);
    assert!(
        hint_visible.width() > 0.0 && hint_visible.height() > 0.0,
        "empty tasks hint should be visible (raw={hint_raw_rect:?}, clip={hint_clip_rect:?})"
    );
    assert!(
        (hint_raw_rect.center().x - 400.0).abs() <= 36.0,
        "empty tasks hint should be centered in 800px viewport (|center.x - 400| <= 36), got center.x={} (raw={hint_raw_rect:?})",
        hint_raw_rect.center().x
    );
}

#[test]
fn profiles_flat_chain_editor_renders_dark_and_light_cleanly() {
    use std::time::Duration;

    use crate::ui::pages::profiles;
    use crate::ui::{fonts, theme};

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut state = DesktopAppState::new(backend);
        state.theme = mode;

        let ctx = egui::Context::default();
        let _ = fonts::configure_fonts(&ctx);
        theme::apply_theme(&ctx, mode);

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1080.0, 700.0),
            )),
            ..Default::default()
        };

        let mut loaded = false;
        let mut shape_count = 0usize;
        let mut texts = Vec::new();
        for _ in 0..40 {
            let out = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        profiles::render(ui, &mut state);
                    });
            });
            state.poll_backend();
            shape_count = out.shapes.len();
            texts.clear();
            for clipped in &out.shapes {
                collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
            }
            if texts.iter().any(|(t, _)| t.contains("基础配置")) {
                // Run 2 settle frames in this theme once initial profile data has loaded.
                for _ in 0..2 {
                    let out_settle = ctx.run(raw.clone(), |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                profiles::render(ui, &mut state);
                            });
                    });
                    shape_count = out_settle.shapes.len();
                    texts.clear();
                    for clipped in &out_settle.shapes {
                        collect_text_shapes(&clipped.shape, clipped.clip_rect, &mut texts);
                    }
                }
                loaded = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(
            loaded,
            "profiles page ({mode:?}) should load initial profile form editor"
        );
        assert!(
            shape_count > 0,
            "profiles page ({mode:?}) should emit non-empty paint shapes"
        );
        for expected in ["请求加密链", "响应加密链", "基础配置", "静态变量"] {
            assert!(
                texts.iter().any(|(t, _)| t.contains(expected)),
                "profiles page ({mode:?}) expected `{expected}` in rendered texts"
            );
        }
    }
}
