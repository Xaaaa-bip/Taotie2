# Round 3 → Round 4 最终收敛修复方案 (`round-3-next-plan.md`)

> **原则**：严格“只做加减法”，仅修改 `apps/ws-desktop/src/ui/**`，零新增依赖，零触碰 `crates/*` 与 `src/backend/*`，100% 保持 12 项红线断言与现有 101 项测试全绿，并新增 4 项针对本轮 P0/P1 的几何/重叠/缩放回归测试。  
> **最高优先级**：彻底落实用户反馈——对 **C2 配置 / Profiles 页面（暗/亮双态）** 做深度视觉降噪，回归成熟专业桌面客户端（GSL / IntelliJ / Burp 级）平面克制风格。  
> **目标**：清零全部 4 项 P0 + 4 项 P1，Round 4 四视角均分达 **`>= 8.7 / 10.0`** 且 **0 P0 / 0 P1**。

---

## 并行分工矩阵（5 组完全互斥文件，零写冲突）

### Worker R3-A — 【最高优先级 P0-0】C2 配置 / Profiles 全面视觉降噪与桌面表单重构
- **独占文件**：
  1. `apps/ws-desktop/src/ui/pages/profiles.rs`
- **降噪与重构目标（保留全部现有功能、字段、YAML 双向同步、导入/导出/还原/校验/保存/另存为、全部测试）**：
  1. **彻底移除花哨彩色胶囊与多余装饰块**：
     - 顶栏 `[内置预设]` 蓝色描边胶囊 → 改为极简无框次级文案 `内置只读`（`palette.text_muted`，无边框、无彩色底）；
     - 二级栏 `[校验通过]` 实心亮绿胶囊 → 改为 6px 极简语义小圆点 + 纯文本 `校验通过`（成功用 `palette.success` 小点 + `palette.text_muted` 文本，失败用 `palette.danger` 小点 + `palette.danger` 文本；去掉亮绿大色块！）；
     - 右侧摘要（`POST · body · ...`）用克制的 `palette.text_muted` 单行截断展示，无任何装饰底色或多余分隔块；
     - 检查全文件所有 `status_badge` / `accent_soft` / `info_soft` / `success_soft` / `warning_soft` 调用，只保留必要语义（主操作蓝按钮、错误红、极克制成功点、未保存提示）。
  2. **底面层次归正（消灭亮色模式“灰底漂白框”）**：
     - 左侧配置列表侧栏：柔和浅灰 `palette.bg_elevated`（亮色 `#F3F5F8` / 暗色 `#161A20`），选中项纯平左竖蓝条 + 克制 `bg_selected`；
     - 右侧表单主画布：纯净平面 `palette.bg_surface`（亮色纯白 `#FFFFFF` / 暗色 `#1B2028`），各区块之间仅用简洁的 1px `hline` 与克制标题分隔，彻底消除灰底上堆满白框/白卡片的视觉噪声。
  3. **加密链彻底去芯片化（从 8 块圆角卡片 + 20 颗微按钮 + 6 个箭头 → 左右并排纯平桌面有序列表）**：
     - 去掉所有圆角芯片卡片与 `→` 装饰箭头；
     - 改为**左右并排双栏纯平紧凑列表**（左栏 `请求加密链`，右栏 `响应加密链`，垂直严格对齐下方左栏 `请求信道`、右栏 `响应信道`，大幅提升一屏信息密度）：
       - 每栏顶部 1 行极简小标题栏：`请求加密链 (N)` + 右侧紧凑无框/轻量下拉 `[+ 添加]`、`[预设]`（左栏再配一个轻量 `同步至响应` 文本按钮）；
       - 下方 1px `palette.border` 纯平细框列表（纯白/纯暗底面、零圆角色块、每行 `24px` 紧凑行高、行间 `palette.divider` 细线）：左列淡灰等宽序号 `1` + 常规处理器名 `xor`（如加密器/编码器）+ 右侧轻量无框操作 `↑` `↓` `×`（仅 hover 时出微弱底色，零嵌套方框）；
       - 完整保留所有操作：添加步骤、常用组合预设、复制请求链至响应链、上移/下移、删除步骤、空链提示。
  4. **表单标签去开发化与严格齐边**：
     - 分区标题精简为纯中文专业命名：`基础配置` / `加密链` / `静态变量` / `请求信道` / `响应信道` / `请求头 (N)` / `响应头 (N)`（原始 YAML 字段名移入悬停 tooltip 或由 `YAML 源码` 页签呈现）；
     - 统一左标签固定列宽（如 `72px`），让 `基础配置`（支持载荷 / 请求方式下拉 / 响应码）、`静态变量`（`xorKey` / `bindKey` + 右侧带 `▸` 折叠箭头的轻量链接 `▸ 展开全部变量 (2/6)`）、`请求信道` / `响应信道` 左右严格齐边；
     - 表单滚动区底部增加 `14px` 底部呼吸留白，确保 `请求头` 行不再紧贴底边裁切；
     - `YAML 源码` 视图保持纯平全高无多余外框。

---

### Worker R3-B — 主题对比度、浅色按钮、菜单栏 1px 缝隙、关于页撞字、状态栏文案与新建目标引导
- **独占文件**：
  1. `apps/ws-desktop/src/ui/theme.rs`
  2. `apps/ws-desktop/src/ui/components.rs`
  3. `apps/ws-desktop/src/ui/topbar.rs`
  4. `apps/ws-desktop/src/ui/state.rs`
  5. `apps/ws-desktop/src/ui/pages/about.rs`
  6. `apps/ws-desktop/src/ui/app.rs`
- **定点改造**：
  - `theme.rs`（P1-2）：将 Dark/Light 的 `warning_soft` 与 `danger_soft` 改为克制不浑浊的实色微底（如 Dark `warning_soft: #2A2418`、`danger_soft: #2E1D20`；Light `warning_soft: #FDF6E7`、`danger_soft: #FDECEC`），并在 `palette_wcag_contrast_and_surface_hierarchy_invariants` 新增 `warning` on `warning_soft`、`danger` on `danger_soft` 均 `>= 4.5` 的 WCAG 断言。
  - `components.rs`（P2）：浅色模式下 `secondary_button` 使用纯白 `palette.bg_surface` (`#FFFFFF`) 底色 + `palette.border_strong` (`#D0D7DE`) 细描边，在 `#F6F8FA` 工具栏上更锐利清晰；暗色模式保持原样。
  - `topbar.rs`（P1-1）：在 `desktop_menu_bar` 内局部设置 `ui.spacing_mut().interact_size.y = 20.0; ui.spacing_mut().button_padding.y = 1.0;`，彻底根治 `24+4=28 > 26` 撑破菜单栏露出的浅色模式 `y=26` 黑色 1px 缝隙。
  - `state.rs`（P1-4 + P0-3）：将 `WorkbenchTab::Network` 标签更新为 `"网络诊断"`（与工作台子页签一致，检查测试无冲突）；将 `ToolWindowKind::About` 默认尺寸收紧为 `[580.0, 260.0]`（最小 `[520.0, 240.0]`），消除底部 ~75px 空白。
  - `pages/about.rs`（P0-3）：排查并彻底修复右下角 `查看快捷键 (?)` 与背后淡灰文本重叠撞字缺陷（用显式单行 `allocate_ui_with_layout(vec2(panel_w, CONTROL_H), Layout::left_to_right(Align::Center), ...)` + 干净的 `right_to_left` 按钮，杜绝双重绘制或截断重影）。
  - `app.rs`（P0-3 + P1-4）：检查 `ToolWindowKind::About` 视口宿主是否有额外底部重叠文案（若有则清理）；在 `ShellForm` 的 `流量配置 *` 下拉框中，当 `c2_profiles.is_empty()` 时显示明确引导 `"暂无已保存配置 — 点击右侧「去配置」"`（不触碰 `ShellFormModal::new_create()` 验证红线）。

---

### Worker R3-C — 全局审计行截断根治、任务抽屉越界列根治及 MCP / 生成器 / 设置打磨
- **独占文件**：
  1. `apps/ws-desktop/src/ui/pages/audit_tasks.rs`
  2. `apps/ws-desktop/src/ui/tasks_drawer.rs`
  3. `apps/ws-desktop/src/ui/pages/mcp.rs`
  4. `apps/ws-desktop/src/ui/pages/generator.rs`
  5. `apps/ws-desktop/src/ui/pages/settings.rs`
- **定点改造**：
  - `pages/audit_tasks.rs`（P0-1）：
    - 在 `render_table` 内部强制 `ui.spacing_mut().item_spacing = egui::Vec2::ZERO;`（彻底解决 `base_spacing.y = 4.0` 撑高行距导致第 6 行被腰斩）；
    - 用 `ui.allocate_ui_with_layout(egui::vec2(avail_w, clamped_table_h), Layout::top_down(Align::Min), |ui| { ... })` 包裹 `TableBuilder`，其中 `clamped_table_h = (filtered.len() as f32 * metrics::TABLE_ROW_H + metrics::TABLE_HEADER_H + 2.0).min(table_h)`，外层 `Frame` 再以 `ui.set_min_height(table_h)` 撑满上半区：既保证全部 6 行 100% 完整无截断，又保证列竖线在最后一行干净截止、不向下方空白延伸！
  - `tasks_drawer.rs`（P0-2）：
    - 入表前捕获 `let pane_w = ui.available_width().max(320.0);` 并用 `let width_bucket = (pane_w / 8.0).round() as i32;` 给 `TASKS_TABLE_ID` 与 `TRANSFERS_TABLE_ID` 加宽桶盐值；
    - 用 `ui.set_max_width(pane_w)` 约束表格宽度，将 `摘要 / 详情` 设为显式计算初宽 `Column::initial((pane_w - 136.0 - 76.0 - 150.0 - 126.0).max(140.0)).at_least(120.0).clip(true)`、末列 `操作` 设为 `Column::remainder().at_least(120.0)`（同步修复 `Transfers` 表格），并预绘全宽表头底色+底线，彻底确保 5 列全部可见、`操作` 稳居视口右侧；
    - 向 `render_empty_hint` 显式传入入表前 `pane_w`，确保空态文案绝对水平+垂直居中！
  - `pages/mcp.rs`（P2）：`分类` 列初宽 `80.0 -> 96.0`，消除 `diagnosti...` 截断。
  - `pages/generator.rs`（P2）：顶部主操作按钮文案统一为 `"生成 (Ctrl+Enter)"`。
  - `pages/settings.rs`（P2）：数字 `DragValue` 与后缀单位（`行 / 页`、`条`、`ms` 等）间加 `4px` 间距。

---

### Worker R3-D — 工作台提醒条对比度、过滤框宽度、网络勾选框、审计去重按钮与表格复用
- **独占文件**：
  1. `apps/ws-desktop/src/ui/workbench/common.rs`
  2. `apps/ws-desktop/src/ui/workbench/post_ex.rs`
  3. `apps/ws-desktop/src/ui/workbench/task_manager.rs`
  4. `apps/ws-desktop/src/ui/workbench/port_forward.rs`
  5. `apps/ws-desktop/src/ui/workbench/tunnels.rs`
  6. `apps/ws-desktop/src/ui/workbench/network.rs`
  7. `apps/ws-desktop/src/ui/workbench/audit.rs`
  8. `apps/ws-desktop/src/ui/workbench/database.rs`
  9. `apps/ws-desktop/src/ui/workbench/repeater.rs`
- **定点改造**：
  - `workbench/post_ex.rs`（P1-2）：将 `render_native_runtime_warning_strip` 改为柔和 `palette.bg_elevated` 底面 + 左侧 `3px` `palette.warning` 语义竖条 + `palette.warning` `"提示："` + `palette.text_primary` 正文 + 底部 `palette.divider`（对比度 >10:1，与 Toast 视觉语言完全统一，彻底去除泥褐色块）。
  - `workbench/task_manager.rs`（P1-3 + P2）：过滤框 `desired_width` 从 `185.0` 扩至 `232.0`，文案精炼为 `"过滤 PID / 进程 / 用户 (Ctrl+F)..."`；表头底色绘制复用 `workbench_table_frame(&palette).with_full_width_header_bg()` 去重。
  - `workbench/port_forward.rs` & `workbench/tunnels.rs`（P2）：复用 `workbench_table_frame(&palette).with_full_width_header_bg()` 去除手写重复绘制块。
  - `workbench/network.rs`（P1-4）：将工具栏裸白文字 `原文` 切换改为标准勾选框 `ui.checkbox(..., "原始输出")`。
  - `workbench/audit.rs`（P2）：将 `参数摘要` 行堆叠的第二个 `secondary_button("复制")` 改为轻量无框 `ghost_button("复制摘要")`，消除双按钮堆叠与语义歧义。
  - `workbench/database.rs`（P2）：将展开空节点下的 `点击加载数据库列表...` 改为克制 `palette.accent_text` + 悬停手型指针，清晰传达可点击性。
  - `workbench/repeater.rs`（P2）：确保左右子页签条底部均有清晰 1px `palette.divider` 细线（亮/暗双态一致）。
  - `workbench/common.rs`（P2）：`split_two_panes_resizable` 与 `split_vertical_panes_resizable` 将 `ctx.data` 持久化键改用 `ui.id().with(spec.id)`，彻底保证多窗绝对隔离。

---

### Worker R3-E — Round 4 几何/重叠/缩放回归单测补齐
- **独占文件**：
  1. `apps/ws-desktop/src/ui/workbench/tests.rs`
- **新增 4 项硬核回归测试**：
  1. `audit_tasks_six_rows_render_fully_unclipped`：在 `1080×720` 下渲染 6 条审计记录，断言第 6 条（`ID = 1`）文字 rect 完整落在裁剪区内且高度正常。
  2. `about_page_renders_without_text_overlap`：在 `580×260` 下渲染 `pages::about::render`（Dark & Light），断言 `查看快捷键 (?)` 与其它所有已绘制文本零 bounding-box 重叠。
  3. `tasks_drawer_resize_keeps_action_column_visible_and_hint_centered`：模拟 `1024 -> 800` 缩放后，断言第 5 列 `"操作"` 可见且 `max.x <= 800.0`，同时空态文案水平居中误差 `<= 24px`。
  4. `profiles_flat_chain_editor_renders_dark_and_light_cleanly`：在 `1080×700` 下渲染 `pages::profiles::render`（Dark & Light），断言 `请求加密链`、`响应加密链`、`基础配置`、`静态变量` 正常渲染且零 panic。

---

## Round 4 门禁与复审闭环
1. 5 组并行完工后统一执行 `fmt --check` / `clippy --all-targets -- -D warnings` / `test --all-targets`（预期 105+ 全绿）/ `build`。
2. 增量编译 `ui_snapper` 并全量重截 38 张 Round 4 截图至 `docs/ui-review/round-4/`，重点目视检查 **`06_profiles_dark.png`、`07_profiles_light.png`**、`02_home_light.png`、`13/14_about`、`15_audit_tasks`、`16_tasks_drawer`、`31_wb_task_manager`、`34_wb_post_ex_bof`。
3. 派出 Round 4 四方独立评审（重点复审 Profiles 暗/亮降噪效果 + 全部 P0/P1 验证），落盘 `docs/ui-review/round-4-review.md` 与 `docs/ui-review/FINAL_SUMMARY.md`。
