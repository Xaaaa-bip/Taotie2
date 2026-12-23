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
    assert_eq!(WorkbenchTab::ALL.len(), 20);
    assert_eq!(WorkbenchDomain::ALL.len(), 5);
    let domain_count: usize = WorkbenchDomain::ALL.iter().map(|d| d.tabs().len()).sum();
    assert_eq!(domain_count, 20);
    let grouped_count: usize = WorkbenchTab::GROUPS
        .iter()
        .map(|(_, tabs)| tabs.len())
        .sum();
    assert_eq!(grouped_count, 20);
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
    // and verify a second frame confirms the command was submitted.
    std::thread::sleep(std::time::Duration::from_millis(25));
    let _ = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            cmd_exec::render(ui, "enter-shell", &mut state);
        });
    });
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
