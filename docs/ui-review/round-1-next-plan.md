# Round 1 → Round 2 增量修复计划（严格“只做加减法” + 12 项红线守卫）

> **目标**：一次性清零 Round 1 发现的全部 5 项 P0 与 13 项 P1 缺陷，同时保持现有 91 个测试（含 12 项红线断言）100% 绿灯，将四方均分从 `6.20` 拉升至 `8.5+`。

---

## 一、红线裁决（驳回/微调项，确保零测试回归）
1. **驳回删除 Workbench Target Header 的 `[刷新]`/`[关闭]` 按钮**：红线测试 #5 (`workbench_header_disconnect_only_when_online_and_shows_opened_tabs`) 强断言 `"测试"`/`"刷新"`/`"编辑"`/`"断开"`/`"关闭"` 全部存在，原样保留。
2. **保留 `BaseInfo` 工具栏 `"待探测"` 徽章**：红线测试 #6 (`base_info_and_file_manager_do_not_spin_on_unknown_target`) 强断言 `"待探测"` 与 `"接口地址"` 存在；改将其移至筛选栏右侧或以 `vline` 清晰区隔，消除与 `[全部]` 筛选按钮的混淆。
3. **保留 `FileManager` 空态精确串 `"目录尚未加载"` 与 `Home` 备注精确串 `"local tomcat"`**。
4. **保留 `theme::tests::palette_wcag_contrast_and_surface_hierarchy_invariants` 全部对比度与亮度单调性不变量**。

---

## 二、5 路并行修复分工（文件 100% 互斥）

### Worker R1-A：设计底座与共享原语（`fonts.rs`, `theme.rs`, `components.rs`, `workbench/common.rs`）
1. **`fonts.rs` [P0-1]**：`Proportional` 与 `semibold` 链尾追加 `C:\Windows\Fonts\seguisym.ttf`（存在时加载，零影响无系统字体环境）；单测补充 `'×'`, `'▼'`, `'▲'`, `'◀'`, `'▶'`, `'→'`, `'·'`, `'…'` 零豆腐块断言。
2. **`theme.rs` [P1-1 / P1-10]**：
   - `apply_theme(ctx, mode)` 同步发送 `ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(sys_theme))`（彻底根治亮色模式原生黑标题栏）。
   - Dark `text_disabled` 由 `#5D6472` 提亮至 `#6E7787`（提升 FileManager 暗色禁用图标/文案可读性，保持 WCAG 不变量全绿）；Dark 复选框/未激活边框增强可见度。
3. **`components.rs` [P0-4 / P1-4]**：
   - `paint_table_header_bg` 与 `paint_table_cell_bg` 底边/右边线内缩 `0.5px`（`rect.bottom() - 0.5`、`rect.right() - 0.5`），根治 `16_tasks_drawer` `Column::exact` 表头断线。
   - `status_badge` 改为 `allocate_exact_size(vec2(text_w + 10.0, 18.0), Sense::hover())` 直接自绘，彻底根治 `12_mcp` 26px 表格行中徽章上下零间距黏连。
4. **`workbench/common.rs` [P0-5 / P1-2]**：
   - `render_result_area_with_meta` 空态 `allocate_ui_with_layout` 内补 `ui.set_min_height(inner_h)` 并将空态垂直居中 `(inner_h - 48.0).max(8.0) * 0.5`，根治 `32/33/34` 右侧输出框半高塌缩。
   - `wb_tunnel_logs_panel` 折叠分支改用 `allocate_ui_with_layout(vec2(avail_w, metrics::SUB_BAR_H), Layout::left_to_right(Align::Center), ...)`，彻底消除折叠日志条在剩余空间正中悬空。

### Worker R1-B：主壳、弹窗、状态栏与任务窗（`state.rs`, `app.rs`, `topbar.rs`, `statusbar.rs`, `tasks_drawer.rs`）
1. **`state.rs` [P1-8]**：`ToolWindowKind::Settings` 默认尺寸调为 `[880.0, 560.0]`（默认展示 164px 左侧栏且消灭 70% 垂直留白）；`ToolWindowKind::Tasks` 调为 `[800.0, 480.0]`。
2. **`app.rs` [P0-4 / P1-1 / P1-3 / P1-6 / P1-13]**：
   - 为所有 `ViewportBuilder`（目标窗、工具窗、表单窗）加 `.with_theme(sys_theme)`，并在主题切换时向已开子视口广播 `ViewportCommand::SetTheme(sys_theme)`。
   - `render_tool_viewports` 去掉外层 `Margin::same(10)` 改 `Margin::same(0)`，消除 10px 灰框夹层。
   - `render_target_viewports` **恢复 `FileManager` 的工作台底部状态栏**（删除 `active_tab != WorkbenchTab::FileManager` 跳过条件）。
   - `render_target_status_strip` 的模块分组名改为直接从 `TopWorkbenchGroup::from_tab(active_tab).label()` 派生（修正 `HTTP 重放` 与 `网络状态`/`操作审计` 分组名漂移）。
   - `render_toasts_for_owner` 为 `body_w` 容器显式设 `ui.set_max_width(body_w)` + clip rect，防止长无空格错误串把 `×/复制/日志` 顶出窗外。
   - `ShellFormModal`：默认高收敛至 `[560.0, 468.0]`；必填 `*` 统一用 `palette.danger`；排查并移除下拉/提示文本异常下划线；`去配置` 改为 `secondary_button`；等宽输入补 `.vertical_align(Align::Center)`。
3. **`topbar.rs` [P0-3 / P1-4]**：
   - 目标 CRUD 与全局工具分区排布：`[+ 新建] [打开] [编辑] [测试] [批量测活] | [生成] [流量配置] [MCP] [审计]`（`打开`/`编辑`/`测试` 随选中目标启用），直接解决主界面缺少打开/编辑目标入口痛点。
   - 状态筛选默认文案 `"状态"` → `"全部状态"`。
4. **`statusbar.rs` [P2]**：数据库路径默认显 `DB: data.db`（hover 显示完整路径），日志抽屉冗余 `[收起]` 改为图标 `×`。
5. **`tasks_drawer.rs` [P1-4 / P1-8]**：表格撑满 `ui.available_height()`（不再缩成顶部 80px 小盒），消除表头多余底色块，空态补充清晰引导句，顶部保留适当内边距（配合工具窗 `Margin::same(0)`）。

### Worker R1-C：首页、流量配置与载荷生成（`pages/home.rs`, `pages/profiles.rs`, `pages/generator.rs`）
1. **`pages/home.rs` [P1-4]**：
   - 列宽调整为 `(80, 196, remainder(>=220), 108, 120, 168, 68)`，让 `备注`、`net_framework`、`socks5://127.0.0.1:1080` 完整展示无截断。
   - 截断省略号清理尾部 `.` 并统一用 `…`（消除 `SpringB..` / `....`）。
2. **`pages/profiles.rs` [P0-1 / P0-2 / P1-7]**：
   - `render_keys_section` 改 `ui.add_sized([input_w, metrics::CONTROL_H], TextEdit::singleline(val)...vertical_align(Align::Center))` 根治 32px 塌缩。
   - 链步骤删除按钮 `"✕"` → `"×"`（清零 8 处豆腐块）。
   - 修正右顶栏按钮顺序，使 `primary_button("保存" / "另存为")` 位于最右侧（`right_to_left` 首位渲染）。
   - 链路摘要加 `.truncate()` + hover 全文 + `8px` 右边距；`还原` 禁用态保留 `1px` 弱描边；表单 `TextEdit` 统一 `.vertical_align(Align::Center)`；内容区补 `Margin::symmetric(12, 8)` 与底部滚动留白。
3. **`pages/generator.rs` [P0-3 / P1-11]**：
   - 将 `[复制凭据] [添加到目标...]` 移出 `gen_params_scroll` 固定钉在左栏底部（`hline` 分隔 + 从 `ScrollArea::max_height` 扣除底条高度），彻底根治裁切与 `混淆/处理器` 箭头倒翻 `▲`。
   - 统一术语 `"流量模板 (C2Profile)"` → `"流量配置"`；右空态补 `立即生成` 按钮；配合工具窗 `Margin::same(0)` 确保内边距舒适。

### Worker R1-D：设置、MCP、全局审计与关于（`pages/settings.rs`, `pages/mcp.rs`, `pages/audit_tasks.rs`, `pages/about.rs`）
1. **`pages/settings.rs` [P1-5 / P1-8]**：
   - 删除顶栏 `· <分类>` 与正文重复分类标题，消除 3 重重复标题；`保存基础设置` → `保存设置`。
   - 修复 `[ 暗色主题 | 亮色主题 ]` 蓝框套灰框双边框（激活段改扁平 `accent_soft`/`bg_selected` 填充无内描边）；配合外层 `Margin::same(0)` 加正文内边距 `(14, 10)`。
2. **`pages/mcp.rs` [P1-5]**：
   - 表格 `权限` 列取消大色块胶囊，改为 `5px` 语义圆点 + 语义文字（`只读` 绿 / `读写` 琥珀）；右侧详情头保留单枚紧凑 `status_badge` 并加大 `8px` 水平间距；`分类` 列宽加至 `104px` 防 `diagnosti...` 截断；顶栏 `共 N 个工具 · 协议 ...` 下沉到底部 `24px` 状态细条释放顶栏呼吸感。
3. **`pages/audit_tasks.rs` [P1-9]**：
   - 操作审计表格 + 底部 JSON 详情改用 `split_vertical_panes_resizable`（默认 `60%/40%`，详情最小 `186px`），彻底解决 JSON 第 7 行被腰斩；`摘要` 截断扩至 40 字符；修 `共 6 条` 空格。
4. **`pages/about.rs` [P2]**：
   - 字体行仅展示文件名（`msyh.ttc / CascadiaMono.ttf`），hover 显完整路径；全部 5 行统一对齐到同一 `egui::Grid` 标签列宽；删除冗余 `[关闭]` 按钮；配合外层 `Margin::same(0)` 补内边距 `(14, 12)`。

### Worker R1-E：工作台核心与扩展 13 模块精修（`workbench/{mod,base_info,cmd_exec,interactive_shell,file_manager,database,network,port_forward,tunnels,repeater,code_runner,runtime_tools,post_ex,audit}.rs`）
*(注：按文件量拆为 E1 与 E2 两个完全互斥并行子代理以提速！)*
- **Worker R1-E1（`workbench/{mod,base_info,cmd_exec,interactive_shell,file_manager,database}.rs`）**：
  - `mod.rs`：顶头在 `c2_profile` 非空时展示 `[java · default_aes]`（保留全部红线按钮文案）；后渗透侧栏分割线下方增加静音小标题 `"其他运行时"`。
  - `base_info.rs`：保留 `"待探测"` 精确徽章（红线 #6），但通过 `vline` 移至筛选按钮右侧/右对齐区，不再与 `[全部]` 混淆。
  - `cmd_exec.rs`：`Unknown` 态文案修正为 `# 目标尚未检测，可点击顶部「测试」检查连通性 · Enter 执行 · ↑↓ 历史`；统一 `UTF-8` / `常用命令` / `执行模板` 三个下拉按钮样式与 `▼` 间距。
  - `interactive_shell.rs`：**P0** `"设置 ▾"` → `"设置 ▼"`；移除 `[新建会话]` 左侧冗余 `[未连接]` 药丸；命令行 `TextEdit` 加 `4px` 左内边距防光标撞 `输`。
  - `file_manager.rs`：**P0** `"+ 新建 ▾"` / `"更多 ▾"` → `"+ 新建 ▼"` / `"更多 ▼"`；统一 `[←]` 为无框 `icon_button`；修正 `目录尚未加载` 与按钮居中；底条 `22px` 稳坐于共享工作台状态栏之上（浅色模式用清晰 `text_muted`）。
  - `database.rs`：SQL 工具栏下方补 `hline`、与上方连接栏增 `4px` 间距、SQL 编辑器接入 `numbered_workbench_code_area_with_lang` 行号；移除结果栏伪标签 `"查询结果"`；`"select"`/`"execute"` 改 `"查询 (SELECT)"`/`"更新 (DML)"`；左树选中改无厚框 `sidebar_nav_item` 柔选。
- **Worker R1-E2（`workbench/{network,port_forward,tunnels,repeater,code_runner,runtime_tools,post_ex,audit}.rs`）**：
  - `network.rs`：表格撑满 `available_height - footer_h` 让 `共 N 条` 稳坐底部；两组 `ALL` 筛选前加 `vline` + `协议:` / `状态:` 前缀；`原文` 改规范 `ghost_button`。
  - `port_forward.rs` & `tunnels.rs`：**P0** `tunnels.rs` `"认证 ▾"` → `"认证 ▼"`；两文件上方表格容器补 `ui.set_min_height(table_pane_h)` 让折叠日志条贴底不悬空；所有地址输入框补 `.vertical_align(Align::Center)`。
  - `repeater.rs`：**P0** `"选项 ▾"` / `"快捷头 ▾"` → `"选项 ▼"` / `"快捷头 ▼"`；右侧主按钮 `[发送]` 归最右（`[选项 ▼] [历史 (0)] [发送]`）；统一按钮描边节奏；URL 框补 `.vertical_align(Align::Center)`。
  - `code_runner.rs`：模式切换统一 `underline_tab`；单行输入补 `.vertical_align(Align::Center)`。
  - `runtime_tools.rs`：**P0** `Java 工具` 顶栏 `拉取 JVM 信息` 降级为 `secondary_button`（全页仅保留 `执行模块调用` 唯一蓝主按钮），`快捷诊断` 改清爽 `ghost_button`，单行输入补 `.vertical_align(Align::Center)`。
  - `post_ex.rs`：未加载 `.o`/`.dll` 文件时禁用主按钮并提示 `"未选择文件"`；加载 `.o` 文件时按 COFF 魔数自动切 `bof_x64`/`bof_x86`；单行输入补 `.vertical_align(Align::Center)`。
  - `audit.rs`：`ID` 单元格改左对齐与表头 `ID ▼` 对齐；列名 `"结果"` → `"状态"`；`详情` 单元格加 `8px` 右留白防贴边；有数据时默认选中首条以便直接审阅底部 JSON 详情。

---

## 三、验证与 Round 2 复审门禁
1. `cargo fmt --all -- --check` + `cargo clippy --all-targets -- -D warnings` + `cargo test --all-targets` + `cargo build` 全绿（含新增字体符号测试）。
2. 全量重截 Round 2 截图至 `docs/ui-review/round-2/`（全员前景 `CopyFromScreen` + 非黑屏像素校验，确保 `31_wb_task_manager_dark.png` 与 `36_test_modal_toast_dark.png` 100% 真实可见，并补截 `03` 展开侧栏与 `37_wb_note_dark.png`）。
3. 再派 4 位独立评审子代理对照 Round 2 截图盲评打分，验证 P0/P1 清零与均分跃升。
