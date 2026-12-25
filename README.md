# Genshin Impact

Rust 实现的桌面端 WebShell 管理工具，整合 glutton 与 GSL5 的工程能力：多语言 Payload、C2Profile 流量加密链、载荷生成、插件体系、后渗透模块、以及纯 Rust（`eframe` / `egui 0.31`）原生桌面客户端。

> 仅用于获得明确授权的安全测试、靶场与自有资产运维场景。

## 功能概览

- **纯 Rust 桌面客户端**：`apps/ws-desktop` 使用 `eframe` + `egui 0.31`，暗/亮主题、多窗口工作区、底部日志抽屉、任务与传输管理；无 WebView / 浏览器依赖。
- **多运行时 Shell 支持**：Java/JSP、ASP/ASPX/ASHX/ASMX、PHP、.NET、.NET Core、Node.js 等运行时驱动与统一操作模型。
- **流量加密与 C2Profile**：
  - 请求/响应可组合加密链：`xor`、`base64`、`hex`、`url`、`gzip`、`aes128`、`aes256`、`rc4`、`json`、`pngidat`、`gifdata`、`pdfstream` 等。
  - 支持 URL 参数、Query、Header、Cookie、Form、原始 Body 等信道载体；密钥派生、header 顺序、cookie 合并、302/TLS/gzip 处理对齐主流实现。
  - 内置示例与业务流量模板：`assets/profiles/business/*.yaml`。
- **载荷生成器**：JSP 模板、引导代码随机化、混淆/修补/处理器链、静态内嵌运行时、WSNP 帧协议。
- **后渗透与工作台模块**：
  - 基础信息、命令执行、交互终端、文件管理、笔记
  - 数据库、网络扫描、端口转发、隧道、HTTP 重放
  - 任务管理、代码执行、Java 运行时工具
  - 后渗透：x64 COFF/BOF、反射 DLL、截屏、端口扫描、SOCKS5 代理
  - 全局审计
- **插件与自动化接口**：内置插件体系（27 个内置插件）、REST/WebSocket 服务（`ws-server`）、MCP 服务（`ws-mcp`）、CLI（`ws-cli`）。
- **本地存储**：SQLite 仓储、敏感字段加密、审计日志、旧库自动升级。

## 仓库结构

```text
ws-next/
├── apps/
│   └── ws-desktop/          # 纯 Rust egui 桌面客户端（独立 workspace）
├── crates/
│   ├── ws-core/             # 核心模型、加密、编码
│   ├── ws-protocol/         # Java 序列化 / glutton 线协议
│   ├── ws-traffic/          # C2Profile 与流量编解码链
│   ├── ws-transport/        # HTTP 传输通道、cookie、重试
│   ├── ws-runtime/          # 多语言运行时驱动与 WSNP
│   ├── ws-shell/            # Shell 会话与操作集
│   ├── ws-generator/        # 载荷生成、修补、混淆
│   ├── ws-plugin/           # 插件运行时与内置插件
│   ├── ws-storage/          # SQLite 仓储与审计
│   ├── ws-server/           # axum REST + WebSocket
│   ├── ws-mcp/              # MCP Streamable HTTP 服务
│   └── ws-cli/              # 命令行
├── assets/                  # 模板、运行时 Java 模块、示例配置、业务流量模板
├── docs/                    # 架构/路线图/实施记录/UI 评审材料
├── scripts/                 # 构建与原生模块嵌入脚本
└── tests/                   # 端到端与 mock 运行时测试
```

## 构建与运行

### 环境要求

- Rust stable 工具链（edition 2021）
- Windows 下构建 `ws-desktop` 需要 MinGW-w64（例如 w64devkit）并将 `bin` 加入 `PATH`，同时确保 `cargo` 可用
- 如需运行 JDK 运行时探针：准备 JDK 6–17（可选）

### 桌面端

```powershell
$env:PATH = "D:\work\tools\w64devkit\w64devkit\bin;C:\Users\nox\.cargo\bin;" + $env:PATH

# 运行
cargo run --manifest-path apps/ws-desktop/Cargo.toml

# 测试 / 检查
cargo fmt   --manifest-path apps/ws-desktop/Cargo.toml --all -- --check
cargo clippy --manifest-path apps/ws-desktop/Cargo.toml --all-targets -- -D warnings
cargo test  --manifest-path apps/ws-desktop/Cargo.toml --all-targets
cargo build --manifest-path apps/ws-desktop/Cargo.toml
```

### 工作区

```bash
cargo test --workspace -j 4
cargo clippy --workspace --all-targets -j 4 -- -D warnings
```

## 界面展示

| 首页（暗色） | 首页（亮色） |
| --- | --- |
| ![Home Dark](docs/ui-review/round-4/01_home_dark.png) | ![Home Light](docs/ui-review/round-4/02_home_light.png) |

| C2 配置（暗色） | 载荷生成器（暗色） |
| --- | --- |
| ![Profiles Dark](docs/ui-review/round-4/06_profiles_dark.png) | ![Generator Dark](docs/ui-review/round-4/08_generator_dark.png) |

| 文件管理（暗色） | 数据库（暗色） |
| --- | --- |
| ![File Manager](docs/ui-review/round-4/22_wb_file_manager_dark.png) | ![Database](docs/ui-review/round-4/24_wb_database_dark.png) |

更多截图与评审记录见 [`docs/ui-review/`](docs/ui-review/)。

## 文档

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)：总体架构与模块边界
- [`docs/COMPARISON.md`](docs/COMPARISON.md)：与 GSL5 / glutton 的能力取舍
- [`docs/ROADMAP.md`](docs/ROADMAP.md)：分阶段路线图
- [`docs/IMPLEMENTATION_LOG.md`](docs/IMPLEMENTATION_LOG.md)：实施记录
- [`docs/UI_REDESIGN_PROPOSAL.md`](docs/UI_REDESIGN_PROPOSAL.md)：桌面 UI 增量重做方案
- [`docs/ui-review/FINAL_SUMMARY.md`](docs/ui-review/FINAL_SUMMARY.md)：四轮截图评审与最终评分

## 当前状态

- `ws-desktop`：105 个单元/回归测试全部通过，`fmt` / `clippy -D warnings` / `build` 全绿
- 桌面 UI 经 4 轮实机截图 + 四方独立评审迭代：综合均分 **8.83 / 10**，0 P0 / 0 P1
  - vs Java Swing：9.2 / 10
  - vs GSL-Web UI：8.9 / 10
- 最近一次 UI 提交：`a949cab feat(ui): incremental desktop UI redesign with 4-round screenshot review loop`

## 安全与合规

本项目面向授权的安全测试、教学靶场与自有系统运维。使用者应自行确保对目标系统拥有明确授权，并遵守当地法律法规；作者不对任何未授权或非法用途负责。
