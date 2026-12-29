# Genshin Impact

纯 Rust 实现的 WebShell 管理与后渗透工作台，提供多语言载荷与运行时、C2Profile 流量加密链、载荷生成器、Java/C# 代码混淆、插件体系、后渗透模块，以及基于 `eframe` / `egui 0.31` 的原生桌面客户端。

> 本项目仅用于获得明确授权的安全测试、教学靶场与自有资产运维场景。

## 功能特性

- **原生桌面客户端（`apps/ws-desktop`）**
  - `eframe` + `egui` 纯 Rust 界面，支持暗色 / 亮色主题、多目标独立窗口、工作台标签页、日志抽屉、任务与审计面板。
  - 无需 WebView、浏览器或额外运行时。
- **多运行时支持**
  - Java / JSP / JSPX：自研 `zq7kx` 运行时与模块，WSNP v1 协议；支持 Java 内存马注入（`filter` / `servlet` / `listener` / `valve` 等组件，含流量模板内存马）。
  - .NET Framework：`ASPX / ASHX / ASMX / SOAP` 动态加载器，`Kx7Qm` 核心与按需模块（`relay_core.dll` + `relay_m_*.dll`）。
  - .NET Core：`cshtml`（ASP.NET Core Razor）载荷与 `relay_core.dll` + 23 个按需 `relay_m_*.dll` 模块。
  - 统一的操作模型：基础信息、命令执行、交互终端、文件管理、数据库、网络与隧道、代码执行、内存马、后渗透等。
- **流量加密与 C2Profile**
  - 请求 / 响应可组合链：`xor`、`rc4`、`aes128`、`aes256`、`base64`、`hex`、`url`、`gzip`、`json`、`xml`、`form`、`datauri`、`pngidat`、`gifdata`、`pdfstream` 等。
  - 支持 Query、Header、Cookie、Form、原始 Body 等信道载体，以及业务化流量样例与实际 Content-Type。
- **载荷生成器**
  - 模板按语言分类：Java（`jsp / jspx`）与 C#（`aspx / ashx / asmx / soap`）。
  - 支持 C2Profile 驱动的请求 / 响应信道生成。
  - JSP 混淆处理器链；C# 代码混淆（默认开启）：字符串 Base64 解码、标识符 `\uXXXX` Unicode 转义、Unicode 空白插入、大小写混用与随机注释。
- **后渗透与工作台模块**
  - C# / .NET Core 运行时：屏幕截图、杀软识别、内存凭据扫描、SharpWeb 浏览器凭据、Mimikatz 封装（Java / .NET 通用 Shellcode 注入）、Potato 提权、Token 管理、进程注入（Ghosting / Herpaderping / Hollowing / Scrunner / Inline）、LSASS 转储、RDP 配置、数据库提供程序加载、BOF / 反射 DLL / Shellcode / Mimikatz / SharpWeb / PolicyProbe / Presets 等。
  - Java 运行时：BOF / 反射 DLL / Shellcode 加载、内存马注入、ClassLoader、Token 管理、目标 JVM 进程管理等。
  - 插件预设与通用后渗透编排；新增 OA 配置读取与 AES 解密插件 `oa.config.decrypt`（通过目标 shell 扫描配置、自动发现 AES key/iv 并解密字段或整份加密配置）。
- **插件体系（运行时族 + 外部热加载）**
  - `ws-family` 运行时族注册表：每个族（`java` / `csharp` / `net_core`）自带容器、加密链、运行时模块与工具清单；桌面侧栏/页签、生成器与运行时能力均按族自动过滤，不支持的模块不会出现。
  - 外部插件热加载：插件目录 `%APPDATA%\ws-next\plugins\<id>\` 放入 `plugin.toml` 即可，支持 **sidecar**（任意语言，按行 JSON-RPC）与 **native cdylib**（`ws_plugin_call_v2` C ABI）两种入口；后台轮询目录变化并原子替换快照，支持启用/禁用、重载与插件管理页。
  - 外部插件可通过宿主回调 `host.shell`（sidecar）或 `WsHostApi::shell_exec`（native）在目标 Shell 会话上执行 `file_list` / `file_read` / `cmd` 等操作；示例见 `examples/plugins/oa-config-decrypt/`（热加载 native 插件，扫描并解密目标上的 OA 配置文件）。
- **自动化接口与桌面增强**
  - 内置插件注册表与任务管理。
  - CLI（`ws-cli`）、REST + WebSocket 服务（`ws-server`）、MCP Streamable HTTP 服务（`ws-mcp`）。
  - 桌面端内嵌 MCP 服务（Streamable HTTP / SSE），支持工具开关、Token 管理，并可一键生成 Claude Code / Codex 配置。
  - Shell 分享链接：主窗口选中目标 `Ctrl+C` 复制 `wsnext://shell/...` 链接，另一台客户端主窗口 `Ctrl+V` 直接导入预填新建目标；弹窗/目标窗口默认居中于主窗口。
- **本地存储**
  - SQLite 仓储（默认 `%APPDATA%\ws-next\data.db`）、敏感字段加密、审计日志与旧库迁移。

## 仓库结构

```text
Genshin Impact/
├── .github/workflows/       # GitHub Actions 持续集成
├── apps/
│   └── ws-desktop/          # 原生桌面客户端（独立 Cargo workspace）
├── crates/
│   ├── ws-core/             # 核心模型、加密、编码、PE→Shellcode
│   ├── ws-protocol/         # 线协议编解码
│   ├── ws-traffic/          # C2Profile 与流量编解码链
│   ├── ws-transport/        # HTTP 传输、Cookie、重试与 SOAP
│   ├── ws-runtime/          # Java / .NET 等运行时驱动（WSNP / Dotnet）
│   ├── ws-shell/            # Shell 会话与统一操作集
│   ├── ws-generator/        # Java / C# / .NET Core 载荷生成、混淆与模板处理
│   ├── ws-family/           # 运行时族插件注册表（容器 / 加密 / 模块 / 工具）
│   ├── ws-plugin/           # 内置插件、外部插件宿主（热加载）与任务管理
│   ├── ws-storage/          # SQLite 仓储与审计
│   ├── ws-server/           # REST + WebSocket 服务
│   ├── ws-mcp/              # MCP 服务
│   └── ws-cli/              # 命令行入口
├── assets/                  # 模板、运行时模块与源码、业务流量配置、后渗透资源
├── examples/plugins/        # 外部插件示例（sidecar echo、热加载 native OA 配置解密）
├── Cargo.toml               # 工作区配置
├── Cargo.lock
└── README.md
```

说明：`scripts/`、`docs/`、`tests/` 属于本地开发辅助目录，不包含在发布仓库中。

## 环境要求

- 支持 Windows、macOS、Linux 构建和运行客户端 / CLI（核心驱动的目标端运行时另行生成对应平台载荷）。
- Rust stable 工具链（edition 2021）；桌面端依赖 `eframe` / `egui 0.31`。
- 发布矩阵覆盖：
  - Windows：`x86_64`（64 位）
  - Linux：`x86_64`（64 位）、`i686`（32 位）
  - macOS：`x86_64`（Intel）、`aarch64`（Apple Silicon）
  - 说明：macOS 自 10.15 起已不支持 32 位应用，Rust 现代工具链也不再提供可用的 32 位 macOS 目标，因此 macOS 只发布 64 位（Intel / Apple Silicon）版本。
- Linux 构建桌面端需要常见 X11/Wayland/OpenGL 开发库：

```bash
sudo apt-get install -y libxkbcommon-dev libx11-dev libxi-dev libxcursor-dev   libxrandr-dev libgl1-mesa-dev libegl1-mesa-dev libwayland-dev   libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcb1-dev pkg-config
```

- 运行已生成的载荷 / 驱动无需额外 JDK 或 .NET SDK；如需重新编译 Java / C# 运行时，请使用对应语言的传统工具链（JDK、.NET Framework `csc`、MinGW-w64 gcc）。

## 构建

仓库中已包含构建所需的运行时资源，可直接编译：

```bash
# 工作区（CLI、服务端、MCP、核心库）
cargo build --release --workspace

# 桌面客户端
cargo build --release --manifest-path apps/ws-desktop/Cargo.toml
```

产物位置：

- Windows：`target/release/ws.exe`、`apps/ws-desktop/target/release/ws-next-desktop.exe`
- Linux / macOS：`target/release/ws`、`apps/ws-desktop/target/release/ws-next-desktop`

## 测试与检查

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cargo fmt --manifest-path apps/ws-desktop/Cargo.toml -- --check
cargo clippy --manifest-path apps/ws-desktop/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path apps/ws-desktop/Cargo.toml
```

## 界面截图

| 首页（暗色） | 首页（亮色） |
| --- | --- |
| ![Home Dark](assets/screenshots/home_dark.png) | ![Home Light](assets/screenshots/home_light.png) |

| 流量配置（暗色） | 载荷生成器（暗色） |
| --- | --- |
| ![Profiles Dark](assets/screenshots/profiles_dark.png) | ![Generator Dark](assets/screenshots/generator_dark.png) |

| 文件管理（暗色） | 数据库（暗色） |
| --- | --- |
| ![File Manager](assets/screenshots/file_manager_dark.png) | ![Database](assets/screenshots/database_dark.png) |

## 快速使用

### 桌面端

```bash
cargo run --manifest-path apps/ws-desktop/Cargo.toml
```

首次启动默认账号：

- 用户名：`admin`
- 密码：`admin123`

启动后可在「载荷生成」页面选择 Java / C# / .NET Core 模板、配置流量模板与凭据、生成并保存载荷，再在「目标」中新建 Shell 连接；顶栏「插件管理」可管理运行时族与热加载外部插件。

### CLI 生成载荷

```bash
# Java JSP（默认启用 JSP 混淆）
ws.exe gen wsnext --container jsp --profile assets/profiles/business/biz_json_log_report.yaml \
  --key 0123456789abcdef --pass your-bind-password --filename shell.jsp -o shell.jsp

# C# ASPX（默认启用 C# 混淆）
ws.exe gen wsnext --container aspx --profile assets/profiles/business/biz_json_log_report.yaml \
  --key 0123456789abcdef --pass your-bind-password --filename shell.aspx -o shell.aspx

# .NET Core (.cshtml)
ws.exe gen wsnext --container cshtml --profile assets/profiles/business/biz_json_log_report.yaml \
  --key 0123456789abcdef --pass your-bind-password --filename shell.cshtml -o shell.cshtml

# 查看全部 C#/Java 模板
ws.exe gen list-templates
```

C# 混淆开关：

```text
--no-obfuscate               关闭全部混淆
--no-csharp-strings          关闭字符串 Base64 解码混淆
--no-csharp-identifiers      关闭标识符 Unicode 转义
--csharp-invisible           插入 Unicode 空白字符
--csharp-comments            插入随机注释
--csharp-unicode-case mixed|upper|lower
```

### MCP / Server

```bash
# MCP Streamable HTTP
ws.exe mcp --db "%APPDATA%\ws-next\data.db" --bind 127.0.0.1 --port 9123

# REST + WebSocket 服务
ws.exe serve --db "%APPDATA%\ws-next\data.db"
```

## GitHub Actions

`.github/workflows/ci.yml` 会在 `push`、`pull_request` 和手动触发时，在 `windows-latest`、`ubuntu-latest`、`macos-latest` 三平台矩阵执行：

1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace`
4. 桌面客户端的 `fmt` / `clippy` / `test`
5. `main` 分支推送或手动触发且全部检查通过后：按目标矩阵编译 release 版本（CLI 与桌面端），打包并统一发布到 tag / Release `1.5`：
   - `Genshin-Impact-1.5-windows-x64.zip`
   - `Genshin-Impact-1.5-linux-x64.tar.gz`
   - `Genshin-Impact-1.5-linux-x86.tar.gz`（i686 32 位）
   - `Genshin-Impact-1.5-macos-x64.tar.gz`（Intel）
   - `Genshin-Impact-1.5-macos-arm64.tar.gz`（Apple Silicon）

## 更新日志

### 1.5 (2026-12-28)

#### 运行时与载荷

- 新增 **.NET Core** 运行时支持：`cshtml`（ASP.NET Core Razor）载荷生成与 `relay_core.dll` + 23 个按需 `relay_m_*.dll` 模块（`info / cmdexec / fileman / taskmanager / interactive_shell / tcp_proxy / socks5 / http_proxy / zip / database / portscan / avscan / peexec / memoryspider / bof / reflective_dll / shellcode / tokenmanager / process_inject / sharpweb / mimikatz / policyprobe / presets`）。
- 新增 **Java 内存马**：自研 `WsMemshellHandler` / `ProfileMemshellFilter`，支持 Tomcat `filter / servlet / listener / valve` 等组件与多容器集成模板；支持按 C2 流量模板注入的“流量模板内存马”，认证密钥自动沿用当前目标。
- 修复 `ProfileMemshellFilter` 帧魔数判断：改用与客户端一致的 bind-key FNV 派生魔数，修复首次请求 `BAD_REQUEST: NumberFormatException: For input string: ""`。

#### 插件体系（运行时族 + 外部热加载）

- 新增 `ws-family` 运行时族注册表：`java / csharp / net_core` 各自声明容器、加密链、运行时模块与工具清单；生成器、运行时能力、桌面后渗透侧栏与页签分发均由注册表驱动，不支持的模块在 UI 中不会出现。
- 新增外部插件宿主（`ws-plugin::external`）：
  - 插件目录 `%APPDATA%\ws-next\plugins\<id>\plugin.toml`，支持 **sidecar**（任意语言，按行 JSON-RPC）与 **native cdylib**（`ws_plugin_call_v2` C ABI）；
  - 后台轮询目录变化热加载、原子替换快照、旧代安全退役、启用/禁用持久化与错误隔离；
  - 宿主回调 `host.shell`（sidecar）/ `WsHostApi::shell_exec`（native）允许插件在目标 Shell 会话上执行 `file_list` / `file_read` / `cmd` 等操作；
  - 新增“插件管理”页面、工作台“外部插件”页签，外部工具以 `ext.<tool-id>` 暴露到 MCP。
- 新增内置插件 `oa.config.decrypt`（通过目标 shell 扫描配置、发现 AES key/iv 并解密字段或整份加密配置）与热加载 native 示例 `examples/plugins/oa-config-decrypt/`；内置插件总数 33 → 34（含 `netcore.info` / `netcore.module`）。

#### 桌面客户端

- 增加多窗口 Alt+Tab/任务栏合并：二级窗口标记为 ToolWindow 并以主窗口为 Owner，切回主窗口时自动恢复并浮于主窗口上方。
- 所有新建/编辑目标窗口、目标工作台窗口、工具窗口默认**居中于主窗口**并限制在当前显示器内。
- 新增 **Shell 分享链接**：`wsnext://shell/<base64url>`，首页右键“复制分享链接”或主窗口 `Ctrl+C` 复制，另一客户端主窗口 `Ctrl+V` 自动解析并预填新建目标（含密码/密钥/流量配置）。
- 目标“编辑/复制”改为加载完整明文配置：密码、通信密钥、代理密码直接显示并可修改，移除“留空保持”和眼睛隐藏机制；清空字段保存即真正清空。
- 内存马注入页新增“一键创建内存马连接目标”：自动沿用源目标密码/密钥与注入模板创建连接目标。
- Mimikatz 页面按运行时能力适配：Java 目标隐藏仅 .NET 支持的进程内反射模式，自动使用 Shellcode 注入方式。
- 内嵌 MCP 服务新增工具开关、Token 管理，并支持一键生成 Claude Code（`~/.claude.json`）与 Codex（`~/.codex/config.toml`）配置。
- 生成结果增加“生成信息”面板；流量配置编辑器与后渗透 UI 改版；`post_ex` / `runtime_tools` 拆分为按工具/运行时页的独立模块。

#### 修复

- 修复 C# 混淆开启注释混淆时，短源码可能因概率性插入而没有任何注释的问题（现保证至少插入一条注释）。
- 修复文件管理器把 UTF-16 BOM 文本误判为二进制的问题；二进制预览由固定前 256 字节改为 4 KB hexdump，并支持「显示全部十六进制」切换（显示上限 256 KB，读取上限 5 MiB）。
- 修复 `.net_core` / Java 等目标工具列表与运行时实际支持模块不一致的问题。
- 修复 Java 目标 Mimikatz 调用不存在的 `mimikatz` 模块报错。
- 修复分享链接过长问题（仅保留连接必要字段，约 200 字符）。
- 修复跨平台编译：`window_chrome` 仅 Windows 使用的常量加上 `cfg`，避免 Linux/macOS dead_code 告警。

#### 兼容性 / 其他

- 新增 `AES-192` 支持（`ws-core::blockcipher`）。
- 新增 `ws-sidecar-echo` 参考 sidecar 二进制。
- 新增 `examples/plugins/echo-plugin/`、`examples/plugins/oa-config-decrypt/` 插件示例。
- 修复 C# 混淆注释概率测试偶发失败；更新 GitHub Actions 发布版本与产物命名为 1.5。

## 安全与合规

本项目面向授权的安全测试、教学靶场与自有系统运维。使用者应自行确保对目标系统拥有明确授权，并遵守当地法律法规；作者不对任何未授权或非法用途负责。
