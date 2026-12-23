# GSL5 与 glutton 对比及整合取舍

> 目的：为全新 Rust WebShell 管理工具（工作名 `ws-next`）提供依据——**不是移植任一实现，而是各取所长重新设计**。
> 参考物（只读）：
> - glutton：`D:\work\glutton_client_analysis_2.md`、`D:\work\glutton_re\pseudo\*`（36 份 / 360 函数 / 191,995 行伪代码）、`D:\work\glutton_re\payloads\`（515 个解密载荷）
> - GSL5：`D:\tool\gsl5-web\src\`（194 个 Java 文件）、`D:\tool\gsl5-web\out\artifacts\gsl5_jar\gsl5.jar`（80 MB fat jar）、`web-ui\`、`profile\*.profile`、`config.yaml.example`

---

## 1. 概览

| 项 | GSL5 | glutton（饕餮 GUI） |
| :--- | :--- | :--- |
| 语言 / 运行时 | Java 8（Swing + JDK HttpServer + OkHttp），fat jar | Rust（x86_64 MSVC）+ Tauri 2（WebView2）+ Vue 3 |
| 交付物 | 单个 `gsl5.jar`（80 MB），`java -jar` 启动 | 单个 `glutton-client.exe`（49.2 MB），无签名 |
| 运行模式 | `java -jar`(GUI) / `web [port] [host]` / `mcp [port] [host]` | 仅桌面 GUI（Tauri 多窗口） |
| 外部依赖 | `lib/`（HikariCP、Undertow、gson、postgresql 驱动等）+ 内置 hutool/okhttp/bouncycastle | 无（静态链接 rusqlite/rustls/aws-lc 等） |
| 代码结构 | `src/core`（应用/服务/Web/UI/persist/c2profile/shellprocessor）+ `src/shells`（channel/cryptions/payloads/plugins） | `core/crates/{application,rules,runtime,traffic,transport,util}` + `core/modules/{bof,interactive_shell,reflective_dll,server}` + `tauri/src-tauri/src/{adapters,commands,services}` |
| 持久化 | SQLite：`shell`、`shellEnv`、`plugin`、`seting`、`shellGroup`、`web_users` 等；`profile/*.profile`（C2Profile）；`config.yaml` | SQLite：`servers`、`database_configs`、`settings`；`config.bin`（GOFF+GPAK 加密资产包） |
| 核心定位 | 多语言 Shell 全家桶 + 插件生态 + MCP/Web 自动化 | 现代 Rust 桌面体验 + 加密载荷/流量伪装/模板生成体系 + Native 后渗透模块 |

---

## 2. 逐维度对比

### 2.1 Shell 模型与配置

| | GSL5 | glutton |
| :--- | :--- | :--- |
| 核心实体 | `core/shell/ShellEntity.java`（990 行）：`url/password/secretKey/payload/cryption/encoding/headers/reqLeft/reqRight/connTimeout/readTimeout/proxyType/proxyHost/proxyPort/remark/c2ProfileName/chunk 大小/useCache/客户端证书/tmpEnv` | `servers` 表 + `modules/server` + `crates/rules/server.rs`：`url/runtime/server_mode/algorithm/pass/key/proxy*/proxy 认证/header_text/timeout_seconds/text_encoding/大文件分块(默认 512KB)/remark` |
| 初始化流程 | `initShellOpertion()`：`payloadModel` → `cryptionModel.init()` → `check()` → `Payload.test()`；支持 **缓存模式**（`useCache` 走 `CachePayload`，不重新握手） | `session_service`：按 `runtime` + `server_mode` + `algorithm` 选择运行时客户端，`crates/runtime/src/client/{mod,flows,session,helpers}` 完成握手/会话密钥；`payload.rs` 按运行时找模块 |
| 连接通道 | `shells/channel/RequestChannel` 抽象，两个实现：`HttpRequestChannel`（直连 POST，`reqLeft/reqRight` 夹数据）与 `C2ProfileHttpRequestChannel`（由 profile 模板决定 method/URL/header/cookie/body 位置/响应提取） | `crates/transport/src/http.rs`：reqwest/hyper 封装，代理、Cookie、报文解析 |
| 会话池 | `ShellSession`（每 shell 初始化锁 + 模块哈希缓存 + 插件缓存 + basics 快照）+ `ShellSessionManager`（并发池、空闲 TTL 驱逐、`invalidate`） | `application/services/session_service.rs`、`interactive_shell_service.rs` |
| 特殊形态 | **Direct JDBC** 数据库直连 shell（`DirectJdbcHelper`，不走 HTTP） | — |

### 2.2 加密 / 流量伪装

| | GSL5 | glutton |
| :--- | :--- | :--- |
| 抽象 | `core/imp/Cryption`（`encode/decode`）+ 注解 `@CryptionAnnotation(payloadName, Name)`，`ApplicationContext` 扫描 `shells.cryptions` 按 payload 分组注册 | `core/crates/traffic/src/*.rs`：`json`、`xor`、`xor_png`、`xor_png_raw`、`xor_png_json`、`xor_png_xml`；`crypto.rs`（AES/RSA/XOR）；`gpak.rs`（GPAK 容器） |
| 已有算法 | `phpXor`(PhpAAXor, PHPAESXOR)、`aspXor`(AspBase64)、`csharpAes`(AesBase64/AsmxXorImage/Gzip/XorImage)、`JavaAes`(AesBase64/C2/Gzip/XorImage)、`netcore`(AesBase64)、`nodejs`(AesBase64/Rc2Hex) | 按 `algorithm` 枚举：`xor` / `xor_png*` / `json` / `aes` / `rsa`；`server_template.rs` 中模板形态 `integra` / `mini` / `compatible_mini` |
| 请求伪装（外层面） | **C2Profile**：`profile/*.profile`（yaml 风格）定义 HTTP 请求模板、URI 参数、headers、cookies、body 放置、响应提取；隐写链 `core/c2profile/chain/impl/{gifdata,pdfstream,pngidat}` | 流量编码内嵌于 codec（`xor_png*` 即把密文嵌进 PNG 像素/JSON/XML） |
| 载荷保护（本地资产） | 无统一强加密；fat jar 明文打包 class 与 515 类资源（可 `unzip`） | **GOFF v1 + GPAK v1**：外层整文件 AES-256-GCM（HKDF 由机器码派生），内层 515 条索引每条独立 `HKDF-SHA256(salt, "glutton-payload:"+name)` + AES-GCM；还含 `asset_key` 解密前端资源 |
| 密钥派生 | 多由 password/secretKey 字符串直接派生（MD5/SHA/AES 惯例） | 硬件机器码 `SHA256("glutton-machine-v1" ‖ uuid|mac)[:16]`；离线/在线两套 HKDF 标签（`glutton-offline-key-v1` / `glutton-config-key-v1`） |

### 2.3 模板与生成器

| | GSL5 | glutton |
| :--- | :--- | :--- |
| 入口 | `core/service/WebShellGeneratorService.java` + `ShellApi.generateWebshell` + Web UI `WebShellGenView.vue` | `commands/server.rs`：`generate_server_preview` / `generate_memshell_preview` / `inject_memshell`；前端 `ServerGeneratorPage.vue` / `MemshellGeneratorPage.vue` |
| 模板体系 | 各语言 payload 模板（`shells/payloads/*` 与 jar 内资源） | `core/static/payload/...` + `template/server/{java,net_core,net_framework,nodejs}/{mini,compatible_mini,integra}`（含 decode 变体）；`server_template.rs` 伪装类名池（ImageHandler/FileService/…） |
| 占位符 | 字符串替换 | `payload/generate.rs`：**二进制级修补** —— Java `.class` 常量池解析回填、.NET `#US` 用户字符串堆回填、Node.js UTF-8 替换；占位符 `__GLUTTON_INJECTED_MARKER__` / `__GLUTTON_RUNTIME_KEY__` / `__GLUTTON_CRYPTO_KEY__` / `__GLUTTON_BIND_KEY__` / `__GLUTTON_TRIGGER_HEADER__` … |
| 混淆处理器 | `core/shellprocessor/*`：`JspEscapesProcessor`/`JspNone`、`ASPXUnicode`/`ASPXJunkCode`/`CSharpNone`、`AspUtf7`、`PhpConstInclude`/`PhpConstEval`/`PhpNone`；`StartProcessor` 按后缀自动匹配，headless/MCP 可设 `AUTO_PROCESSOR` | `crates/runtime/src/obfuscate/{java,net_framework,nodejs}.rs`（.NET Base64+Replace、ASPX `Inherits=` 模板、Java/Node 字符映射） |

### 2.4 载荷 / 后渗透模块

| | GSL5 | glutton |
| :--- | :--- | :--- |
| 组织方式 | `shells/plugins/{java,csharp,netcore,generic}` —— Java 类插件，运行时在**本机 JVM**执行，通过 `Plugin` 接口向远端 shell 下指令/传载荷；`@PluginAnnotation` 扫描注册；`WebPlugin` 接口给 Web/headless 用（`getId/getName/getCategory/getSupportedPayloads/getSchemaFields/execute/toMetadata`） | 远端运行时模块按 4 语言组织：`payload.rs` 映射 `loader.dll/.class/.js` 与模块（`info/filemanager/cmdexec/taskmanager/database/coderunner/jvm_process/bof/peexec/process_ghosting/process_herpaderping/process_hollowing/scrunner/inline_scrunner/godpotato/badpotato/efspotato/dcompotato/reflective_dll/memoryspider/tcp_proxy`）；另有 **Native 内置预设**（BOF / Reflective DLL）：`nanodump`、`lsass_parse`、`e0e1_config`、`login_as`、`token_manager`、`dcom_potato`、`coercedpotato`、`print_spoofer`、`kernel_streaming`、`rdp_query`、`open_rdp`、`add_user_admin`、`inject_process_attach`；`modules/bof`、`modules/reflective_dll` 负责预设调度；`util/pe_to_shellcode.rs` |
| 插件/模块清单 | 数十个：`NewCmd`、`Mimikatz`、`PotatoTool`、`ShellcodeLoader`、`ClassLoader`/`MemShellInjector`/`JndiBypassModule`、`MemCredScan`、`PetitPotam`、`Screen`、`Useradd`、`NEasySocksProxy`/`NHttpProxy`/`NPortScan`/`NRealCmd`/`NExecuteAssembly`/`NShellcodeLoader`/`NSuperTerminal`/`NZip`、`OaTools`、`TH_TOOLS`、`ISECUREController`、`ZipCompressPlugin`、`PortScanPlugin`、`MemoryShellPlugin`、`ExecuteAssemblyPlugin`、`EvalCodePlugin`、`ClassLoaderPlugin`、`DesktopPluginDriver`、`ExtendedDesktopPlugins` | 见上；内置 BOF/Reflective DLL 预设 13 组；另有 `core/static/payload/net_framework/bof_*.dll` |
| 载荷资产 | jar 内打包（明文） | `config.bin` 加密打包 515 个（java class 204 / BOF 112 / Native PE 74 / .NET PE 48 / JS 23 / 模板 51 / jar 1 / PEB stub 2） |
| 工具元数据 | `@McpTool(name, desc, params)` + `@McpParam` 注解，工具描述给 MCP 客户端；`WebPlugin.getSchemaFields()` 给 Web UI 自动渲染表单（type/default/options/language） | Tauri 命令按功能文件拆分（23 个 `commands/*.rs`），无统一插件元数据契约 |

### 2.5 协议 / API / MCP / UI

| | GSL5 | glutton |
| :--- | :--- | :--- |
| REST API | Undertow/HttpServer（`WebServerBootstrap.java`，约 367 行路由）：`/api/auth/*`、`/api/meta/capabilities`、`/api/webshell/generate`、`/api/shells*`（含 export/import/share-links/batch-test）、`/api/shells/{id}/cmd|info|netstat`、`/api/shells/{id}/files/*`（roots/list/read/write/download/upload/mkdir/copy/move/delete/chmod/execute）、`/api/shells/{id}/db/*`、`/api/tunnels*`、`/api/plugins*`、`/api/mcp/*`、`/api/audit/*`、`/api/page-theme/*` … | 无 HTTP API；Tauri IPC `invoke_handler`（`src/lib.rs` + `invoke_handler` 分发器）共 143 个 invoke 命令 + 49 个事件 |
| WebSocket | `TerminalWsHandler`（交互终端）、`EventsWsHandler`（事件推送） | Tauri 事件系统 |
| MCP | `McpServerBootstrap`（JDK HttpServer）+ `McpService`（~5000 行）/`McpToolDispatcher`/`McpSessionManager`/`McpTaskManager`/`McpShellCache`/`McpOutputPager`/`McpSecurityFilter`/`McpConfig`：/**mcp（Streamable HTTP）、/sse、/message（legacy）、/health、/config**；Bearer token（`profile/mcp.token` 或 `GSL5_MCP_TOKEN`）；bind/port、read-only/read-write、allowed_hosts/origins、require_tls_proxy、max_body_bytes、max_sse_sessions、tool_timeout_ms/max_tool_timeout_ms、task_ttl_ms；异步任务 start/poll/cancel | 无 |
| 认证/审计 | `web_users`（username/password_hash/role/enabled）、`/api/auth/login|logout|unlock|me|password`、`OperationAuditLog`、`OperationLogRuntime`、`OperationLogStore`、`AuditSettingsApi` | 在线授权 license/watermark/expires_at（`glutton.niestools.com`），**离线授权缓存 config.bin**（与载荷包同一容器） |
| 前端 | `web-ui/`（Vite + Vue 3）：`App.vue`、`ShellWorkspace`、`TerminalTab`、`FilesTab`、`DbTab`、`NetstatTab`、`PluginsTab`、`TunnelsView`、`WebShellGenView`、`C2ProfileManageView`、`McpManageView`、`PluginsManageView(Settings)`、`AuditTasksView`、`LoginView`、`MonacoCodeEditor`、AI `AiHarnessPanel` 等 | Tauri 内嵌 Vue 3 + Element Plus + AG Grid + CodeMirror；7 个窗口 HTML（main/auth/manager/generator/editor/dialog/utility）→ 6 个窗口根组件 + 17 页面 + 17 个 server-manager Tab；窗口初始化 payload 注入 `window.__GLUTTON_WINDOW_INIT__`；`services/windowing/*` 管窗口所有权/父子/生命周期 |
| AI / 协作 | `core/web/harness/*`（LLM 流式客户端、HarnessEngine、NativeToolRegistry、外部 MCP 客户端管理、技能/会话存储） | — |
| 隧道 | `TunnelManager` + `TunnelApi`（SOCKS / 端口转发 / 反向） | `application/services/{port_forward,tcp_bridge}.rs`、`commands/network/{port_forward,repeater}.rs`、`services/network/http_response.rs` |
| 数据库代理 | `DbApi` + `DirectJdbcHelper`（直连 JDBC） | `application/services/database_proxy.rs`、`types/database.rs`、`rules/database.rs` |

---

## 3. 各自优势（值得吸收）

### GSL5 的优势
1. **功能广度**：多语言 Shell、几十个插件、数据库代理/直连 JDBC、隧道、终端 WebSocket、C2Profile 隐写链、Web/headless 模式。
2. **插件契约**：`WebPlugin` 的“声明式 schema + execute(AsyncTaskHandle)”让 Web UI 自动渲染表单、REST 统一分发、MCP 注解自动暴露工具——**三端共用一份元数据**，扩展成本极低。
3. **MCP 服务器成熟**：Streamable HTTP + legacy SSE，Bearer token、read-only、allowed_hosts/origins、超时/任务 TTL、输出分页、安全过滤、异步任务模型。
4. **运维友好**：GUI/Web/MCP 三模式共存；`config.yaml`+环境变量+命令行三层配置；`profile/*.profile` 可热换 C2Profile；操作审计日志；Web 用户/角色。
5. **Shell 会话池**：`ShellSessionManager`（init 锁、空闲 TTL 驱逐、basics 快照、模块哈希缓存）+ 会话缓存模式。
6. **C2Profile 与隐写链**：HTTP 请求模板化伪装（方法/URL 参数/头/Cookie/体/响应提取分离），gif/pdf/png 隐写链可组合。
7. **生成器处理器体系**：JSP/ASPX/PHP 多种混淆处理器按后缀自动装配，headless 可指定/禁用。
8. **兼容迁移友好**：`data.db` 结构简单、`shell`/`shellEnv`/`seting` 等表可直接读；share-links 导入导出。

### glutton 的优势
1. **语言与性能**：Rust 单文件原生可执行，无 JVM 依赖，异步 tokio 高并发。
2. **现代桌面体验**：Tauri 2 + Vue 3 + Element Plus + AG Grid + CodeMirror，多窗口（6 类窗口）与窗口所有权/初始化 payload 注入机制。
3. **强加密资产包**：GOFF/GPAK + 机器码 HKDF + AES-256-GCM 双层加密，515 个载荷全部加密封装、按条目独立 salt/密钥；`asset_key` 还保护前端资源。
4. **流量编码矩阵**：`xor`/`xor_png`/`xor_png_raw`/`xor_png_json`/`xor_png_xml`/`json`/`aes`/`rsa`；与模板 `mini`/`integra`/`compatible_mini` 的矩阵化组合（515 个载荷里大量按 6 种编码 × 4 语言预生成）。
5. **二进制级模板修补**：Java 常量池、.NET `#US` 堆、Node UTF-8 原文直接回填，以及 `__GLUTTON_*__` 占位符体系；Java/Node/.NET 混淆器。
6. **Native 后渗透模块体系**：BOF/Reflective DLL/PE→Shellcode、内置预设计算表、`modules/{bof,reflective_dll}` 的预设调度与结构化回包解析。
7. **清晰的 Rust 分层**：`core/crates/{application,rules,runtime,traffic,transport,util}` + `core/modules/*` + `tauri/src-tauri/src/{adapters,commands,services}`；SQLite 仓储 + 强类型 DTO 映射。
8. **界面产物齐全**：前端解包 279 个资源、Vite manifest 可还原 50 个 Vue 页面路径。

---

## 4. 各自不足（新设计要规避）

| GSL5 | glutton |
| :--- | :--- |
| Java 8 + Swing + 反射扫描 classpath，插件强绑定 JVM；启动慢、80 MB fat jar、依赖 JRE | 仅有桌面 GUI，没有 headless / HTTP API / MCP，无法自动化编排 |
| 本地配置/资产（class、jar、profile）明文可 `unzip`；无本地加密或完整性保护 | 授权/在线依赖 `glutton.niestools.com`，离线缓存与载荷包耦合在同一个 `config.bin` |
| `ShellEntity` 990 行“大对象”，字段与 UI 耦合；一部分逻辑在反编译恢复的类中（`core/imp` 等不在 `src/`） | 前端/后端功能通过 143 个分散 Tauri 命令，无统一插件注册表与 schema |
| 测试与架构文档缺乏；路由/业务大量堆在 `api/*` 大文件里 | 单一产品形态（桌面），无多语言生态与插件生态 |
| MCP/Web/GUI 三套入口代码路径容易漂移（注释也提到 `McpServerBootstrap` 是为了消除 drift） | 无审计日志、无多用户、无会话池 API |

---

## 5. 整合决策表

| 维度 | 采纳来源 | `ws-next` 设计 |
| :--- | :--- | :--- |
| 语言/运行时 | glutton | Rust 2021 workspace，tokio 异步，单二进制多模式（desktop / web / mcp） |
| 桌面外壳 | glutton | Tauri 2 + Vue 3 + Element Plus + AG Grid + CodeMirror；6 类窗口 + `window.__WS_INIT__` 注入 |
| Shell 数据模型 | 两者融合 | 强类型 `ShellProfile`：GSL5 全字段（url/password/secretKey/payload/cryption/encoding/headers/reqLeft/reqRight/proxy/timeouts/chunk/c2Profile）+ glutton 的 runtime/server_mode/algorithm/text_encoding/大文件分块；`serde` + 版本化 schema |
| 传输通道 | GSL5 抽象 + glutton Rust | `RequestChannel` trait 两实现：`PlainHttpChannel`、`C2ProfileChannel`；底层 `reqwest`（cookie jar、代理、mTLS、chunked、超时、重试、`/*` 随机路径） |
| 流量编码 | glutton 编码矩阵 + GSL5 C2Profile | 两层解耦：`TrafficCodec`（json/xor/xor_png*/aes/rsa）负责数据编码；`C2Profile`（请求模板 + 隐写链 png/gif/pdf）负责 HTTP 外观。任意组合 |
| 本地资产包 | glutton | `AssetPack`（GOFF v1 + GPAK v1 兼容格式）：内置 payload/模板/插件资源全部加密封装，条目级 HKDF+AES-GCM；机器码主密钥 + 可选密码短语导出 |
| 生成器 | 两者融合 | 统一管线：`模板选择 → 占位符渲染 → 二进制修补(java class/#US/node) → 处理器链(混淆) → 预览/导出`；模板矩阵按 runtime × mode × codec 组织 |
| 插件体系 | GSL5 契约 + glutton 模块调度 | Rust `Plugin` trait：`meta()`（id/name/category/description/supported_payloads/schema_json/mcp_tools）+ `async execute(ctx, params, task_handle)`。一份元数据同时驱动：桌面 UI 动态表单、REST 路由、MCP 工具注册 |
| 远端运行时模块 | glutton | `payload.rs` 模块矩阵 + BOF/Reflective DLL/PE 预设调度移植为 Rust；资源直接复用已解密的 515 个载荷（做兼容性校验后导入 AssetPack） |
| 会话管理 | GSL5 | `SessionManager`：每 shell 初始化锁、空闲 TTL 驱逐、缓存模式、basics 快照、插件字节码缓存；`async` + `DashMap` |
| 存储 | GSL5 表 + glutton 仓储 | SQLite（rusqlite）；兼容导入 GSL5 `shell/shellEnv/seting/shellGroup/web_users` 与 glutton `servers/database_configs/settings`；新增 `audit_log/tasks/c2_profiles/plugins/shell_configs`；敏感字段加密存储 |
| Web API | GSL5 | `axum` REST + WebSocket 终端/事件；路由集合对齐 GSL5 `/api/*`，DTO 强类型 |
| MCP | GSL5 | `axum` 实现 Streamable HTTP `/mcp` + legacy `/sse` `/message`；Bearer token、read-only、allowed_hosts/origins、超时、异步任务轮询、输出分页、安全过滤；工具来自 Plugin/核心操作注册表 |
| 认证/审计 | GSL5 | 本地用户（argon2 密码哈希）、login/logout、操作审计日志（落 SQLite，可按 shell/动作过滤） |
| AI Harness | GSL5（P2 可选） | 保留插件化入口，首版不实现 |
| UI 页面 | GSL5 web-ui + glutton 结构 | 工作区 Tab（Terminal/Files/Db/Netstat/Plugins/Tunnels/Audit）+ 生成器 + C2Profile 管理 + MCP 管理 + 设置；前端模块拆分为独立 Vite 入口 |
| 测试 | 新增 | 每 crate 单测 + 本地 loopback mock 集成测试；不访问外部目标 |
