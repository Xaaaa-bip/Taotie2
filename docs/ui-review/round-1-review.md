# Round 1 真实界面自检评审汇总（`ws-next-desktop`）

- **评审基线**：Phase 1 → Phase 4 全部 35 个 UI 文件落地完成（`cargo fmt --check` / `cargo clippy --all-targets -- -D warnings` / 91 个测试 / `cargo build` 全绿）
- **截图目录**：`docs/ui-review/round-1/`（共 36 张真实运行截图，其中 34 张清晰可读；`31_wb_task_manager_dark.png` 与 `36_test_modal_toast_dark.png` 因 OpenGL `PrintWindow` 限制出现黑屏，将在 Round 2 统一采用前景 `CopyFromScreen` 补截验证）
- **四方独立评审均分**：**`6.20 / 10.0`**（未达 `8.5+` 优秀桌面客户端验收线，存在 5 项共识 P0 与 13 项 P1，进入 Round 1 修复与 Round 2 复审）

---

## 一、四视角独立打分矩阵（10 分制）

| 评审视角 | 总分 | 关键细分维度 | 核心结论 |
|---|---:|---|---|
| **Reviewer #1：视觉规范与严格去 AI 味** | **6.3** | Dark 6.8 / Light 5.8 / 排版 6.4 / 去 AI 味 6.9 / 细节打磨 5.6 | 扁平克制骨架成立（无卡片套娃/发光垃圾），但 `□` 豆腐块、`staticVars` 塌缩、`Generator` 裁切、全量亮色窗黑标题栏、半高输出框与 MCP 徽章墙拉低品质 |
| **Reviewer #2：桌面产品与信息架构 UX** | **5.7** | 空间密度 5.8 / 导航 IA 6.0 / 工作流 5.4 / 跨窗一致 5.7 | 首页缺显式 `打开`/`编辑` 入口且 URL 浪费 320px 挤爆代理/运行时；Settings 三重标题 + 70% 留白；Java 工具双主按钮冲突；网络/隧道底栏悬空 |
| **Reviewer #3：GSL UI 与 Java Swing 对标挑刺** | **6.3** | 综合对标 Swing / GSL5-Web / IDEA / Burp / DataGrip | 基础视觉规范优于 Swing，但 `□` 豆腐块、亮色黑标题栏、数据库缺行号、后渗透半高输出框、FileManager 丢失工作台状态栏导致多页仍逊于 GSL-Web 与 DataGrip/Burp |
| **Reviewer #4：egui 0.31 代码、布局缺陷与回归风险** | **6.5** | 布局精度 6.4 / egui 渲染 5.8 / 双主题一致 6.6 / 测试安全 8.2 | 精准定位每处像素缺陷的 egui 0.31 根因（`Grid` 中间列 32px 锁死、`allocate_ui_with_layout` 漏 `set_min_height`、`rect.bottom()` 未内缩 0.5px 导致 `Column::exact` 断线、`RAIL_GROUPS` 旧映射漂移） |
| **Round 1 四方均分** | **6.20** | — | **需立即执行 Round 1 增量修复，彻底清零 P0/P1 后重截复评** |

---

## 二、共识 P0 致命缺陷清单（5 项，100% 实图确证）

| ID | 现象与实证截图 | 精确源码根因 | 评审共识 |
|---|---|---|---|
| **P0-1** | **全局 `□` 豆腐块爆发（6+ 页面）**：`06/07_profiles` 链步骤删除 `□`（8 处）、`21_terminal` `设置 □`、`22/23_file_manager` `+ 新建 □`/`≡ 更多 □`、`28_tunnels` `认证 □`、`29/30_repeater` `选项 □`/`快捷头 □` | `fonts.rs` 的 `Proportional`/`semibold` 链不含 `seguisym.ttf`，且 5 个业务文件使用了 `Segoe UI`/`YaHei` 缺失的 `▾`（U+25BE）与 `✕`（U+2715） | 四方一致 P0 |
| **P0-2** | **Profiles `staticVars` 密钥框塌缩至 32px 不可用**：`06/07_profiles` 中 `xorKey` 仅露 `16+`、`bindKey` 仅露 `wsne` | `pages/profiles.rs:2513` 3 列 `egui::Grid` 中间列 `TextEdit::desired_width` 被 `Grid` 的 `min_col_width=32` 钳死，须改 `ui.add_sized([input_w, CONTROL_H], ...)` | 四方一致 P0 |
| **P0-3** | **Generator 左下操作按钮被裁切一半**：`08/09_generator` 左下 `复制凭据` 与 `添加到目标...` 底部约 40% 被 `ScrollArea` 裁断且无滚动条提示，`混淆/处理器` 箭头倒翻 `▲` | `pages/generator.rs:381` 将底部动作行塞进未扣高的 `gen_params_scroll` 内部 | R1/R3/R4 一致 P0 |
| **P0-4** | **表头底线在 `Column::exact` 列断裂 + `FileManager` 吞掉工作台底部状态栏**：`16_tasks_drawer` 表头 `状态`/`操作` 缺失底线；`22/23_file_manager` 底部工作台状态栏彻底消失 | `components.rs:101` `paint_table_header_bg` 与 `paint_table_cell_bg` 未向内缩 `0.5px` 导致 `Column::exact` clip 裁线；`app.rs:1322` 对 `FileManager` 跳过了 `render_target_status_strip` | R1/R2/R3/R4 一致 P0 |
| **P0-5** | **后渗透/执行页右侧输出框半高塌缩 + `Java 工具` 双主按钮冲突**：`32_code_runner` / `33_java_tools` / `34_bof_loader` 右侧输出框在 ~52% 高度截断，底部 45% 黑空且空态图标贴底；`33` 同时存在 `拉取 JVM 信息` 与 `执行模块调用` 两个实心蓝主按钮 | `workbench/common.rs:334` `render_result_area_with_meta` 空态分支 `allocate_ui_with_layout` 漏调 `ui.set_min_height(inner_h)`；`runtime_tools.rs:403` 误将快捷诊断设为 `primary_button` | R1/R2/R3/R4 一致 P0/P1 |

---

## 三、主要 P1 缺陷清单（13 项，经 12 项红线测试甄别）

1. **P1-1 全量亮色窗口原生标题栏仍为纯黑（11 张亮色截图 `02/05/07/09/11/14/18/20/23/25/30`）**：未向根/子视口同步 `ViewportCommand::SetTheme(SystemTheme::Light/Dark)` 与 `ViewportBuilder::with_theme`。
2. **P1-2 网络/端口转发/隧道底栏与折叠日志抽屉悬空在画面中部（`26/27/28`）**：`port_forward.rs`/`tunnels.rs`/`network.rs` 上方表格容器未调用 `ui.set_min_height(table_pane_h)`，且 `common.rs:1387` 折叠日志条使用 `with_layout(left_to_right(Align::Center))` 导致在剩余高度正中悬空。
3. **P1-3 工具窗口外围 10px 灰框夹层（`06/07/10/11/13/14/16`）**：`app.rs:1568` 给所有工具窗 `CentralPanel` 套了 `Margin::same(10)`，使通栏 `compact_toolbar` 浮在灰框内部（亮色下尤显卡片套娃感）。
4. **P1-4 首页表格列宽失衡 + 缺显式操作入口 + 截断省略号畸形（`01/02/03`）**：`URL` 浪费 ~320px 空白而 `备注(SpringB..)`、`运行时(net_framew...)`、`代理(socks5://127.0.0....)` 被截断；工具栏缺少面向选中目标的 `打开`/`编辑` 按钮且全局导航与目标操作混排；`状态` 下拉未写 `全部状态`。
5. **P1-5 MCP 表格 `只读`/`读写` 徽章零间距纵向黏连 + 顶栏拥挤（`12_mcp`）**：`status_badge` 为 `Frame` 在 26px 表格行中撑满行高导致 20 行色块无缝相接；详情头 `health[只读]system · core` 间距过紧；顶栏塞入 9 项统计与开关。
6. **P1-6 工作台状态栏分类标签漂移 + 顶头残留旧版载荷名（`17/18/29/30/35`）**：`app.rs:1461` 读旧 `RAIL_GROUPS` 导致 `HTTP 重放` 归属显示 `核心工具`、`网络状态` 显示 `网络与扩展`；顶头在已有 `default_aes` 时仍暴露旧 `JavaDynamicPayload · JAVA_AES_BASE64`。*(注：评审建议删除顶头 `[刷新]`/`[关闭]` 按钮因触及红线测试 #5 `workbench_header_disconnect_only_when_online_and_shows_opened_tabs` 精确断言，明确驳回不删！)*
7. **P1-7 Profiles 顶栏主按钮左右倒置 + 链路摘要贴边 + 表单对齐（`06/07`）**：`另存为` 落在右侧组最左端而非最右端；`POST · body · ...` 贴右边框无截断；`还原` 禁用态失框；底部 `请求头` 无滚动提示。
8. **P1-8 Settings 默认未触发左栏 + 三重重复标题 + 双重边框分段开关（`10/11`）**：默认宽 820px 内边距后 `<820` 退化为顶栏 Tab；`外观与界面` 在 80px 内重复 3 次且 70% 留白；主题切换按钮蓝框套在灰框内。
9. **P1-9 审计详情裁切与对齐分裂（`15/35`）**：`15_audit_tasks` 底部 JSON 第 7 行被腰斩；`35_wb_audit` `ID` 列右对齐与左对齐表头错开 40px、列名 `结果` 与 `状态` 不统一、右边缘无内边距、初始未选中首行导致 75% 空白。
10. **P1-10 FileManager 暗色禁用图标几乎不可见 + `[←]` 独有方框 + 空态略偏右（`22/23`）**：`theme.rs` Dark `text_disabled` `#5D6472` 在 `#181A1F` 上对比度过低；仅后退键带方框。
11. **P1-11 Database 缺行号/分割线 + `查询结果` 伪标签 + `select` 原生枚举（`24/25`）**：SQL 编辑器无行号且与工具栏缺 `hline`；结果栏静态 `查询结果` 紧贴 `表格 | JSON` 似第 3 个 Tab；左树选中为厚蓝方框。
12. **P1-12 CmdExec 离线误报文案 + 杂乱下拉样式 + Network 无标签双 `ALL`（`19/20/26`）**：`未检测` 目标误报 `# 目标当前离线`；`UTF-8`/`常用命令`/`执行模板` 下拉样式不统一；`26_network` 两组 `ALL` 缺 `协议:`/`状态:` 分隔。
13. **P1-13 单行等宽 `TextEdit` 文字贴顶 + Toast 超长无空格词溢出风险 + `TasksDrawer` 空表缩成小盒 + `ShellForm` 底部留白与星号配色（`04/05/16/27/28/29/32/34/36`）**。

---

## 四、截图捕获说明（供 Round 2 修正）
- `31_wb_task_manager_dark.png` 与 `36_test_modal_toast_dark.png` 在使用 `PrintWindow` 时 OpenGL 客户区呈纯黑，Round 2 截图脚本将全量采用稳定前景 `CopyFromScreen`（先确保目标窗口 `HWND_TOPMOST` + 前台激活并验证非全黑像素后保存），同时新增 `37_wb_note_dark.png` 与 `03_home_sidebar_logs_dark.png`（确认侧栏展开截图）确保 100% 真机像素覆盖。
