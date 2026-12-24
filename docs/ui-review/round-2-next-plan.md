# Round 2 → Round 3 增量修复方案 (`round-2-next-plan.md`)

> **原则**：严格“只做加减法”，仅修改 `apps/ws-desktop/src/ui/**`，零新增依赖，零触碰 `crates/*` 与 `src/backend/*`，100% 保持 12 项红线测试与现有 95 项测试全绿，并新增 6 项几何/路由回归单测。  
> **目标**：清零全部 2 项 P0 + 10 项 P1，四视角评分均达到 `>= 8.5 / 10.0`。

---

## 并行分工矩阵（6 组完全互斥文件，零写冲突）

### Worker R2-A — 设计系统、字体、顶栏与公共分栏原语
- **独占文件**：
  1. `apps/ws-desktop/src/ui/theme.rs`
  2. `apps/ws-desktop/src/ui/fonts.rs`
  3. `apps/ws-desktop/src/ui/topbar.rs`
  4. `apps/ws-desktop/src/ui/workbench/common.rs`
  5. `apps/ws-desktop/src/ui/pages/mod.rs`
- **定点改造**：
  - `theme.rs`：浅色主题将 `code_bg` 调整为 `Color32::WHITE`（修复浅色编辑器灰底主从反转），同时确认 `bg_elevated` 保持柔和浅灰 `#F3F5F8` 且 `palette_wcag_contrast_and_surface_hierarchy_invariants` 单测全绿；深色 `success` 提亮至 `#64BE6E` 提升暗底对比度。
  - `fonts.rs`：将 `symbol_key` 追加到 `FontFamily::Monospace` 兜底链。
  - `topbar.rs`：`desktop_menu_bar` 与 `desktop_command_bar` 均显式设置 `.show_separator_line(false)`，用 `palette.divider` 细线取代浅色模式下突兀的纯黑 1px 分隔线。
  - `workbench/common.rs`：
    - `split_vertical_panes_resizable` 两个子窗格首行强制 `ui.set_min_size(egui::vec2(total_w, top_h))` / `ui.set_min_size(egui::vec2(total_w, bottom_h))`；
    - `split_two_panes_resizable` 两个子窗格首行强制 `ui.set_min_size(egui::vec2(left_w, total_h))` / `ui.set_min_size(egui::vec2(right_w, total_h))`；
    - `wb_header_cell` / `wb_sortable_header_cell` 将 `ui.horizontal_centered` 换为 `ui.with_layout(Layout::left_to_right(Align::Center), ...)`；
    - `workbench_table_frame` 内部强制 `ui.set_min_width(pane_w)` 并提供表头通栏底色绘制支持，彻底消除右边缘缺口。
  - `pages/mod.rs`：表格选中行文字统一常规字重，消除比例字粗、等宽字细的半粗割裂感。

---

### Worker R2-B — 主宿主、Toast 对齐与跨窗路由、多窗 ID 隔离、目标表单与任务抽屉
- **独占文件**：
  1. `apps/ws-desktop/src/ui/state.rs`
  2. `apps/ws-desktop/src/ui/app.rs`
  3. `apps/ws-desktop/src/ui/tasks_drawer.rs`
- **定点改造**：
  - `state.rs`：补充 `toast_for_owner(owner, level, message)`，保留现有 `toast_info` / `toast_error` 行为兼容。
  - `app.rs`：
    - **Toast 垂直对齐（P1-4）**：`render_toasts_for_owner` 将外层 `ui.horizontal` 改为 `ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), ...)`，对称 `Margin::symmetric(10, 8)`，消除 2 行错误下沉 12px 与按钮悬空错位。
    - **异步 Toast 归属路由（P1-4）**：为 `pending_inline_tests`（及 `pending_delete_shell`/`pending_close_shell`）记录发起 `ModalOwner`，回包时路由至原视口；CLI `--open-shell <id> --test-shell` 触发的测活归属 `ModalOwner::Target(id)`（保留在主窗触发测活时归属 `ModalOwner::Main`）。
    - **多窗 ID 隔离（P1-4）**：在 `render_target_windows` 调用 `workbench::render` 外层包裹 `ui.push_id(("wb_viewport", &shell_id), |ui| ...)`。
    - **ShellForm 表单精细对齐（P1-4）**：第 2 行（流量配置 + 刷新 + 去配置）与第 3 行（运行时 + 编码）宽度按 `full_field_w` 精确扣减，与第 1/4/5/6 行右边缘齐平；激活 Tab 蓝色下划线零缝贴合底部分隔线；快捷键提示挪至底栏中间行内，缩减弹窗底部 ~80px 空洞；新建模式若当前未选流量配置且列表非空则自动预选首项（注意不破坏 `shell_form_modal_parses_and_validates_all_fields` 单测）。
  - `tasks_drawer.rs`（P1-1）：
    - 移除外层 `Margin::same(10)` 与圆角外边框，改为通栏无边距 `bg_surface`；
    - `render_empty_hint` 首行补 `ui.set_min_size(egui::vec2(avail_w, box_h))`，彻底消除半高截断与空态贴底；
    - 统一 Tab 计数文案（`异步任务 (N)` / `文件传输 (N)`）。

---

### Worker R2-C — 首页目标列表、流量配置、MCP 与系统设置
- **独占文件**：
  1. `apps/ws-desktop/src/ui/pages/home.rs`
  2. `apps/ws-desktop/src/ui/pages/profiles.rs`
  3. `apps/ws-desktop/src/ui/pages/mcp.rs`
  4. `apps/ws-desktop/src/ui/pages/settings.rs`
- **定点改造**：
  - `home.rs`（P0-2 + P2）：`TargetConnState::Offline { error, .. }` 仅当 `error` 含 `timeout` / `timed out` / `超时`（忽略大小写）时显示 `"超时"`，否则显示 `"失败"`（保留 `CellTone::Danger` 与悬停完整错误提示）；统一选中行常规字重；补充 `"超时"` vs `"失败"` 回归单测。
  - `profiles.rs`（P1-8）：
    - 加密链步骤卡片内的移动/删除按钮改为无框轻量 ghost 控件（`‹` / `›` / `×`，`16×18` 命中区），去除芯片内嵌套三边框；
    - `显示全部密钥 (N)` 改为 `展开全部变量 (2/N)`（收起时显示 `收起扩展变量 (N/N)`）；
    - `xorKey` 空值提示改为 `留空沿用目标密钥（推荐 ≥16 B）`；
    - 统一请求/响应信道标签为 `信道前缀` / `信道后缀`；
    - 顶部校验摘要右侧增加 `8px` 留白并 `.truncate()`；
    - `信道模板` 单行输入框使用比例字体 `FONT_SM`（或适当字距）彻底消除 `@@@CHANNEL` 字符挤叠。
  - `mcp.rs`（P1-7）：
    - 移除外层 `Margin::symmetric(10, 8)` / `Margin::symmetric(4, 2)` 与 `bordered_table_frame`，实现通栏无边距左右分栏；
    - `mcp_tools_hsplit` 默认比例 `0.46 -> 0.56`，让工具 `说明` 列完整可读；
    - 开启 `只读保护` 时降低 `读写` 工具行对比度并在右侧详情头栏显示 `只读已拦截` 轻标识；
    - 为后半段英文 MCP 工具说明增加 UI 层中文映射兜底，统一全表 42 项语言风格。
  - `settings.rs`（P2）：`[保存设置]` 启用态受 `is_dirty && page.pending_save_batch.is_empty()` 约束；在 `外观与界面` 区补精简分类标题与 `主题切换即时生效` 单行提示。

---

### Worker R2-D — 全局审计中心与工作台审计页
- **独占文件**：
  1. `apps/ws-desktop/src/ui/pages/audit_tasks.rs`
  2. `apps/ws-desktop/src/ui/workbench/audit.rs`
- **定点改造**：
  - `pages/audit_tasks.rs`（P0-1 + P1-10）：
    - **根治文字撞按钮**：将详情区头栏改为紧凑两行（首行：`记录 #ID · 动作 · 状态点 · 时间 · 操作人 · 目标`，左侧限定在 `(avail_w - right_w).max(120.0)` 裁剪区内，右侧稳放 `[打开目标工作台][复制 JSON]`；次行：`摘要 ...` 带 `.truncate()`），彻底杜绝字符钻入按钮下方；
    - 移除详情区外层圆角描边卡片（消除卡片套卡片双边框），改用通栏 `bg_surface` + 顶 `hline` + 通栏 JSON 编辑器；
    - 移除外层表格圆角边距，且空行区不再绘制向下穿透的竖列分隔线；
    - 统一页签文案（`操作审计 (N)` / `异步任务 (N)` / `文件传输 (N)`）与筛选标签。
  - `workbench/audit.rs`（P1-2 + P1-7）：
    - `render_audit_detail_panel` 接收并使用 `bottom_h`，将 JSON 编辑器高度动态铺满至状态栏上方（彻底消灭 ~200px 底部空白）；
    - 移除 `Margin::symmetric(6, 4)` 内缩边框，通栏贴齐；
    - 统一筛选下拉标签风格与全局审计一致。

---

### Worker R2-E — 工作台核心模块（导航、基础信息、交互终端、文件管理、数据库、笔记）
- **独占文件**：
  1. `apps/ws-desktop/src/ui/workbench/mod.rs`
  2. `apps/ws-desktop/src/ui/workbench/base_info.rs`
  3. `apps/ws-desktop/src/ui/workbench/interactive_shell.rs`
  4. `apps/ws-desktop/src/ui/workbench/file_manager.rs`
  5. `apps/ws-desktop/src/ui/workbench/database.rs`
  6. `apps/ws-desktop/src/ui/workbench/note.rs`
- **定点改造**：
  - `workbench/mod.rs`：二级页签 `网络状态` 重命名为 `网络诊断`（不动任何枚举与测试别名）；保留顶栏 `"测试"/"刷新"/"编辑"/"断开"/"关闭"` 全部按钮，优化 `[刷新]` tooltip 说明。
  - `base_info.rs`：将 `"待探测"` / `"目标离线"` 由带边框矩形改为语义圆点 + 文案（**严守精确文案 `"待探测"`**，满足红线单测）；当属性值为 `"-"` 时不显示悬停 `复制` 按钮。
  - `interactive_shell.rs`：修复空终端右侧常驻 99% 高度滚动条滑块（改用 `ScrollBarVisibility::VisibleWhenNeeded`，不再把空态占位高度超额分配到超出视口）。
  - `file_manager.rs`：统一浅色模式下路径栏底色与右侧过滤框一致（`palette.bg_surface` / 纯白），消除灰底禁用错觉。
  - `database.rs`（P1-6 + P1-9 + P2）：
    - 左侧数据库树在浅色模式使用 `palette.bg_elevated`（柔和浅灰侧栏衬托纯白 SQL 编辑器）；
    - 默认 SQL 上分栏高度由 `148.0 -> 220.0`（比例钳位 `0.30..=0.42`，`max_first = usable_h * 0.65`）；
    - `默认 MySQL` 等未加载数据源默认折叠（或展开且未加载时显示可点击的弱化提示 `点击或双击加载数据库...`）；
    - SQL 动态结果表末列启用余量撑满（修复 `SELECT 1;` 等 1–2 列结果右侧留空）。
  - `note.rs`：工具栏补充 `已保存` / `未保存` 轻状态提示与 `(Ctrl+S)` 提示。

---

### Worker R2-F — 工作台扩展模块（进程、网络、端口转发、隧道、重放、后渗透）与回归测试
- **独占文件**：
  1. `apps/ws-desktop/src/ui/workbench/task_manager.rs`
  2. `apps/ws-desktop/src/ui/workbench/network.rs`
  3. `apps/ws-desktop/src/ui/workbench/port_forward.rs`
  4. `apps/ws-desktop/src/ui/workbench/tunnels.rs`
  5. `apps/ws-desktop/src/ui/workbench/repeater.rs`
  6. `apps/ws-desktop/src/ui/workbench/runtime_tools.rs`
  7. `apps/ws-desktop/src/ui/workbench/post_ex.rs`
  8. `apps/ws-desktop/src/ui/workbench/code_runner.rs`
  9. `apps/ws-desktop/src/ui/workbench/tests.rs`
- **定点改造**：
  - `task_manager.rs`（P1-3）：尾列 `操作` 改为 `Column::exact(68.0)`；表头通栏底色绘制 + 宽度桶（`pane_w as i32 / 8`）自动刷新 `TableBuilder` 缓存宽，根治 ~58px 右边缘缺口；原始插件 ID（`taskmanager`/`taskmanager_linux`/`taskmanager_win_x64`/`taskmanager_win_x86`/`process_list`）映射为中文可读标签；`[ ] 原始 JSON` 与 `共 N 个进程` 间加 `vline`；过滤框补 `(Ctrl+F)` 提示。
  - `network.rs`（P1-10）：在 `端口探测` 与 `协议:` 之间插入清晰 `vline(ui, &palette)`，视觉隔离导航子页签与筛选控件。
  - `port_forward.rs` & `tunnels.rs`（P1-10）：工具栏 Row 1 与 Row 2 间增加 `4px` 垂直间距；尾列 `操作` 改为 `Column::exact(...)`；0 活跃项时默认 `5s 自动` 为关闭；统一 `添加并启动` / `5s 自动` 文案。
  - `repeater.rs`（P2）：`[发送]` 补充 `(Ctrl+Enter)` 提示。
  - `runtime_tools.rs`（P1-9）：将 `Java 工具` 蓝色主按钮 `[执行模块调用 (Ctrl+Enter)]` 统一挪到顶栏右侧（`[拉取 JVM 信息]` 作为次级按钮在其左侧）；移除 `320px` JSON 框硬上限，改按 `ui.available_height()` 动态填满左侧；移除快捷诊断栏中重复的 `JVM 子进程` 按钮。
  - `post_ex.rs`（P1-9）：`BOF` / `PE` 参数 JSON 区按 `ui.available_height()` 动态铺满左侧（消除 ~200px 死空）；当选中不匹配当前目标运行时的模块时展示 1 行柔和提醒条；禁用态 `[加载并执行]` 补充原因提示（`"请先选择本地 .o 文件"`）。
  - `code_runner.rs`（P1-9）：`代码执行` 头部由蓝框药丸改为 `underline_tab` 与同级模块统一；`ScrollArea::vertical()` 加 `shell_id` 盐值防跨窗串扰。
  - `workbench/tests.rs`（P2 回归测试补齐）：新增 6 项几何/路由/隔离回归测试：
    1. `tasks_drawer_empty_state_fills_full_height`
    2. `split_vertical_panes_preserves_min_height_for_short_content`
    3. `audit_tasks_detail_header_does_not_overlap_copy_button`
    4. `task_manager_header_spans_full_width_after_resize`
    5. `home_offline_latency_distinguishes_timeout_from_failure`
    6. `two_target_windows_isolate_split_pane_ids`

---

## 门禁与 Round 3 验证流程
1. 6 组并行落地完成后，协调者统一执行：
   - `cargo fmt --manifest-path apps/ws-desktop/Cargo.toml --all`
   - `cargo fmt --manifest-path apps/ws-desktop/Cargo.toml --all -- --check`
   - `cargo clippy --manifest-path apps/ws-desktop/Cargo.toml --all-targets -- -D warnings`
   - `cargo test --manifest-path apps/ws-desktop/Cargo.toml --all-targets`
   - `cargo build --manifest-path apps/ws-desktop/Cargo.toml`
2. 重新构建 scratch `ui_snapper`（~5s 增量编译），全量重截 38 张 Round 3 实机 GPU 截图至 `docs/ui-review/round-3/`（彻底不受锁屏/遮挡影响），目视重点核验 P0/P1 修复画面。
3. 派出 Round 3 四方独立评审子代理盲评并产出 `docs/ui-review/round-3-review.md`，确认全部 P0/P1 清零且均分 `>= 8.5 / 10.0`。
