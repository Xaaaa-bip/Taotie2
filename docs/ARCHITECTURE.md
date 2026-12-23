# ws-next 架构设计（整合 GSL5 + glutton）

> 配套文档：`COMPARISON.md`（取舍依据）、`ROADMAP.md`（分阶段实施）。
> 定位：Rust 实现的新一代 WebShell 管理工具；整合 glutton 的 Rust/Tauri 工程能力与加密资产体系，以及 GSL5 的多语言生态、插件契约与 MCP/Web 自动化能力。

---

## 1. 目标与非目标

**目标**
1. 单一 Rust 二进制、三种运行模式：`desktop`（Tauri 2 桌面）、`web`（HTTP REST + WebSocket）、`mcp`（MCP Streamable HTTP 服务器）。
2. 覆盖 GSL5 的多语言 Shell 生态（JSP / ASP / ASPX / ASHX / ASMX / PHP / Java / .NET / .NET Core / Node.js）与主流加密/流量伪装。
3. 把 glutton 的模板/二进制修补/混淆/流量编码/Native 模块（BOF、Reflective DLL、PE→Shellcode）与 515 个已解密载荷带进新体系。
4. 一套统一的插件契约，同时驱动 UI 表单、REST 接口与 MCP 工具。
5. 本地资产安全：AssetPack 加密容器 + 敏感字段加密存储 + 审计日志。
6. 可迁移：导入 GSL5 `data.db` / `config.yaml` / `profile/*.profile` 与 glutton `data.db`。

**非目标**
- 不做在线授权/云服务（glutton 的 `glutton.niestools.com` 鉴权体系不引入）。
- 不实现 AI Harness（预留插件位，P2 可选）。
- 首版不做团队协作/多人实时协同（预留用户模型与权限字段）。

---

## 2. 设计原则

1. **核心与外壳分离**：`ws-core` 不依赖 Tauri/axum/rusqlite；UI、HTTP、MCP 都只是对核心服务的薄适配层。
2. **一切皆模块**：传输、编码、C2Profile 链、处理器、插件、载荷模板都走 trait + 注册表，运行期只读查找。
3. **元数据驱动**：插件通过 `schemars` 输出 JSON Schema；桌面端/Web 端据此渲染表单，MCP 端据此生成 tool schema。
4. **兼容优先**：对已部署的 GSL5/glutton 风格 Shell，保持 URL/密码/payload/cryption 语义兼容；导入迁移见 §8。
5. **安全默认**：默认只监听 `127.0.0.1`；MCP 强制 Bearer token；敏感字段落盘加密；所有操作写审计日志。
6. **可测试**：编解码、容器、派生密钥纯函数化；集成测试用本地 loopback mock 服务。

---

## 3. 总体架构

```mermaid
flowchart TB
    subgraph Frontends["前端 / 调用方"]
        T["Tauri 2 桌面窗口<br/>(Vue3 + Element Plus + AG Grid + CodeMirror)"]
        W["Web UI / 自动化脚本<br/>(REST + WS)"]
        M["MCP 客户端<br/>(AI / 编排器)"]
        C["CLI 子命令<br/>(cp / test / gen / exec)"]
    end

    subgraph Adapters["适配层"]
        IPC["apps/ws-desktop (src-tauri)<br/>IPC commands + 多窗口"]
        REST["crates/ws-server<br/>axum REST + WS"]
        MCP["crates/ws-mcp<br/>/mcp + /sse + /message"]
        CLI["apps/ws-cli"]
    end

    subgraph Core["ws-core 服务层"]
        SVC["Services<br/>ShellService · GeneratorService · PluginService · TunnelService · AuditService"]
        SESS["SessionManager<br/>ShellSession (init lock/缓存/TTL)"]
        REG["Registry<br/>Codec · Profile · Plugin · Template · Processor"]
    end

    subgraph Engine["执行引擎"]
        GEN["ws-generator<br/>模板渲染 + 占位符 + 二进制修补 + 处理器链"]
        PLG["ws-plugin<br/>插件运行时 + 异步任务"]
        SHELL["ws-shell<br/>Payload 运行时 + 操作集"]
    end

    subgraph IO["IO 与存储"]
        TR["ws-transport<br/>RequestChannel + C2ProfileChannel"]
        COD["ws-codec<br/>TrafficCodec + C2Profile + 隐写链"]
        ST["ws-storage<br/>rusqlite 仓储 + 迁移 + 审计"]
        PACK["Asset Pack<br/>GOFF/GPAK 加密容器"]
    end

    T --> IPC --> SVC
    W --> REST --> SVC
    M --> MCP --> SVC
    C --> SVC
    SVC --> SESS --> SHELL --> TR
    TR --> COD
    SVC --> GEN
    SVC --> PLG --> SHELL
    REG --- GEN
    REG --- COD
    REG --- PLG
    SVC --> ST
    SVC --> PACK
```

---

## 4. Workspace 布局

```text
D:\tool\ws-next\
├── Cargo.toml                     # [workspace]
├── crates\
│   ├── ws-core\                   # 领域模型、错误、编码、加密原语、配置
│   │   └── src\{model,crypto,encoding,assetpack,config,error}.rs
│   ├── ws-codec\                  # TrafficCodec trait + 内建编码器 + C2Profile + 隐写链
│   │   └── src\{traffic,c2profile,stego,registry}.rs
│   ├── ws-transport\              # RequestChannel trait + reqwest 实现 + cookie/proxy/chunk/retry
│   │   └── src\{channel,plain,profile,http_client}.rs
│   ├── ws-shell\                  # Shell 会话、Payload 运行时抽象、操作集 (cmd/file/db/tunnel)
│   │   └── src\{session,manager,ops,payload_traits,runtime_*.rs}
│   ├── ws-generator\              # 模板注册、占位符引擎、二进制修补、处理器链、预览
│   │   └── src\{template,render,patch_java,patch_dotnet,patch_node,processor,preview}.rs
│   ├── ws-plugin\                 # Plugin trait、注册表、schema、任务句柄、内建插件
│   │   └── src\{lib,task,registry,builtin\}  # builtin 下按类目分模块
│   ├── ws-storage\                # rusqlite 仓储、schema 迁移、GSL5/glutton 导入
│   │   └── src\{db,migrations,repos\*,import\*}
│   ├── ws-server\                 # axum REST + WS 终端/事件 + 鉴权中间件 + 审计中间件
│   │   └── src\{lib,routes\*,ws\*,auth,audit}
│   ├── ws-mcp\                    # MCP JSON-RPC、/mcp + /sse + /message、会话/任务/分页/过滤
│   │   └── src\{lib,protocol,session,task,pager,filter,tools}
│   └── ws-cli\                    # 命令行入口（也可复用 apps/ws-cli）
├── apps\
│   ├── ws-desktop\                # Tauri 2 应用（src-tauri）
│   │   └── src-tauri\src\{main.rs,commands\*,windows\*,services\*}
│   └── ws-cli\                    # 独立的 headless 入口 bin（web/mcp/gui 分派）
├── frontend\                      # Vue 3 前端（desktop 与 web 共用组件库）
│   └── src\{windows,pages,components,services,stores}
├── assets\                        # 构建期资源：payload 包 / 模板（导入后生成 AssetPack）
└── docs\                          # 本目录
```

依赖方向（无环）：
`ws-core ← ws-codec ← ws-transport ← ws-shell ← ws-plugin / ws-generator ← {ws-server, ws-mcp, ws-storage} ← apps/*`

---

## 5. 核心抽象（Rust trait 草案）

### 5.1 基础类型（`ws-core`）

```rust
pub struct ShellId(pub String);
pub struct ShellProfile {
    pub id: ShellId,
    pub url: String,
    pub runtime: RuntimeKind,            // Java | NetFramework | NetCore | NodeJs | Php | Asp | Aspx ...
    pub server_mode: ServerMode,         // Mini | CompatibleMini | Integra
    pub payload: String,                 // 载荷模板名，如 "java" / "csharp" / "nodejs"
    pub cryption: String,                // 加密器名，如 "JavaAesBase64" / "xor_png"
    pub encoding: TextEncoding,          // utf-8 / gbk / gb2312 / auto
    pub auth: ShellAuth,                 // password / secret_key / key（敏感字段）
    pub headers: Vec<(String, String)>,  // 含 User-Agent 等
    pub req_left: Vec<u8>,               // 请求前缀（GSL5 reqLeft）
    pub req_right: Vec<u8>,              // 请求后缀（GSL5 reqRight）
    pub proxy: ProxyConfig,
    pub timeouts: Timeouts,
    pub chunk_bytes: ChunkConfig,        // upload / download（默认 512 KiB，glutton 值；GSL5 默认 1 MiB 可配）
    pub c2_profile: Option<String>,      // C2Profile 名（可选）
    pub remark: String,
    pub note: String,
    pub env: HashMap<String, String>,    // shellEnv（如 bigFileErrorRetryNum）
    pub extras: serde_json::Value,       // 向前兼容
}
```

### 5.2 传输与通道（`ws-transport`）

```rust
#[async_trait]
pub trait RequestChannel: Send + Sync {
    async fn send(&self, req: RawRequest) -> Result<RawResponse, ChannelError>;
}

pub struct RawRequest {
    pub url: String,
    pub method: Method,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    pub timeout: Duration,
}
pub struct RawResponse {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    pub cookies: Vec<String>,
}
```

- `PlainHttpChannel`：对应 GSL5 `HttpRequestChannel`（`reqLeft + codec.encode(data) + reqRight` 作为 body；`url` 以 `/*` 结尾时替换随机路径）。
- `C2ProfileChannel`：对应 `C2ProfileHttpRequestChannel`；由 profile 决定 method、URL/query/cookie/header/body 放置、响应提取（正则/切分/偏移）与隐写链。
- `HttpClient`：单例 `reqwest::Client` 池，按 profile 生成；支持系统代理/指定代理/代理认证、mTLS 客户端证书、chunked 上传、cookie jar 合并、超时、重试策略（`RETRY_NUM`/`bigFileErrorRetryNum`）。

### 5.3 流量编码与 C2Profile（`ws-codec`）

```rust
pub trait TrafficCodec: Send + Sync {
    fn id(&self) -> &'static str;
    fn encode(&self, ctx: &CodecContext, data: &[u8]) -> Result<Vec<u8>>;
    fn decode(&self, ctx: &CodecContext, data: &[u8]) -> Result<Vec<u8>>;
}

pub struct CodecContext<'a> {
    pub profile: &'a ShellProfile,
    pub runtime_key: &'a [u8],   // 运行期参数（password/key → 派生密钥）
}
```

内建 codec（名称对齐 glutton 与 GSL5）：
- `json`、`xor`、`xor_png`、`xor_png_raw`、`xor_png_json`、`xor_png_xml`（glutton 矩阵）
- `aes` / `rsa`（glutton `crypto.rs` 语义：AES-CBC/GCM 参数按 template 约定；RSA 仅握手期）
- GSL5 兼容：`JavaAes`(Base64/C2/Gzip/XorImage)、`CSharpAes`(AesBase64/AsmxXorImage/Gzip/XorImage)、`AspBase64`、`NetCoreAesBase64`、`NodeJSAesBase64`/`NodeJSRc2Hex`、`PhpAAXor`/`PHPAESXOR`

C2Profile（YAML/TOML，兼容 GSL5 `profile/*.profile` 字段）：

```rust
pub struct C2Profile {
    pub name: String,
    pub basic: BasicConfig,      // merge_basic_header, merge_response_cookie, use_http_chunk, chunk_len...
    pub core: CoreConfig,
    pub request: C2Request,      // method, url params, headers, cookies, body placement, param name
    pub response: C2Response,    // extraction strategy, param name, regex/slice
    pub chain: Vec<StegoChainId>,// 隐写链: png_idat | gif_data | pdf_stream | raw
}
```

隐写链移植：`CryptionPngIdatChain`、`CryptionGifDataChain`、`CryptionPdfStreamChain`。

### 5.4 载荷运行时与会话（`ws-shell`）

```rust
#[async_trait]
pub trait PayloadRuntime: Send + Sync {
    async fn test(&self, ctx: &ShellCtx) -> Result<BasicInfo>;
    async fn cmd(&self, ctx: &ShellCtx, argv: CommandReq) -> Result<CommandOutput>;
    async fn file_list(&self, ctx: &ShellCtx, path: &str) -> Result<Vec<FileEntry>>;
    async fn file_read(&self, ctx: &ShellCtx, path: &str) -> Result<Vec<u8>>;
    async fn file_write(&self, ctx: &ShellCtx, path: &str, data: Vec<u8>) -> Result<()>;
    async fn file_delete(&self, ctx: &ShellCtx, path: &str) -> Result<()>;
    async fn module_invoke(&self, ctx: &ShellCtx, module: &str, payload: serde_json::Value) -> Result<serde_json::Value>;
    // 进一步操作以「能力」枚举 + 通用 invoke 扩展（见下）
}

#[async_trait]
pub trait PayloadRuntime: Send + Sync {
    fn capabilities(&self) -> Capabilities;     // file/cmd/db/tunnel/screenshot...
    async fn call(&self, ctx: &ShellCtx, op: Operation) -> Result<OperationResult>;
}
```

设计取舍：**统一为 `Operation` + `OperationResult` 枚举**（`Cmd`、`FileList`、`FileRead`、`FileWrite`、`FileUpload/Download`、`Info`、`Netstat`、`DbQuery`、`PluginInvoke` …），由 `RuntimeDriver` 按 `RuntimeKind`（java/netcore/netframework/nodejs/php/asp）翻译成对应的远端协议请求。这样上层（REST/MCP/插件）不需要关心语言差异，也便于后续新增运行时。

会话管理（对齐 GSL5 `ShellSession/ShellSessionManager`）：

```rust
pub struct SessionManager {         // DashMap<ShellId, Arc<ShellSession>>
    idle_ttl: Duration,
    // reaper task
}
pub struct ShellSession {
    profile: ShellProfile,
    init_lock: tokio::sync::Mutex<()>,   // 每 shell 串行初始化
    state: OnceCell<SessionCtx>,          // codec 实例/派生密钥/basics 快照
    module_hashes: DashMap<String, String>, // 已下发模块缓存（避免重复传输）
    discovered: DashMap<String, serde_json::Value>, // 能力探测结果
}
```

### 5.5 生成器管线（`ws-generator`）

```rust
pub struct GenerateRequest {
    pub runtime: RuntimeKind,
    pub server_mode: ServerMode,        // mini / compatible_mini / integra
    pub codec: String,                  // 对应模板变体
    pub template: String,               // 模板名，或内建资源路径
    pub params: GenerateParams,         // password/key/trigger header/伪装类名/自定义占位符
    pub processor: Option<String>,      // 混淆处理器（默认自动）
}
pub struct GenerateOutput {
    pub bytes: Vec<u8>,
    pub filename: String,
    pub mime: String,
    pub warnings: Vec<String>,
}

pub trait TemplateRenderer: Send + Sync {
    fn render(&self, req: &GenerateRequest, tpl: &TemplateAsset) -> Result<Vec<u8>>;
}
```

管线：`选模板 → 渲染占位符 → 二进制修补（Java 常量池 / .NET #US / Node UTF-8）→ 处理器链 → 校验 → 输出`

- 占位符命名对齐 glutton：`__GLUTTON_INJECTED_MARKER__` / `__GLUTTON_RUNTIME_KEY__` / `__GLUTTON_CRYPTO_KEY__` / `__GLUTTON_BIND_KEY__` / `__GLUTTON_TRIGGER_HEADER__` / `__GLUTTON_TRIGGER_VALUE__` / `__GLUTTON_GZIP___` / `__GLUTTON_PROFILE__`（新包内可保留原名以复用现有模板，同时定义 `__WS_*__` 别名）。
- 二进制修补（`patch_java` / `patch_dotnet` / `patch_node`）语义复刻 glutton `runtime_payload_generate.md`。
- 处理器（`ws-processor` trait）移植 GSL5：`JspEscapes/JspNone`、`ASPXUnicode/ASPXJunkCode/CSharpNone`、`AspUtf7`、`PhpConstInclude/PhpConstEval/PhpNone`。

### 5.6 插件契约（`ws-plugin`）

```rust
pub struct PluginMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,        // exec / file / cred / privesc / tunnel / memory / ...
    pub description: &'static str,
    pub supported_payloads: Vec<&'static str>, // 空 = 全部
    pub schema: serde_json::Value,     // JSON Schema（由 schemars 生成），UI 表单 + MCP tool schema 共用
    pub mcp_tools: Vec<McpToolMeta>,   // 名称/描述/参数/是否长任务
    pub requires_authz: bool,          // 是否要求高级权限（用于 UI 提示/审计）
}

#[async_trait]
pub trait Plugin: Send + Sync {
    fn meta(&self) -> &PluginMeta;
    async fn execute(&self, ctx: &PluginCtx, params: serde_json::Value, task: &TaskHandle) -> Result<PluginOutput>;
}

#[async_trait]
pub trait TaskHandle: Send + Sync {
    fn progress(&self, done: u64, total: Option<u64>, msg: &str);
    fn cancelled(&self) -> bool;
}

pub enum PluginOutput {
    Json(serde_json::Value),
    Text { content: String, truncated: bool },
    File { name: String, data: Vec<u8> },
}
```

- 注册表：`inventory` 或构建期清单（`build.rs` 扫描 `builtin/`），启动时 `PluginRegistry::load()`。
- 插件运行上下文 `PluginCtx` 提供：`session()`（统一 Operation 调用）、`asset_pack()`（读取内建 BOF/DLL/Class 资源）、`workdir()`（上传中转目录）、`audit()`、`mcp_clients()`（可选外部 MCP）。
- 迁移来源：GSL5 `shells/plugins/{generic,java,csharp,netcore}` 与 `WebPlugin` 实现；glutton 的 `modules/bof`、`modules/reflective_dll` 预设调度。

### 5.7 异步任务（`ws-plugin::task`）

- 对应 GSL5 `McpTaskManager`/`AsyncTaskManager`：`start → {task_id}`、`poll(task_id, offset)`、`cancel(task_id)`。
- 任务状态机：`Queued → Running → (Done | Error | Cancelled)`；输出分页缓冲（`OutputPager`，默认保留 1 MiB / 可调）；结果 TTL 过期清理。
- 长任务（大文件传输、压缩、凭据扫描、插件批处理）统一走任务系统，REST 与 MCP 共用。

---

## 6. 数据模型与 SQLite schema（`ws-storage`）

**原则**：新库使用本工具自己的 schema；提供只读导入器读取 GSL5 / glutton 的旧库并转换成新格式。

```sql
-- 目标 Shell 配置（GSL5 shell 表 + glutton servers 表字段的并集）
CREATE TABLE shells (
    id           TEXT PRIMARY KEY,
    url          TEXT NOT NULL,
    runtime      TEXT NOT NULL,          -- java | net_framework | net_core | nodejs | php | asp | aspx
    server_mode  TEXT NOT NULL DEFAULT 'mini',
    payload      TEXT NOT NULL,
    cryption     TEXT NOT NULL,
    encoding     TEXT NOT NULL DEFAULT 'auto',
    -- 敏感字段以密文存储（见 §9 密钥管理），列名 *_enc
    auth_enc     BLOB NOT NULL DEFAULT X'',  -- password / secret_key 等密封 JSON
    headers_json TEXT NOT NULL DEFAULT '[]',
    req_left     TEXT NOT NULL DEFAULT '',
    req_right    TEXT NOT NULL DEFAULT '',
    c2_profile   TEXT NOT NULL DEFAULT '',
    proxy_json   TEXT NOT NULL DEFAULT '{}',
    conn_timeout_ms  INTEGER NOT NULL DEFAULT 60000,
    read_timeout_ms  INTEGER NOT NULL DEFAULT 60000,
    upload_chunk_bytes   INTEGER NOT NULL DEFAULT 524288,
    download_chunk_bytes INTEGER NOT NULL DEFAULT 524288,
    remark       TEXT NOT NULL DEFAULT '',
    note         TEXT NOT NULL DEFAULT '',
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);

CREATE TABLE shell_env (
    shell_id TEXT NOT NULL,
    key      TEXT NOT NULL,
    value    TEXT,
    PRIMARY KEY (shell_id, key)
);

CREATE TABLE shell_groups (
    group_id TEXT PRIMARY KEY,
    name     TEXT NOT NULL DEFAULT ''
);

CREATE TABLE database_configs (
    id TEXT PRIMARY KEY,
    shell_id TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    db_type TEXT NOT NULL,
    access_mode TEXT NOT NULL DEFAULT 'native',   -- native | direct_jdbc
    host TEXT DEFAULT '', port INTEGER DEFAULT 0,
    username TEXT DEFAULT '', password_enc BLOB DEFAULT X'',
    driver TEXT DEFAULT '', connection_mode TEXT DEFAULT 'auto',
    connection_string TEXT DEFAULT '', service_name TEXT DEFAULT '',
    oracle_connect_mode TEXT DEFAULT 'service_name', file_path TEXT DEFAULT '',
    datasource_source_type TEXT DEFAULT '', datasource_source_name TEXT DEFAULT '',
    datasource_type_name TEXT DEFAULT '', datasource_id TEXT DEFAULT '',
    datasource_locator_kind TEXT DEFAULT '', datasource_locator_value TEXT DEFAULT '',
    datasource_context_path TEXT DEFAULT '', datasource_host_name TEXT DEFAULT '',
    created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE c2_profiles (
    name TEXT PRIMARY KEY,
    body TEXT NOT NULL,               -- 原始 profile（yaml/toml）
    updated_at TEXT NOT NULL
);

CREATE TABLE plugins_state (
    plugin_id TEXT PRIMARY KEY,
    enabled INTEGER NOT NULL DEFAULT 1,
    config_json TEXT NOT NULL DEFAULT '{}',
    updated_at TEXT NOT NULL
);

CREATE TABLE web_users (
    username TEXT PRIMARY KEY,
    password_hash TEXT NOT NULL,      -- argon2id
    role TEXT NOT NULL DEFAULT 'operator',
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);

CREATE TABLE audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts TEXT NOT NULL,
    actor TEXT NOT NULL,              -- 'desktop' | 'web:<user>' | 'mcp' | 'cli'
    shell_id TEXT,
    action TEXT NOT NULL,             -- 'shell.exec' | 'file.upload' | 'plugin.invoke' | ...
    params_digest TEXT,               -- 参数摘要/脱敏后的 JSON
    result_status TEXT NOT NULL,      -- ok | error | denied
    detail TEXT
);

CREATE TABLE tasks (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    shell_id TEXT,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL,
    finished_at TEXT,
    summary TEXT
);
```

导入器：
- `ws-storage::import::gsl5`：读 `data.db` 的 `shell/shellEnv/seting/shellGroup/web_users/plugin` → 映射到 `shells/shell_env/settings/shell_groups/web_users`。
- `ws-storage::import::glutton`：读 `servers/database_configs/settings` → 映射 `shells/database_configs/settings`（`runtime/server_mode/algorithm/pass/key` 对应 `runtime/server_mode/cryption/auth`）。
- `profile/*.profile` → `c2_profiles` 表；`config.yaml` → 设置（端口/auth/mcp 配置由运行时配置加载，不强制入 DB）。

---

## 7. 关键数据流

### 7.1 连接测试
```
UI/API → ShellService::test(id)
  → SessionManager::ensure(id)  [init_lock]
     → 读 shells + 解密 auth_enc
     → Registry.codec(cryption) 构造 CodecContext(runtime key)
     → Channel(profile) 选定：PlainHttpChannel | C2ProfileChannel
     → 发送 test 请求 → 解码 → 解析 basics（os/user/arch/runtime）
     → 缓存 basics 快照 + SessionCtx
  → 返回 ShellInfo
```

### 7.2 命令执行
```
ShellService::exec(id, cmd)
  → SessionManager::ensure(id)
  → PayloadRuntime::call(Operation::Cmd{argv})
      → 编码（codec）→ channel 发送 → 解码响应 → OperationResult
  → AuditLog.write(action="shell.exec", params_digest)
```

### 7.3 WebShell 生成
```
GeneratorService::generate(GenerateRequest)
  → Registry.template(runtime, mode, codec)
  → 渲染占位符（params → 模板变量）
  → 二进制修补（class 常量池 / #US / UTF-8 替换）
  → 处理器链（processor 可为 None / 指定 / auto）
  → 校验（魔数、语法特征）→ 返回字节 + 文件名 + warnings
```

### 7.4 插件（异步任务）
```
REST POST /api/shells/{id}/plugins/{pluginId}/execute  |  MCP tools/call
  → PluginService::invoke(id, plugin_id, params) 校验 schema
  → TaskManager::start → 后台 tokio task
      → Plugin::execute(PluginCtx{session,...}, params, task_handle)
      → 输出写 OutputPager，状态更新
  → 立即返回 {task_id}（短任务可直接同步返回）
  → 轮询 GET /api/tasks/{id}?offset=  |  MCP tools/call task_poll
```

### 7.5 MCP tool call
```
MCP client → POST /mcp  (Authorization: Bearer <token>)
  → McpService: 鉴权/Origin/Host 校验 → JSON-RPC (initialize/tools/list/tools/call)
  → tools/call: 查 ToolRegistry（核心操作 + 插件 @mcp_tools）
  → 调用对应 Service（与 REST 同一实现）
  → 返回 content（文本/JSON）+ 可选的 task_id
```

---

## 8. 三种运行模式与安全

### 8.1 模式
- `ws-desktop`（Tauri 2）：`apps/ws-desktop` 载入 `frontend/dist`，多窗口（main/manager/generator/editor/dialog/utility），IPC 命令层只暴露白名单操作；窗口初始化注入 `window.__WS_INIT__`（对应 glutton `window.__GLUTTON_WINDOW_INIT__`）。
- `ws web [port] [bind]`：`ws-server` 启动 axum，默认 `127.0.0.1:9123`；提供 `/api/*` 与 WS `/ws/terminal/:shellId`、`/ws/events`。
- `ws mcp [port] [bind]`：`ws-mcp` 启动，默认 `127.0.0.1:9123`（与 web 不同实例或可同进程挂载）；Bearer token 来自 `profile/mcp.token` 或 `WS_MCP_TOKEN`。

### 8.2 配置优先级
`命令行参数 > 环境变量 > config.yaml > 内置默认`（沿用 GSL5）。配置项保留 GSL5 的 `server/auth/mcp` 结构（`mcp.mode=read-only|read-write`、`allowed_hosts/allowed_origins`、`max_body_bytes`、`max_sse_sessions`、`tool_timeout_ms/max_tool_timeout_ms`、`task_ttl_ms` 等）。

### 8.3 鉴权
- Web：`web_users` argon2id；登录 → 会话 token（HttpOnly cookie 或 Bearer）；`role=admin|operator|viewer`；viewer 只读。
- MCP：强制 Bearer token（常量时间比较）；`read-only` 模式只注册只读工具。
- 桌面：本机用户，无网络暴露（IPC 无 CORS 面）；仍写审计日志（actor=desktop）。

### 8.4 密钥与敏感数据
- 机器码（沿用 glutton 算法）：`machine_code = hex(sha256("glutton-machine-v1" || (wmic csproduct get uuid) || "|" || (getmac first mac))[..16])`。
- 本地主密钥：`HKDF-SHA256(ikm=os_keystore_key_or_machine_code, salt="ws-next-vault-v1", info="ws-next-secret-store")`；`auth_enc` 等敏感列以 AES-256-GCM 加密（`nonce(12) || ct || tag(16)`）。
- 导出/跨机迁移：用用户口令派生的密钥重加密（`--passphrase`），不依赖本机机器码。
- AssetPack 容器：保持与 glutton `GOFF v1 + GPAK v1` 的**结构兼容**，便于直接导入已提取的 515 个载荷与 `asset_key`；新生成包使用同样双层密钥派生（外层整包 + 条目级 `HKDF(seed, salt, info="glutton-payload:"+name)`）。
- 所有敏感值在日志/审计中只记摘要（SHA256 前 8 位或长度），不落明文。

### 8.5 审计
每个 Service 方法入口写一条 `audit_log`（action、shell_id、actor、params_digest、status）。提供 `/api/audit` 查询与导出。

---

## 9. 前端（桌面 + Web 共用）

目录：`frontend/src/`
- `windows/`: `MainWindowApp.vue`、`ManagerWindowApp.vue`、`GeneratorWindowApp.vue`、`EditorWindowApp.vue`、`DialogWindowApp.vue`、`UtilityWindowApp.vue`
- `pages/`: Shell 表单、连接测试页、设置页、WebShell 生成页、内存马生成页、C2Profile 管理、MCP 管理、插件管理、审计日志
- `pages/workspace/`: `BaseInfoTab`、`TerminalTab`（xterm）、`FilesTab`、`DbTab`、`NetstatTab`、`PluginsTab`、`TunnelsTab`、`AuditTab`
- `components/`: `WindowShell`、`AppLogPanel`、`TaskDrawer`、`PluginForm`（按 PluginMeta.schema 动态渲染）、`CodeEditor`（CodeMirror 6）
- `services/`: `ipc.ts`（桌面走 Tauri invoke，Web 走 fetch）、`events.ts`（事件流）、`client.ts`

关键点：
- 桌面/Web 同一套页面，通过 `Transport` 适配层切换（Tauri `invoke/emit` ↔ REST/WS）。
- 插件表单完全由 `PluginMeta.schema`（JSON Schema）渲染，不写死前端表单。
- 大文件传输、长任务统一用任务抽屉 + 进度事件。

---

## 10. 移植/复用清单（实现时对照）

| 来源 | 具体项 | 去向 |
| :--- | :--- | :--- |
| glutton `payloads/` 515 个 | 按 `payloads_manifest.json` 的类型标签（Java class / BOF / Native PE / .NET / JS / 模板 / jar / stub）分类 | 导入 `assets/pack/`，生成/沿用 AssetPack；作为内置载荷资源 |
| glutton `runtime_server_template.md` | 模板列表 + 命名池 + 占位符 | `ws-generator/template` |
| glutton `runtime_payload_generate.md` | Java 常量池修补、.NET `#US` 修补、Node UTF-8 | `ws-generator/patch_*` |
| glutton `runtime_obfuscate.md` | java/net_framework/nodejs 混淆器 | `ws-generator/processor`（并保留 GSL5 处理器） |
| glutton `traffic_encoders.md` / `runtime_gpak.md` / `runtime_crypto.md` / `runtime_payload_decrypt.md` | 编码器与容器/密钥派生 | `ws-codec`、`ws-core::assetpack`、`ws-core::crypto` |
| glutton `module_bof.md` / `module_reflective_dll.md` / `util_pe_to_shellcode.md` | BOF/反射 DLL 预设调度、PE→Shellcode | `ws-plugin/builtin`（native 类插件） |
| GSL5 `shells/channel/*` | RequestChannel 两实现语义 | `ws-transport` |
| GSL5 `shells/cryptions/*` | 各语言加密器 | `ws-codec` 兼容 codec |
| GSL5 `core/c2profile/chain/impl/*` | png idat/gif data/pdf stream 隐写链 | `ws-codec/stego` |
| GSL5 `core/shellprocessor/*` | 混淆处理器 | `ws-generator/processor` |
| GSL5 `shells/plugins/*` | 插件清单与元数据/行为 | `ws-plugin/builtin`（按优先级分批移植） |
| GSL5 `shells/plugins/generic/mcp/*` | MCP 协议/会话/任务/分页/安全过滤语义 | `ws-mcp` |
| GSL5 `core/web/api/*` | REST 路由与 DTO | `ws-server/routes` |
| GSL5 `web-ui/src/components/*` | 页面/组件结构 | `frontend` |
| GSL5 `core/Db.java` 表结构 | 旧库兼容导入 | `ws-storage/import/gsl5` |
| glutton SQLite schema | 旧库兼容导入 | `ws-storage/import/glutton` |

---

## 11. 兼容性边界（明确要做/不做）

- **要做**：可导入旧库；模板/占位符兼容（复用现有 payload 生成规则）；MCP 工具命名尽量对齐 GSL5 现有工具名（方便已有调用脚本）。
- **不做**：不直接加载 GSL5 的 Java 插件类（新插件一律 Rust 实现）；不引入 glutton 的在线授权与 `glutton.niestools.com` 通信；不修改 GSL5 / glutton 原始目录。
