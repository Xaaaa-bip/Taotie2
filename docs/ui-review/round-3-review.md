# Round 3 UI/UX 自评审汇总报告 (`docs/ui-review/round-3/`)

> **评审基线**：已完成 Round 2 全部 2 项 P0 + 10 项 P1 修复与 6 项几何/路由回归单测（`FMT=0 CLIPPY=0 TEST=0 BUILD=0`，**101 passed, 0 failed**）。  
> **实机截图**：共 38 张 GPU 原生帧缓冲截图（`docs/ui-review/round-3/01_home_dark.png` .. `38_main_error_toast_and_unread_dark.png`，`OK=38 FAIL=0`）。  
> **纳入重要用户反馈（最高优先级 P0 打回）**：**C2 配置 / Profiles 页面视觉仍过于花里胡哨**（过多彩色胶囊、8 块圆角加密链卡片 + 20 颗微按钮 + 6 个箭头、亮色灰底漂白框、双语调试标题），要求在 Round 4 彻底视觉降噪，回归成熟专业桌面工具风格（平面、清晰分层、表单/列表优先、极克制用色）。

---

## 1. 四视角盲评总分与三轮收敛趋势

| 评审视角 | Round 1 | Round 2 | **Round 3** | 较 R2 | 累计较 R1 | 达标线 (`>= 8.5` 且 `0 P0/P1`) |
| --- | ---: | ---: | ---: | ---: | ---: | :---: |
| **R1 — 视觉规范与严格去 AI 味** | 6.3 | 7.8 | **8.2** | +0.4 | +1.9 | 未达标（含 3 P0 / 3 P1） |
| **R2 — 桌面产品与信息架构 UX** | 5.7 | 7.0 | **8.3** | +1.3 | +2.6 | 未达标（含 4 P1） |
| **R3 — Java Swing & GSL UI 对标** | 6.3 | 7.7 | **8.3** | +0.6 | +2.0 | 未达标（vs Swing **8.7**，vs GSL **8.1**） |
| **R4 — Rust egui 0.31 代码/布局/回归** | 6.5 | 7.5 | **7.7** | +0.2 | +1.2 | 未达标（含 2 P0 / 5 P1） |
| **综合均分** | **6.20** | **7.50** | **8.13** | **+0.63** | **+1.93** | **进入 Round 4 最终收敛修复** |

---

## 2. Round 3 已验证达标亮点（85%+ 页面已达 8.7–9.0 水准）

1. **核心 4 工作台 + HTTP 重放达到 DataGrip / Burp Pro 水准（R3 评分 8.8/10）**：
   - 浅色模式主从反转 100% 根治（`23_wb_file_manager_light`, `25_wb_database_light`, `30_wb_repeater_light`, `20_wb_cmd_exec_light` 均为柔和浅灰导航框 + 纯白数据/编辑主画布）；
   - 数据库 220px 默认 SQL 分栏 + 点击加载提示、交互终端空态滚动条消失（`21`）、文件管理通栏与底栏、命令执行统一 REPL 均全面超越 Java Swing。
2. **多窗 Toast 归属路由、垂直对齐与错误准确性闭环（`36`, `38`）**：
   - 工作台测活失败 Toast 精准弹出在发起工作台窗口（`36_test_modal_toast_dark`），顶对齐、上下留白对称，不再污染主窗；
   - 主窗延迟列精准区分非超时错误为红色 `失败`（不再误报 `超时`），同时 `▲ 日志 (1) ● (1)` 与 `已开窗: 1` 稳定显示。
3. **目标表单（`04`/`05`）、MCP（`12`）、工作台审计（`35`）、后渗透顶栏 CTA（`32`/`33`）、端口转发/隧道/进程表头右齐边（`27`/`28`/`31`）**：
   - ShellForm 6 行右边缘像素级对齐、激活页签零缝贴合、底部紧凑无死空；
   - MCP 通栏 56/44 分栏、42 项工具全中文说明、只读保护自动降灰写操作并标 `只读已拦截`；
   - 工作台审计底部分栏完全铺满至状态栏（消灭 ~200px 空白）。

---

## 3. 归并后的 Round 3 残余问题与用户打回项（严格 P0 / P1 / P2）

### P0 — 必须修复（用户打回 + 阻断缺陷，共 4 项）

| ID | 来源 | 截图证据 | 代码位置 | 问题描述与根因 |
| --- | --- | --- | --- | --- |
| **P0-0** | **用户最高优先级打回** + R3 + R4 | `06_profiles_dark.png`, `07_profiles_light.png` | `pages/profiles.rs` | **Profiles / C2 配置页过于花里胡哨**：顶部堆叠蓝色 `[内置预设]` 胶囊 + 亮绿实心 `[校验通过]` 胶囊；中间堆叠 8 块圆角加密链芯片 + 20 颗微按钮 + 6 个装饰箭头 + 4 颗下拉框；亮色模式右侧主表单用灰底漂满白框；分区标题混杂中英调试尾缀（`staticVars` / `request` / `requestHeaders`）。必须彻底降噪为专业、平面、克制的桌面配置表单与紧凑有序列表风格。 |
| **P0-1** | R1, R2, R3, R4 | `15_audit_tasks_dark.png` | `pages/audit_tasks.rs:562-580, 829-833` | **审计表第 6 行（ID=1）横向腰斩 + 下方 ~160px 空网格竖线**：`audit_tasks.rs:830` 恢复 `item_spacing = base_spacing (y=4.0)`，导致 6 行实际高度超出 `clamped_table_h` ~20px 被截断，同时外层 `ui.set_min_height(table_h)` 在 `TableBuilder` 之前调用导致空竖线穿透下方空白。 |
| **P0-2** | R1, R2, R3, R4 | `16_tasks_drawer_dark.png` | `tasks_drawer.rs:376-395, 422-443, 800-816` | **任务与传输第 5 列 `操作`（126px）被挤出右视口外 + 空态文案右偏 ~60px**：静态 `id_salt` 在首帧冻结偏宽列宽且 `Column::remainder()` 置于 `Column::exact(126.0)` 之前，导致 `操作` 列被推出视口外，同时撑大 `ui.available_width()` 让空态文字偏右。 |
| **P0-3** | R1, R3, R4 | `13_about_dark.png`, `14_about_light.png` | `pages/about.rs:239-253`, `state.rs:1849` | **关于窗口右下角 `查看快捷键 (?)` 存在重叠文字撞字**（暗/亮两态均可见淡灰字符穿透“查看快”），且 `330px` 默认高度底部空出 ~75px 死白。 |

### P1 — 高优修复（清除剩余体验/对比度/细节瑕疵，共 4 项）

| ID | 来源 | 截图证据 | 代码位置 | 问题描述与根因 |
| --- | --- | --- | --- | --- |
| **P1-1** | R1, R4 | `02_home_light.png`, `01_home_dark.png` | `topbar.rs:176-197`, `theme.rs:355` | 浅色模式菜单栏（`y=26`）下方仍有深色 1px 缝隙：根因是 `desktop_menu_bar` 固定 `exact_height(26.0)` + `inner_margin(2)`（内高 22px），而 `theme.rs` 全局 `interact_size.y = 24.0` 使菜单按钮撑破 26px，露出底层 GL 清除色缝隙。 |
| **P1-2** | R1, R2, R3, R4 | `34_wb_post_ex_bof_dark.png` | `workbench/post_ex.rs:254-272`, `theme.rs:206-207` | BOF/DLL 运行时提醒条使用 `warning_soft` 线性预乘后变成浑浊泥褐色，琥珀字对比度仅 `~3.1:1`（未达 WCAG AA 4.5:1）。需改用柔和暗/亮底色 + 左侧 3px `warning` 竖条 + `text_primary` 正文（对比度 >10:1），并补齐 `theme.rs` 对 `warning_soft`/`danger_soft` 的 WCAG 断言。 |
| **P1-3** | R1, R2, R3, R4 | `31_wb_task_manager_dark.png` | `workbench/task_manager.rs:860-865` | 进程管理过滤框 `desired_width(185.0)` 过窄，占位符被截断成 `过滤 PID / 名称 / 用户 / 命令行 (`。 |
| **P1-4** | R2, R3, R4 | `04/05_shell_form`, `26_wb_network` | `app.rs`, `state.rs:340`, `workbench/network.rs` | ① 新建目标在 0 已保存配置时下拉框空泛显示 `请选择流量配置` 缺引导；② `26_wb_network` 子页签已改 `网络诊断` 但状态栏仍显示 `网络状态`（`state.rs:340`），且 `原文` 裸文字缺勾选框语义。 |

### P2 — 顺带打磨（共 6 项）
1. `pages/mcp.rs:571`：`分类` 列宽 `80.0 -> 96.0`，消除 `diagnosti...` 截断。
2. `workbench/audit.rs:753-795`：将 `参数摘要` 行堆叠的第二个 `[复制]` 按钮改为轻量 `ghost_button("复制摘要")`，消除双按钮堆叠。
3. `components.rs:628-650`：浅色模式 `secondary_button` 使用纯白 `#FFFFFF` 底色 + `#D0D7DE` 边框，在 `#F6F8FA` 工具栏上更干脆清晰。
4. `pages/generator.rs`：主按钮文案统一补 `(Ctrl+Enter)`。
5. `workbench/database.rs`：`点击加载数据库列表...` 赋予克制的 `palette.accent_text` + 手型指针；`pages/settings.rs` 数字输入框与单位间加 `4px` 间距；`workbench/repeater.rs` 浅色子页签条底加 `1px` `palette.divider`；`workbench/common.rs` `split_*_resizable` 使用 `ui.id().with(spec.id)`，并让 `task_manager`/`port_forward`/`tunnels` 复用 `.with_full_width_header_bg()` 去重。

---

## 4. 结论

Round 3 均分已升至 **8.13 / 10.0**（vs Java Swing 已达 **8.7**），但受用户对 **Profiles 视觉过花（P0-0）** 的打回以及 **3 项布局/撞字 P0 + 4 项 P1** 拖累，尚不能终止循环。启动 **Round 4（最后一轮收敛）** 精准清零全部 P0/P1 并专门深度复审 Profiles 暗/亮两页，目标冲刺 **8.8+ / 10.0（0 P0 / 0 P1）**。
