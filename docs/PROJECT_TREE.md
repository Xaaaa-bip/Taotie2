# ws-next 项目目录树（融合 glutton + 哥斯拉 优缺点的重构版蓝图）

> 本文 = **ws-next 本项目**的完整目标目录树 + 每个目录/文件的功能说明。
> 设计方法：先研究两份参考仓库树（`docs/REFERENCE_REPO_TREES.md`：A=glutton 逆向还原树，B=哥斯拉 Godzilla 源码树），取长补短后重新组织。
> 标记：`[有]` = 当前仓库已实现；`[改]` = 现有文件建议拆分/移动/重命名；`[新]` = 需要新建。
> 当前代码状态与测试见 `docs/HANDOFF_ARCHITECTURE.md` / `docs/PROGRESS.md`。

---

## 1. 从两棵树学到什么 & 本树怎么取舍

| 维度 | glutton 的做法（学什么 / 避什么） | 哥斯拉的做法（学什么 / 避什么） | ws-next 新树的做法 |
| :--- | :--- | :--- | :--- |
| 语言/工程 | Rust workspace 分层清晰（application/rules/runtime/traffic/transport/util），原生性能；**避**：只有桌面 GUI，无 headless/API/MCP，资产封在加密 config.bin 里难直接看 | Java 单工程按 `core/` + `shells/` + `util/` 分；**避**：Swing 与核心耦合、`ShellEntity` 巨石、反射扫描 classpath 启动慢、无测试 | Rust workspace 多 crate；核心与 UI/服务端/MCP 完全解耦；一个二进制三种模式（desktop/web/mcp）；资产明文目录 + 可打包成加密容器 |
| 架构抽象 | 只有具体实现，没有清晰 trait 契约；`core/crates/*` 内部按技术分层 | `core/imp/{Cryption,Payload,Plugin,ShellProcessor}` 接口 + 注解自动注册，概念非常清晰 | `traffic/TrafficCodec`、`transport/RequestChannel`、`protocol`（wire 层）、`runtime/RuntimeDriver`、`generator/ShellProcessor`、`plugin/Plugin` 全部 trait + 注册表（学哥斯拉的接口清晰，用 Rust trait 重写） |
| 加密器/流量 | `traffic/src/{json,xor,xor_png*,xor_png_json,xor_png_raw,xor_png_xml}.rs` 按算法一文件；`runtime/src/{crypto,gpak,payload_decrypt}.rs` | `shells/cryptions/<family>/<Name>.java`：按 **payload 家族** 分目录（JavaAes/cshapAes/phpXor/aspXor），每个 cryption 一个类 + 每个家族一个 `Generate.java` + `template/` 资源目录 | `ws-traffic/src/codec/` 按家族分组文件（`glutton/*.rs`、`gsl5/{java,csharp,netcore,nodejs,php,asp}.rs`）+ `chain.rs` + `c2profile.rs`；模板/生成资源进 `assets/templates/` 而不是散在代码目录 |
| 载荷/运行时 | 按 4 语言 + 模块名组织 `.dll/.class/.js`；`loader` + 按需 `loadmodule/invokemodule`（**最优秀的设计**）；模板 `template/server/<lang>/<mode>/decode/*.template` 按“语言×模式×编码”矩阵 | `shells/payloads/<lang>/` + `assets/` ；`payload.classs`/`payload.dll` + `payloadBytes` 动态模块上传（类似） | 采纳 glutton 的 **loader + 按需模块加载**，载荷/模板统一放 `assets/payloads/` 与 `assets/templates/`（按 runtime×mode×codec 矩阵）；协议层独立 `ws-protocol`，驱动层 `ws-runtime` 按 runtime 一文件 |
| 插件/后渗透 | `core/modules/{bof,reflective_dll,interactive_shell,server}` 各自独立 crate/service；前端 Tab 与命令一一对应 | `shells/plugins/{generic,java,cshap,asp,php}/` 按语言 + generic，每个插件带 `assets/` 资源目录；插件元数据驱动 GUI | `ws-plugin/src/builtin/` 按类别分文件（recon/exec/file/cred/privesc/network/module/utility），后续语言专用插件放 `builtin/{java,dotnet,nodejs,php}/`；插件声明 `PluginMeta{schema,access_mode,mcp_tools}` 一份元数据驱动桌面表单/REST/MCP |
| 存储/配置 | 强类型 SQLite 仓储（`adapters/sqlite/{migrations,repositories}`）+ 历史旧库导入 | `Db.java` 千万能静态类 + 手写 SQL 字符串 | `ws-storage`（schema/仓储/只读导入器）保持；配置/旧库导入规则按 glutton `server.rs` 校验规则（`ws-core::model::validate()`） |
| 传输 | `transport/src/http.rs` 单文件全包代理/cookie/解析 | `util/http/{Http,HttpResponse,OkHttpHttpResponse,Parameter,ReqParameter}`；Parameter 线格式独立 | `ws-transport` 管连接（PlainHttpChannel/ProfileChannel）；**线格式（Java 序列化/Parameter/JSON）移到 `ws-protocol`**，传输不认识协议（哥斯拉把 Parameter 放在 util/http 下太混） |
| 会话 | `application/services/{session_service,interactive_shell_service,transfer_service,...}` 按业务域拆文件 | `core.shell.ShellEntity` 990 行大对象，UI/业务/网络全塞一起 | `ws-shell` 只保留会话模型/客户端/池/工厂；业务操作（cmd/file/db/tunnel）拆到 `ws-shell::ops` 或插件；绝不造巨石对象（`ShellProfile` 纯数据） |
| 前端 | Tauri 多窗口 + Vue3：`windows/`(6 窗口) + `pages/`(17 页) + `pages/server-manager/`(17 Tab) + `components/services/stores` 命名清晰，按窗口拆分很好 | Swing 一堆 dialog 混在 `core/ui` | 桌面端完整采纳 glutton 的 **windows/pages/pages\server-manager/components/services/stores** 结构 + 参考哥斯拉功能 Tab 命名（终端/文件/数据库/插件/隧道/审计）；Web 控制台共享同一套前端构建（双适配器） |
| 服务端/API | 无 | 无（GSL5 有 `core/web/api/*`，按资源一文件） | `ws-server/src/routes/` 按资源一文件（auth/shells/ops/files/plugins/tasks/generator/c2profiles/settings/audit/tunnels）+ `ws/` + `tunnels`；`ws-mcp` 独立 crate |
| 优缺点总结 | **优点**：Rust 工程分层、加密资产包、流量编码矩阵、按需模块加载、Tauri 多窗口前端组织、模块化业务 service。**缺点**：缺少协议抽象、无自动化/无 MCP、资产不透明、强绑定云端授权 | **优点**：接口/注解注册模型清晰、加密器按家族组织、模板资源与代码同构、多语言 payload+插件生态、C2Profile、ShellProcessor；**缺点**：Swing 巨石耦合、启动慢、无测试、无 Rust 式类型约束、线格式与 HTTP 混在 util | 见上：**“接口清晰（哥斯拉）+ 工程分层（glutton）+ 按需加载（glutton）+ 资产目录化 + 多模式（GSL5/glutton 融合）”** |

---

## 2. 顶层目录树总览

```text
D:\tool\ws-next\
├── Cargo.toml                        # [有] workspace（10 member + exclude apps/ws-desktop）；统一依赖版本
├── Cargo.lock                        # [有]
├── .gitignore                        # [有]
├── rust-toolchain.toml               # [新] 锁定 stable 与组件（也可不建）
├── README.md                         # [新] 项目简介/构建/三种模式启动命令
├── docs\                             # [有] 设计/交接文档（见 §7 文档清单）
├── scripts\                          # [有] check.ps1、test_java_runtime.py；[新] build-assets.ps1、test_e2e.py
├── assets\                           # [新] ★统一资产目录（替代散落的 include_bytes / 外部 jar）
│   ├── payloads\                     #   运行时载荷（glutton 515 解包 + 自研）
│   ├── templates\                    #   服务端模板矩阵
│   ├── runtime\                      #   各语言运行时源码 + 编译产物
│   ├── schemas\                      #   JSON Schema（配置/插件/assetpack manifest 校验）
│   └── fonts\                        #   前端字体（思源黑体 WOFF2）
├── crates\                           # Rust workspace 业务 crate（10 个）
│   ├── ws-core\                      # [有] 零 I/O 基础：model/error/crypto/blockcipher/encoding/assetpack
│   ├── ws-traffic\                   # [改] 原 ws-codec：流量编码器 + chain + c2profile（保留 crate 名 ws-codec 亦可）
│   ├── ws-transport\                 # [有] HTTP 通道（PlainHttpChannel/ProfileChannel）
│   ├── ws-protocol\                  # [新] ★线协议层：Java 序列化、glutton loader/module 帧、WSNP、Parameter（与传输解耦）
│   ├── ws-runtime\                   # [新] ★运行时驱动层：GluttonDriver/Java 等 + WsnDriver + JsonDriver + 驱动注册
│   ├── ws-shell\                     # [改] 会话/池/客户端/Operation/工厂（Driver 移到 ws-runtime）
│   ├── ws-generator\                 # [改] 模板渲染/二进制修补/处理器/混淆（processor 按语言拆文件）
│   ├── ws-storage\                   # [有] SQLite + 导入器
│   ├── ws-plugin\                    # [改] 插件契约/任务/内建插件（builtin 拆文件/按类目）
│   ├── ws-server\                    # [改] axum REST/WS/WebUI（routes 按资源拆文件 + tunnels）
│   ├── ws-mcp\                       # [有] MCP 网关
│   └── ws-cli\                       # [有] `ws` 命令行
├── apps\ws-desktop\                  # [改] Tauri2 桌面端（workspace.exclude）
│   ├── src-tauri\                    #   Rust 胶水：commands/adapters/services/windows（仿 glutton）
│   └── frontend\                     #   Vue3 前端（原 webui 单文件 → 正式工程；windows/pages/server-manager/...）
└── tests\                            # [新] 工作区级集成测试与 fixtures（本地 mock 全链路）
```

---

## 3. crates 详细目录树（逐文件功能）

### 3.1 `crates\ws-core\` [有，保持]
```text
crates\ws-core\
├── Cargo.toml
└── src\
    ├── lib.rs                      # 模块导出 + Result/WsError
    ├── error.rs                    # WsError（Io/Json/Crypto/AssetPack/Validation/Encoding/Codec/Transport/Storage/Session/Generator/NotFound）
    ├── model.rs                    # RuntimeKind/ServerMode/TextEncoding/ShellAuth/ProxyConfig/Timeouts/ChunkConfig/ShellProfile + validate()
    ├── crypto.rs                   # sha256/hkdf_sha256/aes256_gcm_*/machine_code_*/derive_*_key/SecretBox
    ├── blockcipher.rs              # md5_hex；aes_ecb_*/aes_cbc_*（PKCS7）
    ├── encoding.rs                 # base64/hex/文本编码(UTF-8/GBK/Auto BOM)/take_base64_from
    └── assetpack.rs                # GOFF v1 + GPAK v1 解析/构建/逐条解密；[新] pack builder 支持多包（payload-pack/template-pack）
```

### 3.2 `crates\ws-traffic\`（现 `ws-codec`，建议更名或保留 `ws-codec` 名）
> 学哥斯拉 `shells/cryptions/<family>/`：按**家族**分文件；学 glutton `traffic/src/*.rs`：算法一文件。c2profile 从 codec 里独立出来。

```text
crates\ws-traffic\            （现 crates\ws-codec，改名可选）
├── Cargo.toml
└── src\
    ├── lib.rs                  # 导出
    ├── context.rs              # CodecContext{key,bind_key}、TrafficCodec trait、注册表入口
    ├── registry.rs             # [改自 traffic.rs 末尾] all_codecs/canonical_name/find_codec/codec_names + 别名表
    ├── codec\
    │   ├── mod.rs              # 公共辅助：xor_cycle/gzip/gunzip/form_urlencode/json_wrap/json_unwrap
    │   ├── glutton\
    │   │   ├── mod.rs
    │   │   ├── xor.rs              # xor
    │   │   ├── xor_png.rs          # xor_png（PNG 像素 + FF 88 00 后缀；xor_png_encode_image/decode_image 共用）
    │   │   ├── json.rs             # json
    │   │   ├── xor_png_json.rs     # xor_png_json
    │   │   ├── xor_png_raw.rs      # xor_png_raw
    │   │   └── xor_png_xml.rs      # xor_png_xml
    │   └── gsl5\
    │       ├── mod.rs          # [改自 gsl5.rs] 公共：secret_key_x/markers_*/pass_param/extract_b64_body/add_key_cycle
    │       ├── java.rs             # java_aes_base64、java_gzip、java_xor_image
    │       ├── csharp.rs           # csharp_aes_base64、csharp_gzip、csharp_xor_image、asmx_xor_image
    │       ├── netcore.rs          # netcore_aes_base64
    │       ├── nodejs.rs           # nodejs_aes_base64、nodejs_rc2_hex
    │       ├── asp.rs              # asp_base64
    │       └── php.rs              # php_xor_base64、php_aes_xor_base64
    ├── chain.rs                # [有] ChainStep/ChainKeys/parse_chain/apply_encode/decode + pngidat/gifdata/pdfstream 容器
    └── c2profile.rs            # [有] C2Profile(yaml 子集)/build_request/extract_response/ProfileCodec
```

### 3.3 `crates\ws-transport\` [有，保持]
```text
crates\ws-transport\src\
├── lib.rs        # RawRequest/RawResponse/RequestChannel trait/HttpClientConfig/proxy_url/assemble_body/resolve_rand_path/PlainHttpChannel
└── profile.rs    # ProfileChannel（profile 信封 → inner PlainHttpChannel → extract_response）
```

### 3.4 `crates\ws-protocol\` ★新（线协议层，学 glutton「loader 协议」+ 哥斯拉「Parameter」，与传输解耦）
```text
crates\ws-protocol\
├── Cargo.toml
└── src\
    ├── lib.rs
    ├── javaser.rs              # [新] 最小 Java Object 序列化读写（HashMap/LinkedHashMap/ArrayList/String/byte[]/Integer/Long/Boolean/引用/handle）
    │                           #      规格与真样本见 docs/HANDOFF_ARCHITECTURE.md §6.3.5 与 D:\work\glutton_re\decompiled_java\javaser_samples.txt
    ├── glutton\
    │   ├── mod.rs              # glutton loader/dispatch 协议编解码：
    │   │                       #   请求体 {"<bind_key>":"<b64(gzip(xor(crypto_key, java_ser(HashMap))))>"}
    │   │                       #   响应体 {"message":"<伪装修饰>","result":"<b64..."}
    │   ├── envelope.rs         # bind_key/crypto_key/xor+gzip+base64+JSON 包壳 编/解码
    │   ├── command.rs          # 命令对象构造：loadmodule{op,moduleName,implClassName,classMap}/invokemodule{op,moduleName,action,args}/listmodules
    │   └── result.rs           # 响应结果 JValue → 统一 RResult（Map/List/Bytes/Int/Long/Bool/String/err）
    ├── wsnp.rs                 # [新]（现有 WSNP v1 的协议编解码：ping/load/call 的 JSON 帧构造/解析；从 wsdriver.rs 抽出来）
    ├── gsl5_parameter.rs       # [新/可选] 哥斯拉/GSL5 Parameter 线格式（key|type|u32len|data）——用于兼容导入的 GSL5 shell
    └── json_wire.rs            # [新/可选] 通用 JSON Operation 协议（现 JsonDriver 的编解码）
```

### 3.5 `crates\ws-runtime\` ★新（运行时驱动层：学 glutton `crates/runtime` + 哥斯拉 `shells/payloads/java|.NET|node` 按运行时一文件）
```text
crates\ws-runtime\
├── Cargo.toml
└── src\
    ├── lib.rs                  # [新] 导出 RuntimeDriver trait、driver_for_runtime、各驱动
    ├── operation.rs            # [移自 ws-shell] Operation/OperationResult/BasicInfo/FileEntry
    ├── traits.rs               # [移自 ws-shell/driver.rs] RuntimeDriver trait
    ├── registry.rs             # [新] 驱动注册表：按 ShellProfile.payload/runtime/cryption 选择驱动（glutton / wsnp / json / future）
    ├── glutton\
    │   ├── mod.rs              # [新] GluttonDriver：按需 loadmodule + invokemodule；已加载缓存；错误响应(空体/err map)处理
    │   ├── assets.rs           # [新] 从 assets/payloads/<runtime>/ 读取 loader/modules（include_dir 或 include_bytes!），module→class 名映射
    │   ├── java.rs             # [新] Java 运行时映射：info.basic/ping、cmdexec.exec、filemanager.{list,read,write,mkdir,delete,...}
    │   ├── net_framework.rs    # [新] .NET Framework payload.dll 驱动映射（同协议：methodName 直发/按需 payloadBytes）
    │   ├── net_core.rs         # [新] .NET Core payload_core.dll
    │   └── nodejs.rs           # [新] Node.js loader.js/modules.js
    ├── wsnp\
    │   └── mod.rs              # [改自 ws-shell/wsdriver.rs] WsDriver（自研协议，保留给 assets/runtime/java/wsnext 模板）
    └── json_driver.rs          # [移自 ws-shell/driver.rs] JsonDriver（回环测试/通用 JSON 端点）
```

### 3.6 `crates\ws-shell\` [改]（会话/池/客户端/工厂）
```text
crates\ws-shell\src\
├── lib.rs              # 导出 ShellClient/ShellSession/SessionManager/build_session + RuntimeDriver 等 re-export
├── client.rs           # ShellClient（codec + channel + 装配 req_left/req_right + roundtrip）
├── session.rs          # ShellSession（init 锁 + BasicInfo 缓存）、SessionManager（DashMap + TTL 驱逐）
├── factory.rs          # build_session(profile, Option<C2Profile>)（ProfileCodec+ProfileChannel 或 cryption+PlainHttpChannel；driver 来自 ws-runtime::registry）
├── ops\                # [新] 业务操作封装（学 glutton application/services/* 按域分文件）
│   ├── mod.rs
│   ├── file_ops.rs     #   文件列/读/写/删/改/分块上传下载（多次 FileWrite/Read 编排）
│   ├── shell_ops.rs    #   test/info/cmd/netstat 高频组合
│   └── tunnel_ops.rs   #   隧道会话字节收发（基于 ModuleInvoke/Operation 扩展）
└── tests\loopback.rs   # [有] 本地 mock HTTP + JsonDriver E2E
```

### 3.7 `crates\ws-generator\` [改]（学哥斯拉 `shellprocessor/` + glutton `obfuscate/`、`payload/generate.rs` 分文件）
```text
crates\ws-generator\src\
├── lib.rs
├── template.rs         # [有] {{var}}/__GLUTTON_*__ 渲染 + 未解析占位符检测
├── patch\              # [改自 patch.rs] 按语言分文件
│   ├── mod.rs
│   ├── java.rs         #   patch_java_class_utf8（常量池）
│   ├── dotnet.rs       #   patch_dotnet_utf16（#US 堆）
│   └── nodejs.rs       #   patch_node_utf8
├── processor\          # [改自 processor.rs] 按语言分文件（对应哥斯拉 core/shellprocessor/jspescapes、jspunicode…）
│   ├── mod.rs          #   [新] ShellProcessor trait + 注册表 processor_names/find_processor/processors_for_extension
│   ├── jsp.rs          #   jsp_escapes / jsp_none（process_jsp_escapes）
│   ├── aspx.rs         #   aspx_unicode / aspx_junk / csharp_none
│   ├── asp.rs          #   asp_utf7
│   └── php.rs          #   php_none / php_const_include / php_const_eval
├── obfuscate\          # [新] 学 glutton runtime/obfuscate：java/net_framework/nodejs 代码混淆（模板生成阶段）
│   ├── mod.rs
│   ├── java.rs
│   ├── net_framework.rs
│   └── nodejs.rs
├── loader_pack.rs      # [新] 把 assets/runtime/<lang> 的 loader 类编译/打包为模板占位符（如 Java loader base64 注入模板）
└── generator.rs        # [有] GeneratorService（模板注册/渲染/按魔数分派修补/processor）
```

### 3.8 `crates\ws-storage\` [有，保持]
```text
crates\ws-storage\src\
├── lib.rs / store.rs / import.rs
# 建议 [新]：repos\ 拆文件（shell_repo.rs/settings_repo.rs/c2profile_repo.rs/user_repo.rs/audit_repo.rs），import\ 拆（gsl5.rs/glutton.rs）——可选
```

### 3.9 `crates\ws-plugin\` [改]（学哥斯拉 `shells/plugins/{generic,java,cshap,asp,php}` 分类 + glutton `core/modules/*`）
```text
crates\ws-plugin\src\
├── lib.rs
├── registry.rs         # [有] Plugin trait/PluginMeta/PluginOutput/PluginCtx/PluginRegistry/invoke
├── task.rs             # [有] TaskManager/TaskHandle/分页
└── builtin\            # [改自 builtin.rs 拆文件]
    ├── mod.rs          #   builtin_plugins() 汇总
    ├── system.rs       #   sys.info / sys.cmd / net.netstat / diag.echo / diag.sleep
    ├── file.rs         #   file.list/read/write/mkdir/delete/upload_b64
    ├── database.rs     #   db.query
    ├── module.rs       #   module.invoke
    ├── utility.rs      #   util.codec
    └── (后续按运行时扩展)
        ├── java\       # [新] 参考哥斯拉 shells/plugins/java（NewCmd/Mimikatz/ShellcodeLoader/Suo5V2MemShell/BypassRasp…）
        ├── dotnet\     # [新] 参考 cshap/{NewCmd,Mimikatz,EfsPotato,BypassRasp…}
        ├── nodejs\     # [新]
        └── network\    # [新] PortScan/SocksProxy/PortForward
```

### 3.10 `crates\ws-server\` [改]（学 GSL5 `core/web/api/*` 按资源一文件 + glutton application/service 分层）
```text
crates\ws-server\src\
├── lib.rs              # ServerConfig/build_state/serve
├── state.rs            # AppState/ApiError/Actor/EventMessage/public_profile/req_str
├── auth.rs             # Argon2id + GSL5 pbkdf2 + token + roles
├── routes\
│   ├── mod.rs          # build_router 汇总各 sub-router
│   ├── ui.rs           # GET /、/ui 内嵌/静态前端
│   ├── health.rs       # GET /api/health
│   ├── auth.rs         # /api/auth/{login,logout,me,register,password,users}
│   ├── shells.rs       # /api/shells CRUD/test/close/note
│   ├── ops.rs          # /api/shells/{id}/cmd|info|netstat
│   ├── files.rs        # /api/shells/{id}/files*
│   ├── plugins.rs      # /api/plugins、/api/shells/{id}/plugins/{plugin}/execute
│   ├── tasks.rs        # /api/tasks*
│   ├── generator.rs    # /api/generator/*、/api/webshell/generate
│   ├── c2profiles.rs   # /api/c2profiles*
│   ├── settings.rs     # /api/settings/{key}
│   ├── audit.rs        # /api/audit
│   └── tunnels.rs      # [新] /api/tunnels/{start,stop,list}（SOCKS5/端口转发）
├── ws\
│   ├── mod.rs
│   ├── events.rs       # /ws/events
│   └── terminal.rs     # /ws/terminal/{id}（升级为 PTY 流：stdin/stdout 帧 + resize 事件）
├── tunnels\            # [新] TunnelManager：本地 SOCKS5/端口转发监听 ↔ session 隧道收发
│   ├── mod.rs
│   ├── socks5.rs
│   └── forward.rs
└── static\index.html   # [改] 过渡期保留；正式版由 frontend 构建产物替换（ServeDir 挂载）
```

### 3.11 `crates\ws-mcp\` [有，保持；可选拆分]
```text
crates\ws-mcp\src\
├── lib.rs        # McpContext/McpConfig/JSON-RPC/HTTP handlers(/mcp /sse /message /health /config)
└── tools.rs      # core_tools/list_tools/call_tool；[可选改] tools\ 拆 core.rs/plugin.rs/task.rs…
```

### 3.12 `crates\ws-cli\` [有，保持]
```text
crates\ws-cli\src\main.rs   # ws pack/gen/storage/import/serve/mcp/list
# 建议 [新] 子命令模块化：commands\{pack.rs,gen.rs,import.rs,serve.rs,mcp.rs,list.rs}（当 main.rs 超过 ~600 行再拆）
```

---

## 4. `assets\` 详细目录树 ★新（学 glutton 载荷组织 + 哥斯拉 cryption template 同构）

```text
assets\
├── payloads\                          # 运行时载荷（glutton config.bin 515 解包 + 自研）
│   ├── java\
│   │   ├── loader\{json,xor,xor_png,xor_png_json,xor_png_raw}\loader.class     # glutton 初始 loader（模板 decode 后 load）
│   │   ├── modules\{info,cmdexec,filemanager,database,coderunner,jvm_process,taskmanager_win_x64,taskmanager_win_x86,taskmanager_linux,tcp_proxy,memoryspider}.class
│   │   ├── bof_x64.class / bof_x86.class / reflective_dll_x64.class / reflective_dll_x86.class
│   │   ├── plugin\{interactive_shell,zip}.class
│   │   ├── memshell\{integra,mini\{json,xor,xor_png,xor_png_json,xor_png_raw,xor_png_xml}}\<26 容器>.class
│   │   ├── bof\<17 组>\*.{x64,x86}.o   #（nanodump 另含 exe）
│   │   └── native\<9 组>\*_{x64,x86}.dll
│   ├── net_framework\ {loader\*/loader.dll, modules\*.dll, only\*.dll, bof\*, native\*, plugin\*}
│   ├── net_core\      {loader\*/loader.dll, modules\*.dll, bof\*, native\*, plugin\*}
│   ├── nodejs\        {loader\*/loader.js, modules\*.js, memshell\*, bof\*, native\*, plugin\*}
│   ├── lib\           {java\commons-compress-1.12.jar, net_core\*.dll, net_framework\*.dll}
│   ├── stub32.bin / stub64.bin
│   ├── process_windows.csv / process_linux.csv
│   └── manifest.json                 # 条目清单（名称/大小/sha256/类型/所属 runtime/模块动作），构建期用于校验
├── templates\                        # 服务端模板矩阵（按 runtime × server_mode × codec，学 glutton template/server）
│   ├── java\
│   │   ├── mini\{server.jsp,server.jspx} + mini\decode\{json,xor,xor_png,xor_png_json,xor_png_raw,xor_png_xml}.template
│   │   ├── compatible_mini\{server.jsp,server.jspx} + compatible_mini\decode\{...}.template
│   │   └── integra\{server.jsp,server.jspx}
│   ├── net_core\{mini\{server.cshtml}+mini\decode\*, integra\{server.cshtml,shell.cshtml,memshell\RequestDelegate.cs}, Nlog\server.cs}
│   ├── net_framework\{mini\{server.ashx,server.asmx,server.aspx,server.soap}+decode\*, integra\{...}}
│   └── nodejs\{mini\server.html + decode\*}
├── runtime\                          # 运行时源码与编译产物（自研 WSNP 运行时；可放 glutton Java 模块反编译源作参考）
│   ├── java\
│   │   ├── src\wsnext\{WsRuntime.java, modules\{CmdExec.java, FileMan.java}}      # 自研 WSNP v1 运行时（javac 1.8 可编）
│   │   └── classes\wsnext\{WsRuntime*.class, modules\{CmdExec.class, FileMan.class}}   # 编译产物（构建脚本生成）
│   └── (未来) dotnet\ / nodejs\ / php\ / asp\
├── schemas\                          # [新] JSON Schema：assetpack manifest、config.yaml、plugin schema 约定、MCP tool 定义
├── fonts\source-han-sans-sc\         # 前端中文字体 WOFF2（Regular/Medium/Bold）
└── config.yaml.example               # [新] 统一配置样例（server/auth/mcp/mcp 只读/allowed_hosts/limits…，参考 GSL5 config.yaml.example）
```

> 资产打包：构建脚本 `scripts/build-assets.ps1`（[新]）把 `assets/payloads` + `assets/templates` 打成 ws-next 自己的 **GPAK/AssetPack**（复用 `ws-core::assetpack::build_asset_pack`），运行时由 `ws-core::assetpack` 按需读取/解密；明文目录保留用于开发调试。

---

## 5. `apps\ws-desktop\` 详细目录树 [改]（完全采纳 glutton 的前端窗口/页面/Tab 组织）

```text
apps\ws-desktop\
├── src-tauri\
│   ├── Cargo.toml / build.rs / tauri.conf.json / icons\
│   └── src\
│       ├── main.rs                   # 启动内嵌 ws-server（127.0.0.1:17888，数据目录 %APPDATA%\ws-next\data.db）+ tauri Builder
│       ├── lib.rs                    # [新] Tauri Builder、plugin 注册、invoke_handler 总装配（仿 glutton tauri/src-tauri/src/lib.rs）
│       ├── commands\                 # [新] #[tauri::command] 薄转发层（按域分文件，业务全在 core services）
│       │   ├── mod.rs
│       │   ├── server.rs             #   list/get/save_server、delete_server、test/connect、generate preview/memshell
│       │   ├── shell.rs              #   会话操作：cmd/info/netstat/open/close/note
│       │   ├── files.rs              #   文件列表/读写/上传下载进度/cancel（参照 glutton file_transfer.rs）
│       │   ├── plugins.rs            #   插件列表/执行/任务 start/poll/cancel
│       │   ├── generator.rs          #   模板列表/生成/处理器选择
│       │   ├── c2profile.rs          #   C2Profile 管理
│       │   ├── auth.rs / settings.rs / window.rs / clipboard.rs / audit.rs / tunnels.rs
│       ├── adapters\sqlite\          # [新]（或直接复用 ws-storage 的 rusqlite 仓储）：migrations.rs/settings.rs/shell_repo.rs
│       ├── services\
│       │   ├── windowing\{mod.rs,ownership.rs,payload.rs}   # 多窗口归属/初始化 payload 注入（window.__WS_INIT__）
│       │   ├── auth\{state.rs,asset_handler.rs}             # 本地授权/资产解密
│       │   └── mappers.rs                                   # DTO 转换
│       └── state.rs                  # 桌面端共享 AppState（复用 ws-server::AppState）
├── frontend\                         # [新] Vue3 + Vite + Element Plus + AG Grid + CodeMirror 6 正式工程（替代单文件 webui）
│   ├── package.json / vite.config.ts / tsconfig.json / index.html / auth.html / manager.html / generator.html / editor.html / dialog.html / utility.html
│   └── src\
│       ├── main.ts / App.vue
│       ├── windows\                  # 6 个窗口根组件（同 glutton）
│       │   ├── MainWindowApp.vue / ManagerWindowApp.vue / GeneratorWindowApp.vue
│       │   ├── EditorWindowApp.vue / DialogWindowApp.vue / UtilityWindowApp.vue
│       ├── pages\                    # 业务页面（学 glutton pages/ + 融合 GSL5 Web 视图）
│       │   ├── ServerFormPage.vue / ServerTestPage.vue / ServerConnectPage.vue / ServerManagerPage.vue
│       │   ├── ServerGeneratorPage.vue / MemshellGeneratorPage.vue / MemshellInjectorTab? (Tab 在 server-manager 下)
│       │   ├── FileTransferPage.vue / FilePickerPage.vue / FileActionPage.vue
│       │   ├── DatabaseConfigPage.vue / MessageBoxPage.vue / SettingsPage.vue / AboutPage.vue
│       │   ├── ZipCompressTaskPage.vue / ZipViewerPage.vue / InteractiveShellSettingsPage.vue / PortForwardLogPage.vue
│       │   ├── C2ProfileManagePage.vue        # [新] C2Profile 管理（来自 GSL5 C2ProfileManageView）
│       │   ├── McpManagePage.vue              # [新] MCP 工具/令牌/只读状态管理（来自 GSL5 McpManageView）
│       │   └── AuditTasksPage.vue             # [新] 审计/任务中心（来自 GSL5 AuditTasksView）
│       ├── pages\server-manager\     # 目标工作台 Tab（glutton 17 Tab + GSL5 融合项）
│       │   ├── BaseInfoTab.vue / CmdExecTab.vue / FileManagerTab.vue / TaskManagerTab.vue
│       │   ├── BofLoaderTab.vue / ReflectiveDllTab.vue / CSharpToolsTab.vue / JavaToolsTab.vue / CodeRunnerTab.vue
│       │   ├── DatabaseTab.vue / MemorySpiderTab.vue / MemshellInjectorTab.vue / PluginTab.vue
│       │   ├── NetworkTab.vue / PortForwardTab.vue / RepeaterTab.vue / JvmChildProcessTab.vue
│       │   ├── InteractiveShellTab.vue        # [新] 独立交互式终端 Tab（glutton 放在 CmdExecTab 内，可拆）
│       │   ├── TunnelsTab.vue                 # [新] SOCKS5/端口转发/反向隧道
│       │   └── AuditTab.vue                   # [新] 该 shell 操作审计
│       ├── components\               # WindowShell / AppEmptyState / AppInstanceTabs / AppLogPanel / SystemContextMenu / TokenManagerPanel /
│       │                            # PluginDynamicForm（按 PluginMeta.schema 渲染表单）/ TaskDrawer / CodeEditor / FileIcon / Terminal
│       ├── services\                 # 双适配器：ipc.ts（Tauri invoke）/ http.ts（REST+WS）→ 统一 ControlClient；events.ts；tasks.ts；plugins.ts
│       ├── stores\                   # pinia：shellStore / taskStore / pluginStore / windowStore / authStore / settingsStore
│       ├── types\                    # TS 类型：ShellProfile/OperationResult/PluginMeta/TaskStatus/...（与 Rust serde 对齐）
│       └── assets\fonts\source-han-sans-sc\   # 字体（从 assets/fonts 复制/构建引入）
└── webui\index.html                  # [有] 过渡单文件控制台（保留作为最小 Web UI；正式版由 frontend 构建到 ws-server/static）
```

---

## 6. `tests\` 与 `scripts\`

```text
tests\                                 # [新] 工作区级测试（fixtures + e2e）
├── fixtures\                         #   测试用模板/class/序列化样本（引用 assets/ 小样本；javaser_samples.json）
├── mock_runtime\                     #   本地 mock 运行时服务器（Rust，回放 glutton 协议）
└── e2e_flow.rs                       #   CLI/Server/MCP 全链路：创建 shell→mock 测试→cmd→文件→插件→任务→生成→审计
scripts\
├── check.ps1                         # [有] fmt/clippy/test 门禁
├── test_java_runtime.py              # [有] 自研 WSNP Java 运行时冒烟（12 请求）
├── build-assets.ps1                  # [新] 把 assets/payloads+templates 打成 AssetPack；编译 runtime/java 源到 classes
├── test_glutton_protocol.py          # [新] 用本机 JDK 跑 glutton loader.java + 模块做 Java 序列化协议真机互操作
└── build-frontend.ps1                # [新] 构建 Vue3 前端并输出到 ws-server/static（或 apps/ws-desktop 打包）
```

---

## 7. `docs\` 文档清单

```text
docs\
├── COMPARISON.md                     # glutton vs GSL5 对比 + 整合决策
├── ARCHITECTURE.md                   # 初版架构设计
├── ROADMAP.md                        # P0/P1/P2 路线图
├── PROGRESS.md                       # 实现进度与验证流水
├── HANDOFF_ARCHITECTURE.md           # 交接规格书：逐 crate/文件/协议/接口 + GluttonDriver 规格
├── REFERENCE_REPO_TREES.md           # 参考项目目录树：glutton 逆向还原树 + 哥斯拉源码树
└── PROJECT_TREE.md                   # ★本文：融合后的 ws-next 目标目录树
```

---

## 8. 与现状的映射（迁移清单，供实施）

| 现有位置 | 新位置 | 动作 |
| :--- | :--- | :--- |
| `crates/ws-codec/src/{traffic,gsl5,chain,c2profile}.rs` | `crates/ws-traffic/src/{codec/**,chain,c2profile,registry,context}.rs` | 改名可选；按家族拆文件 |
| `crates/ws-shell/src/{operation,driver,factory}.rs` | `ws-runtime/{operation,traits,registry,glutton/*,wsnp,json_driver}.rs` + `ws-shell/factory.rs` 调 `ws-runtime::registry` | 新 crate `ws-runtime`；`Operation`/`OperationResult` 可放 `ws-core::ops` 供双方引用（避免循环依赖：`ws-core ← ws-runtime ← ws-shell`） |
| `crates/ws-shell/src/wsdriver.rs` | `ws-runtime/src/wsnp/mod.rs` + `ws-protocol/src/wsnp.rs`（协议帧构造/解析） | 拆协议与驱动 |
| （无） | `ws-protocol/src/{javaser.rs, glutton/{envelope,command,result}.rs}` | **实现 GluttonDriver 前置**（规格见 HANDOFF §6.3） |
| `crates/ws-shell/assets/wsruntime/**` | `assets/runtime/java/{src,classes}/**` | 迁移；`ws-runtime` 用 `include_bytes!` 或 `include_dir` 指向 `assets/runtime/java/classes` |
| （无，载荷在 `D:\work\glutton_re\payloads`） | `assets/payloads/**` | 复制 515 载荷（含 `payload/java/{loader,cmdexec,info,filemanager,...}`）与 `manifest.json` |
| （模板无内置） | `assets/templates/server/**` | 从 glutton/GSL5 模板复制 51 个 + 新 loader 模板 |
| `crates/ws-generator/src/{patch,processor}.rs` | `ws-generator/src/{patch/*,processor/*,obfuscate/*}.rs` | 按语言拆文件 |
| `crates/ws-plugin/src/builtin.rs` | `ws-plugin/src/builtin/{mod,system,file,database,module,utility}.rs` | 拆分 |
| `crates/ws-server/src/routes.rs`、`ws.rs` | `ws-server/src/routes/{mod,ui,health,auth,shells,ops,files,plugins,tasks,generator,c2profiles,settings,audit,tunnels}.rs`、`ws/{events,terminal}.rs` | 按资源拆文件 |
| `apps/ws-desktop/{src/main.rs, webui/index.html}` | `apps/ws-desktop/{src-tauri/src/**, frontend/**}` | 补 src-tauri commands/windows；前端升级为 Vue3 工程 |
| （无） | `tests/**`、`scripts/build-assets.ps1`、`scripts/test_glutton_protocol.py`、`README.md`、`assets/schemas/**` | 新建 |

**建议实施顺序**：① `ws-protocol`（javaser + glutton 包壳/命令/结果）→ ② `ws-runtime`（GluttonDriver + registry，接入 `assets/payloads`）→ ③ `ws-traffic`/`ws-generator`/`ws-plugin`/`ws-server` 文件级拆分（纯重构，保持测试绿）→ ④ `assets/templates` + 模板加载 → ⑤ tunnels/PTY → ⑥ `apps/ws-desktop/frontend` Vue3 工程 + `ws-server` 托管构建产物。
