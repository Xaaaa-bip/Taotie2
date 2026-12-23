# ws-next 实施进度（P0 + P1 + P2 源码）

> 工作区：`D:\tool\ws-next`（设计文档见 `docs/COMPARISON.md` / `ARCHITECTURE.md` / `ROADMAP.md`）
> 工具链：Rust stable `x86_64-pc-windows-gnu`（`C:\Users\nox\.cargo\bin`）+ MinGW-w64 GCC（`D:\work\tools\w64devkit\w64devkit\bin`），
> `.cargo/config.toml` 已把 `x86_64-pc-windows-gnu` 链接器指向该 GCC；crate 源使用 rsproxy 稀疏镜像。

## 已完成（P0 代码骨架 + 核心逻辑）

| Crate | 状态 | 内容 |
| :--- | :--- | :--- |
| `crates/ws-core` | ✅ | `model`：`RuntimeKind/ServerMode/TextEncoding/ShellAuth/ProxyConfig/Timeouts/ChunkConfig/ShellProfile`（serde + validate）<br>`crypto`：HKDF-SHA256（RFC5869 向量测试）、AES-256-GCM 封装（`nonce‖ct‖tag`）、机器码派生（`glutton-machine-v1`，wmic/getmac 解析 + PowerShell 回退）、glutton config 离线/在线密钥派生、`SecretBox`<br>`encoding`：UTF-8/GBK/GB2312/自动 BOM 探测、base64<br>`assetpack`：**GOFF v1 + GPAK v1** 解析/构建/逐条解密（`HKDF-SHA256(seed, salt, "glutton-payload:"+name)` + AES-GCM） |
| `crates/ws-codec` | ✅ | `TrafficCodec` trait + 注册表（别名、大小写不敏感）；内建 `xor`、`xor_png`（RGB PNG 像素 + `FF 88 00` 后缀 + 3 字节对齐）、`json`（`{"bind": base64(gzip(xor(data)))}`）、`xor_png_json`、`xor_png_raw`（form-urlencoded）、`xor_png_xml`（SOAP 信封，兼容 Java mini 模板的“第二个 `<bind>`”规则） |
| `crates/ws-transport` | ✅ | `RequestChannel` trait、`RawRequest/RawResponse`、`PlainHttpChannel`（reqwest + rustls；connect/read 超时、代理、cookie jar、默认头、重定向关闭）、`assemble_body(req_left‖encoded‖req_right)`、`/*` 随机 API 路径替换；本地回环单测 |
| `crates/ws-storage` | ✅ | rusqlite（bundled）；schema v1：`shells/shell_env/shell_groups/database_configs/settings/c2_profiles/plugins_state/web_users/audit_log/tasks`；`save_shell/get_shell/list_shells/delete_shell`（auth 字段以 `SecretBox` AES-GCM 加密，AAD=shell id）、`set/get_setting`、`shell_env`、`c2_profiles`、`write_audit/list_audit`；单测覆盖 CRUD/错误 vault/审计 |
| `crates/ws-shell` | ✅ | `Operation`/`OperationResult`、`ShellClient`（encode→装配→channel→decode）、`RuntimeDriver` trait + `JsonDriver`（P0 通用 JSON 协议，供回环 mock 与后续驱动共享）、`ShellSession`（init 锁 + BasicInfo 缓存）、`SessionManager`（DashMap 会话池 + last_access + `evict_idle`）；`tests/loopback.rs` 本地 HTTP mock 全链路（Test/Info/Cmd/FileWrite/FileRead/FileList/FileDelete + TTL 驱逐） |
| `crates/ws-generator` | ✅ | `render_template`（`{{var}}` + `__GLUTTON_*__` 映射 + 未解析占位符检测）、`patch_java_class_utf8`（常量池解析/原位替换/超长报错）、`patch_dotnet_utf16`、`patch_node_utf8`、`ShellProcessor` trait + `NoneProcessor`（其余处理器 P1）、`GeneratorService`（模板注册、文本渲染、按魔数分派补丁） |
| `crates/ws-cli` | ✅ | `ws pack info`、`ws pack extract --machine-code … --out …`（离线解密 glutton config.bin 并落盘 manifest）、`ws gen render`、`ws gen patch`、`ws storage init` |

## 验收命令

```powershell
cd D:\tool\ws-next
powershell -ExecutionPolicy Bypass -File .\scripts\check.ps1
# 或手动：
$env:PATH = "D:\work\tools\w64devkit\w64devkit\bin;C:\Users\nox\.cargo\bin;$env:PATH"
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## P1 已完成（2026-12-20 第二轮）

| 模块 | 内容 |
| :--- | :--- |
| `ws-core::blockcipher` | `md5_hex`、AES-ECB/CBC（PKCS#7，AES-128/256，NIST 向量测试） |
| `ws-codec::gsl5` | GSL5 兼容 codec 13 个：`java_aes_base64`（AES-ECB）、`nodejs_aes_base64`（AES-ECB）、`csharp_aes_base64`/`netcore_aes_base64`（AES-CBC, IV=key）、`java_gzip`/`csharp_gzip`（加轮密钥+gzip）、`java_xor_image`/`csharp_xor_image`/`asmx_xor_image`（SOAP 模板）、`asp_base64`、`php_xor_base64`、`php_aes_xor_base64`（AES/XOR 回退）、`nodejs_rc2_hex`（rc2 crate）——密钥派生 `md5(secretKey)[..16]`、响应标记 `md5(pass+key)` 上下半区 |
| `ws-codec::chain` | 链步骤 `raw/base64/hex/url/xor/aes128/aes256/pngidat/gifdata/pdfstream`；`parse_chain("aes128->hex")`；PNG-IDAT 全 PNG 容器（zlib+CRC）、GIF89a 手写 LZW 编解码、PDF FlateDecode 流 |
| `ws-codec::c2profile` | GSL5 `.profile` 子集解析（request/response 模板、header/cookie/query/form、`@@@CHANNEL` 通道、start/end append、encryption chain、staticVars keys）→ `C2Profile::build_request/extract_response` + `ProfileCodec`（实现 `TrafficCodec`） |
| `ws-transport::profile` | `ProfileChannel`：请求按 profile 信封化、响应提取 channel 并交给 `ProfileCodec.decode`（回环 E2E 单测） |
| `ws-shell::factory` | `build_session(profile, Option<Arc<C2Profile>>)`：自动选择 codec/channel（C2 profile 用 `ProfileCodec`+`ProfileChannel`）；`Operation` 扩 `Netstat/FileMkdir/ModuleInvoke`，结果扩 `Text/Json` |
| `ws-generator::processor` | 移植 GSL5 处理器 9 个：`jsp_escapes`（`<jsp:root>`/scriptlet/declaration + XML 实体转义）、`jsp_none`、`aspx_unicode`、`aspx_junk`、`csharp_none`、`asp_utf7`、`php_none`、`php_const_include`、`php_const_eval`（内嵌 GSL5 bypass 模板 + SHA-256 密钥 XOR）；`GeneratorService::generate_with_processor` |
| `ws-plugin`（新 crate） | `Plugin` trait + `PluginMeta`（id/category/access_mode/schema/mcp_tools）；`PluginRegistry`（14 个内建插件：diag.echo、diag.sleep(长任务)、sys.info、sys.cmd、net.netstat、file.list/read/write/mkdir/delete/upload_b64、module.invoke、db.query、util.codec）；`TaskManager`（start/poll/cancel/list/evict、输出分页、TTL、取消标志）；`PluginOutput` |
| `ws-storage::import` | `import_gsl5_db`（shell/shellEnv/seting/web_users，read-only 打开，headers 行解析、payload→runtime、c2Profile env 回填）、`import_glutton_db`（servers/settings，`glutton-<id>` 前缀）、`import_c2_profiles_dir`；`WebUserRecord` 仓储（含 GSL5 `pbkdf2$...` 验证） |
| `ws-server`（新 crate） | axum REST（`/api/health`、auth login/logout/me/register/password/users（Argon2id + GSL5 pbkdf2 验证 + token + 角色 admin/operator/viewer）、shells CRUD/test/close/note、cmd/info/netstat、files list/read/download/write/upload/mkdir/delete、plugins list/execute、tasks status/page/cancel/evict、generator templates/register/generate、c2profiles CRUD、settings、audit）+ WebSocket `/ws/events`、`/ws/terminal/{id}` + 内嵌 Web UI（`/`、`/ui`，单文件控制台） |
| `ws-mcp`（新 crate） | MCP JSON-RPC（initialize / notifications / ping / tools/list / tools/call，支持批处理）；Streamable HTTP `POST /mcp`、legacy SSE `GET /sse` + `POST /message`、`/health`、`/config`；工具 = 24 个核心工具（shell.*/plugin.*/task.*/webshell.generate/c2profile.*/settings.get/audit.list）+ 全部插件工具（`sys.cmd` 等，schema 自动加 `shell_id`）；bearer token（常量时间比较）、allowed_hosts/allowed_origins、只读模式拦截 Mutating、响应信封 `{untrusted:true,source,tool,result}`、超长输出截断分页 |
| `ws-cli` | 新增 `ws serve`（REST+WS+WebUI）、`ws mcp`（--token/--read-only/--allowed-host/--allowed-origin）、`ws import gsl5/glutton/profiles`、`ws list codecs/processors/plugins`、`ws gen render --processor` |

## P2 已完成（源码级）

- `apps/ws-desktop`：Tauri 2 桌面壳（`Cargo.toml`/`build.rs`/`tauri.conf.json`/`src/main.rs`）——启动时在 `127.0.0.1:17888` 拉起内嵌 `ws-server`（SQLite 存于 `%APPDATA%\ws-next\data.db`，机器码派生 vault），窗口加载 `webui/index.html`（内嵌控制台，`API_BASE` 指向本地服务）。该 crate 已通过根 `workspace.exclude` 排除，需在装有 VS Build Tools/WiX 的机器上 `cargo tauri build`（当前 GNU 工具链环境未编译它）。
- 内嵌 Web 控制台：`crates/ws-server/static/index.html`（Shell 列表/新建/测试、命令、文件读写、插件执行、任务查看/取消、生成器下载、审计），由 `ws-server` 直接提供，也为桌面端复用。

## 自研运行时协议 WSNP v1（2026-12-20 第三轮，纠正第二轮误用 GSL5/Godzilla 载荷）

参考 glutton 的“loader + 按需模块加载”思路，但**协议、运行时、模块全部新写**，不采用 Godzilla/GSL5 的 `Parameter` 格式，也不内嵌 GSL5 的 class：

- **协议（`crates/ws-shell/src/wsdriver.rs` 文档注释为准）**：UTF-8 JSON 帧，经任意 `TrafficCodec` 加密/伪装后传输
  - `{"v":1,"id":..,"op":"ping"}` → `data:{runtime,version,os,arch,user,hostname,javaVersion,modules}`
  - `{"v":1,"id":..,"op":"load","module":"cmdexec","class":"wsnext.modules.CmdExec","hash":"..","data":"<base64 class>"}`
  - `{"v":1,"id":..,"op":"call","module":"cmdexec","method":"exec","args":{...}}` → 未加载时返回 `{"ok":false,"code":"MODULE_NOT_LOADED","module":"cmdexec"}`，客户端自动 `load` 后重试一次；后续调用复用已加载模块
  - 响应统一 `{"v":1,"id":..,"ok":true,"data":..}` / `{"ok":false,"code","err",..}`
- **`WsDriver`**：`RuntimeDriver` 实现，内建按需加载逻辑与客户端 `loaded` 缓存；`factory::driver_for_runtime` 现在默认返回 `WsDriver`（`JsonDriver` 保留给通用 JSON 端点和回环测试）
- **自研 Java 运行时**（`runtime/java/src/wsnext/`，JDK 1.8 `javac` 编译到 `crates/ws-shell/assets/wsruntime/`，通过 `include_bytes!` 内嵌）：
  - `WsRuntime`（`dispatch(byte[])->byte[]`、`ping/load/call` 分发、自定义 `WsClassLoader.defineClass`、内置极简 JSON 读写、可独立 `main` 跑 NDJSON 便于测试）
  - 模块：`wsnext.modules.CmdExec`（`exec`）、`wsnext.modules.FileMan`（`list/read/write/mkdir/delete`）；模块契约 = `public Object method(Map args)`，返回值需可 JSON 序列化（Map/List/String/Number/Boolean/byte[]→base64）
- **验证**：Rust 侧 mock 通道 E2E（验证 `call → MODULE_NOT_LOADED → load(CAFEBABE/class/hash) → retry` 序列、已加载模块不重复上传、ModuleInvoke、未知模块报错）；`scripts/test_java_runtime.py` 在真实 JVM 上跑通 12 条请求
- 之前误用的 `GodzillaDriver` 与从 GSL5 jar 拷贝的 `assets/java_modules/*.class` 已删除

## 仍未实现 / 已知边界

- 其他语言运行时模块（.NET/Node/PHP/ASP）尚未编写（WSNP 协议语言无关，按同一契约补 loader + 模块类即可）；JSP 生成器模板尚未把 `WsRuntime` 装载流程做成模板（`RUNTIME_CLASSES` 已暴露，供模板层/生成器内嵌）。
- Tunnel（SOCKS/端口转发）与交互式终端 WebSocket 的完整 PTY 流只做到 `/ws/terminal/{id}` 行级命令。
- 模板资源库未随仓库分发（glutton 515 个载荷/模板可用 `ws pack extract` 解出后经 `/api/generator/register` 注册）。
- Tauri 桌面端未在本机编译验证（缺 MSVC/Build Tools）。

## 对设计文档的补充（来自 agy 评审值得吸收的点，已在实现中落实）

- `ShellProfile` 只存配置与凭据，不持有 UI/运行时对象（规避 GSL5 `ShellEntity` 巨石）。
- `SecretBox` 的 AAD 绑定条目 id（`shell id`），防条目替换（同 `entry_id` 作 AAD 思路）。
- 插件/驱动/处理器统一 trait + 注册表，后续新增能力自动被 CLI/CLI 与（P1）REST/MCP/UI 复用。
- 本地回环测试全部 `127.0.0.1:0` 随机端口，不访问外部目标。

## 验证结果（2026-12-20）

- `cargo test --workspace`：**97 个测试全部通过**（ws-core 17 / ws-codec 25 / ws-generator 15 / ws-transport 5 / ws-storage 8 / ws-shell 6 / ws-plugin 7 / ws-server 9 / ws-mcp 5），无失败。
- `scripts/test_java_runtime.py`（本机 JDK 1.8 实跑自研 Java 运行时）：12 条 WSNP v1 请求全部通过（ping / 未加载报 MODULE_NOT_LOADED / load / exec / fileman 写读列删 / BAD_OP）。
- `cargo clippy --workspace --all-targets -- -D warnings`：0 警告。
- `ws pack extract D:\tool\taotie\mcp\config.bin --machine-code 68aabe04c2f547951c778ff27af524a7`：
  **515/515 条目解密成功**，逐个与 `D:\work\glutton_re\payloads_manifest.json` 比对：名称集合一致、size 与 sha256 **0 差异**，明文总字节 16,990,990 —— 证明 `ws-core::assetpack` + `crypto` 与 glutton 容器格式完全兼容。
- `ws storage init`：成功创建并迁移 schema v1。

### 本地构建环境备注（Windows GNU 工具链）

- Rust 通过 rustup 安装在 `C:\Users\nox\.cargo`（`stable-x86_64-pc-windows-gnu`；已加装 `clippy`/`rustfmt` 组件）。
- 链接器：`C:\Users\nox\.cargo\config.toml` 指向 `D:\work\tools\w64devkit\w64devkit\bin\gcc.exe`（w64devkit 2.12.1；补建了空的 `libgcc_eh.a`）。
- crate 源：`config.toml` 已切换 `rsproxy-sparse` 镜像。
- 已知坑：首次编译 proc-macro 时偶发 `LoadLibraryExW failed ... os error 32`（文件被占用），重跑 cargo 即可；`scripts/check.ps1` 里同样建议带上 `-j 4` 并在失败时重试。
