# ws-next 实施路线图

> 配合 `COMPARISON.md`（取舍）与 `ARCHITECTURE.md`（设计）。按 P0 → P1 → P2 推进，每阶段可独立验收。
> 约束：只做本地静态测试与本地 loopback 测试；不访问外部目标；每阶段 `cargo fmt --check && cargo clippy -- -D warnings && cargo test` 全绿。

---

## 阶段总览

| 阶段 | 目标 | 核心产出 | 验收 |
| :--- | :--- | :--- | :--- |
| **P0** 核心 MVP | 能连、能跑命令、能生成 | workspace + core/codec/transport/shell/generator/storage + CLI | 单测 + 本地 mock 集成测试全绿；CLI 完成一次本地生成与本地回环执行 |
| **P1** 能力对齐 | 插件 / 生成器全量 / C2Profile / REST / MCP / 隧道 | plugin + server + mcp + 完整 generator/codec + 迁移导入 | 路由与 MCP 工具清单对齐 GSL5；导入真实旧库成功；插件本地回环测试通过 |
| **P2** 桌面与高级 | Tauri 桌面 + 高级插件 + 前端 + 打包 | apps/ws-desktop + frontend + builtin 插件补齐 | 桌面端手工冒烟 + 自动化 e2e 脚本；打包产物可运行 |

---

## P0 — 核心 MVP（约 2–3 周）

### P0.1 工程骨架
- [ ] `Cargo.toml` workspace（edition 2021，resolver 2）、`rust-toolchain.toml`
- [ ] crates 空壳：`ws-core`、`ws-codec`、`ws-transport`、`ws-shell`、`ws-generator`、`ws-storage`、`ws-cli`
- [ ] 公共 lint 配置（`clippy.toml`、`rustfmt.toml`）、`deny.toml`（依赖许可证/重复版本检查）
- [ ] CI 脚本：`scripts/check.ps1`（fmt → clippy → test）

**验收**：`cargo check` 通过，`cargo test` 0 失败（空测试）。

### P0.2 `ws-core`
- [ ] `model`：`ShellProfile`、`ShellId`、`RuntimeKind`、`ServerMode`、`TextEncoding`、`ShellAuth`、`ProxyConfig`、`Timeouts`、`ChunkConfig`（serde + 默认值 + 校验）
- [ ] `error`：`WsError`（thiserror）+ 错误码
- [ ] `crypto`：
  - [ ] `hkdf_sha256(ikm, salt, info, len)`
  - [ ] `aes256_gcm_seal/open`（`nonce(12) || ct || tag(16)`）
  - [ ] `machine_code()`（wmic/getmac，结果可注入以便测试）
  - [ ] `SecretBox`（本地敏感字段加解密接口，测试用固定 key）
- [ ] `encoding`：UTF-8 / GBK(GB18030) / 自动探测（BOM）、base64/hex 编解码
- [ ] `assetpack`：**GOFF v1 + GPAK v1 读取器**（按 `glutton_client_analysis_2.md §7` 的字段布局）与写入器
  - [ ] 读取已知测试向量（用 515 载荷的 manifest 校验名称/大小/sha256 对应关系）
  - [ ] 单条目解密：`HKDF-SHA256(seed, salt, "glutton-payload:"+name)` + AES-GCM
  - [ ] 单元测试：roundtrip（写入→读取→逐条 sha256 一致）

**验收**：`cargo test -p ws-core` 全绿；对 `D:\work\glutton_re\payloads_manifest.json` 的 515 条能全部校验通过（只读）。

### P0.3 `ws-codec`（MVP 编码）
- [ ] `TrafficCodec` trait + 注册表（名称不区分大小写，别名表）
- [ ] 内建：`json`、`xor`、`xor_png`、`xor_png_raw`、`xor_png_json`、`xor_png_xml`（语义对齐 glutton `traffic_encoders.md`）
- [ ] `CodecContext` 派生密钥规则（从 password/secretKey 派生，规则与模板一致）
- [ ] 单测：每种 codec 的 encode/decode roundtrip + 已知输入输出向量

**验收**：roundtrip 全绿；与 glutton 伪代码行为逐项核对（在 PR 说明里列出对照函数 VA）。

### P0.4 `ws-transport`
- [ ] `RequestChannel` trait；`PlainHttpChannel`（`reqLeft + encode(data) + reqRight`；`/*` 随机路径）
- [ ] `HttpClient`：reqwest 封装（headers、cookie jar 合并、超时、代理、重试、chunked）
- [ ] 单测：本地 axum mock server 验证方法/路径/头/体/重试/超时

**验收**：集成测试通过。

### P0.5 `ws-shell`（MVP 操作）
- [ ] `RuntimeDriver` trait + `Operation` / `OperationResult` 枚举
- [ ] `SessionManager`：`DashMap` 会话池、init 互斥锁、空闲 TTL 驱逐、失效
- [ ] MVP 操作：`Test/Info`、`Cmd`、`FileList`、`FileRead`、`FileWrite`、`FileDelete`
- [ ] 大文件分块：Upload/Download（默认 512 KiB，可配）
- [ ] 至少一个运行时驱动（Java 系）对接 P0 的 codec + 本地 mock 验证

**验收**：本地 mock 回环：test → info → cmd → file list/read/write 全通；TTL 驱逐单测通过。

### P0.6 `ws-generator`（MVP）
- [ ] 模板注册表 + 资源加载（从 AssetPack 内 `template/server/...`）
- [ ] 占位符渲染引擎（`__GLUTTON_*__` + `__WS_*__` 别名）
- [ ] `patch_java`（常量池修补）单元测试（构造最小 class fixture）
- [ ] `patch_dotnet` / `patch_node`：接口 + MVP 实现（P1 补全边界）
- [ ] 处理器 trait（MVP：none；其余 P1）
- [ ] 输出 `GenerateOutput` + 校验（魔数/关键字）

**验收**：用内置模板生成 1 个 Java 模板 + 1 个 .NET 模板，fixture 校验修补位置正确。

### P0.7 `ws-storage`（MVP）
- [ ] `rusqlite` 打开/迁移（`PRAGMA user_version`）
- [ ] `shells` / `shell_env` / `settings` / `shell_groups` / `shell_api` 基础仓储
- [ ] 敏感字段加密（`SecretBox`）
- [ ] 单元测试：内存库 migration/CRUD

**验收**：`cargo test -p ws-storage` 全绿。

### P0.8 `ws-cli`
- [ ] `ws shell test <id>` / `ws shell exec <id> -- <cmd>` / `ws gen server --runtime java --mode mini --codec xor_png`
- [ ] `ws pack info <file>`（列出 AssetPack 条目）

**验收**：CLI 对本地 mock 完成一次完整流程并输出任务结果。

### P0 里程碑验收清单
1. `cargo test --workspace` 全绿；2. `clippy -D warnings` 无警告；3. 515 载荷 manifest 校验通过；4. 本地 mock 集成测试通过；5. `docs/` 有 P0 完成度记录。

---

## P1 — 能力对齐（约 4–6 周）

### P1.1 codec / C2Profile 补全
- [ ] `aes`、`rsa` 编码器（glutton 语义）
- [ ] GSL5 兼容 codec：`JavaAesBase64/C2/Gzip/XorImage`、`CSharpAes` 系列、`AspBase64`、`NetCoreAesBase64`、`NodeJSAesBase64/Rc2Hex`、`PhpAAXor/PHPAESXOR`
- [ ] `C2Profile` 解析（兼容 `profile/*.profile`）+ `C2ProfileChannel`
- [ ] 隐写链：`png_idat`、`gif_data`、`pdf_stream`
- [ ] 单测：profile 往返、各隐写链 roundtrip

### P1.2 generator 全量
- [ ] 模板矩阵补齐（runtime × mini/compatible_mini/integra × codec 变体）
- [ ] 处理器移植：`JspEscapes/JspNone`、`ASPXUnicode/ASPXJunkCode/CSharpNone`、`AspUtf7`、`PhpConstInclude/PhpConstEval/PhpNone`
- [ ] 混淆器移植：java/net_framework/nodejs（对齐 glutton `runtime_obfuscate.md`）
- [ ] 内存马生成/模板路径
- [ ] 生成器测试向量（含语法/魔数/占位符残留检查）

### P1.3 运行时驱动扩展
- [ ] 其余语言驱动：.NET Framework、.NET Core、Node.js、PHP、ASP/ASPX
- [ ] `Operation` 扩展：`Netstat`、`Database`（native + direct JDBC 可选）、`ModuleInvoke`（下发运行时模块）
- [ ] 兼容缓存模式（对应 GSL5 `useCache`/`CachePayload`）

### P1.4 插件体系
- [ ] `Plugin` trait + `PluginMeta`（schemars JSON Schema）+ `inventory` 注册
- [ ] `TaskManager`：start/poll/cancel、输出分页、TTL
- [ ] 内建插件（按优先级）：
  - [ ] 核心：shell 信息/命令扩展/文件压缩/编码转换
  - [ ] 数据库：查询计划、凭据/数据源发现（对齐 glutton `database_proxy` 能力与 GSL5 `DbApi`）
  - [ ] 网络：端口扫描、SOCKS/正向/反向隧道
  - [ ] 内存/加载：JVM ClassLoader/内存马注入入口（对接 AssetPack 的 class 资源）
  - [ ] Native：BOF 预设执行、反射 DLL 预设、PE→Shellcode（对接 glutton `module_bof/reflective_dll` 与载荷资源）
- [ ] 插件单测：每个插件一个 mock 会话测试

### P1.5 REST/WS 服务器 `ws-server`
- [ ] axum 路由（对齐 GSL5 `/api/*`）：
  - [ ] `/api/auth/*`、`/api/shells*` CRUD/test/export/import
  - [ ] `/api/shells/{id}/cmd|info|netstat`
  - [ ] `/api/shells/{id}/files/*`
  - [ ] `/api/shells/{id}/db/*`
  - [ ] `/api/tunnels*`
  - [ ] `/api/webshell/generate`
  - [ ] `/api/plugins*`、`/api/tasks/{id}`
  - [ ] `/api/audit*`
- [ ] WS：`/ws/terminal/{shellId}`、`/ws/events`
- [ ] 中间件：auth（cookie/Bearer）、CORS/Origin、body 限制、审计
- [ ] OpenAPI 文档（utoipa）
- [ ] 契约测试：路由存在性/状态码/DTO 结构

### P1.6 MCP 服务器 `ws-mcp`
- [ ] JSON-RPC 2.0：`initialize`、`tools/list`、`tools/call`、`ping`
- [ ] 传输：Streamable HTTP `POST/GET /mcp`、legacy `GET /sse` + `POST /message`
- [ ] 会话管理、Bearer 鉴权、allowed_hosts/origins、read-only 模式、`max_body_bytes`
- [ ] 工具注册：核心工具（shell CRUD/test/exec/file/db/plugin/task/生成器）+ 插件 `mcp_tools`
- [ ] 异步任务：长任务返回 `task_id`、`task_poll/task_cancel`
- [ ] 输出分页 `OutputPager`
- [ ] 与 GSL5 工具名对齐表（`docs/MCP_TOOLS_MAP.md`）

### P1.7 存储与迁移
- [ ] 全表 schema（见 `ARCHITECTURE.md §6`）
- [ ] `import gsl5 <data.db>`（只读打开）、`import glutton <data.db>`、`import profile <dir>`
- [ ] 导入测试：用 `D:\tool\gsl5-web\out\artifacts\gsl5_jar\data.db` 副本 + `D:\tool\taotie\mcp\data.db` 副本

### P1 里程碑验收
1. REST 路由与 GSL5 路由清单逐条对照（差异记录在 `docs/API_PARITY.md`）；
2. MCP `tools/list` 覆盖核心 + 插件工具；
3. 导入真实旧库不丢字段（行数/关键字段逐一核对）；
4. 所有集成测试只走 loopback。

---

## P2 — 桌面与高级（约 4–6 周）

### P2.1 Tauri 2 桌面
- [ ] `apps/ws-desktop`（src-tauri）：多窗口（main/manager/generator/editor/dialog/utility）、窗口所有权、`window.__WS_INIT__` 注入
- [ ] IPC command 层（与 `ws-server` 共用 Service）
- [ ] `frontend/`：Vue3 + Element Plus + AG Grid + CodeMirror 6 + xterm
  - [ ] 页面：主列表、Shell 表单、工作区（BaseInfo/Terminal/Files/Db/Netstat/Plugins/Tunnels/Audit）、WebShell 生成、C2Profile 管理、MCP 管理、设置
  - [ ] 插件动态表单（JSON Schema → 表单）
  - [ ] 任务抽屉/进度/日志
- [ ] 桌面端 smoke 脚本（启动/窗口/关键页面截图）

### P2.2 高级插件 & 功能
- [ ] 按 GSL5 插件清单分批补齐（记录移植对照表 `docs/PLUGINS_MAP.md`）
- [ ] 外部 MCP 客户端接入（可选，对应 GSL5 `ExternalMcpClientManager`）
- [ ] AI Harness（可选，预留）
- [ ] 页面主题、分享链接导入导出（可选）

### P2.3 打包与发布
- [ ] Windows 发布脚本（`cargo build --release` + Tauri bundle）
- [ ] 资产包构建脚本（从 `assets/` 生成 AssetPack）
- [ ] 版本号/`--version`/更新日志

---

## 风险与应对

| 风险 | 应对 |
| :--- | :--- |
| glutton 模板/占位符语义细节与伪代码有偏差 | 以 `runtime_payload_generate.md` 为基准写 fixture；对 Java class/#US 用最小样本校验 |
| GSL5 codec 与 glutton codec 名字/语义重叠但参数不同 | 注册表支持别名 + 命名空间（`gsl5:JavaAesBase64` / `glutton:xor_png`），测试向量分别来自两边 |
| GSL5 部分核心类（`core/imp/*`）不在 `src/` 中 | 需要时从 `gsl5.jar` 用 `javap`/反编译补看接口签名，仅用于对齐语义 |
| AssetPack 515 条目里类型/语言混合 | 用 manifest 的 `type`/`name` 前缀做导入分类，导入后校验 sha256 |
| MCP 协议细节（Streamable HTTP） | 严格按 MCP 规范实现 + 参考 GSL5 `McpService` 的会话/任务行为做互操作测试 |
| 范围膨胀 | P0 严格只做 MVP；插件/高级功能一律放 P1/P2，按清单勾选 |

---

## 立即开始的 P0 第一步（建议）

1. `cargo init --lib crates/ws-core` 等 6 个 crate 空壳 + workspace `Cargo.toml`；
2. 先写 `ws-core::crypto` 与 `ws-core::assetpack`（有现成的 515 载荷 manifest 可验证，最能快速建立信心）；
3. 再写 `ws-codec::xor_png*` + `ws-transport::PlainHttpChannel` + 本地 axum mock 的集成测试；
4. 最后接 `ws-shell::SessionManager` 与 `ws-generator` 的 Java 修补最小实现，打通 CLI 的 `gen → mock exec` 回路。

---

## 交付物清单（每个阶段结束）

- 代码：对应 crates + 单测/集成测试
- 文档：`docs/PROGRESS.md`（本阶段完成项勾选、偏差说明、对表 PR 函数 VA/源码文件）
- 验证：`scripts/check.ps1` 输出 + 测试报告摘要
