# Genshin Impact

纯 Rust 实现的 WebShell 管理与后渗透工作台，提供多语言（Java / C# / .NET Core / Node.js）载荷与运行时、C2Profile 流量加密链、载荷生成器、Java/C# 代码混淆、插件体系、后渗透模块，以及基于 `eframe` / `egui 0.31` 的原生桌面客户端。

> 本项目仅用于获得明确授权的安全测试、教学靶场与自有资产运维场景。

## 功能特性

- **原生桌面客户端（`apps/ws-desktop`）**
  - `eframe` + `egui` 纯 Rust 界面，支持暗色 / 亮色主题、多目标独立窗口、工作台标签页、日志抽屉、任务与审计面板。
  - 无需 WebView、浏览器或额外运行时。
- **多运行时支持**
  - Java / JSP / JSPX：自研 `zq7kx` 运行时与模块，WSNP v1 协议；支持 Java 内存马注入（`filter` / `servlet` / `listener` / `valve` 等组件，含流量模板内存马）。
  - .NET Framework：`ASPX / ASHX / ASMX / SOAP` 动态加载器，`Kx7Qm` 核心与按需模块（`relay_core.dll` + `relay_m_*.dll`）。
  - .NET Core：`cshtml`（ASP.NET Core Razor）载荷与 `relay_core.dll` + 23 个按需 `relay_m_*.dll` 模块。
  - SQL Server 数据库 Shell：通过 SQL Server CLR 将 .NET 运行时承载在数据库进程内，直接以数据库连接作为载荷通道（`jdbc:sqlserver://host:port;databaseName=库名`，数据库用户名填入连接密码、数据库密码填入通信密钥）；自动注册 CLR 加载器/运行时/按需模块程序集并调用 `WSN_DB_CALL` 分发 WSNP 请求，命令/文件/进程等操作以 SQL Server 服务账号权限运行；需要 `sa`/sysadmin 以启用 CLR 与数据库 `TRUSTWORTHY`。目标菜单「新建数据库 Shell...」可直接创建。
  - Oracle 数据库 Shell：通过 Oracle JVM（OJVM）Java 存储过程将 Java 运行时承载在数据库进程内，直接以数据库连接作为载荷通道（`jdbc:oracle:thin:@host:port:SID` 或 `jdbc:oracle:thin:@//host:port/service`）；客户端优先使用官方纯 Rust Thin 驱动（`oracledb` crate，Oracle 12c+ 免 Oracle Client/免 Java），旧版本（10g/11g）自动回退到内嵌 Java JDBC 桥接（`ojdbc5.jar`，仅需本机 `java`，同样免 Oracle Client）；首次连接自动授予 `JAVASYSPRIV`/Java 权限、安装 `WsOracleDbShell` Java Source 与 `WSN_DB_CALL(BLOB)` 函数，并复用现有 Java 运行时与按需模块分发 WSNP 请求；命令/文件/进程/终端等操作以 Oracle 服务账号权限运行。数据库内核加载器与 Java 运行时按 Java 5 字节码/API 编译（`java.sql.Blob` 原地读写、无 MethodHandle/反射分发），兼容 OJVM Java 5+（Oracle 10g R2 / 11g / 12c / 19c / 21c）。
  - Node.js：单文件 CommonJS `.js` 载荷（独立 `node payload.js` 启动 HTTP 服务，或 `require` 挂载到 Express / 原生 `http` 路由），核心载荷仅包含协议分发与信道解析，加密链实现按所选流量模板实际使用的步骤生成（不使用的链步骤不会写入，简单 xor 载荷约 14KB）；8 个基础模块（`info / cmdexec / filemanager / taskmanager / interactive_shell / portscan / database / zip`）由驱动按需下发并动态加载（首次调用或目标 Node 进程重启后自动重发）；支持常见加密链组合（`xor / rc4 / base64 / hex / url / gzip / json / form / aes128 / aes256`）；SQLite 使用 Node 内置 `node:sqlite` 或 `sqlite3` CLI，MySQL / PostgreSQL / MSSQL / Oracle 使用目标端可选的 `mysql2` / `pg` / `mssql` / `oracledb` 驱动；不含后渗透模块。
  - 统一的操作模型：基础信息、命令执行、交互终端、文件管理、数据库、网络与隧道、代码执行、内存马、后渗透等。
- **流量加密与 C2Profile**
  - 请求 / 响应可组合链：`xor`、`rc4`、`aes128`、`aes256`、`base64`、`hex`、`url`、`gzip`、`json`、`xml`、`form`、`datauri`、`pngidat`、`gifdata`、`pdfstream` 等。
  - 支持 Query、Header、Cookie、Form、原始 Body 等信道载体，以及业务化流量样例与实际 Content-Type。
- **载荷生成器**
  - 模板按语言分类：Java（`jsp / jspx`）、C#（`aspx / ashx / asmx / soap`）、.NET Core（`cshtml`）与 Node.js（`js`）。
  - 支持 C2Profile 驱动的请求 / 响应信道生成。
  - JSP 混淆处理器链；C# 代码混淆（默认开启）：字符串 Base64 解码、标识符 `\uXXXX` Unicode 转义、Unicode 空白插入、大小写混用与随机注释。
- **后渗透与工作台模块**
  - C# / .NET Core 运行时：屏幕截图、杀软识别、内存凭据扫描、SharpWeb 浏览器凭据、Mimikatz 封装（Java / .NET 通用 Shellcode 注入）、Potato 提权、Token 管理、进程注入（Ghosting / Herpaderping / Hollowing / Scrunner / Inline）、LSASS 转储、RDP 配置、数据库提供程序加载、BOF / 反射 DLL / Shellcode / Mimikatz / SharpWeb / PolicyProbe / Presets 等。
  - Java 运行时：BOF / 反射 DLL / Shellcode 加载、内存马注入、ClassLoader、Token 管理、目标 JVM 进程管理等。
  - Node.js 运行时：仅提供基础管理模块（命令执行、文件管理、进程管理、交互终端、端口扫描、数据库、压缩包），不显示后渗透工具。
  - 插件预设与通用后渗透编排；新增 OA 配置读取与 AES 解密插件 `oa.config.decrypt`（通过目标 shell 扫描配置、自动发现 AES key/iv 并解密字段或整份加密配置）。
- **插件体系（运行时族 + 外部热加载）**
  - `ws-family` 运行时族注册表：每个族（`java` / `csharp` / `net_core` / `nodejs`）自带容器、加密链、运行时模块与工具清单；桌面侧栏/页签、生成器与运行时能力均按族自动过滤，不支持的模块不会出现。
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
│   ├── ws-runtime/          # Java / .NET / Node.js 等运行时驱动（WSNP / Dotnet / Node）
│   ├── ws-shell/            # Shell 会话与统一操作集
│   ├── ws-generator/        # Java / C# / .NET Core / Node.js 载荷生成、混淆与模板处理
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
- Rust 工具链 **1.89 及以上**（Oracle 驱动 `oracledb 26.0.0-beta.7` 使用 edition 2024，要求 rustc ≥ 1.89；建议使用当前 stable，实测 1.100.1）。桌面端依赖 `eframe` / `egui 0.31`。
- C 编译器与 CMake：`oracledb` 依赖 `rustls 0.23` → `aws-lc-rs` → `aws-lc-sys`，首次编译会编译原生 C/汇编代码，需要提前准备：
  - **Windows（MSVC）**：Visual Studio Build Tools（勾选“使用 C++ 的桌面开发”）、CMake、NASM；在 “x64 Native Tools Command Prompt for VS” 中执行，或使用 `windows-latest` CI runner。
  - **Windows（GNU）**：w64devkit（自带 gcc/g++/cmake/make）。把 `w64devkit\bin` 加入 `PATH`，设置 `CC`/`CXX`，并配置 GNU linker（见下方「Windows GNU 工具链配置」）。
  - **Linux**：`build-essential cmake nasm perl pkg-config`（桌面端另需 X11/Wayland/OpenGL 开发库，见下）。
  - **macOS**：`xcode-select --install`，并 `brew install cmake nasm`。
- 国内网络访问 crates.io 较慢时，可在 `%USERPROFILE%\.cargo\config.toml`（Linux/macOS 为 `~/.cargo/config.toml`）配置镜像（如 `replace-with = "rsproxy-sparse"`）。
- 发布矩阵覆盖：
  - Windows：`x86_64`（64 位）
  - Linux：`x86_64`（64 位）、`i686`（32 位）
  - macOS：`x86_64`（Intel）、`aarch64`（Apple Silicon）
  - 说明：macOS 自 10.15 起已不支持 32 位应用，Rust 现代工具链也不再提供可用的 32 位 macOS 目标，因此 macOS 只发布 64 位（Intel / Apple Silicon）版本。
  - 说明：Linux 32 位（i686）版本不包含 Oracle 数据库 Shell（官方 `oracledb` 驱动仅支持 64 位架构）；需要使用 Oracle 数据库 Shell 时请使用 64 位版本。
- Linux 构建桌面端需要常见 X11/Wayland/OpenGL 开发库：

```bash
sudo apt-get install -y \
  build-essential cmake nasm perl pkg-config \
  libxkbcommon-dev libx11-dev libxi-dev libxcursor-dev \
  libxrandr-dev libgl1-mesa-dev libegl1-mesa-dev libwayland-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcb1-dev
```

- 运行已生成的载荷 / 驱动无需额外 JDK、.NET SDK 或 npm 依赖；如需重新编译 Java / C# 运行时，请使用对应语言的传统工具链（JDK、.NET Framework `csc`、MinGW-w64 gcc）。
- Oracle 数据库 Shell 不再需要 Oracle Client / Instant Client：Oracle 12c+ 使用纯 Rust `oracledb` Thin 驱动，无需任何外部依赖；Oracle 10g/11g 自动回退 Java JDBC 桥接（内嵌 `ojdbc5.jar` + 本机 `PATH` 或 `JAVA_HOME` 中的 `java` 5+）。数据库内 Java 加载器兼容 OJVM Java 5+；Windows OJVM 的命令执行使用随仓库内置的 `assets/runtime/java/modassets/wsnext_wcmd_x64.exe`（通过 `wcmd.dat` 资产按需下发，以 `CREATE_NO_WINDOW` 启动 `cmd.exe`），目标机无需额外安装组件。

## 构建

仓库中已包含构建所需的运行时资源（Java/C# 运行时、数据库 Shell 加载器、Windows 命令 helper 等），可直接编译，不需要安装 JDK、.NET SDK 或 Oracle Client。

### 编译命令

```bash
# 工作区（CLI、服务端、MCP、核心库）
cargo build --release --workspace
# 或仅编译 CLI（生成 ws.exe / ws）
cargo build --release -p ws-cli

# 桌面客户端（独立 workspace，必须显式指定 manifest）
cargo build --release --manifest-path apps/ws-desktop/Cargo.toml
```

产物位置：

- Windows：`target/release/ws.exe`、`apps/ws-desktop/target/release/ws-next-desktop.exe`
- Linux / macOS：`target/release/ws`、`apps/ws-desktop/target/release/ws-next-desktop`

说明：

- 根目录 `cargo build --release --workspace` **不会**编译桌面端，桌面端必须带 `--manifest-path apps/ws-desktop/Cargo.toml`。
- Windows 上重新编译桌面端前请**先关闭正在运行的 `ws-next-desktop.exe`**，否则会报 `failed to remove file ... 拒绝访问`。不方便关闭时可加 `--target-dir target\desktop-release` 输出到其他目录（会重新编译依赖，耗时更长）。
- 根目录存在多个二进制目标（`ws`、`ws-sidecar-echo`），直接 `cargo run` 会报 `could not determine which binary to run`。请使用：
  ```bash
  cargo run --release -p ws-cli --bin ws -- serve --db demo.db --bind 127.0.0.1 --port 8088
  ```
  或直接运行编译好的 `target\release\ws.exe`。
- 首次编译 `aws-lc-sys` 耗时较长属正常现象；后续增量编译会使用缓存。

### Windows GNU 工具链配置

使用 `x86_64-pc-windows-gnu` 工具链（本机实测环境）时，需要 w64devkit 并把 gcc 配为 C 编译器和 linker：

```powershell
$env:PATH = "D:\work\tools\w64devkit\w64devkit\bin;$env:PATH"
$env:CC   = "D:\work\tools\w64devkit\w64devkit\bin\gcc.exe"
$env:CXX  = "D:\work\tools\w64devkit\w64devkit\bin\g++.exe"
```

在 `%USERPROFILE%\.cargo\config.toml` 中配置 linker（路径按实际安装位置修改）：

```toml
[target.x86_64-pc-windows-gnu]
linker = "D:/work/tools/w64devkit/w64devkit/bin/gcc.exe"
```

从 Git Bash 编译时可将 `CC` 直接写在命令前：

```bash
CC="D:/work/tools/w64devkit/w64devkit/bin/gcc.exe" cargo build --release -p ws-cli
```

使用 MSVC 工具链时不需要 `CC`，但必须安装 Visual Studio C++ Build Tools、CMake 和 NASM，并从 VS 原生工具命令行运行。

### 常见编译错误

| 报错 | 原因与处理 |
| --- | --- |
| `oracledb v26.0.0-beta.7 ... requires rustc 1.89 or newer` | Rust 版本太低，执行 `rustup update stable` |
| `failed to find tool "gcc"` / `failed to run custom build command for aws-lc-sys` / `cmake not found` | 缺少 C 编译器 / CMake / NASM，按上方环境要求安装并设置 `CC`、`CXX`、`linker` |
| `couldn't read ...assets/runtime/java/modassets/wsnext_wcmd_x64.exe` | 资源文件不完整（未同步新增二进制），拉取完整仓库或重新编译 helper（见下文） |
| `failed to remove file ...ws-next-desktop.exe: 拒绝访问` | 桌面端正在运行，关闭后重编 |
| `could not determine which binary to run` | 指定 `-p ws-cli --bin ws` 或直接运行 `ws.exe` |
| 下载依赖超时 | 配置 crates.io 镜像（如 rsproxy）或代理，并使用 `--locked` 固定依赖版本 |

### 重新编译运行时资源（可选）

仅在修改目标端运行时源码时需要；仓库已内置编译好的资源。

```bash
# Java 运行时：必须使用 JDK 8（新版本 JDK 已移除 -source 1.5 支持）
# 源码按 Java 5 / classfile 49 编译，以兼容旧 OJVM / 老 JVM
find assets/runtime/java/src -name '*.java' > /tmp/java_sources.txt
javac -encoding UTF-8 -source 1.5 -target 1.5 -g:none \
  -d assets/runtime/java/classes @/tmp/java_sources.txt

# Windows 命令 helper（MinGW-w64 gcc，x64）
gcc -Os -s -municode \
  -o assets/runtime/java/modassets/wsnext_wcmd_x64.exe \
  assets/runtime/java/modassets/wsnext_wcmd.c
```

- SQL Server CLR 加载器：`assets/runtime/dbshell/mssql_clr.cs` 用 .NET Framework `csc` 编译为 `mssql_clr.dll`。
- Oracle Java 加载器：`assets/runtime/dbshell/oracle_dbshell.java` 作为 Java Source 源码内嵌，由客户端首次连接时自动安装。
- Oracle JDBC 回退桥：`assets/runtime/dbshell/WsOracleJdbcBridge.java` 用 `javac -source 1.5 -target 1.5` 编译为同名 `.class`。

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

| 文件管理（暗色） | 数据库（暗色） | 新建目标（暗色） |
| --- | --- | --- |
| ![File Manager](assets/screenshots/file_manager_dark.png) | ![Database](assets/screenshots/database_dark.png) | ![New Target](assets/screenshots/shell_form_dark.png) |

## 快速使用

### 桌面端

```bash
cargo run --manifest-path apps/ws-desktop/Cargo.toml
```

首次启动默认账号：

- 用户名：`admin`
- 密码：`admin123`

启动后可在「载荷生成」页面选择 Java / C# / .NET Core / Node.js 模板、配置流量模板与凭据、生成并保存载荷，再在「目标」中新建 Shell 连接；顶栏「插件管理」可管理运行时族与热加载外部插件。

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
5. `main` 分支推送或手动触发且全部检查通过后：按目标矩阵编译 release 版本（CLI 与桌面端），打包并统一发布到 tag / Release `1.7`：
   - `Genshin-Impact-1.7-windows-x64.zip`
   - `Genshin-Impact-1.7-linux-x64.tar.gz`
   - `Genshin-Impact-1.7-linux-x86.tar.gz`（i686 32 位）
   - `Genshin-Impact-1.7-macos-x64.tar.gz`（Intel）
   - `Genshin-Impact-1.7-macos-arm64.tar.gz`（Apple Silicon）

## 更新日志

### 1.7 (2026-12-30)

#### 运行时与数据库 Shell

- 新增 **Oracle 数据库 Shell**：支持 `jdbc:oracle:thin:@host:port:SID`、`jdbc:oracle:thin:@//host:port/service`、`host:port/service` 以及完整 TNS 描述符 URL；桌面端「新建数据库 Shell...」支持选择 Oracle 并填写主机/端口/服务名（SID / Service Name）/用户名/密码，编辑已有 Oracle 数据库 Shell 可正确回填。
- 客户端采用双后端：Oracle 12c+ 默认使用官方纯 Rust Thin 驱动 `oracledb`（免 Oracle Client、免 Java；超过 RAW 32KB 的请求通过 `WSN_DB_CHUNK_PKG` 分块拼接 BLOB）；连接失败（如旧版 Oracle）时自动回退内嵌 Java JDBC 桥接 `WsOracleJdbcBridge` + `ojdbc5.jar`（仅需本机 `java`，免 Oracle Client）。
- 首次连接自动：授予当前用户 `JAVASYSPRIV` 并在权限允许时刷新 `DBMS_JAVA` AllPermission、安装 Java Source `WsOracleDbShell`（重载式 WSN1 引导帧解析 + 动态类加载）与 PL/SQL 函数 `WSN_DB_CALL(BLOB) RETURN BLOB`；每次新会话 Bootstrap 时重新加载运行时的 Java 类，升级客户端后立即生效。
- 复用现有 Java WSNP 运行时与模块（info / cmdexec / fileman / taskmanager / interactive_shell / portscan / zip / database 等），已在本机 Oracle 21c XE（SYSTEM 与仅 `JAVASYSPRIV` 的普通用户）实测连接、命令执行、文件读写、进程列表、端口扫描与交互终端。
- Java 运行时适配 OJVM 与低版本：对照 Godzilla/GSL 的 `OracleChannel` + `oracleShell.javax` 实现改为 `java.sql.Blob` 输入/原地写回（不依赖 `oracle.sql.BLOB`/服务端 JDBC/temp LOB）、通过 `WsDispatchBridge` 虚方法 `equals()` 完成请求/响应分发（不使用反射 `Method.invoke` 或 Java 7 `MethodHandle`）、Java Source 经 PL/SQL `EXECUTE IMMEDIATE` 安装；全部 Java 运行时类按 Java 5（classfile 49）编译，`FileMan` 的 `canExecute/setReadable/setWritable/setExecutable` 改为反射兼容 Java 5，`Info` 在无 `getenv.*` 权限时安全降级为空环境变量，`TaskManagerModule` 通过反射读取共享原生资源避免 OJVM 动态类加载器 `LinkageError: loader constraints violated`。
- 修复 Oracle OJVM（JServer VM）Windows 命令执行无回显：新增内置 Windows 命令 helper `wsnext_wcmd_x64.exe`（`assets/runtime/java/modassets/wsnext_wcmd.c`，通过 `wcmd.dat` 资产按需下发），以 `CREATE_NO_WINDOW` 启动 `cmd.exe` 并合并 stdout/stderr；`CmdExec` 与 `InteractiveShell` 在 OJVM 下自动使用该 helper，`whoami`、`hostname`、`ipconfig | findstr`、批处理与管道等命令均可正常回显。
- 修复 Oracle 数据库 Shell 第 15 次左右调用出现 `LinkageError: loader constraints violated`：`WsOracleDbShell` 缓存 `WsDispatchBridge` 实例、`WsRuntime` 缓存模块单例，OJVM 下保持 native Method accessor 并关闭反射 accessor 膨胀，避免动态 ClassLoader 触发 accessor 生成失败。
- 桌面端新建/目标菜单中的「数据库 Shell (SQL Server)...」统一更名为「数据库 Shell...」。
- 构建文档补充：Rust ≥ 1.89 要求、`aws-lc-sys` 需要的 C 编译器/CMake/NASM、Windows GNU/MSVC 工具链配置、桌面端独立 workspace 编译方式、`cargo run` 指定 `-p ws-cli --bin ws` 以及运行时资源重编命令。

### 1.6 (2026-12-29)

#### 运行时与载荷

- 新增 **SQL Server 数据库 Shell**：目标菜单新增「新建数据库 Shell...」，支持 `jdbc:sqlserver://host:port;databaseName=db`（也支持 `host\SQLEXPRESS` 命名实例）；连接密码字段填数据库用户名、通信密钥填数据库密码。客户端通过 Rust TDS（`tiberius`）连接 SQL Server，自动在目标库启用 CLR/部署 CLR 加载器与 .NET 运行时/按需模块程序集（`WSN_DB_*` 命名，`CREATE FUNCTION dbo.WSN_DB_CALL`），CLR 内复用现有 `Kx7Qm.Runtime` 与 C# 模块分发 WSNP v1 请求；已在本机 SQL Server 2022 Express 实测连接、命令执行、文件读写、进程列表等。

- 修复 SQL Server 数据库 Shell 交互终端提示符重复：Windows 路径提示符比较改为忽略大小写（cmd 输出 `C:\Windows\System32>` 与运行时 `C:\Windows\system32> ` 大小写不一致）；C# 交互终端默认 cmd 改用 `/D /Q /K` 并通过 `PROMPT=$h` 隐藏远端提示符、避免启动横幅混入输出；终端解析支持退格擦除；数据库 Shell 连接时自动检测并 `ALTER ASSEMBLY` 更新本地已部署的旧运行时模块程序集。

- 修复 Java 目标数据库面板连接 SQL Server 等外部数据库失败：Java `DatabaseModule` 现在会按 JDBC URL 主动通过 payload ClassLoader `Class.forName` 加载目标类路径（如 `WEB-INF/lib`）中已有但未注册的驱动类（覆盖 MySQL/MariaDB/PostgreSQL/SQL Server/Oracle/H2/SQLite/达梦/人大金仓等），「驱动」检测也会列出目标已有驱动；桌面端驱动选择支持 Java JAR 并同时下发 `driverJarBase64/driverJarName`；随载荷内置 `mssql-jdbc-12.8.1.jre8.jar`，SQL Server JDBC URL 默认补全 `encrypt=false;trustServerCertificate=true` 兼容自签证书。

- 兼容低版本 SQL Server / 老 JVM：Java 数据库模块在 `mssql` 场景同时下发微软 JDBC 驱动与 `jtds-1.2.8.jar`；当 `jdbc:sqlserver://` 连接失败时自动转换为 jTDS URL 重试，覆盖 SQL Server 2000/2005/2008 等旧版本以及无法加载高版本驱动的旧 JVM；用户手动指定驱动 JAR 时优先使用用户驱动不再覆盖。

- Java 数据库内置驱动对齐哥斯拉：新增内置 `sqljdbc41.jar`（Microsoft JDBC 4.1 / Java 7，适配旧版 SQL Server）与 `ojdbc5.jar`（Oracle 11.2 / Java 5）；SQL Server 依次尝试 `mssql-jdbc-12.8.1.jre8` → `sqljdbc41` → `jtds-1.2.8`，Oracle 自动下发 `ojdbc5`；支持三驱动槽位（`driverJar*` / `fallbackJar*` / `fallbackJar2*`），修复「驱动」检测对嵌套 `connection` 中已上传 JAR 未加载的问题，Oracle 测试连接默认改用 `SELECT 1 FROM dual`。

- 增强 C# / .NET Core 数据库模块主动加载：按数据库类型主动从目标 `AppDomain.BaseDirectory`、`bin`、当前目录及入口程序集目录 `Assembly.Load`/`LoadFrom` 目标已有但未加载的 provider DLL（如 `System.Data.SqlClient.dll`、`Microsoft.Data.SqlClient.dll`、`Npgsql.dll`、`MySql.Data.dll`、`MySqlConnector.dll`、`System.Data.SQLite.dll`、`Oracle.ManagedDataAccess.dll`、`DmProvider.dll`、`Kdbndp.dll`、`System.Data.Odbc/OleDb`），AssemblyResolve 依赖解析同步覆盖这些目录；「驱动」检测会主动探测并列出可用的 `DbProviderFactory`；Oracle 测试连接默认改用 `SELECT 1 FROM dual`。

- 首页左侧筛选栏调整：「运行时」更名为「载荷」，载荷分组仅保留 Java / .NET Framework / .NET Core / Node.js（移除 PHP / ASP / ASPX 项）；下方新增「数据库」分组，支持按全部数据库 Shell 或具体类型（SQL Server / Oracle / MySQL / PostgreSQL）筛选；数据库 Shell 不再计入载荷分类，列表中「载荷」列显示数据库类型。

- 新建/编辑 WebShell 目标窗口的「运行时」字段更名为「载荷」，下拉选项移除 PHP / ASP / ASPX，仅保留 Java / .NET Framework / .NET Core / Node.js，并显示友好名称。

- 新增 **Node.js** 运行时支持：生成单文件 CommonJS `server.js` 载荷，支持 `xor / rc4 / base64 / hex / url / gzip / json / form / aes128 / aes256` 流量链组合与 C2Profile 请求/响应载体（raw / form / url / query / header / cookie 及响应 body / header / cookie）。
- Node.js 运行时模块：`info`、`cmdexec`、`filemanager`、`taskmanager`、`interactive_shell`、`portscan`、`database`、`zip`；不提供任何后渗透模块。
- Node.js 基础模块按需动态加载：生成的 `server.js` 仅保留核心协议/信道，并只生成流量模板实际用到的加密链步骤实现（不内嵌模块实现，简单 xor 载荷约 14KB）；`NodeJsDriver` 在首次调用某模块时以 gzip+hex 形式随请求下发 `assets/runtime/nodejs/modules/<module>.js` 源码，载荷动态注册到内存模块表；若目标 Node 进程重启导致模块缓存丢失，载荷返回 `MODULE_NOT_FOUND`，驱动会自动重发模块源码并重试。
- 修复 Node.js 实测发现的问题：`zip_list/zip_compress/zip_extract` 模块别名方法丢失；form/url 载体按原始百分号字节解析避免 UTF-8 破坏二进制密文；`url` 链步骤对齐 Java `URLEncoder/URLDecoder` 字节语义；桌面端口扫描/单端口探测对 Node 目标适配原生 `portscan` 模块并统一输出结构；文件管理支持 `setattr` 与分块上传追加写入。
- 修复 Windows 命令执行：Node.js `cmdexec` 使用 `windowsVerbatimArguments` 调用 `cmd.exe`，兼容桌面命令模板 `cmd /c "{command}"` 等嵌套引号写法；命令输出按配置编码解码并在 UTF-8 非法时自动回退 GBK。
- 修复进程结束：`normalize_module_call` 不再把 `taskmanager.kill` 强制改写成 `taskmanager.list`，桌面进程管理会检查 `success` 字段并在结束失败时提示错误。
- 修复 Node.js 文件上传：写入前自动创建缺失的父目录；覆盖只读文件遇到 `EPERM` 时自动清除只读属性后重试；目标目录无写权限（如非管理员写 `C:\` 根目录）时返回明确的 `permission denied` 提示。
- Node.js 数据库模块支持 SQLite（Node 内置 `node:sqlite`，回退 `sqlite3` CLI）以及可选 npm 驱动 `mysql2` / `mysql` / `pg` / `mssql` / `oracledb`，缺少驱动时返回明确错误。
- Node.js 压缩包模块使用 Node 内置 `zlib` 纯 JS 实现 ZIP 列表 / 压缩 / 解压；交互终端模块基于 `child_process` 管道；端口扫描模块基于 `net` 并发探测。
- 桌面端生成器新增 Node.js（`.js`）模板分类；Node.js 语言下自动隐藏包含不支持链步骤的流量模板（如 `pdfstream_stego` / `pngidat_stego` / `gifdata_stego` / `biz_soap_order_xml` 等），后端生成时同样拒绝不兼容模板并给出具体步骤；Node.js 目标工作台隐藏“后渗透”页签，网络扫描自动走原生 `portscan` 模块，文件管理支持 ZIP 操作与分块上传追加写入。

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
