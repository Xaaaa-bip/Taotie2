# 更新日志

## 1.5 (2026-12-28)

### 运行时与载荷

- 新增 **.NET Core** 运行时支持：`cshtml`（ASP.NET Core Razor）载荷生成与 `relay_core.dll` + 23 个按需 `relay_m_*.dll` 模块（`info / cmdexec / fileman / taskmanager / interactive_shell / tcp_proxy / socks5 / http_proxy / zip / database / portscan / avscan / peexec / memoryspider / bof / reflective_dll / shellcode / tokenmanager / process_inject / sharpweb / mimikatz / policyprobe / presets`）。
- 新增 **Java 内存马**：自研 `WsMemshellHandler` / `ProfileMemshellFilter`，支持 Tomcat `filter / servlet / listener / valve` 等组件与多容器集成模板；支持按 C2 流量模板注入的“流量模板内存马”，认证密钥自动沿用当前目标。
- 修复 `ProfileMemshellFilter` 帧魔数判断：改用与客户端一致的 bind-key FNV 派生魔数，修复首次请求 `BAD_REQUEST: NumberFormatException: For input string: ""`。

### 插件体系（运行时族 + 外部热加载）

- 新增 `ws-family` 运行时族注册表：`java / csharp / net_core` 各自声明容器、加密链、运行时模块与工具清单；生成器、运行时能力、桌面后渗透侧栏与页签分发均由注册表驱动，不支持的模块在 UI 中不会出现。
- 新增外部插件宿主（`ws-plugin::external`）：
  - 插件目录 `%APPDATA%\ws-next\plugins\<id>\plugin.toml`，支持 **sidecar**（任意语言，按行 JSON-RPC）与 **native cdylib**（`ws_plugin_call_v2` C ABI）；
  - 后台轮询目录变化热加载、原子替换快照、旧代安全退役、启用/禁用持久化与错误隔离；
  - 宿主回调 `host.shell`（sidecar）/ `WsHostApi::shell_exec`（native）允许插件在目标 Shell 会话上执行 `file_list` / `file_read` / `cmd` 等操作；
  - 新增“插件管理”页面、工作台“外部插件”页签，外部工具以 `ext.<tool-id>` 暴露到 MCP。
- 新增内置插件 `oa.config.decrypt`（通过目标 shell 扫描配置、发现 AES key/iv 并解密字段或整份加密配置）与热加载 native 示例 `examples/plugins/oa-config-decrypt/`；内置插件总数 33 → 34（含 `netcore.info` / `netcore.module`）。

### 桌面客户端

- 增加多窗口 Alt+Tab/任务栏合并：二级窗口标记为 ToolWindow 并以主窗口为 Owner，切回主窗口时自动恢复并浮于主窗口上方。
- 所有新建/编辑目标窗口、目标工作台窗口、工具窗口默认**居中于主窗口**并限制在当前显示器内。
- 新增 **Shell 分享链接**：`wsnext://shell/<base64url>`，首页右键“复制分享链接”或主窗口 `Ctrl+C` 复制，另一客户端主窗口 `Ctrl+V` 自动解析并预填新建目标（含密码/密钥/流量配置）。
- 目标“编辑/复制”改为加载完整明文配置：密码、通信密钥、代理密码直接显示并可修改，移除“留空保持”和眼睛隐藏机制；清空字段保存即真正清空。
- 内存马注入页新增“一键创建内存马连接目标”：自动沿用源目标密码/密钥与注入模板创建连接目标。
- Mimikatz 页面按运行时能力适配：Java 目标隐藏仅 .NET 支持的进程内反射模式，自动使用 Shellcode 注入方式。
- 内嵌 MCP 服务新增工具开关、Token 管理，并支持一键生成 Claude Code（`~/.claude.json`）与 Codex（`~/.codex/config.toml`）配置。
- 生成结果增加“生成信息”面板；流量配置编辑器与后渗透 UI 改版；`post_ex` / `runtime_tools` 拆分为按工具/运行时页的独立模块。

### 修复

- 修复 C# 混淆开启注释混淆时，短源码可能因概率性插入而没有任何注释的问题（现保证至少插入一条注释）。
- 修复 `.net_core` / Java 等目标工具列表与运行时实际支持模块不一致的问题。
- 修复 Java 目标 Mimikatz 调用不存在的 `mimikatz` 模块报错。
- 修复分享链接过长问题（仅保留连接必要字段，约 200 字符）。
- 修复跨平台编译：`window_chrome` 仅 Windows 使用的常量加上 `cfg`，避免 Linux/macOS dead_code 告警。

### 兼容性 / 其他

- 新增 `AES-192` 支持（`ws-core::blockcipher`）。
- 新增 `ws-sidecar-echo` 参考 sidecar 二进制。
- 新增 `examples/plugins/echo-plugin/`、`examples/plugins/oa-config-decrypt/` 插件示例。
- 修复 C# 混淆注释概率测试偶发失败；更新 GitHub Actions 发布版本与产物命名为 1.5。
