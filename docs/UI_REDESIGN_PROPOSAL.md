# `ws-desktop` UI/UX 新一轮重设计实施方案（收敛定稿）

> **基线提交**：`ad4e371`（`apps/ws-desktop/src/ui` 共 35 个原版文件，全仓共 56 个 `#[test]` 单元测试）  
> **实施范围**：仅限 `apps/ws-desktop/src/ui/**`（35 个文件）；**本阶段仅产出方案文档，零源码改动、零 git commit**。  
> **参考对标**：`D:\tool\gsl5\src\core\ui`（Java Swing GSL5）与 `D:\tool\gsl5-web\web-ui\src`（GSL5-Web）。  
> **核心铁律**：
> 1. **严格“只做加减法”**：基于现有 `src/ui` 文件、结构体、主题 token、公共组件、状态、布局与快捷键做定点增补、删减或局部替换；不推倒重写、不另起 UI 架构、不照抄 GSL 源码。
> 2. **严格边界**：不修改 `backend/` / `crates/*` 的协议、网络、存储等业务逻辑；不新增外部 crate（保持 `eframe/egui/egui_extras 0.31` + `rfd 0.15`）。
> 3. **零回归**：保留全部现有功能、字段、快捷键能力，并确保现有 56 个单元测试 100% 持续通过。
> 4. **严格“去 AI 味”**：杜绝卡片套娃、渐变光晕、空洞大标题+长副标题、冗余操作说明段落、模板化 SaaS 布局、假大空 KPI 统计卡、无意义徽章轰炸。追求 JetBrains / Burp Pro / DataGrip / 精炼版 GSL 般的专业、克制、耐看、高信息密度原生桌面工具质感。

---

## 目录

- [一、全站设计系统唯一真相源（评审收敛定稿）](#一全站设计系统唯一真相源评审收敛定稿)
- [二、9 个模块设计子代理原始要点汇总](#二9-个模块设计子代理原始要点汇总)
- [三、4 位独立评审专家打分与核心裁决](#三4-位独立评审专家打分与核心裁决)
- [四、最终收敛实施方案（4 阶段 × 35 文件逐文件清单）](#四最终收敛实施方案4-阶段--35-文件逐文件清单)
- [五、现有 56 个测试红线守卫与新增 UI 回归测试清单](#五现有-56-个测试红线守卫与新增-ui-回归测试清单)
- [六、总验收标准（DoD）与延后项 Backlog](#六总验收标准dod与延后项-backlog)

---

## 一、全站设计系统唯一真相源（评审收敛定稿）

> 以下规范经模块⑨提案与 4 位独立评审专家（特别是评审 #2 视觉规范与评审 #3 egui 0.31 技术审计）联合校准，**强制覆盖全部 35 个 UI 文件**，严禁各业务文件私定半像素字号、私写行高或硬编码色值。

### 1.1 双主题精确色表（`theme.rs::palette`，已校验 WCAG AA 对比度与三阶亮度层次）

| Token 字段 | 原 Dark | **最终 Dark** | 原 Light | **最终 Light** | 设计依据与评审校准 |
|---|---|---|---|---|---|
| `bg_base` | `#1E1E1E` | **`#181A1F`** | `#F3F3F3` | **`#ECEFF4`** | 外壳/侧栏底，与内容区拉出清晰 6–7 阶梯度 |
| `bg_surface` | `#1F1F1F` | **`#1F2228`** | `#FFFFFF` | **`#FFFFFF`** | 主工作区/通栏工具条/表格偶行底 |
| `bg_elevated` | `#272727` | **`#272B33`** | `#F0F0F0` | **`#F4F6F9`** | 表头/静态按钮/详情顶条，修复亮色层级倒置 |
| `bg_hover` | `#262F37` | **`#2E3440`** | `#E8ECF0` | **`#E9EEF5`** | 克制清晰的悬停态 |
| `bg_selected` | `#21303D` | **`#22344D`** | `#D6E3F0` | **`#DCE8FA`** | 柔蓝选中态，保证行内红/绿状态字清晰可读 |
| `border` | `#3A3A3A` | **`#343944`** | `#D4D4D8` | **`#D4DAE3`** | `1.0px` 清晰冷灰边框 |
| `border_strong` | `#585858` | **`#4B5262`** | `#B9B9B9` | **`#B3BCCB`** | 弹窗外框、表头底边、悬停描边 |
| `divider` | `#303030` | **`#2B2F38`** | `#E2E4E9` | **`#E4E8EF`** | 内部网格线与结构分割线 |
| `text_primary` | `#F3F3F3` | **`#E1E5EC`** | `#222222` | **`#1C2128`** | 评审 #2 软化 Dark 眩光（13.6:1 护眼耐看） |
| `text_muted` | `#9B9B9B` | **`#8E96A4`** | `#666E7A` | **`#5B6574`** | Dark 5.4:1 / Light 5.9:1（双达 AA） |
| `text_disabled` | `#707070` | **`#5D6472`** | `#999999` | **`#949EAE`** | 弱化占位与禁用层级 |
| `accent` | `#55697D` | **`#2F6CE5`** | `#3B82F6` | **`#2B6CE0`** | 评审 #2 压实半档，配白字 Dark **4.64:1** / Light **5.05:1**（达 AA） |
| `accent_hover` | `#607589` | **`#3E7AF2`** | `#2563EB` | **`#1F5BC7`** | 主按钮悬停态 |
| `accent_text` *(新)* | *(无)* | **`#6FA4FF`** | *(无)* | **`#1E54B7`** | 链接、激活排序表头、日志 Info 级文字（Dark 6.8:1 / Light 7.1:1） |
| `accent_soft` | `55697D@56` | **`2F6CE5@40`** | `3B82F6@30` | **`2B6CE0@26`** | 轻柔强调底 |
| `folder_accent` | `#6397EA` | **`#CFA052`** | `#3670D4` | **`#B7812A`** | 评审 #2 改为低饱和暖赭黄，根治文件管理“蓝文件夹叠蓝选条” |
| `success` / `_soft` | `#5BA361@44` | **`#57A660@38`** | `#257A2E@28` | **`#237A32@24`** | 状态绿 |
| `warning` / `_soft` | `#D69E36@44` | **`#D9A13B@38`** | `#B45309@28` | **`#B45A09@24`** | 警告琥珀 |
| `danger` / `_soft` | `#D25D5D@44` | **`#D95C5C@38`** | `#C62828@28` | **`#C52929@24`** | 危险红 |
| `terminal_bg` / `_fg` | `#171717/#F3F3F3` | **`#13151A/#E2E5EC`** | `#FAFAFA/#222222` | **`#F3F5F8/#1C2128`** | 评审 #2 统一冷色调凹陷质感，消除暖灰夹生 |
| `code_bg` / `_fg` | `#171717/#F3F3F3` | **`#13151A/#DCE0E8`** | `#FAFAFA/#222222` | **`#F5F7FA/#1C2128`** | 亮色代码区不再与 `#FFFFFF` 融为一体 |
| `status_bg` / `_fg` | `#23252A/#D4D8DF` | **`#14161B/#A9B2C0`** | `#1E293B/#F8FAFC` | **`#DFE4EC/#2C3545`** | 评审 #2 压沉亮色状态栏，消灭黑带割裂且与 `bg_base` 清晰区分 |
| `table_alt_row` | `#24262A` | **`#23262D`** | `#F8FAFC` | **`#F8FAFC`** | 4 阶克制斑马纹 |
| `badge_neutral_bg` | `#2F3238` | **`#2D313A`** | `#E8ECF0` | **`#EAEFF5`** | 中性标签底 |

> **Diff 专用低饱和行底色**（仅 `repeater.rs` Diff 使用）：Dark 增行 `(70,153,82,34)` / 删行 `(217,83,79,38)`；Light 增行 `(34,134,58,24)` / 删行 `(203,36,49,24)`。  
> **`BadgeTone::colors`**：全部改为从 `Palette` 派生，彻底删除 `components.rs` 中的 5 组硬编码暗色 RGB。

### 1.2 全站统一尺寸、字体与描边度量（`theme::metrics`）

| 度量项 | 唯一标准常量 | 强制约束说明 |
|---|---|---|
| **字号 4 档（整数 px）** | `FONT_XS = 11.0`<br>`FONT_SM = 12.0`<br>`FONT_MD = 13.0`<br>`FONT_LG = 14.0` | **严禁使用 `11.5 / 12.5 / 13.5` 半像素字号**；`FONT_XS(11)` 仅限 `semibold` 极短徽章与代码行号，**严禁用于常规 muted 正文与状态栏**（防 Windows 100% DPI 灰度抗锯齿发虚）；状态栏固定 `FONT_SM(12)` |
| **字重体系** | `theme::semibold_font(size)`（`OnceLock<FontFamily>`） | egui 0.31 下 `RichText::strong().color(c)` 不加粗字形，**严禁继续使用 `.strong().color(...)`**；需加粗处统一走 `semibold_font(size)` |
| **字体栈与内存透明说明** | `Proportional`: `[segoeui, msyh, builtin]`<br>`Name("semibold")`: `[seguisb?, msyhbd?, segoeui?, primary_cjk..., builtin...]`<br>`Monospace`: 按字体独立 `y_offset_factor`（`CascadiaMono=0.03`, `Consolas=0.06`） | 删除重复 `msyhl.ttc`（-12MB）；新增 `seguisb.ttf` (~0.4MB) + `msyhbd.ttc` (~16.5MB) 实现完整中英 Semibold（**诚实口径：净增约 +5MB 内存**；若实测冷启动超预期可降级中文 Semibold 复用 `msyh.ttc` 仅留 `seguisb.ttf`）。**必须无条件注册 `"semibold"` 完整回退链**，保证无系统字体的 CI / Linux 环境零豆腐块 |
| **高度阶梯** | `CONTROL_H = 24.0`（同步 `interact_size.y = 24.0`）<br>`TOOLBAR_H = 30.0` / `SUB_BAR_H = 26.0`<br>`TAB_H_PRIMARY = 30.0` / `TAB_H_SUB = 26.0`<br>`TABLE_HEADER_H = 28.0` / `TABLE_ROW_H = 26.0`<br>`SIDEBAR_NAV_W = 164.0` | 全部业务文件强制拉齐，消除 24/25/27 行高与 32/34 工具栏分裂（仅双行摘要列表如 Repeater 历史允许 `40px`） |
| **圆角与描边** | `RADIUS_INSET = 2` / `RADIUS_CTRL = 3` / `RADIUS_WIN = 6`<br>UI 边框/分割线/焦点框：**`1.0px`**；`13~14px` 矢量图标：**`1.25px`** | 区分 UI 边框与图标笔画，避免 100% DPI 斜线断笔发虚 |

### 1.3 公共原语三合一与危险按钮三档契约

1. **语法高亮 & 行号代码区（唯一真源）**：
   - 将 `pages/mod.rs` 的 JetBrains 配色高亮引擎（`CodeLang`, `detect_code_lang`, `build_syntax_layout_job`）上收至 `components.rs`，内置 `>64KB` 纯等宽降级；删除 `components.rs` 重复的 337 行旧高亮器与 `pages/mod.rs` 453 行私实现（`pages/mod.rs` 通过 `pub(super) use` 重导出，100% 保单测）。
   - `workbench/common.rs` 新增唯一带语言参数的行号代码区 `numbered_workbench_code_area_with_lang`（修 `split('\n').count().max(1)` 末尾换行漏号、字号读 `TextStyle::Monospace.resolve(ui.style()).size` 消除行号漂移），原 `numbered_workbench_code_area` 留 3 行转发。
2. **可拖拽分栏（严禁三层 `SidePanel` 嵌套）**：
   - 统一在 `workbench/common.rs` 提供 **`split_two_panes_resizable`**（左右）与 **`split_vertical_panes_resizable`**（上下），基于 `ctx.data_mut` 比例存储 + `4px` 拖拽热区 + `allocate_ui_with_layout`，从根源免疫 egui 0.31 `SidePanel` 在窄/headless 视口下的 `max < min` panic。
3. **统一表格与排序表头**：
   - 整行 hover 状态与 `paint_table_cell_bg` / 矢量三角 `sort_header_button` 统一收编至 `components.rs`；`pages/mod.rs` 重导出，`workbench/common.rs` 用极薄包装 `wb_sortable_header_cell` 复用之，`wb_table_cell_bg` 接入整行 hover。
4. **危险操作 3 档严格边界**：
   - **L1（表格行内轻量化销毁）**：`×` ghost 按钮（常态 `text_muted`，hover 显 `palette.danger`，无红底）——用于隧道/转发等表格行尾。
   - **L2（工具栏/页内破坏操作）**：`danger_button`（常态透明底 + `1px` 柔红边 + 红字，hover 铺 `danger_soft`）——用于工具栏「删除」「断开」「结束」。
   - **L3（不可逆最终确认）**：`danger_primary_button`（实底 `palette.danger` + 白字）——**仅限确认弹窗与内联防误杀确认条中的最终确认按钮**，其余位置一律禁用。
5. **弹窗 / 遮罩 / Toast 四层 Z-Order 唯一正确架构（评审 #3 修正）**：
   - `CentralPanel (Order::Background)` < `Backdrop (Order::Middle)` < `Modal Window (Order::Middle + 每帧 ctx.move_to_top(layer_id))` < `ComboBox/Menu Popup & Toast (Order::Foreground)` < `Hover Tooltip (Order::Tooltip)`。
   - **严禁将含 `ComboBox` 的模态 `egui::Window` 提升至 `Order::Foreground`**，否则会与弹窗内的下拉菜单撞层！

### 1.4 全仓快捷键单一真源表（消除截胡、双触发与误关）

| 作用域 | 快捷键 | 唯一处理位置 | 行为与守卫条件 |
|---|---|---|---|
| **全局/多窗口** | `Alt+0` | `app.rs` 三视口统一 | 聚焦 Window 1 主窗口 |
| **Window 1 主窗** | `Ctrl+N` / `Ctrl+F` / `Ctrl+L` / `Ctrl+Shift+T` / `F5` / `F1` 或 `?` | `app.rs::handle_main_shortcuts` | 新建目标 / 聚焦搜索 / 开关运行日志抽屉 / 开任务与传输窗 / 刷新目标 / 快捷键帮助（`?` 必须守卫 `!wants_keyboard_input() && !modal_open`） |
| **Window 1 主窗** | `Ctrl+B` | `app.rs::handle_main_shortcuts` | 切换可选轻量筛选侧栏（默认折叠，仅 `>=980px` 展开） |
| **Window 1 首页表** | `↑/↓` / `Enter` / `F2` / `Delete` / `Ctrl+A` / `Ctrl+C` / `Ctrl+T` | `F2` 仅留 `app.rs`（删 `home.rs:106`）；其余在 `home.rs` | 移动 / 打开工作台 / 编辑 / 删除 / 全选 / 复制 URL / 测活（`Ctrl+T` 必须判 `!modifiers.shift` 防被 `Ctrl+Shift+T` 误触） |
| **Window 2 目标窗** | `Ctrl+1..9`、`Ctrl+Tab` / `Ctrl+Shift+Tab`、`F5` | **唯一收口至 `workbench/mod.rs`**（删 `app.rs:1047-1091` 截胡旧代码！） | 切换 9 个顶层工作台分组（经 `WorkbenchNavMemory`）、9 组循环、刷新当前模块（单次 `consume_key` 防 `F5` 双触发） |
| **Window 2 目标窗** | `Ctrl+W` / `Ctrl+Shift+T` | `app.rs::render_target_viewports` | 关当前目标窗（**严格守卫 `!vp_ctx.wants_keyboard_input() && !modal_open`**，杜绝在编辑器/命令框中误杀整窗）/ 开任务与传输窗 |
| **工具窗** | `Ctrl+W`（全部工具窗）；`Esc`（仅 `About`/`Tasks` 且无焦点） | `app.rs::render_tool_viewports` | 彻底禁止裸 `Esc` 关闭 `Generator`/`Profiles`/`Settings`/`Mcp`/`AuditTasks` 编辑类工具窗 |
| **全站 `Esc` 消费链** | `Esc` | 单次 `consume_key` 逐层向下 | `Popup/ComboBox` > 活跃模态弹窗（`deleting==false`） > 页面内联确认条/编辑态/清空筛选 > 仅 `About`/`Tasks` 关窗 |
| **工作台内高频键** | `Ctrl+Enter`（执行/生成/发送）、`Ctrl+S`（保存）、`Ctrl+F`（表/输出搜索）、`Ctrl+L`（终端清屏/FM切路径）、`Ctrl+U`（终端清行） | 各对应模块内部 | 独立 OS Viewport 隔离互不劫持；`ShellFormModal` 增 `Ctrl+T` 试连、`Ctrl+Enter` 保存 |

---

## 二、9 个模块设计子代理原始要点汇总

> 完整保留 9 个模块设计子代理的源码诊断与原始增量提案要点，便于追溯设计意图与下文评审裁剪对照。

| 模块 | 负责文件（共 35 个） | 现状源码核心痛点 | 原始提案主要加减法 |
|---|---|---|---|
| **① 主壳与导航** | `mod.rs`, `state.rs`, `topbar.rs`, `statusbar.rs`, `tasks_drawer.rs`, `app.rs`(壳) | 顶栏双层与状态栏重复统计；多 OS 窗缺管理入口；`?`/`Ctrl+B` 未绑定；工具窗裸 `Esc` 误关；状态栏与日志抽屉硬编码色值+亮色白竖线；日志写死 132px 无检索；`tasks_drawer` 重复关闭键与双标题。 | 删顶栏重复统计/低频设置/多余文字；增 `窗口(N)` 菜单、快捷条 `窗口 N▾`、`Ctrl+K` 快速切换器、`Alt+0..9`；状态栏清硬编码色+自适应 `status_tokens`+4px 拖拽日志抽屉+3-Tab `BottomDock(Logs/Tasks/Transfers)`+折叠错误红点；修工具窗 `Ctrl+W` 与三视口快捷键。 |
| **② 首页与目标弹窗** | `pages/home.rs`, `app.rs`(表单/批操作), `state.rs`(辅助) | 仅单选无批量；批测逐条刷 Toast；列 2–6 左边距 0px、占位同色、hover 闪烁、空库无引导；`ShellFormModal` Tab1 重试错位、Tab2 空白冗余、**Tab3 `half_w` 明确水平溢出**、无 URL 推断运行时。 | 盘活 `sidebar_open` 做 164px 4 区块筛选栏 + 28px 复选框列 + `Ctrl/Shift` 多选 + 按需 26px 批测/多选上下文条 + 批测汇总 Toast/取消 + `extras["group"]` 分组 + 批量删除队列 + 克隆目标；`ShellFormModal` 扩 `560×500` 重排 3 均衡 Tab 修 Tab3 溢出、代理按需折叠、`Ctrl+T` 试连。 |
| **③ Profiles 配置页** | `pages/profiles.rs` | 6 张圆角卡片竖排滚 3–4 屏；6 密钥全常驻；`kv_editor` 泄露 `+ 添加 (req_headers)`；`!is_ascii_channel` 误藏非 RawBody 附加头；右顶栏按钮左右倒置；一错双显；38px 底部死区；左栏固定 210px 溢出且切项静默丢修改。 | 100% 单文件改动：删 6 卡片盒/冗余说明/`id_salt` 泄露/重复错误/38px 死区；左栏自适应+单一全高滚动同时过滤预设+切项 `pending_switch` 脏确认条；修右顶栏按钮顺序；链编排加 `→`/3 色语义块/复制响应链/一键补 `base64`；按需显隐 `staticVars`；收发信道宽屏并排；新增 `Split` 分屏对照 Tab。 |
| **④ Generator 生成页** | `pages/generator.rs`, `pages/mod.rs`(3行) | 双头工具栏+圆角卡片吞 256px 静态高；双 `primary_button`；`selected_codec`/`decode_source_text` 未接线、`filtered_processors` 被忽略、`changed` 死变量、**截断预览导致复制残缺载荷 Bug**、语言检测顺序倒置。 | 删参数卡片与双头工具栏/第二主按钮；宽屏(`>=760px`)改 IDE 左右双栏 + 右侧 `生成结果/模板源码/解码器源码` 3 Tab + `split_compare`；接通 `selected_codec`/`filtered_processors`/`params_dirty`；修截断复制 Bug 与语言检测；加随机文件名、复制凭据、一键「添加到目标...」；`pages/mod.rs` 空标题隐去内头。 |
| **⑤ 工作台壳与核心五模块** | `workbench/{mod,base_info,cmd_exec,interactive_shell,file_manager,note}.rs` | `mod.rs` 双层盒壁 chrome 128px、800px 截断 9 Tab、缺 `Ctrl+7..9`；`base_info` 80+行混排+冗余横幅+复制键闪烁+长值不可划选；`cmd_exec` 单色输出+3 行调试头+硬编码绿；`interactive_shell` **32px 底行裁切 Bug + 多会话串台 Bug** + ANSI 乱码；`file_manager` 底部 16 键重复垃圾栏、`breadcrumb_segments` 写好未用、缺拖拽/改时排序/编码切换；`note` 重复标题+提前清脏。 | `mod.rs` 实测宽度+安全 `user@host`+压薄顶/子栏改下划线+极简 `156px` 后渗透栏；`base_info` 删横幅+分类筛选+修闪烁+按需 68px 长值检视；`cmd_exec` `LayoutJob` 分色+`Ctrl+F/L/U`+点击聚焦；`interactive_shell` 删黑框内条修裁切+`session_buffers` 修串台+轻量 ANSI 着色；`file_manager` 删 16 键底栏+接面包屑+拖拽上传+6 标签多文件编辑器+本地编码瞬切；`note` 去标题+脏态主按钮+时间戳。 |
| **⑥ 工作台网络与数据五模块** | `workbench/{database,network,port_forward,tunnels,repeater}.rs` | `database` 注释写上 SQL 实际锁在底部、列宽写死 136px 无排序；`network` 5 层栏位+串味+垃圾 `"tcp_proxy"` badge+扫描纯 JSON；`port_forward`/`tunnels` 85% 雷同、日志死占 42%、行内红底删除刺眼、`socks5` 占死目标框；`repeater` 固定 50/50、双边框套娃、URL 硬减 265px 挤出按钮、单色 Diff、72px 胖历史卡。 | `common.rs` 抽 `wb_sortable_header_cell`/`wb_tunnel_endpoint_summary`/`wb_tunnel_logs_panel` 去重 150 行；`database` 改上 SQL 下结果+左树过滤/Count+结果排序/行号/弹窗内测；`network` 合并单行栏+快筛/端口数值排序+开放端口表；`port_forward`/`tunnels` 统一 6 列拓扑表与轻量化 `×`；`repeater` 可调左右/上下分屏+`Raw` HTTP 双向编辑+真红绿 Diff+40px 高密历史。 |
| **⑦ 工作台执行与扩展五模块** | `workbench/{task_manager,code_runner,runtime_tools,post_ex,audit,tests}.rs` | `task_manager` `detail` 未渲染、缺 CPU/内存/排序、**杀进程无确认**；`code_runner` 双层栏+无行号+二进制覆写代码；`runtime_tools`/`post_ex` 50/50 死分栏、JSON 塞进顶栏、长路径 badge 溢出、**COFF/PE 校验全绿 Bug**、悬空 `auto_probe`、内存马卸载无确认；`audit` 缺多维筛选与 JSON 格式化。 | `task_manager` 补 8 列排序+内联防误杀确认条+底部详情条；`code_runner` 单行栏+行号+载荷状态条+`Ctrl+Enter`；`postex_hub` 扩 192px+搜索+4过滤+4分组树；`common.rs` 增 `split_config_and_output_panes`；修 COFF/PE 红黄绿语义+架构一键切+内存马卸载确认；`audit` 4 维筛选+JSON 高亮+底部/右侧停靠切换；梳理 19 项 `tests.rs` 约束。 |
| **⑧ 系统管理与反馈** | `pages/{settings,mcp,audit_tasks,about}.rs`, `app.rs`/`components.rs` 反馈 | `settings` 3 Tab 塞爆 General、代理跳宽、明文暴露 token；`mcp` 3 重狭缝滚动+4 代码块长墙+重复复制；`audit_tasks` `DragValue` 每帧刷 SQLite、显裸 UUID、传输缺筛选 hover；`about` 盒中盒+裸秒数；**Toast 永不消失 Bug + `error_banner` 溢出 + 遮罩 `Order::Middle` 反盖弹窗 Bug**。 | `settings` 5 类 164px 左栏(`>=660px`)+对齐表单+token 复制/生成+脱敏；`mcp` 双栏 Inspector(含必填参数 chip)+Config 单框 3-Tab；`audit_tasks` 离散条数+备注解析+142px JSON 详情+无总量动画进度条+传输筛选；`about` 去框+410px 增 8 项快捷键 keycap 墙；Toast 补 `request_repaint_after`+悬停续期+去重；弹窗升 `Order::Foreground`+`confirm_dialog_window`。 |
| **⑨ 设计系统与公共底座** | `theme.rs`, `fonts.rs`, `components.rs`, `workbench/common.rs`, `pages/mod.rs` | Dark 色阶塌陷(`#1E1E1E/#1F1F1F`)、泥灰 accent(2.3:1)、4 蓝打架；Light `bg_elevated` 倒置+黑状态栏；`msyh` 占第 0 位+`.strong().color` 失效+7 档半像素；卡片套娃+34×34 空态盒；按钮 hover 失效+红底噪点；3 套表格+2 套高亮(790行)+末尾回车漏行号+搜索框跳宽+图标撞脸。 | 重调双主题色表+`accent_text`+4 档整数 `metrics`+`1.0px` 描边；`Proportional=[segoeui,msyh]`+`semibold` 字体族+删 `msyhl.ttc`+校准 mono 基线；废弃套娃框+新增 `flat_section_header`/`toolbar_strip`+修按钮(`danger_button` 透明描边)+统一表格整行 hover 与单一 JetBrains 高亮+增 4 图标；`common.rs` 压 Tab 高度+`split_two_panes_resizable`；`pages/mod.rs` 删 453 行重复并修搜索跳宽。 |

---

## 三、4 位独立评审专家打分与核心裁决

### 3.1 四视角独立打分矩阵（10 分制）

| 模块 | 评审 #1<br>产品与 IA/UX | 评审 #2<br>视觉与去 AI 味 | 评审 #3<br>egui 0.31 与 56 测试 | 评审 #4<br>GSL/Swing 实战对标 | **四方均分** | 收敛结论 |
|---|---:|---:|---:|---:|---:|---|
| **模块⑨（底座规范）** | 8.7 | 7.8 | 8.3 | 8.7 | **8.38** | **全案定海神针**；按评审 #2/#3 修正 4 处色表对比度、`semibold` 全回退链与 `1.25px` 图标线宽后率先落地 |
| **模块④（Generator）** | 7.3 | 8.4 | 8.5 | 8.5 | **8.18** | **最佳业务模块**；砍 `split_compare`，双栏阈值提至 `>=960px` |
| **模块③（Profiles）** | 7.2 | 7.2 | 8.3 | 8.3 | **7.75** | 高质量减法；砍 `Split` 分屏对照与 3 色彩虹糖步骤块、砍 `Ctrl+Enter` 校验 |
| **模块⑧（系统与反馈）** | 8.3 | 6.4 | 6.7 | 7.6 | **7.25** | 真 Bug 猎手；**修正 Z-order 方案**（严禁把含 ComboBox 弹窗升 `Foreground`），砍 keycap 墙、参数 chip、60fps 动画条 |
| **模块⑥（网络与数据）** | 7.2 | 7.2 | 6.3 | 7.3 | **7.00** | 方向极好；砍 Raw 双向解析器与上下分屏，禁嵌 `SidePanel`，补 SQL 示例/CSV 与侦察转转发 |
| **模块⑤（工作台核心）** | 6.2 | 7.9 | 6.0 | 7.4 | **6.88** | 必修 32px 裁切/串台/16 键底栏；**按写入态剥 ANSI**、清理 `app.rs` 快捷键截胡、砍 6 标签编辑器、补就地传输进度与 `base_info` 跳转 |
| **模块②（首页与弹窗）** | 6.5 | 7.3 | 6.7 | 6.8 | **6.83** | `ShellFormModal` 改版极优；首页侧栏默认折叠且砍常驻复选框列/6×6 蓝块/`extras["group"]` 与批删队列，保半屏与窄窗测试 |
| **模块⑦（执行与后渗透）** | 6.0 | 6.4 | 6.3 | 7.0 | **6.43** | 修 COFF/PE 全绿与防误杀极值；**枪毙 192px 后渗透重型树与重复助手**，砍 `audit` 右侧停靠 |
| **模块①（主壳与导航）** | 5.8 | 7.0 | 6.5 | 6.0 | **6.33** | 清硬编码与修工具窗 `Esc` 必做；**砍 3-Tab `BottomDock`、`Ctrl+K`、`Alt+1..9`、`⌘` 与重复窗口入口**，回主窗移入目标窗顶头 |
| **初稿总均分** | **6.9** | **7.3** | **7.1** | **7.5** | **7.20** | **裁剪 18 项过度设计 + 拆解 5 个 P0 硬雷后，预期落地品质达 9.0+** |

### 3.2 四方评审挖出的 5 个 P0 致命雷区与强制解法

1. **【P0-1 / 评审 #3】模态弹窗升 `Order::Foreground` 会撞死弹窗内 `ComboBox`**：`ShellFormModal`（4 个 ComboBox）与 `db_cfg_modal` 均内含 `Order::Foreground` 下拉；正确解法为 **Backdrop 与 Modal 均留在 `Order::Middle`，每帧对 Modal 调用 `ctx.move_to_top(inner.response.layer_id)`**，Toast 留在 `Order::Foreground` + `request_repaint_after`。
2. **【P0-2 / 评审 #3】三层 `SidePanel` 嵌套在窄视口 / headless 下必触发 `clamp(min, max)` Panic**：全面禁止在 `render_postex_hub` 或工作台子页内二次嵌套 `SidePanel::left`；一律改用 `workbench/common.rs` 基于 `ctx.data_mut` 比例存储的 `split_two_panes_resizable` / `split_vertical_panes_resizable`。
3. **【P0-3 / 评审 #3】在 `TextEdit::layouter` 内剥离 ANSI 会在用户划选文本时引发字节越界 Panic**：必须改为在 `append_output` 写入阶段即完成 ANSI 解析并存储 `(clean_text, spans)`，喂给 `TextEdit` 的文本与 `LayoutJob.text` 保持逐字节等长。
4. **【P0-4 / 评审 #1 & #3】`app.rs:1047-1099` 提前截胡工作台快捷键 + `F2/F5` 双触发 + `Ctrl+W` 误杀整窗 + `FileManager` 隐藏回主窗底条**：彻底删除 `app.rs:1047-1089` 的旧 `Ctrl+B/1..6/Tab` 拦截与 `home.rs:106` 重复 `F2`；Window 2 快捷键唯一收口到 `workbench/mod.rs`；`Ctrl+W` 严守 `!wants_keyboard_input() && !modal_open`；「返回主窗口 (`Alt+0`)」锚点移至 Window 2 顶部 Target Header 目标切换下拉（`FileManager` 下永不消失）。
5. **【P0-5 / 评审 #2 & #3】设计系统 4 处对比度/字号漏洞与 `semibold` 回退**：Dark `accent` 压至 `#2F6CE5`(4.64:1)、`text_primary` 软化 `#E1E5EC`、`folder_accent` 改暖赭黄 `#CFA052`、`code_bg/terminal_bg` 冷调 `#13151A`；Light `status_bg` 压至 `#DFE4EC`、`code_bg=#F5F7FA`；`semibold` 强制挂全量 fallback 链并用 `OnceLock<FontFamily>`；`workbench/common.rs:855` 硬编码 `12.5` 改为动态读取 `TextStyle::Monospace` 防行号漂移。

### 3.3 明确砍掉 / 降级的 18 项过度设计与 AI 味装饰清单

| # | 原提案位置 | 裁决 | 理由与极简替代 |
|---:|---|---|---|
| 1 | 模块① `statusbar.rs` 3-Tab `BottomDock` + `tasks_drawer::render_dock_panel` | **砍掉** | 造出 3 套重复任务视图，且 Window 2 干活时根本看不到 Window 1 底部 Dock。底部抽屉回归纯粹可调高/可搜索「运行日志」。 |
| 2 | 模块① `app.rs` `Ctrl+K` QuickSwitcher（~120行） | **延后/砍出本轮** | `app.rs` 已 3093 行，多 viewport 焦点风险高，顶栏菜单+状态栏+目标下拉已完全覆盖；移入 Post-v1 Backlog。 |
| 3 | 模块① `topbar.rs` `⌘` 符号 + 快捷条第 4 个 `窗口 N ▾` + `Alt+1..9` 盲切窗 | **砍掉** | Windows 下 `⌘` 违和；`Alt+1..9` 撞子 Tab 且反直觉；保留 `Alt+0` + 菜单 `窗口(N)` + 状态栏点击 + 目标下拉即可。 |
| 4 | 模块② `home.rs` 默认常开 164px 4 区块筛选栏 + 常驻 28px 复选框列 | **大幅简化** | 默认吃掉 192px 挤爆 `960px` 半屏 URL 列与 `840px` 测试。改为侧栏**默认折叠**（`Ctrl+B` 在 `>=980px` 展开，仅留状态+运行时 2 块）+ 桌面原生 `Ctrl/Shift+Click` 行多选 + 按需 26px 批测/多选上下文条。 |
| 5 | 模块② `home.rs` 6×6 实心蓝方块 `win_open` 微标 + `extras["group"]` 隐式协议 + 批量删除队列 | **砍掉/简化** | 6×6 蓝块像坏点且与蓝选条撞色（改为轻量静音小图标且不拼入备注串）；不强造后端无感知的隐式分组字段与复杂队列删表，单删统一走 `confirm_dialog_window`。 |
| 6 | 模块③ `profiles.rs` 第 3 Tab `Split` 表单/YAML 分屏对照 + 3 色链步骤块 + `Ctrl+Enter` 校验 | **砍掉** | 920px 下双边仅 ~340px 极挤且双向同步易跳光标；3 色块呈低代码彩虹糖味（保留 `→` 箭头 + 中性步骤块，仅 ASCII 告警上色）；保留 `Ctrl+S` 自动校验。 |
| 7 | 模块④ `generator.rs` `split_compare` 上下分屏对照 + `Ctrl+Shift+C` | **砍掉** | 与 3-Tab 重复且重新腰斩代码区；双栏阈值由 `760px` 提至 `>=960px` 保代码行宽。 |
| 8 | 模块⑤ `file_manager.rs` 6 标签多文件编辑器 | **砍掉** | 2323 行巨文件内造 6-Tab IDE 严重违背“只做加减法”；保留单文件行内编辑器 + UTF-8/GBK 本地瞬切 + 脏确认 + `Ctrl+F` + >64KB 降级。 |
| 9 | 模块⑥ `repeater.rs` Raw HTTP 双向解析器 + 上下分屏切换 | **降级/砍掉** | 手写 HTTP 双向解析器是 Bug 黑洞；降级为 30 行**只读 Raw 预览 / 一键复制 Raw 或 cURL**；保留可拖拽左右分屏与低饱和红绿 Diff。 |
| 10 | 模块⑦ `workbench/mod.rs::render_postex_hub` 192px 搜索+4过滤+4分组树 | **砍掉** | 9 个 chrome 控件管 8 个静态项，盲抄 GSL-Web 插件市场；**采用模块⑤ `164px` 极简平铺列表 + `1px` 运行时分割线**。 |
| 11 | 模块⑦ `audit.rs` 底部/右侧停靠切换 | **砍掉** | 专注做好底部可拖拽结构化 JSON 高亮详情。 |
| 12 | 模块⑦/⑥/⑤ 重复 `common.rs` 助手（`split_config_and_output_panes`、`numbered_workbench_code_area_lang`、`wb_sortable_header_cell` 独立实现） | **合并去重** | 收敛为 `components.rs` + `workbench/common.rs` 唯一真源三件套。 |
| 13 | 模块⑧ `pages/about.rs` 8 项快捷键 keycap 墙 + 拉高至 410px | **砍掉** | 与 `?` 快捷键弹窗 100% 重复的 SaaS 模板墙；保持精简 `580×330` 诊断窗，仅放 1 枚 `查看快捷键 (?)` 按钮，去版本号蓝胶囊。 |
| 14 | 模块⑧ `pages/mcp.rs` 必填参数 chip 速览 | **降级** | 避免圆角标签墙，改为紧贴 Schema 上方的单行静音等宽文本 `必填: shell_id, command`。 |
| 15 | 模块⑧ `pages/audit_tasks.rs` 60fps 无总量动画进度条 | **砍掉** | 避免 egui 即时模式 60fps 全窗空转耗电；改用克制的 `ui.spinner()` + 已处理计数文本。 |
| 16 | 模块⑧ `pages/settings.rs` 主题「即时生效」标注 + `660px` 就切左栏 | **删/调优** | 删废话微文案；左栏阈值从 `660px` 提高至 `>=820px`（`<820px` 回退单行 5 顶 Tab，保表单不挤压）。 |
| 17 | 模块⑧ `error_banner` / `Toast` 四边彩色亮框 + 左侧 3px 色条双叠 | **收敛** | 撤掉四周亮色框，统一采用 `1px` 中性 `border_strong` + 左侧 `3px` 语义色条（JetBrains/VSCode 质感）。 |
| 18 | 公共 `workbench/common.rs:235` `spinner` + `status_badge("执行中")` 双重提示 | **砍掉重复** | 执行中仅显 `spinner` + 静音文字 `"执行中..."`，撤掉多余黄色胶囊。 |

### 3.4 评审补齐的 5 项高价值实战微加法（总计 <150 行，彻底甩开 Swing & GSL-Web）

1. **`workbench/base_info.rs`**：顶部新增 `26px` 1 行静音关键上下文条（`OS · Arch · User@Host · WebRoot`），支持点击 `WebRoot` / `currentDir` **一键跳转 `FileManager` 并打开该目录**（~25 行）。
2. **`workbench/file_manager.rs`**：顶部动作条精准直出 7 项高频动作 + 右键菜单 100% 同步 10 项（含空白区右键）；**在 Window 2 底部 `24px` 状态条右侧就地渲染本目标活跃传输微型进度条 + 百分比 + 取消按钮**，解决多窗传输无进度感知的致命断点（~35 行）。
3. **`workbench/network.rs` → `port_forward.rs`**：Netstat 与端口扫描表格右键新增 **「一键转发此端口」**，自动带入 `host:port` 填入 `port_forward` 目标框并切换过去，打通红队侦察→隧道闭环（~20 行）。
4. **`workbench/database.rs`**：上 SQL 默认高收敛为 `148px`（可拖 `96..=320px`），确保保留 `常用 SQL` 下拉、一键 `导出 CSV`、结果表右键 `复制单元格 / 复制整行 (TSV)`（~25 行）。
5. **`components.rs` / `pages/home.rs`**：补齐表格通用 `复制单元格 / 复制整行 (TSV)` 习惯及首页空白处右键（`新建目标 / 导入 / 刷新`）；`repeater.rs` 增加 30 行「只读 Raw HTTP 预览 + 一键复制 Raw / cURL」。

---

## 四、最终收敛实施方案（4 阶段 × 35 文件逐文件清单）

> 每个 Phase 均为**独立可编译、可过全套门禁的原子交付单位**。按顺序依次实施，严禁跨阶段混改。

---

### Phase 1：设计系统底座与公共原语收敛（5 文件，0 破坏现有调用）

> **目标**：先建好全站唯一的色彩、字体、度量、高亮、表格、分栏与反馈原语底座；旧封装暂留薄转发保 100% 向后兼容。

#### 1. `apps/ws-desktop/src/ui/theme.rs`
- **保留**：`ThemeMode` 全部方法、`Palette` 现有 31 个公开字段名、`disabled_fg_for_faded_ui`、`apply_theme` 骨架、`theme_roundtrip_and_palettes` 测试。
- **删除**：暗色泥灰 `#55697D`/`#607589`、亮色层级倒置 `#F0F0F0` 与黑状态栏 `#1E293B`、所有 `1.25px` UI 边框描边、所有 `11.5`/`12.5` 半像素 `TextStyle`。
- **新增 / 局部替换**：
  - `Palette` 末尾新增 `pub accent_text: Color32`；按 [1.1 节精确色表](#11-双主题精确色表theme_rs_palette已校验-wcag-aa-对比度与三阶亮度层次) 更新 `palette(mode)`。
  - 新增 `pub mod metrics`（[1.2 节全部整数常量](#12-全站统一尺寸字体与描边度量thememetrics)）与 `pub fn semibold_font(size: f32) -> egui::FontId`（内部用 `OnceLock<FontFamily>`）。
  - `apply_theme`：`extreme_bg_color` Dark 改 `#13151A` / Light 改 `#FFFFFF`；`window_corner_radius = RADIUS_WIN(6)`、`menu_corner_radius = 4`；阴影收紧 `blur: 12`；`interact_size.y = CONTROL_H(24.0)`；`hyperlink_color = p.accent_text`；`text_styles` 统一整数 `14/13/13/12/12`；`spacing.scroll` 设 `bar_width=7.0, handle_min_length=24.0`。

#### 2. `apps/ws-desktop/src/ui/fonts.rs`
- **保留**：`FontLoadReport` 公开 API、内置 `source-han-sans-sc` 兜底发现、`configure_fonts`、现有单测 `loads_cjk_and_renders_chinese_glyphs_without_tofu`。
- **删除**：`WINDOWS_CJK_CANDIDATES` 中的 `msyhl.ttc`（`cjk_keys.len() >= 1` 即停，避免双份雅黑常规体浪费 12MB）。
- **新增 / 局部替换**：
  - `Proportional` 链路改为 `[latin_segoeui?, primary_cjk..., builtin...]`（实测校准 `segoeui` `FontTweak` 避免混排基线跳脚）。
  - **无条件注册 `FontFamily::Name("semibold".into())`**：`[latin_seguisb?, cjk_msyhbd?, latin_segoeui?, primary_cjk..., builtin...]`（保证无系统字体的 CI/Linux 零豆腐块）。
  - `WINDOWS_MONO_CANDIDATES` 改为独立 `y_offset_factor` 三元组（`CascadiaMono/Code = 0.03`, `Consolas = 0.06`, `Courier = 0.04`）。

#### 3. `apps/ws-desktop/src/ui/components.rs`
- **保留**：`BadgeTone`, `status_badge`, `target_status_dot`, `terminal_frame`, `code_frame`, `hline`, `vline`, `flat_bar_frame`, `key_value_row`, `copy_to_clipboard`, `format_bytes`, `format_ts_*`, `truncate_middle`, `paint_icon`, `icon_button`, `IconKind` 现有全部变体与单测 `all_icons_and_workbench_tabs_render_without_panic`。
- **删除 / 废弃收敛**：
  - 删除 337 行旧 VS Code 语法高亮私实现（`L579-915`），替换为上收自 `pages/mod.rs` 的单一 JetBrains 高亮引擎（保留 `highlight_code_layout_job` 签名薄转发，内置 `>64KB` 纯等宽降级）。
  - `card_frame` / `card` / `elevated_frame` / `toolbar_frame` / `empty_state*` 标 `#[deprecated]` 并收敛（`toolbar_frame` 委托 `flat_bar_frame` 去圆角；`card_frame` 委托 `framed_container`）。
  - 删除 `centered_empty_state` 的 `34×34` SaaS 图标方盒、删除 `error_banner` 硬写 `[错误]` 前缀。
- **新增 / 局部替换**：
  - `BadgeTone::colors` 100% 改为基于 `Palette` 派生（`Info` 用 `accent_soft` + `accent_text`），圆角 `RADIUS_INSET(2)`，字号 `semibold_font(FONT_XS)`。
  - `target_status_dot`：`Unknown` 改空心 `1.25px` 圆环。
  - 新增原语：`flat_section_header`、`toolbar_strip`、`danger_primary_button`（实底红，仅限确认弹窗/内联确认条）、`confirm_dialog_window`（`Order::Middle + ctx.move_to_top`、`430px`、`Danger` 态禁裸 `Enter`、`busy` 时禁 `Esc`）、统一整行 hover `table_hovered_row / set_table_hovered_row / paint_table_cell_bg`、矢量三角 `sort_header_button`。
  - 修复交互：`primary_button`（`ui.scope` 分别设 `inactive/hovered/active` + `semibold_font(13)`）、`secondary_button`（清静态 fill 恢复原生 hover）、`danger_button`（常态透明描边红字、hover `danger_soft`）、`underline_tab`（`allocate_exact_size` 消 hover 抖动，高 `TAB_H_SUB(26)`）、`sidebar_nav_item`（`semibold_font(13)` + `Monospace 11` 计数）、`error_banner`（`.wrap()` 防顶飞关闭键 + 左侧 `3px` 语义条 + `1px` 中性外框 + 一键 `复制` + 图标 `×`）。
  - 图标精修：`paint_icon_in_rect` 内缩 `0.08`、**线宽保持 `1.25px` 夹取 `(1.25..=1.65)`**；修复 `Note`/`Settings`/`Info`/`Stop`；新增 `Target` / `Cpu` / `Layers` / `Alert` 并更新 `tab_icon` 映射。

#### 4. `apps/ws-desktop/src/ui/workbench/common.rs`
- **保留**：全部数据解析/格式化纯函数（`parse_host_port`, `format_endpoint`, `parse_kv_entries`, `parse_json_object`, `build_module_params`, `extract_task_id`, `pretty_json` 等）、`WorkbenchRefreshFlag`、`wb_empty_table_hint`、现有函数签名（旧接口薄转发零破坏）。
- **删除**：`wb_header_cell` 重复画线、`render_result_area` 的 `hline`+边框 2px 双线重影及 `spinner` 旁的重复 `status_badge("执行中")`、行号区硬编码 `12.5` 字号。
- **新增 / 局部替换**：
  - `workbench_toolbar` 委托 `components::toolbar_strip`（高 `TOOLBAR_H=30`）；`wb_border_card_tab` 压至 `TAB_H_PRIMARY(30)` + `semibold` 消宽度跳动；`wb_sub_tab_button` 压至 `TAB_H_SUB(26)` 改为下划线风格（删左右盒壁）。
  - `wb_header_cell` 委托统一表头；`wb_table_cell_bg` 接入整行 hover；新增 `wb_sortable_header_cell`（薄包装 `components::sort_header_button`）。
  - 新增 **`split_two_panes_resizable`** 与 **`split_vertical_panes_resizable`**（`ctx.data_mut` 比例存储 + `4px` 拖拽条 + `allocate_ui_with_layout`，零 `SidePanel` 嵌套），旧 `split_two_panes` 薄转发。
  - 新增 **`numbered_workbench_code_area_with_lang`**（使用 `text.split('\n').count().max(1)`、动态 `TextStyle::Monospace` 字号、统一 `build_syntax_layout_job` 含 `>64KB` 降级），原 `numbered_workbench_code_area` 转发传 `CodeLang::Auto`。
  - 新增 **`wb_tunnel_endpoint_summary`**（调用 `format_endpoint`，用干净 `→` 箭头）与 **`wb_tunnel_logs_panel`**（统一底部可折/可拖日志抽屉，使用 `split_vertical_panes_resizable` 或安全 clamp，供 `port_forward` / `tunnels` 共用去重 ~150 行）。
  - `render_result_area` 单层边框包头+体，`tid` 走 `truncate_middle(tid, 10)`，新增 `render_result_area_with_meta` 支持显示耗时。

#### 5. `apps/ws-desktop/src/ui/pages/mod.rs`
- **保留**：全部路由、`take_page_state`/`save_page_state`、`copy_with_toast`、`responsive_bar`、`middle_truncate_path`、`task_progress_fraction`、`task_state_*` 及全部 5 个既有测试。
- **删除**：453 行私有语法高亮实现与私有表格 hover 实现（改 `pub(super) use crate::ui::components::{...}` 重导出）；消除 `numbered_code_area` `wrap=true/false` 50 行重复。
- **新增 / 局部替换**：
  - `compact_toolbar` 委托 `components::toolbar_strip`；`bordered_table_frame` 统一 `bg_surface` + `RADIUS_INSET(2)`；`bottom_detail_bar` 内边距 `(10, 5)`。
  - `search_input_focusable` 固定右侧 `18px` 清除槽位，根治首字跳宽 `26px`。
  - `numbered_code_area`：仅当 `!spec.title.is_empty() || spec.show_copy` 渲染内部标题栏（3 行零破坏，供 `generator.rs` 去双头）；`detect_code_lang` 增加 `.tpl` 归入 `CStyle`。
  - `truncated_cell` / `truncated_text` 统一 `FONT_MD(13.0)` + `semibold_font(13.0)`。

**Phase 1 独立验证门禁**：
`cargo fmt --check` → `cargo clippy --all-targets -- -D warnings` → `cargo test`（56 原有 + Phase 1 新增 `palette_wcag_contrast_and_surface_hierarchy_invariants` / `semibold_family_and_no_redundant_msyhl` / `numbered_code_area_counts_trailing_newline` 全绿）→ `cargo build`。

---

### Phase 2：主壳、反馈体系与 7 大全局页（13 文件）

> **目标**：根治 Toast/遮罩/快捷键截胡/工具窗误关/弹窗溢出/截断复制/刷库等所有主壳与全局页真 Bug，全面拍平卡片套娃。

#### 6. `apps/ws-desktop/src/ui/mod.rs`
- **保留**：全部现有 `pub mod` 与 `pub use` 签名不变（零破坏）。

#### 7. `apps/ws-desktop/src/ui/state.rs`
- **保留**：全部公开枚举/结构体/测试锁死常量（`WorkbenchDomain::ALL`, `WorkbenchTab::{ALL, CORE_SIX, RAIL_ORDER, GROUPS, from_str_lossy}`, `ToolWindowKind`, `mark_shell_online`, `open_workbench`, `ModuleStateStore`, `truncate_middle` 等）；`tasks_drawer_open` 与 `ToolWindowKind::Tasks` 同步语义不变。
- **删除 / 收敛**：`sync_workbench_tab_titles` 当 `self.tabs.len() <= 1` 时短路跳过已废弃遍历；`sidebar_open` 默认值由 `true` 改为 **`false`**（保半屏与窄窗主表视野）。
- **新增 / 局部替换**：
  - 日志抽屉字段：`log_panel_height: f32`（默认 `156.0`, `110.0..=380.0`）、`log_search: String`、`log_auto_scroll: bool`（默认 `true`）、`unread_error_logs: usize`（折叠态收到 `Error` 日志递增，展开清零）。
  - 窗口与多选字段：`selected_shell_ids: BTreeSet<String>`、`batch_test_progress: Option<BatchTestProgress>`；辅助方法 `open_window_total()`、`ordered_open_target_ids()`、`close_all_target_windows()`、`close_all_tool_windows()`、`select_single_shell()`（`pending_shells` 刷新时清理失效 ID）。
  - `UiEvent` 新增：`FocusTargetWindow(String)`、`CloseAllTargetWindows`、`CloseAllToolWindows`、`OpenCloneShellModal(String)`、`BatchTestShells(Vec<String>)`、`CancelBatchTests`、`ExportSelectedShellsJson(Vec<String>)`、`OpenCreateShellModalPrefilled { pass, key, c2_profile, filename }`（供 Generator 一键入库）。
  - `ToastItem` 新增 `repeat_count: u32`、`duration_secs: f64`；`toast()` 同 `owner+level+message` 去重递增，满 5 条优先保 `Error`，TTL 3s / 5s / 8s。
  - `ToolWindowKind::About` 尺寸微调为 `[580.0, 330.0]`（精简诊断窗，不加 keycap 墙）。

#### 8. `apps/ws-desktop/src/ui/app.rs`
- **保留**：`CliLaunchArgs`、`DesktopApp::{new, from_egui_ctx*, render_ui}`、`ShellFormModal::{new_create, from_existing, validate, to_shell_profile}` 全部公开/测试字段、`render_shell_form_viewport` 双通道、全部已有事件处理。
- **删除**：
  - **删除 `app.rs:1047-1091` 提前截胡 Window 2 的旧 `Ctrl+B/Ctrl+1..6/Ctrl+Tab` 死代码**（统一交由 `workbench/mod.rs` 单真源管理）。
  - 删除 `render_tool_viewports` 中裸 `Esc` 强制关闭编辑类工具窗的高危逻辑。
  - 删除 `render_delete_modal` 手写窗口胶水（改委派 `components::confirm_dialog_window`）；删除 `render_toasts_for_owner` 硬编码 `316.0` 宽与四边彩色框；删除 `render_target_status_strip` 硬编码色值；删除 `toast_bottom` 硬编码 `216.0`。
  - 删除 `ShellFormModal` Tab1 错位重试+说明、独立明文 Checkbox、Tab2 冗余解释、Tab3 溢出 `half_w` 嵌套布局。
- **新增 / 局部替换**：
  - **Z-Order 与 `Esc` 根治**：所有模态 `egui::Window` 保持 `Order::Middle` 并每帧执行 **`ctx.move_to_top(inner.response.layer_id)`**（Backdrop 留 `Order::Middle`，保弹窗内 `ComboBox` 在 `Order::Foreground` 100% 可点）；抽取 `try_dismiss_owner_modal` 统一三视口 `Esc` 消费链（`deleting==true` 不可取消；仅 `About`/`Tasks` 且无焦点允许 `Esc` 关窗，全部工具窗支持 `Ctrl+W`）；Window 2 `Ctrl+W` 严格守卫 `!vp_ctx.wants_keyboard_input() && !modal_open`。
  - **Toast 根治 (`render_toasts_for_owner`)**：留在 `Order::Foreground`，补 **`ctx.request_repaint_after(Duration::from_secs_f32(min_remaining.clamp(0.05, 0.25)))`**；悬停续期暂停倒计时；单视口最多渲染 3 条 + 溢出提示；动态 `toast_bottom = if log_panel_open { log_panel_height + 56.0 } else { 30.0 }`；外观改 `bg_surface + 1px border_strong + 左侧 3px 语义条`，`repeat_count > 1` 显 `×N`，**仅 Error/Warning 或 >48 字符显 `复制`（直接调 `copy_to_clipboard` 不弹新 Toast）**，Error 附 `日志` 快捷按钮。
  - **快捷键补齐**：主窗补 `Ctrl+B`、`F1`/`?`（`!wants_keyboard_input() && !modal_open`）、`Alt+0`（三视口通用）；重写 `render_shortcuts_modal` 为「主窗口 / 目标工作台 / 全局与工具窗」3 节对齐清单。
  - **批测汇总 & 克隆**：`BatchTestAllShells` / `BatchTestShells(ids)` 共用 `start_batch_test`，进行中不弹单条 Toast，完成弹 1 条汇总 Toast；处理 `CancelBatchTests`、`OpenCloneShellModal`、`OpenCreateShellModalPrefilled`。
  - **`ShellFormModal` 重构**：默认 `[560.0, 500.0]`（min `500×440`），增 `Ctrl+T` 试连、`runtime_touched` URL 后缀自动推断运行时、`from_clone`、`tab_has_error` 红点；3 均衡 Tab（`核心连接`[82px Grid 首屏免滚动、C2Profile 旁刷新+「去配置」、凭据内联明文开关] / `网络与传输`[代理 `off` 时收起子项、全宽 Grid 彻底修超时/分块溢出、分块默认折叠] / `请求与附加`[请求头含缺冒号提醒+默认UA/清空、环境变量、笔记]）；底部测试带固定 `26px` 高防跳动；`render_test_modal` 增副行元信息与 `复制详情`。
  - `render_target_status_strip` 改用 `statusbar::status_tokens` + `status_vline` 消除亮色硬编码割裂。

#### 9. `apps/ws-desktop/src/ui/topbar.rs`
- **保留**：2 层桌面结构（`26px` 菜单栏 + `30px` 快捷命令栏）、现有主菜单核心动作与 `global_search` 回车直开匹配目标。
- **删除**：菜单栏右侧重复统计文案（`L266-278`）；快捷条低频 `设置` 按钮；`暗色/亮色` 与 `刷新` 冗余文字（改 `24×24` 纯图标+tooltip）。
- **新增 / 局部替换**：
  - 菜单栏新增第 6 菜单 **`窗口 (N)`**：`聚焦主窗口 (Alt+0)` → 分隔线 → 动态列 `ordered_open_target_ids()`（6px 状态点 + 名称 + 当前模块短名，点击聚焦）→ 分隔线 → 已开工具窗 → `关闭全部目标窗口` / `关闭全部工具窗口`。
  - 修正 `目标→测试连接` 统一发 `TestShell`，新增 `连接诊断详情...` 发 `OpenTestShellModal`；`工具` 菜单明确区分文案：`任务与传输 (Ctrl+Shift+T)` vs `全局审计中心`；`视图` 补 `显示/隐藏筛选侧栏 (Ctrl+B)`。
  - 快捷条右侧过滤框放宽至 `150..=240px`，修复 Enter 误触发并支持 `Esc` 清空失焦；紧邻过滤框加紧凑 `状态▾` 快速下拉（在侧栏默认折叠时 1 击筛选在线/离线/未检测）；窄屏 `<1040px` 缩短次要按钮文案。

#### 10. `apps/ws-desktop/src/ui/statusbar.rs`
- **保留**：`24px` 底部状态栏结构、数据库路径点击复制、耗时展示、`快捷键 (?)` 入口、运行日志过滤/复制/清空/收起。
- **删除**：全部硬编码 RGB（`0x94a3b8` / `0x4ade80` / `0x60a5fa` / `0x111317` 等）、写死 `132px` 日志高度、硬编码 `truncate_middle(&db_path, 52)`。
- **新增 / 局部替换**：
  - 新增 `pub(crate) fn status_tokens(palette: &Palette)` 与 `pub(crate) fn status_vline(ui, color)`，自动适配新 Dark (`#14161B`) 与新 Light (`#DFE4EC`) 状态栏，全部文案固定 `FONT_SM(12.0)`。
  - `已开窗: N` 升级为可点击窗口菜单（聚焦或 `×` 关窗）；`任务: N` 仍直达 `OpenTasksDrawer`（绝不造第 3 套底部迷你表）；`日志` 折叠态有新错误时右侧绘 `6px danger` 圆点 + `({unread})`；数据库路径 `<1080px` 仅显文件名防挤压；耗时用等宽字防抖动。
  - 底部**纯粹「运行日志」抽屉**升级：顶部 `4px` 拖拽调高句柄（双击复原 `156px`）+ `26px` 顶栏（级别筛选 + `136px` 关键字搜索 + `自动滚动` 开关 + 复制/清空/收起）；日志正文全走 `palette.terminal_bg/fg`，Info 用 **`palette.accent_text`**、Warn 用 `warning`、Error 用 `danger`，行右键可复制单条。

#### 11. `apps/ws-desktop/src/ui/tasks_drawer.rs`
- **保留**：`render_window_contents` 独立 OS 窗入口（`Ctrl+Shift+T`）、`TasksDrawerState`、`poll_drawer_pending`、核心表列与分页输出。
- **删除**：窗内右上角冗余 `关闭` 按钮、分页输出重复标题行与 `code_block` 二重标题、冗长空态句。
- **新增 / 局部替换**：增 `All / Active / Failed` 状态筛选与传输 `仅进行中` 开关；可见且有运行中任务时每 `1.5s` 静默刷新；任务表全行可点选，分页栏压为单行 `SUB_BAR_H(26)`，统一 `TABLE_HEADER_H(28) / TABLE_ROW_H(26)`。

#### 12. `apps/ws-desktop/src/ui/pages/home.rs`
- **保留**：`STATE_KEY`, `TargetSortCol`, `sort_rows`（严守未知延迟显 `"-"` 绝不显 `"0 ms"`）、键盘 `↑/↓/Enter/Del`、单行右键菜单与空白处右键、全幅无 KPI 卡数据表。
- **删除**：`home.rs:106` 重复的 `F2` 处理（已由 `app.rs` 唯一处理）；重复内联的 7 处 `bind_row_events` 闭包与跳跃列 salt `5u8->7u8`；纯文字无交互空库态。
- **新增 / 局部替换**：
  - **默认全幅无侧栏**（`sidebar_open` 默认 `false`），按 `Ctrl+B` 且 `avail_w >= 980px` 时展开 `SIDEBAR_NAV_W(164)` 极简 2 区块筛选栏（`状态` + `运行时`，实时计数 + 重置），`<980px` 自动退化隐藏保窄窗测试。
  - **无常驻复选框列**：采用桌面原生 `Ctrl/Shift+Click`、`Ctrl+A` 全选、`Ctrl+C` 复制 URL、`Ctrl+T`（判 `!shift`）测活、`Esc` 退回单选/清筛选；仅当 `selected_shell_ids.len() > 1` 或 `batch_test_progress.is_some()` 时在表格正上方按需浮出 `SUB_BAR_H(26)` 上下文条（批测进度条+`取消剩余` / 多选批量测活/复制/导出）。
  - 7 列紧凑对齐（`TABLE_HEADER_H=28 / TABLE_ROW_H=26`，全列统一 `6px` 左内边距，总宽适配 `840px` 窄窗与 `960px` 半屏零横滚）：占位文本（`未检测`/`默认直连`/`直连`/`-`）改 `text_muted`；已开窗在状态列末尾绘克制线框微图标（绝不拼进备注，保 `"local tomcat"` 精确文本）；合并 `cell_resp || lbl_resp` 根治 hover 闪烁；悬停状态格展示非空 `BasicInfo` 摘要；右键菜单补多选批量操作、单选 `克隆为新目标`、`测试连接（详情弹窗）`、`复制单元格/整行(TSV)`；空库态提供紧凑 `+ 新建目标` / `导入配置...` 按钮。

#### 13. `apps/ws-desktop/src/ui/pages/profiles.rs`
- **保留**：全部常量、`ProfileForm` 与双向 `from_yaml`/`to_yaml`、ASCII 安全校验、5 个异步槽、`Ctrl+S`/`Ctrl+F`/`rfd`、现有 2 个单测。
- **删除**：校验失败写 `error_message`（去一错双显）、Tab 栏重复脏文案、6 个 `form_section` 圆角卡片盒、底部冗长说明段、`kv_editor` 泄露的 `({id_salt})`、请求侧错误的 `!is_ascii_channel()` 条件、左栏写死 `210px/-22px`、右栏 `38px` 死区。
- **新增 / 局部替换**：
  - 左栏 `(avail_w * 0.20).clamp(188, 236)` 单一全高滚动（同时过滤已保存与内置预设），名称裁切省略防溢出+脏态橙点；右键补复制/导出/基于模板新建；`dirty=true` 切项弹出内联 `warning_soft` 确认条（`pending_switch`）。
  - 右顶栏用 `responsive_bar`，修正顺序 `[删除(L2)] | [导入][导出][还原] | [校验] [保存(主)]`；仅保留 **`表单配置 | YAML 源码`** 2 Tab（右侧合一展示单行校验摘要，失败下挂单行错误条）；编辑区占满 `ui.available_height()`。
  - 表单改 `flat_section_header` + 统一 `120px` 左列；基础配置 3 项压 1 行；链编排补 `→` 流向箭头 + 中性步骤块（**仅 ASCII 不安全告警着色并提供 `[+ 追加 base64]` 一键修复**）+ `[复制至响应链]`；`staticVars` 按当前链引用或非空值按需显隐（可切全部）+ 字节数提示；`>=740px` 收发信道左右并排 + 缺 `@@@CHANNEL` 一键插入 + KV 走 `CollapsingHeader`；高级配置默认折叠带启用摘要；YAML 页补「格式化」；解析失败展示精确 `form_parse_error`。

#### 14. `apps/ws-desktop/src/ui/pages/generator.rs`
- **保留**：全部模板分类/排序/默认常量、`GeneratorPageState` 既有字段、异步轮询、解码器发现、随机生成器与全部 4 个既有测试。
- **删除**：外层圆角参数卡片与硬分 3 列、预览区第二条冗余 `compact_toolbar`、第二枚 `primary_button`、死变量 `changed` 与 `grid_label`、上下腰斩「模板源码」Checkbox。
- **新增 / 局部替换**：
  - 状态增量：`PreviewTab { Output, TemplateSource, DecodeSource }`、`params_dirty: bool`。快捷键：`Ctrl+Enter` 生成、`Ctrl+S` 保存。
  - 顶栏单一 `TOOLBAR_H(30)`：分类 Tab + 计数 + 搜索框 + 唯一 `primary_button("生成")` + `刷新`/`导入模板...`。
  - **自适应布局（评审 #4 阈值调优）**：`avail_w >= 960.0` 走左右双栏（左 `(avail_w * 0.30).clamp(310, 360)` 垂直滚动，右全高代码区）；`<960.0` 自动退化上下流。
  - 左栏 4 无框小节：接通 **`selected_codec`** 下拉；C2Profile 空态加「去配置」；后缀动态联动 `list_processors(ext)` + 随机文件名按钮；认证凭据必填红标；混淆下拉真正消费 `filtered_processors`；底部按需显脏提示 + `复制凭据` + **`添加到目标...`**（发 `OpenCreateShellModalPrefilled`）。
  - 右侧单头检视条（`TOOLBAR_H=30`，`numbered_code_area` 传 `title: ""` 去双头）：3 Tab 切 `生成结果 | 模板源码 | 解码器源码` + 元信息 + `保存...`/`复制`（**修复截断复制 Bug**：未编辑态复制完整 `out.preview`）/编辑态 `还原`/`换行`；修复语言检测优先按 `output_filename`。

#### 15. `apps/ws-desktop/src/ui/pages/settings.rs`
- **保留**：全部 10 个 SQLite 键、`ui.theme`、读写轮询、`Ctrl+S`、导入导出、`AdvancedKv`。
- **删除**：顶部旧 3 Tab 与冗余 `thin_panel`、`symmetric_choice_button`、`Storage` 单行截断健康句。
- **新增 / 局部替换**：
  - 拆 5 语义分类（外观与界面 / 连接与代理 / 服务与安全 / 本地存储与迁移 / 高级键值配置）；**评审 #4 阈值调优**：`>=820px` 用 `SIDEBAR_NAV_W(164)` 左栏 `sidebar_nav_item`，`<820px` 退化单行 5 顶 Tab。
  - 统一 `116px` 标签 + `240px` 主控件宽；`global_proxy` 固定 2 段不跳宽（大小写兼容 + 快捷端口）；`mcp_api_token` 补 `复制`/`随机生成`；`Storage` 改无框 2 列键值表；`AdvancedKv` 动态占高 + 敏感键表格脱敏 + 回车写入；顶栏加 `恢复默认`。

#### 16. `apps/ws-desktop/src/ui/pages/mcp.rs`
- **保留**：`build_mcp_call_example` 及单测 `builds_jsonrpc_call_example_from_schema` 零改动、`Ctrl+F`、异步槽。
- **删除**：`Config` 顶部 `elevated_frame` 说明框、重复 `复制启动命令` 按钮、4 代码块竖排长墙；`Tools` 表低密度 `来源`/`长任务` 独立列。
- **新增 / 局部替换**：
  - 顶栏折行阈值降至 `740px`；`Tools` 在 `>=820px` 改左右双栏（左 46% 4 列表支持 `↑/↓`，右 54% Inspector：元信息头 + 单行静音等宽必填参数提示 `必填: ...` + `参数 Schema | JSON-RPC 示例` Tab 或双栏全高代码区；`<820px` 回退上下）。
  - `Config` 改左右双栏（左 42% 运行形态单行说明 + 可配 `bind_host`/`port` + 启动命令单框；右 58% `客户端 JSON | Streamable HTTP | YAML` 单框 Tab）。

#### 17. `apps/ws-desktop/src/ui/pages/audit_tasks.rs`
- **保留**：3-Tab 架构、`AuditSortCol`、`task_progress_fraction`（单测锁定）、分页输出、表格渲染管线。
- **删除**：顶栏跨 Tab 无关按钮、`audit_limit` `DragValue`（根治拖拽每帧刷 SQLite）、审计底部 `46px` 单行 `|` 拼接。
- **新增 / 局部替换**：
  - 顶栏按钮按当前 Tab 自适应；`audit_limit` 改离散 `ComboBox (100/200/500/1000)`；目标列 `resolve_shell_display` 解析 `remark/url`；审计底部详情扩至 `142px` 结构化头 + JSON 美化只读滚动框 + `↑/↓` 导航。
  - 任务 Tab：补行内统计与 `重置`、无总量运行中用克制 `ui.spinner()` + 计数（**不用 60fps 动画进度条**）、选中即显元信息/错误条 + 「收起」输出按钮、取消按钮防连点。
  - 传输 Tab：补单行搜索/方向/状态筛选栏、行 hover/选中高亮、备注解析、底部失败错误详情条。

#### 18. `apps/ws-desktop/src/ui/pages/about.rs`
- **保留**：顶部身份条（`ws-next 控制台` + 静音版本号文本）与 `复制诊断 / 刷新 / 关闭`、截断路径+单项复制。
- **删除**：外层 `framed_container`（去盒中盒）、裸秒数格式 `"3725 s"`、版本号多余蓝胶囊。
- **新增 / 局部替换**：`format_uptime`（`1h 02m 05s`）；扩充扁平 3 列诊断网格（版本/OS/Arch/Debug-Release、主题与 `font_report` 字体摘要、目标/在线/开窗/会话/运行时长、目录与数据库路径）；底部仅放 1 枚克制 `ghost_button("查看快捷键 (?)")`（发 `OpenShortcutsModal`，**不堆 keycap 墙**）。

**Phase 2 独立验证门禁**：
`cargo fmt --check` → `cargo clippy --all-targets -- -D warnings` → `cargo test`（56 原有 + Phase 2 新增 Toast 去重/保 Error、`format_uptime`、窄屏 Settings/MCP、`confirm_dialog_window`+超长 `error_banner`、`ShellFormModal` 3-Tab/克隆/URL 推断、`unread_error_logs`、工具窗 `Esc/Ctrl+W` 全绿）→ `cargo build`。

---

### Phase 3：工作台壳与核心五模块（6 文件，严守 6 个高危红线测试）

> **目标**：根治工作台顶部双盒壁、终端 32px 裁切、多会话串台、ANSI 乱码、文件管理 16 键底栏与传输进度盲区，打通实战直达闭环。

#### 19. `apps/ws-desktop/src/ui/workbench/mod.rs`
- **保留**：9 个 `TopWorkbenchGroup` 精确文案与 20 路由映射、`WorkbenchNavMemory`、`render_target_header` 状态徽章精确文案（`"在线 {ms} ms"` / `"在线"` / `"离线"` / `"未检测"`）及右侧按钮精确文案（`"测试"` / `"刷新"` / `"编辑"` / `"断开"` / `"关闭"`）、`"后渗透模块"` 标题与 `"BOF 加载"` 精确文案。
- **删除**：脆弱的 `chars * 7.5` 宽估算与固定 `right_actions_w = 216.0`、过时注释。
- **新增 / 局部替换**：
  - **快捷键唯一真源**：补齐 `Ctrl+1..9`、`Ctrl+Tab`/`Ctrl+Shift+Tab`（9 组循环）、单点 `F5` 刷新（均用 `consume_key`）。
  - **Header 实测宽度 & 信息升级**：用 `layout_no_wrap` 实测 badge 与按钮宽度，`vline` 隔离 `"编辑"` 与 `"断开"/"关闭"`；非空 `user`/`hostname` 安全外显（双非空拼 `user@host`，单非空仅显该项，绝无 `"| @"`，且保证 `920px` 不碰 `"测试"`）；左上角目标切换下拉前置状态圆点，**顶部常驻置顶「返回主窗口 (`Alt+0`)」项**（在 `FileManager` 下永不丢失回主窗入口！）。
  - **壳层压薄**：一级 Tab `TAB_H_PRIMARY(30)`、二级子栏 `TAB_H_SUB(26)` 改为无左右盒壁下划线风格，总顶壳由 `96px` 压至 `86px`。
  - **后渗透侧栏（采纳模块⑤极简版）**：`SIDEBAR_NAV_W(164)`（可调 `136..=220`，带 `max_w.max(min_w)` 防护），行高 `26px`，当前运行时专属项与其余项间用 `1px divider` 分隔（**0 搜索框、0 过滤条、0 分组标题**）。

#### 20. `apps/ws-desktop/src/ui/workbench/base_info.rs`
- **保留**：未知目标不自动自旋、工具栏 `"待探测"` 徽章与 `"接口地址"` 通道行、3 列 `TableBuilder`、右键与双击复制。
- **删除**：`!has_info` 时工具栏下方冗余横幅与重复 `"拉取主机信息"` 按钮。
- **新增 / 局部替换**：
  - **实战微加法**：已获取主机信息时，在表格正上方呈现 `SUB_BAR_H(26)` 单行静音上下文条（`OS · Arch · User@Host · WebRoot`），**点击 `WebRoot` / `currentDir` 直接写入文件管理初始路径并切换至 `FileManager`**。
  - 工具栏 `TOOLBAR_H(30)` 增平铺分类筛选（`全部|通道|主机|属性|环境`）+ `Ctrl+F` 聚焦过滤 + `复制 JSON`。
  - 表格 `TABLE_HEADER_H(28) / TABLE_ROW_H(26)`；修复第 3 列 `"复制"` 悬停闪烁（改用 `cell_rect.contains(pointer_hover_pos)`）；支持 `Ctrl+C` 复制选中值。
  - 仅选中行时在底部按需展开 `68px` 扁平长值检视条（可划选复制 `PATH`/`java.class.path`，未选中占 `0px`）。

#### 21. `apps/ws-desktop/src/ui/workbench/cmd_exec.rs`
- **保留**：`cmd_exec_input` ID、`auto_focus`、`Enter` 提交（含 `lost_focus` 兼容）、`↑/↓` 历史、`QUICK_COMMANDS`、`seed_output_for_test`、工具栏右侧 `"exit {c}"`/`"{ms} ms"`/`"复制输出"`/`"清屏"` 精确文案与左→右相对顺序、全屏画布（高 >400px）。
- **删除**：顶部 3 行 `currentUser:/osInfo:/hostName:` 调试头、控制台重复 `"取消等待"` 按钮、硬编码提示符绿 `0x4e,0xc9,0x6a`、空操作 `"保存配置"`。
- **新增 / 局部替换**：
  - 顶部改单行低饱和会话头（`# root@host · Linux x86_64 · cwd`），保留编码快切/展示（改静音等宽文本降噪）。
  - 自定义 `layouter` 为 `> cmd [exit N · X ms]` 行与 `Ctrl+F` 折叠检索词分色着色（>64KB 降级纯等宽，**不增删原字符串字节**，保证划选安全）。
  - 仅点击**输出框下方空白区**或无选区单击时聚焦 `cmd_exec_input`（评审 #3 防劫持文本划选）；补 `Ctrl+L` 清屏、`Ctrl+U` 清行、`Ctrl+F` 折叠搜索条（默认折叠保 `y < 300` 测试）；模板菜单补 5 项常用 Shell 预设。

#### 22. `apps/ws-desktop/src/ui/workbench/interactive_shell.rs`
- **保留**：`term_cmd_input` ID、`auto_focus_cmd`、无会话回车入队建连、`Ctrl+C` 选区智能保护、`TerminalPrefs`、`pending_state_for_test`。
- **删除**：黑框终端画布内顶部 `工作目录/提示符/拉取` 横条与 `hline`（**根治 32px 底行裁切 Bug**）；`show_settings` 12 控件杂乱折行区；硬编码绿 `0x4e,0xc9,0x6a`。
- **新增 / 局部替换**：
  - **`session_buffers: HashMap<String, TerminalSessionBuffer>`**（彻底修多会话输出串台并消除每帧 `join("\n")`）。
  - **写入态 ANSI 解析（评审 #3 防越界 Panic）**：在 `append_output` 时剥离 CSI/OSC 控制码，解析 SGR 色彩为 `(clean_text: String, spans: Vec<(usize, usize, Option<Color32>)>)`，喂给 `TextEdit` 的字符串与 `LayoutJob.text` 逐字节等长，>64KB 自动降级无着色纯文本。
  - 会话标签改自绘扁平标签（高 `24px` + 顶部 `2px accent` + 内联 `×`）；设置改 `menu_button` 对齐双栏 Grid；`cwd · cols×rows · encoding` + 手动拉取收入 `22px` 终端极细信息条；`ScrollArea` 前重算 `body_h`；空白区点击聚焦 + `Ctrl+L`/`Ctrl+U`。

#### 23. `apps/ws-desktop/src/ui/workbench/file_manager.rs`
- **保留**：`build_disk_tree`、`parent_remote_path`、`breadcrumb_segments` 公开签名；未知/离线目标不自动自旋，保留 `"目录尚未加载"` 精确文案与加载/测试按钮；文件属性/新建/重命名/删除弹窗。
- **删除**：**彻底删除底部 16 键 Swing 遗留栏 `fm_bottom_tools`**（移除完全重复的“大文件上传/下载”与第 3 处“刷新”，净释 34–64px 高度）。
- **新增 / 局部替换**：
  - 左目录树 `200px`（`150..=320`，带安全 clamp）+ 树顶刷新/全部折叠微图标 + 全行宽 `24px` 选中高亮 + 暖赭色文件夹图标（`palette.folder_accent`）。
  - 右侧第 1 条 `TOOLBAR_H(30)` 导航+面包屑栏：`[树切换][←][↑][↻] | [基于 breadcrumb_segments 的可点击面包屑，Ctrl+L/点空白切文本输入] | [过滤文件名 Ctrl+F]`。
  - 右侧第 2 条 `SUB_BAR_H(26)` 上下文动作条（评审 #4 精准直出 7 项最高频）：`上传 | 下载 | 新建▾(文件/目录) | 编辑 | 删除 | 属性 | 更多▾(重命名/复制路径/压缩/查看压缩包/传输队列)`，**同时右键菜单 100% 同步平铺全部 10 项，并补空白处右键（上传/新建文件/新建目录/刷新）**。
  - **底部 `24px` 状态条**：左侧 `N 文件 · M 目录 · 总大小`；**右侧当本目标有活跃传输时就地渲染微型进度条 + 百分比 + `×` 取消按钮**（无活跃传输时显示已选路径或 `支持拖拽本地文件上传`）。
  - 高密度表（`TABLE_HEADER_H=28 / TABLE_ROW_H=26`）：补 `Modified` 修改时间列排序与 `148px` 列宽；补键盘 `↑/↓/Enter/Backspace/F2/Delete`；接入 `hovered_files / dropped_files` 原生拖拽上传（悬停 `2px accent` 内描边）。
  - **精修单文件行内编辑器（砍 6 标签防膨胀）**：保留单文件视图，新增 `raw_bytes: Vec<u8>`（来自 `FileReadResult.data`）支持顶栏下拉**本地零延迟切换 `UTF-8 / GBK / GB2312 / Auto`**（调用已有 `ws_core::encoding::decode_text`）；补脏态切目录/关闭内联确认防丢；补 `Ctrl+F` 查字；复用 `numbered_workbench_code_area_with_lang`（按后缀高亮，>64KB 降级）。

#### 24. `apps/ws-desktop/src/ui/workbench/note.rs`
- **保留**：异步读写、`Ctrl+S` 保存、无框多行编辑与 `error_banner`。
- **删除**：与子栏重复的 `"目标笔记"` 粗体标题；`do_load` 发起前无条件 `dirty = false`（改成功回写后清零）。
- **新增 / 局部替换**：超薄 `SUB_BAR_H(26)` 状态条（未保存显 `● 未保存`，已保存显 `已保存 HH:MM:SS · N行 M字` + `+ 时间戳` + 复制/重载/保存）；**仅 `dirty=true` 时保存键用 `primary_button`，干净态降为禁用 `secondary_button`**；画布改 `bg_surface` + `(16, 12)` 内边距安静阅读感，保存键兼容 `command || ctrl`。

**Phase 3 独立验证门禁**：
`cargo fmt --check` → `cargo clippy --all-targets -- -D warnings` → `cargo test`（重点确认 6 个工作台红线测试 + 新增 `Ctrl+7..9`、`base_info` 分类筛选与跳转、ANSI 剥离无越界、多会话缓冲隔离、终端底行不裁切、面包屑跳转与编码重解码测试全绿）→ `cargo build`。

---

### Phase 4：工作台扩展十模块 + 废弃原语清扫（11 文件 + `tests.rs` 增补）

> **目标**：全员接入 Phase 1 统一比例分屏、排序表头、日志抽屉与代码区，彻底消除 50/50 死分栏、COFF/PE 校验全绿 Bug、进程/内存马无确认误操作及死代码。

#### 25. `apps/ws-desktop/src/ui/workbench/database.rs`
- **保留**：`extract_table` 签名与契约、配置持久化键、3 级树加载、SQL 高亮、CSV 导出与单元格/TSV 复制。
- **删除**：锁死底部的 `TopBottomPanel::bottom(...).exact_height`、挤在 SQL 栏的 3 个连接维护键、`L966` 4px 缝隙、`原始 JSON` Checkbox、空态伪造 2 列表头。
- **新增 / 局部替换**：
  - 左树（保留既有 `SidePanel::left` 并加窄窗保护）加 `26px` 过滤框、loading spinner、表右键 `统计行数 (COUNT)` / `查看建表语句`。
  - 右侧顶部单行 `TOOLBAR_H(30)` 连接栏（配置切换 + 摘要 + 库名 + `编辑/测试/驱动`）；下方用 **`split_vertical_panes_resizable`** 实现**上 SQL（默认 `148px`，`96..=320px`）+ 下全高结果表**（零 `TopBottomPanel` 嵌套 panic）。
  - SQL 顶栏保留 `执行 (Ctrl+Enter)`、`select/execute`、**`常用 SQL` 下拉**、新增 `历史 (20)`、清空；结果表统一 `TABLE_HEADER_H=28 / TABLE_ROW_H=26`、增 `38px` 静音行号列、自适应列宽、接入 `wb_sortable_header_cell`、`NULL` 斜体弱显、`Ctrl+F` 过滤、`表格|JSON` 切换、**`导出 CSV`** 与右键 **`复制单元格 / 复制整行 (TSV)`**。
  - 连接配置弹窗增密码显隐与内联 `测试连接`（弹窗保持 `Order::Middle + move_to_top` 保驱动下拉可用）。

#### 26. `apps/ws-desktop/src/ui/workbench/network.rs`
- **保留**：`parse_netstat_rows` 签名与解析、3 子模式与后端调用。
- **删除**：独立顶层子模式 toolbar（合并单行）、`L627` 垃圾 `"tcp_proxy"` badge、共用 `plugin_output` 串味。
- **新增 / 局部替换**：
  - 单行复合工具栏 `TOOLBAR_H(30)`：3 子模式 `underline_tab` + `vline` + 动态参数（Netstat 增 `ALL/TCP/UDP` 与 `ALL/LISTEN/ESTAB` 快筛 + `Ctrl+F` + `复制 TSV`；PortScan 增常用端口预设 + `仅开放` + Enter 提交；TcpProbe 支持 Enter 提交）。
  - 拆分 `scan_output`/`probe_output`；Netstat 接入 `wb_sortable_header_cell`（本地/远端列按端口号数值排序）+ `22px` 极简统计细条 + 语义状态色；**右键新增「探测此端口」与「一键转发此端口」（预填 `port_forward` 目标 `host:port`）**。
  - 端口扫描新增 `parse_port_scan_rows` 渲染 4 列开放端口高密度表（支持右键一键探测/转发与回退原始 JSON）。

#### 27–28. `apps/ws-desktop/src/ui/workbench/port_forward.rs` & `tunnels.rs`
- **保留**：两独立模块入口（保 20 Tab 测试）、全部后端调用与 `parse_host_port`/`format_endpoint` 校验、5s 轮询。
- **删除**：双层状态条与冗余大药丸、两文件重复的 ~150 行日志面板代码、`port_forward` 42% 写死日志高度、每行实底红 `danger_button("删除")`；`tunnels.rs` 删冗余 `"forward"` 下拉项、`socks5` 无效目标框与高饱和类型蓝药丸。
- **新增 / 局部替换**：
  - 顶部压为 `SUB_BAR_H(26)` 状态/筛选栏（6px 绿点 + 活跃/连接数 + 过滤 + `仅运行中` + 轮询/刷新）+ `TOOLBAR_H(30)` 单行新建条（`socks5` 藏目标框改 `认证` 菜单，支持 Enter 提交）；明确文案分工（端口转发专注 TCP 正/反向映射，隧道专注 SOCKS5/动态代理）。
  - 统一 6 列高密度表（`28/26px`）：纯色短标（`L→R`/`R→L`/`SOCKS5`） | 单列拓扑 `监听 → 目标` | 圆点状态 | `流量/连接` | `备注/错误` | `停止/日志/×`（L1 轻量化 `×` ghost 按钮，运行态删前提醒）；右键补 `复制 curl -x socks5://...`。
  - 底部统一复用 `common::wb_tunnel_logs_panel`（默认折叠 `26px` 底条，展开可拖拽并支持按隧道 ID 过滤）。

#### 29. `apps/ws-desktop/src/ui/workbench/repeater.rs`
- **保留**：`parse_headers_lines`、`format_headers_lines`、`build_line_diff_summary` 签名与输出语义、后端发送/历史调用、JSON 高亮。
- **删除**：手算 50/50 不可调分栏、内嵌 `wb_bordered_panel_frame` 双边框套娃、第二层响应头与 4 药丸、硬减 `265px` 的 `url_w`、3 行 72px 历史大卡。
- **新增 / 局部替换**：
  - 顶栏 `TOOLBAR_H(30)` 改 `right_to_left` 自适应防 URL 挤压（支持 URL Enter / `Ctrl+Enter` 发送）。
  - 主区改 **`split_two_panes_resizable`** 可拖拽左右分屏（内部请求头/体用 `split_vertical_panes_resizable`，零嵌套 `SidePanel`、零双边框）。
  - 左请求区顶栏 `SUB_BAR_H(26)`：`JSON 格式化` + `快捷头` 下拉 + **`Raw 预览 / 复制 cURL`**（只读单向弹窗/切换预览，~30 行，**不写高危双向解析器**）。
  - 右响应区合并单行 `SUB_BAR_H(26)` 顶栏（`响应体 | 响应头 | Diff` + `200 OK` + 耗时/大小 + `换行/格式化/复制`）；Diff 视图保留 `build_line_diff_summary` 并逐行渲染 [1.1 节低饱和红绿行底色](#11-双主题精确色表theme_rs_palette已校验-wcag-aa-对比度与三阶亮度层次)。
  - 历史抽屉补 `24px` 过滤框，条目压为 2 行 `40px`（去药丸，双击回填、右键设基准 A/B）。

#### 30. `apps/ws-desktop/src/ui/workbench/task_manager.rs`
- **保留**：`ProcessRow` 既有公开字段与 `parse_processes` 签名、自动模块选择与 `list/kill` 协议。
- **删除**：`ProcessRow.detail` 的 `#[allow(dead_code)]`、无确认直接杀进程、`rows.is_empty()` 强制切走表头。
- **新增 / 局部替换**：补 `cpu`/`mem` 解析；8 列可排序高密度表（`28/26px`：`PID/PPID/进程名/用户/CPU/内存/命令行/操作`），过滤覆盖 `ppid/detail` + `Ctrl+F`；行内/右键/`Delete` 触发 **`TOOLBAR_H(30)` 内联 `danger_soft` 防误杀确认条**（L3 `danger_primary_button("确认结束")` + `Esc` 取消）；选中行底部按需展开 `84px` 进程详情条（完整命令行 + `筛选子进程` + `复制 PID/命令行`）。

#### 31. `apps/ws-desktop/src/ui/workbench/code_runner.rs`
- **保留**：`RunnerMode`, `KNOWN_MODULES`, `build_module_params`, `parse_json_object`, `render_result_area`。
- **删除**：独立模式切换第二层 toolbar、两处重复固定 50/50 布局、左栏静态 `"代码 / 载荷"` 头、`ModuleInvoke` 重复的 `ComboBox+TextEdit`、加载二进制覆写 `snippet`。
- **新增 / 局部替换**：合并单一 `TOOLBAR_H(30)` 工具栏（`underline_tab` + 模块输入紧跟 `▾` 菜单 + 耗时/取消 + `Ctrl+Enter` 执行）；改用 **`split_two_panes_resizable`** + `numbered_workbench_code_area_with_lang`；加载二进制改顶部 `SUB_BAR_H(26)` 载荷提示条（带 `清除`）。

#### 32. `apps/ws-desktop/src/ui/workbench/runtime_tools.rs`
- **保留**：`JAVA_MODULES` 与 3 个渲染入口及后端调用协议。
- **删除**：`render_jvm_process` 顶栏内 4 行 JSON 框、`render_csharp` 重复标题与长路径 `status_badge`、`render_java` 静态标题。
- **新增 / 局部替换**：全员统一 `TOOLBAR_H(30)` 单行顶栏（补 `取消`）+ **`split_two_panes_resizable`**（左默认 `34%` 宽配置带内部滚动，右 `66%` 宽输出区）；`render_java` 补方法快捷按钮与 JSON 格式化；`render_csharp` 用 `underline_tab` 拆「程序集执行 | 模块调用」，文件改单行截断芯片（hover 全路径 + 大小 + `×` 清除）。

#### 33. `apps/ws-desktop/src/ui/workbench/post_ex.rs`
- **保留**：`inspect_coff_header` / `inspect_pe_header` 精确返回串（测试硬断言）、4 个公开入口与后端字段映射。
- **删除**：与左树重复的模块标题、`render_memory_spider` 顶栏内 JSON 框、长路径 `status_badge`、`render_memshell_injector` 长说明段落与悬空无效的 `auto_probe` 复选框。
- **新增 / 局部替换**：
  - 新增 `coff_inspect_tone` / `pe_inspect_tone` 彻底修复**魔数校验全绿 Bug**（非法 `Danger`、架构冲突 `Warning` + 一键 `切换为 x86/x64`、匹配 `Success`）。
  - 共用紧凑文件行（截断文件名 + hover 全路径 + `×` 清除 + 语义魔数结果）；4 模块全部接入 **`split_two_panes_resizable`**；`memshell` 卸载加 `TOOLBAR_H(30)` 内联 `danger_soft` 防误删确认条，参数参考收进默认折叠 `CollapsingHeader`。

#### 34. `apps/ws-desktop/src/ui/workbench/audit.rs`
- **保留**：`filter_audit_entries` 精确签名与语义（测试硬断言）、`LIMIT_OPTIONS`、`is_audit_ok`、7 列模型。
- **删除**：底部详情将元数据与正文拼成单一平铺纯文本的写法。
- **新增 / 局部替换**：新增 `filter_audit_multi`（复用 `filter_audit_entries` + `actor` + `action` 前缀 + `status`）；工具栏 `TOOLBAR_H(30)` 补 `操作人`/`动作` 动态下拉 + `重置` + `Ctrl+F`；表格 `28/26px` 支持 `ID`/`时间` 排序、右键反选、`↑/↓/Esc`；底部可拖拽详情区（用 `split_vertical_panes_resizable`，**不加右侧停靠切换**）升级为结构化顶条 + `params_digest` 单行复制 + JSON 自动格式化高亮。

#### 35. `apps/ws-desktop/src/ui/workbench/tests.rs` & 废弃清理
- 保持原有 19 个测试 100% 原样绿灯，增量补入下文 5.2 节的工作台回归测试；全仓检查 Phase 1 标记 `#[deprecated]` 的无调用旧原语（如 `card_frame`/`toolbar_frame`/`elevated_frame`），确认无残留引用后清理，保障 `cargo clippy --all-targets -- -D warnings` 0 警告。

**Phase 4 独立验证门禁**：
`cargo fmt --check` → `cargo clippy --all-targets -- -D warnings` → `cargo test`（56 原有 + 全量新增单测全绿）→ `cargo build`。

---

## 五、现有 56 个测试红线守卫与新增 UI 回归测试清单

### 5.1 12 个高危现有测试红线守卫表（实施阶段一票否决）

| # | 测试名称与文件位置 | 必须死守的精确断言 | 规避措施 |
|---:|---|---|---|
| 1 | `cmd_exec_with_output_retains_visible_code_block` (`workbench/tests.rs:333`) | 输出含 `"TOMCAT_CMD_OUTPUT_VISIBLE"` 且 `top<300 && bottom<=860`；画布 `height>400` 填 `terminal_bg/code_bg`；精确文案 `"67 ms"` 位于 `"复制输出"` 左侧 | 禁改 `"复制输出"` 为纯图标；`Ctrl+F` 条默认折叠 |
| 2 | `singleline_enter_submits_cmd_exec_despite_surrender_focus` (`workbench/tests.rs:254`) | `egui::Id::new(("cmd_exec_input", ...))` 与 `Enter` 提交 | 保留 ID 与 `(lost_focus \|\| has_focus) && Enter` |
| 3 | `interactive_shell_queues_initial_command_without_active_session` (`workbench/tests.rs:418`) | 无会话自动聚焦 `term_cmd_input` 并入队首命令 | 保留无会话输入框与 `auto_focus_cmd` |
| 4 | `workbench_online_sync_renders_without_empty_at_sign` (`workbench/tests.rs:484`) | 含 `"在线 55 ms"`、无 `"0 ms"`、无 `"\| @"`；920px 下 `"在线"` 严格在 `"测试"` 左；含全部 9 顶栏精确文案 | Header 实测宽度计入 `user@host`；禁改 `"测试"` 为图标 |
| 5 | `workbench_header_disconnect_only_when_online_and_shows_opened_tabs` (`workbench/tests.rs:658`) | 离线 `"关闭"` 无 `"断开"`、在线 `"断开"`；含 `"网络相关"/"HTTP 重放"/"端口转发"/"后渗透模块"/"BOF 加载"` | 严格保留全部精确中文标签与按钮文案 |
| 6 | `base_info_and_file_manager_do_not_spin_on_unknown_target` (`workbench/tests.rs:607`) | BaseInfo 含 `"待探测"`/`"接口地址"` 无 `"探测中..."`；FM 含 `"目录尚未加载"` 无 `"正在读取远程目录..."` | 保留工具栏 `"待探测"` 徽章与 FM 精确空态串 |
| 7 | `headless_desktop_app_starts_directly_in_workspace_without_login_gate` (`app.rs:3041`) | `OpenTasksDrawer` 必须打开 `ToolWindowKind::Tasks` 使 `open_tool_windows.len() == ALL.len()` | 已砍底部 3-Tab Dock，原语义 100% 保留 |
| 8 | `online_unknown_latency_never_displays_zero_ms_in_home` (`pages/mod.rs:1185`) | `1280×800` 无 `"0 ms"`、有 `"42 ms"`、无 `"- / - / - / -"`、无 `"进入工作台"`、精确等于 `"local tomcat"` | 侧栏默认折叠保 `42 ms` 可见；微标绝不拼入 `remark` |
| 9 | `headless_narrow_home_and_non_wrapping_code_area_align` (`pages/mod.rs:1141`) | `640×720` Home 无 panic；`wrap: false` 不软折行 | `<980px` 短路不渲染侧栏；保留 `f32::INFINITY` |
| 10 | `all_20_workbench_tabs_render_headless_without_panic` & `..._in_light_theme_...` (`workbench/tests.rs:218,724`) | 默认/1280×800 暗亮双主题 20 Tab 无 panic | 禁用三层 `SidePanel`，统一比例分栏 |
| 11 | `path_truncation_and_syntax_highlight_work_in_dark_and_light` (`pages/mod.rs:1330`) & `loads_cjk_and_renders_chinese_glyphs_without_tofu` (`fonts.rs:175`) | `pages/mod` 可访 `detect_code_lang/build_syntax_layout_job` 且分段数达标；`report.cjk_loaded` 非空、中英 0 tofu | `pub(super) use` 重导出；`Proportional` 与 `semibold` 均含 CJK 回退 |
| 12 | 逻辑签名锁：`shell_form_modal_*` / `theme_roundtrip_*` / `repeater_headers_and_diff_*` / `coff_pe_header_*` / `audit_filter_*` / `database_table_and_process_*` / `generator_*` / `profiles_*` / `mcp_*` | 全部公开字段、签名与返回串锁定 | 零破坏性签名变更，仅在新增辅助函数上扩展 |

### 5.2 建议分阶段新增的 16 项高价值 UI 回归测试

- **Phase 1（4 项）**：
  1. `theme::tests::palette_wcag_contrast_and_surface_hierarchy_invariants`（数学断言 Dark/Light 对比度与四阶亮度单调性）
  2. `fonts::tests::semibold_family_renders_cjk_without_tofu_and_no_msyhl`
  3. `components::tests::confirm_dialog_and_long_error_banner_render_dark_and_light`
  4. `workbench::tests::numbered_code_area_counts_trailing_newline_and_resizable_splits_survive_small_viewport`
- **Phase 2（6 项）**：
  5. `state::tests::toast_deduplicates_and_preserves_errors_over_info`
  6. `state::tests::unread_error_log_counter_and_ordered_open_targets`
  7. `app::tests::tool_window_esc_preserves_editor_tools_while_ctrl_w_closes`
  8. `app::tests::shell_form_modal_clone_and_url_runtime_inference_and_3_tabs_headless`
  9. `pages::profiles::tests::required_static_keys_and_no_id_salt_leak_and_dirty_switch_guard`
  10. `pages::generator::tests::truncated_preview_copies_full_payload_and_params_dirty_lifecycle` + `pages::about::tests::formats_uptime_human_readable`
- **Phase 3（3 项）**：
  11. `workbench::tests::workbench_ctrl_7_to_9_and_narrow_800px_show_all_9_tabs`
  12. `workbench::tests::interactive_shell_ansi_strip_equal_len_and_isolated_session_buffers_and_prompt_visible`
  13. `workbench::tests::file_manager_breadcrumb_encoding_redecode_and_dirty_guard`
- **Phase 4（3 项）**：
  14. `workbench::tests::post_ex_coff_and_pe_arch_tone_validation_and_process_cpu_mem_parsing`
  15. `workbench::tests::network_port_scan_parser_port_sort_and_tunnel_endpoint_summary`
  16. `workbench::tests::audit_multi_dim_filter_and_populated_data_renders_dark_light_narrow`

---

## 六、总验收标准（DoD）与延后项 Backlog

### 6.1 强制验收门禁（全部必须绿灯）
1. **构建与测试全绿**（在 `D:\tool\ws-next\apps\ws-desktop` 执行）：
   - `cargo fmt --check` — 0 diff
   - `cargo clippy --all-targets -- -D warnings` — 0 warning
   - `cargo test` — 原有 56 个测试 **0 修改断言全过** + 新增 16 项回归测试全过
   - `cargo build` — 正常编译出 `ws-next-desktop.exe`
2. **源码静态去 AI 味与度量红线检查**（实施完毕后脚本核验）：
   - `apps/ws-desktop/src/ui` 内 0 处 `.size(11.5)` / `.size(12.5)` / `.size(13.5)` 半像素字号；
   - 0 处 `.strong().color(` 无效伪加粗调用；
   - `statusbar.rs` / `app.rs` / `cmd_exec.rs` / `interactive_shell.rs` 内 0 处绕过 `Palette` 的硬编码业务色值；
   - 除 `confirm_dialog_window` 与内联防误杀/卸载确认条外，0 处 `danger_primary_button` 调用；
   - `git diff --stat` 确认 **0 修改 `crates/` 与 `apps/ws-desktop/src/backend/`，0 修改 `Cargo.toml` 外部依赖**。
3. **人工实机走查清单（Dark & Light × Windows 100%/125%/150% DPI × 960px 半屏 / 1280px 全屏）**：
   - `Segoe UI + YaHei` 中英混排基线平稳、Semibold 标题/表头清晰锐利、Light 状态栏 (`#DFE4EC`) 层次通透无黑带；
   - `ShellFormModal` 与 `db_cfg_modal` 弹窗中点击背景遮罩不会盖住弹窗，且弹窗内所有 `ComboBox` 正常弹出点选；
   - 静置桌面时 Toast 自动消失、鼠标悬停暂停倒计时、复制错误不触发二次 Toast；
   - `interactive_shell` 底部输入行完整可见、双会话输出不串台、ANSI 输出无乱码且可划选复制不崩溃；
   - `file_manager` 拖拽上传、面包屑跳目录、编辑中文 GBK 瞬切、底部就地传输进度+取消全部闭环；
   - `generator` 截断大载荷复制完整代码并一键预填新建目标；`profiles` 表单一屏概览无调试字样泄露；
   - 全站关键快捷键（`Alt+0`、`Ctrl+1..9`、`Ctrl+Tab`、`Ctrl+W`、`Ctrl+F`、`Ctrl+Enter`、`Esc`）单次生效无打架、编辑类工具窗误按 `Esc` 不丢状态。

### 6.2 Post-v1 可选延后 Backlog（明确不纳入本轮实施，避免范围蔓延）
- 轻量 `Ctrl+K` 跨窗口/目标跳转器（约 70 行，待多 OS 窗口焦点模型稳定后再按需引入）。
- 目标持久化分组管理（需先评估是否升级 `ws-storage` Schema，绝不在 UI 层暗埋隐式 `extras["group"]` 协议）。
- 桌面端内置 MCP 服务启停控制（需后端新增 daemon 生命周期接口，超出本轮纯 UI 边界）。
