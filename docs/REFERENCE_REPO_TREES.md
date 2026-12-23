# 参考项目仓库目录树（glutton 逆向还原树 / 哥斯拉 Godzilla 源码树）

> 配套 `docs/HANDOFF_ARCHITECTURE.md`。本文给出 ws-next 的两个参考实现的**完整源码目录树 + 逐文件功能说明**，供接手实现的 AI 对照参考（不是 ws-next 自己的目录树；ws-next 目录树见 HANDOFF §2）。
>
> - **glutton**：从 `glutton-client.exe` 逆向还原出的工程目录（真实源码路径提取自 `.rdata` 的 `core::panic::Location` 与内嵌 `/.vite/manifest.json`）；同时附从 `config.bin` 解出的运行时载荷/模板资源树。
> - **哥斯拉（Godzilla）**：本机 `D:\tool\gsl\src`（由 `gsl.jar` 经 FernFlower 反编译得到的 Java 源码，143 个文件；经典 Godzilla 系 WebShell 管理器）；并说明 `gsl4` / `gsl5` / `gsl5-web` 几个变体。

---

# Part A — glutton（Rust + Tauri v2 客户端）

恢复依据：`D:\work\glutton_client_analysis_2.md` §2/§3/§8；反编译伪代码 `D:\work\glutton_re\pseudo\`（36 份 / 360 函数 / 83 个 `.rs` 文件）；515 个解密载荷 `D:\work\glutton_re\payloads\`。

> 说明：以下为二进制里保留的真实路径（`core/` 51 个业务文件 + 7 个 vendored 文件，`tauri/src-tauri/src/` 35 个文件；前端 50 个显式入口来自 Vite manifest）。纯类型定义或 `mod.rs` 胶水文件若不含 panic 位置信息则不会出现在字符串中，实际工程文件数略多。

## A.1 顶层 `C:\project\glutton\`

```text
C:\project\glutton\
├── core\                                         # Rust 核心业务 Workspace
├── tauri\                                        # Tauri v2 桌面端工程
└── (C:\Users\nie\...)                            # 构建机用户目录（.cargo/rustup 路径痕迹）
```

## A.2 `core\` —— Rust 核心业务层

```text
core\
├── static\
│   └── payload\
│       └── net_framework\bof_*.dll               # 载荷构建/同步引用路径（运行时打包进 config.bin 加密封装）
├── crates\
│   ├── application\src\                          # [应用服务层] 16 个文件
│   │   ├── common.rs                             #   通用上下文、参数校验与辅助逻辑
│   │   ├── mappers.rs                            #   领域对象 <-> DTO 映射
│   │   ├── types\database.rs                     #   数据库代理类型定义（连接/配置/查询结果等）
│   │   └── services\
│   │       ├── database_proxy.rs                 #   数据库代理：连接管理、驱动检测、数据源/凭据发现、SQL 执行
│   │       ├── interactive_shell_service.rs      #   交互式 Shell 会话调度（打开/提交行/轮询/中断/关闭）
│   │       ├── login_as_service.rs               #   Windows 凭据模拟登录（login_as）上下文管理
│   │       ├── module_service\mod.rs             #   目标端动态模块/插件加载与状态维护（list/is_loaded/install）
│   │       ├── network\http_response.rs          #   HTTP 响应解析（Repeater / Web 操作）
│   │       ├── port_forward.rs                   #   端口转发规则与生命周期管理
│   │       ├── session_service.rs                #   服务端会话核心编排与命令派发（基础信息/进程/模块调用）
│   │       ├── tcp_bridge.rs                     #   TCP 隧道/桥接转发
│   │       ├── token_manager_service.rs          #   Windows Access Token 枚举与提权上下文切换
│   │       ├── transfer_service\
│   │       │   ├── mod.rs                        #   文件传输任务总控（cancel/进度事件）
│   │       │   ├── transfer_download.rs          #   大/小文件分块下载（默认 512 KiB/块）
│   │       │   └── transfer_upload.rs            #   大文件分块上传（默认 512 KiB/块）
│   │       └── web_ops_service.rs                #   基础信息、文件管理、压缩/解压等 Web 操作统一入口
│   ├── rules\src\                                # [规则与配置校验层] 2 个文件
│   │   ├── database.rs                           #   数据库配置/查询计划规则校验
│   │   └── server.rs                             #   目标服务器配置与连接参数校验（runtime/server_mode/algorithm 枚举等）
│   ├── runtime\src\                              # [运行时协议、载荷生成与混淆层] 17 个文件
│   │   ├── client\
│   │   │   ├── mod.rs                            #   运行时客户端入口（按 runtime 构造）
│   │   │   ├── compat_client.rs                  #   兼容模式通信客户端（多语言统一）
│   │   │   ├── flows.rs                          #   握手、初始化与请求流控制
│   │   │   ├── helpers.rs                        #   请求编解码辅助函数
│   │   │   └── session.rs                        #   远端运行时会话状态与密钥上下文
│   │   ├── compat\
│   │   │   ├── dotnet.rs                         #   .NET Framework / .NET Core 兼容适配
│   │   │   └── java.rs                           #   Java / JVM 兼容适配
│   │   ├── obfuscate\
│   │   │   ├── java.rs                           #   Java 载荷字符映射/代码混淆
│   │   │   ├── net_framework.rs                  #   .NET/ASPX Base64+Replace 混淆、ASPX Inherits 模板
│   │   │   └── nodejs.rs                         #   Node.js 载荷混淆
│   │   ├── payload\generate.rs                   #   Loader/内存马占位符修补（Java 常量池 / .NET #US 堆 / Node UTF-8）+ 绑定/加密密钥派生
│   │   ├── payload.rs                            #   运行时模块映射（.dll/.class/.js 名称表、loader、按运行时分发）+ compat 路径
│   │   ├── payload_decrypt.rs                    #   加密载荷解密（HKDF + config.bin 密钥表，名字查 salt）
│   │   ├── server_template.rs                    #   WebShell 模板选择、伪装类名池（ImageHandler/FileService…）、占位符装配
│   │   ├── gpak.rs                               #   自定义 GPAK 容器封包/解析（含 GOFF 头、条目 index/salt/offset/len）
│   │   ├── crypto.rs                             #   会话通信加解密（AES / RSA / XOR）与离线/在线 config 密钥派生
│   │   └── machine_code.rs                       #   本机硬件指纹/机器码采集（wmic UUID + getmac）
│   ├── traffic\src\                              # [HTTP 流量伪装编码器] 6 个文件（TrafficCodec 矩阵）
│   │   ├── json.rs                               #   JSON 封装（gz+base64 {"field":...}）
│   │   ├── xor.rs                                #   纯 XOR 封装
│   │   ├── xor_png.rs                            #   XOR + PNG 像素隐写基础实现（FF 88 00 后缀）
│   │   ├── xor_png_json.rs                       #   XOR + PNG + JSON（data:image/png;base64）
│   │   ├── xor_png_raw.rs                        #   XOR + PNG + form/Raw 变体
│   │   └── xor_png_xml.rs                        #   XOR + PNG + SOAP/XML 变体
│   ├── transport\src\
│   │   └── http.rs                               # [网络传输层] HTTP/HTTPS 传输（reqwest/hyper）、代理、Cookie、报文解析
│   └── util\src\                                 # [底层工具库] 2 个文件
│       ├── pe_to_shellcode.rs                    #   原生 PE（需 .reloc，排除 .NET）转 Shellcode
│       └── text_encoding.rs                      #   多字符集（UTF-8/GBK 等）编解码与 BOM 检测
└── modules\                                      # [独立功能领域模块]，每个是独立 crate
    ├── bof\src\service.rs                        # BOF(COFF) 文件校验、内置预设读取（nanodump/lsass_parse/…）与执行编排、回包解析
    ├── interactive_shell\src\
    │   ├── service.rs                            #   交互式终端会话状态机（PTY 轮询）
    │   └── types.rs                              #   轮询结果/会话类型
    ├── reflective_dll\src\service.rs             # 反射式 DLL 预设（nanodump/potato/rdp/login_as/token_manager…）调度与回包解析
    └── server\src\
        ├── mapper.rs                             #   服务器配置实体 ↔ DTO 映射
        ├── service.rs                            #   服务器配置 CRUD 领域服务
        └── types.rs                              #   服务器配置实体/类型
```

## A.3 `tauri\` —— 前端（Vue 3，源码路径来自 `/.vite/manifest.json`）

```text
tauri\
├── index.html / auth.html / manager.html / generator.html / editor.html / dialog.html / utility.html   # 7 个多窗口入口 HTML
├── src\                                          # [Vue 3 前端源码]（Vite 打包，Element Plus + AG Grid + CodeMirror）
│   ├── windows\                                  # 6 个窗口根组件
│   │   ├── MainWindowApp.vue                     #   主窗口（服务器列表、导航、授权到期/水印状态）
│   │   ├── ManagerWindowApp.vue                  #   目标管理窗口容器（承载 ServerManagerPage）
│   │   ├── GeneratorWindowApp.vue                #   服务端/内存马生成器窗口
│   │   ├── EditorWindowApp.vue                   #   远程文件代码编辑器窗口（CodeMirror）
│   │   ├── DialogWindowApp.vue                   #   模态对话框窗口（表单/选择器/配置/消息框）
│   │   └── UtilityWindowApp.vue                  #   独立弹出工具窗口（日志/传输/压缩任务）
│   ├── pages\                                    # 17 个页面/对话框视图
│   │   ├── AboutPage.vue                         #   关于
│   │   ├── DatabaseConfigPage.vue                #   数据库连接配置表单
│   │   ├── FileActionPage.vue                    #   文件操作确认/属性页
│   │   ├── FilePickerPage.vue                    #   远程目录/文件选择器
│   │   ├── FileTransferPage.vue                  #   大文件上传/下载传输进度管理
│   │   ├── InteractiveShellSettingsPage.vue      #   交互式 Shell 轮询间隔等设置
│   │   ├── MemshellGeneratorPage.vue             #   内存马生成页
│   │   ├── MessageBoxPage.vue                    #   自定义消息框
│   │   ├── PortForwardLogPage.vue                #   端口转发实时日志
│   │   ├── ServerConnectPage.vue                 #   服务器连接进度
│   │   ├── ServerFormPage.vue                    #   新增/编辑目标配置表单
│   │   ├── ServerGeneratorPage.vue               #   WebShell 服务端生成页
│   │   ├── ServerManagerPage.vue                 #   已连目标主工作台（聚合 17 个 Tab）
│   │   ├── ServerTestPage.vue                    #   目标连通性测试
│   │   ├── SettingsPage.vue                      #   全局设置
│   │   ├── ZipCompressTaskPage.vue               #   远程压缩任务
│   │   └── ZipViewerPage.vue                     #   远程 ZIP 内容预览
│   ├── pages\server-manager\                     # 17 个目标操作功能标签页
│   │   ├── BaseInfoTab.vue                       #   目标基础环境信息
│   │   ├── BofLoaderTab.vue                      #   BOF 加载与内置预设执行
│   │   ├── CSharpToolsTab.vue                    #   .NET/C# 后渗透工具（PE 内存执行、Inline SC）
│   │   ├── CmdExecTab.vue                        #   单次命令执行 + 交互式 Shell 终端
│   │   ├── CodeRunnerTab.vue                     #   动态代码/Class 运行器
│   │   ├── DatabaseTab.vue                       #   数据库管理/查询/凭据与数据源发现/表格导出
│   │   ├── FileManagerTab.vue                    #   远程文件管理器
│   │   ├── JavaToolsTab.vue                      #   Java 工具入口（动态挂载 4 个子 Tab）
│   │   ├── JvmChildProcessTab.vue                #   JVM 子进程隔离/管理
│   │   ├── MemorySpiderTab.vue                   #   内存/本地软件凭据爬虫
│   │   ├── MemshellInjectorTab.vue               #   在线内存马注入
│   │   ├── NetworkTab.vue                        #   网络工具入口（Repeater / PortForward）
│   │   ├── PluginTab.vue                         #   远端插件安装与加载状态管理
│   │   ├── PortForwardTab.vue                    #   端口转发规则管理
│   │   ├── ReflectiveDllTab.vue                  #   反射式 DLL 预设与执行
│   │   ├── RepeaterTab.vue                       #   基于代理的 HTTP 请求重放器
│   │   └── TaskManagerTab.vue                    #   远程进程列表与终止
│   ├── components\ & services\ & stores\（打包 Chunk 还原的逻辑模块）
│   │   ├── client / serverStore / serverDefaults / serverTest / serverWindowContext
│   │   ├── webManager / fileTransfer / interactiveShell / database / network / bof / pluginManager
│   │   ├── appWindows / viewRegistry / windowInit / serverToolPopout / useElevatedState / useDragAutoScroll
│   │   ├── WindowShell / AppEmptyState / AppInstanceTabs / AppLogPanel / SystemContextMenu / TokenManagerPanel
│   │   └── clipboard / textEncoding / remotePath / dateTime / fileIcon / editorModes / openMessageBox / constants
│   └── assets\fonts\source-han-sans-sc\          # 思源黑体（Regular/Medium/Bold WOFF2）
└── src-tauri\
    ├── vendor\{tao-0.34.8, wry-0.54.3}\          # 自定义/本地化窗口与 WebView2 运行时依赖
    └── src\                                      # [Tauri 后端胶水层] 35 个文件
        ├── lib.rs                                #   Tauri Builder、插件注册、窗口与 IPC 总装配（invoke_handler 0x1402dc590）
        ├── adapters\sqlite\
        │   ├── migrations.rs                     #   建表/迁移：servers / database_configs / settings
        │   ├── database_config_repository.rs     #   database_configs 仓储
        │   └── settings.rs                       #   settings 键值仓储
        ├── commands\                             # 23 个 Tauri #[tauri::command] 命令文件（143 个 invoke 命令、49 个事件）
        │   ├── auth.rs                           #   auth_submit/submit_cached/submit_offline/get_status/get_cache_info/get_watermark/get_expires_at/exit_app
        │   ├── bof.rs                            #   get_bof_info/inspect_bof_file/pick_local_bof_file/read_builtin_bof_preset/run_bof_file/run_bof_preset
        │   ├── clipboard.rs                      #   read/write_clipboard_text
        │   ├── cmdexec.rs                        #   execute_cmdexec
        │   ├── coderunner.rs                     #   get_coderunner_info/pick_local_class_file/run_coderunner_file
        │   ├── database.rs                       #   数据库配置 CRUD、preview、query plan、detect drivers、discover credentials/datasources、connect/disconnect proxy、execute query/update、export tabular
        │   ├── file_transfer.rs                  #   pick_local_upload/download_file、read_local_upload_file(_info)、start_large_file_upload/download、start_small_file_download、cancel_file_transfer
        │   ├── interactive_shell.rs              #   open/submit_line/poll/interrupt/close/kill_session/list_sessions
        │   ├── jvm_process.rs                    #   get_jvm_process_info/list_jvm_processes/create_jvm_process/stop_jvm_process
        │   ├── local_fs.rs                       #   本地文件选择/读写（write_text_file/write_bytes_file 等）
        │   ├── login_as.rs                       #   prepare/release_login_as_context
        │   ├── memoryspider.rs                   #   run_memory_spider
        │   ├── peexec.rs                         #   execute_pe_ghost/pe_transacted/pe_hollow、execute_inline_sc
        │   ├── plugin.rs                         #   list_server_plugins/is_plugin_loaded/install_plugin
        │   ├── reflective_dll.rs                 #   get_reflective_dll_info/read_builtin_reflective_dll_preset/run_reflective_dll_preset
        │   ├── server.rs                         #   list/get/save/delete_server、prepare/start_prepared_server_test、start_server_connect、generate_server_preview/generate_memshell_preview/inject_memshell
        │   ├── settings.rs                       #   get_setting/set_setting
        │   ├── taskmanager.rs                    #   get_taskmanager_snapshot/kill_taskmanager_process
        │   ├── token_manager.rs                  #   list_token_candidates、prepare/release_token_context、prepare/release_elevated_server_manager
        │   ├── webmanager.rs                     #   webmanager_execute / start_webmanager_execute
        │   ├── window.rs                         #   open/focus/close_owned_windows、close/minimize/toggle_maximize/drag_current_window
        │   └── network\
        │       ├── port_forward.rs               #   start/stop/stop_all/list_port_forward、get_port_forward_logs
        │       └── repeater.rs                   #   tcp_proxy_http_request
        └── services\                             # 桌面端辅助服务（8 个文件）
            ├── auth\
            │   ├── asset_handler.rs              #   前端资源/授权资产实时解密（用 config.bin asset_key）
            │   ├── cloud.rs                      #   云端授权通信（glutton.niestools.com，RSA + session）
            │   └── state.rs                      #   授权状态机（在线/离线缓存/过期/水印）
            ├── windowing\
            │   ├── mod.rs                        #   多窗口服务入口
            │   ├── ownership.rs                  #   父子窗口归属、owned window 生命周期
            │   └── payload.rs                    #   窗口初始化 payload 注入（window.__GLUTTON_WINDOW_INIT__）
            ├── mappers.rs                        #   Tauri 层 DTO 转换
            ├── tabular_export.rs                 #   数据库查询结果表格导出（CSV 等）
            └── network\repeater.rs               #   重放器后端（经 tcp_proxy 发请求并解析响应）
```

## A.4 运行时载荷与资源（`config.bin` 解密后 → `D:\work\glutton_re\payloads\`，515 个条目）

```text
payloads\                                          # GOFF+GPAK 解密落盘（明文 16,990,990 字节；清单 payloads_manifest.json）
├── process_linux.csv / process_windows.csv        # 进程目录（taskmanager 用）
├── stub32.bin / stub64.bin                        # PEB 反射加载 stub（x86/x64，原始二进制）
├── lib\
│   ├── java\commons-compress-1.12.jar             # Java 模块依赖库（TAR/压缩等）
│   ├── net_core\ICSharpCode.SharpZipLib1.4.2.dll  # .NET Core 模块依赖库
│   └── net_framework\ICSharpCode.SharpZipLib0.86.0.dll
├── payload\
│   ├── java\                                      # ── Java 运行时载荷（.class）
│   │   ├── info.class / cmdexec.class / filemanager.class / database.class / coderunner.class / jvm_process.class
│   │   ├── taskmanager_{linux,win_x64,win_x86}.class / tcp_proxy.class / memoryspider.class
│   │   ├── bof_x64.class / bof_x86.class / reflective_dll_x64.class / reflective_dll_x86.class
│   │   ├── loader\{json,xor,xor_png,xor_png_json,xor_png_raw}\loader.class      # 5 种 codec 对应的初始 loader 类
│   │   ├── plugin\{interactive_shell,zip}.class
│   │   ├── memshell\integra\<26 个中间件容器>.class          # bes/glassfish/jetty/resin/tomcat/undertow/weblogic/…（filter/listener/servlet/valve）
│   │   ├── memshell\mini\{json,xor,xor_png,xor_png_json,xor_png_raw,xor_png_xml}\<同上 26 个>.class   # 6 编码 × 26 容器
│   │   ├── bof\{add_user_admin,dcom_potato,inject_inline,inject_process_spawn,ipconfig,kernel_streaming,login_as,nanodump,netstat,netuser,open_rdp,print_spoofer,rdp_query,reg_query,tasklist,token_manager,whoami}\*.{x64,x86}.o   # BOF 产物（nanodump 另含 .exe）
│   │   └── native\{coercedpotato,dcompotato,e0e1_config,login_as,lsass_parse,nanodump,open_rdp,rdp_query,token_manager}\*_{x64,x86}.dll  # 原生/反射 DLL
│   ├── net_framework\                             # ── .NET Framework 载荷（.dll / .ashx/.asmx/.aspx/.soap 模板）
│   │   ├── info/cmdexec/filemanager/database/memoryspider/reflective_dll_{x64,x86}/bof_{x64,x86}/taskmanager/tcp_proxy .dll
│   │   ├── loader\{json,xor,xor_png,xor_png_json,xor_png_raw,xor_png_xml}\loader.dll      # 6 编码 loader
│   │   ├── only\{badpotato,dcompotato,efspotato,godpotato,inline_scrunner,process_ghosting,process_herpaderping,process_hollowing,scrunner}.dll
│   │   ├── plugin\{interactive_shell,zip}.dll
│   │   ├── bof\<17 组同上>\*.{x64,x86}.o
│   │   └── native\<9 组同上>\*_{x64,x86}.dll
│   ├── net_core\                                  # ── .NET Core 载荷（.dll，结构同 net_framework，bof 5 组 / native 9 组 / plugin 2）
│   └── nodejs\                                    # ── Node.js 载荷（.js）
│       ├── {info,cmdexec,filemanager,bof_x64,bof_x86,reflective_dll_x64,reflective_dll_x86,taskmanager,tcp_proxy}.js
│       ├── loader\{json,xor,xor_png,xor_png_json,xor_png_raw,xor_png_xml}\loader.js
│       ├── memshell\{json,xor,xor_png,xor_png_json,xor_png_raw,xor_png_xml}\http_server_listener.js
│       ├── plugin\{interactive_shell,zip}.js
│       ├── bof\<17 组>\*.{x64,x86}.o
│       └── native\<7 组>\*_{x64,x86}.dll
└── template\server\                               # ── 服务端脚本模板（51 个）
    ├── java\
    │   ├── mini\{server.jsp,server.jspx} + mini\decode\{json,xor,xor_png,xor_png_json,xor_png_raw,xor_png_xml}.template
    │   ├── compatible_mini\{server.jsp,server.jspx} + compatible_mini\decode\{xor,xor_png,xor_png_json,xor_png_raw,xor_png_xml}.template
    │   └── integra\{server.jsp,server.jspx}（内存马 integra 模板）
    ├── net_core\
    │   ├── mini\{server.cshtml} + mini\decode\{6 编码}.template
    │   ├── integra\{server.cshtml,shell.cshtml} + integra\memshell\RequestDelegate.cs
    │   └── Nlog\server.cs
    ├── net_framework\
    │   ├── mini\{server.ashx,server.asmx,server.aspx,server.soap} + mini\decode\{6 编码}.template
    │   └── integra\{server.ashx,server.asmx,server.aspx,server.soap}
    └── nodejs\
        └── mini\{server.html} + mini\decode\{6 编码}.template
```

**其他逆向产物位置**：

```text
D:\work\glutton_re\
├── pseudo\         # 36 个 Hex-Rays 伪代码 md（360 函数 / 83 .rs）：traffic_encoders, runtime_{client,crypto,gpak,payload,payload_decrypt,payload_generate,server_template,machine_code,obfuscate,compat}, module_{bof,reflective_dll,interactive_shell,server}, transport_http, util_pe_to_shellcode, util_text_encoding, app_* (application 服务), tauri_* (IPC/commands/services/sqlite/auth) …
├── payloads\       # 见 A.4
├── payloads_manifest.json / .md
├── decompiled_java\# CFR 反编译 glutton loader.java + CmdExecModule/InfoModule/FileManagerModule.java + Java 序列化样本（实现 GluttonDriver 用）
└── (python 分析脚本若干)
```

---

# Part B — 哥斯拉（Godzilla）源码树（`D:\tool\gsl\`）

> `D:\tool\gsl\src`：由 `gsl.jar` 用 FernFlower 反编译出的源码（文件头 `// Source code recreated from a .class file by IntelliJ IDEA (powered by FernFlower decompiler)`），共 **143 个文件**，是经典 Godzilla（哥斯拉）系 Java WebShell 管理器的源码形态（本项目自有改造版，包名仍为 `core/shells/util`）。
> 同目录还有 `gsl.jar`(35 MB，完整 654 个 core/shells/util 条目)、`Godzill.jar`(114 KB)、`profile\*.profile`、`shellprocessor\*.class`（处理器编译产物）、`GodzillaCache\`（运行时 shell 缓存）、`data.db`、`payload.class`、各种测试用 `*.jsp/*.aspx/*.asp`、`.idea` 等。

## B.1 仓库根目录（`D:\tool\gsl\`）

```text
D:\tool\gsl\
├── src\                                # ★反编译源码（143 文件，见 B.2）
├── gsl.jar                             # 完整可运行 fat jar（含核心类+资源+lib，654 条目）
├── Godzill.jar                         # 精简/入口 jar（114 KB）
├── profile\                            # C2Profile 配置样例：json.profile、json1.profile、newC1Profile.profile、newC21111Profile.profile、newC2Profile.profile、newC3Profile.profile
├── shellprocessor\                     # 处理器编译产物（StartProcessor/ChooseProcessor/JspEscapesProcessor/JSPUnicode 及内部类）
├── GodzillaCache\                      # 运行时缓存（每 shell 的临时/模块字节码缓存目录）
├── data.db                             # 本地 SQLite（shell 配置等）
├── payload.class                       # 生成的 Java payload 类样本
├── ClassLoader for God.jar / tinyjna.jar / okhttp* / okio* / kotlin-stdlib*   # 依赖/工具 jar
├── fscan.exe / fscan.dll / useradd.exe # 附带工具
├── DecryptToolsV2.4.jar                # 解密辅助工具
├── s.war                               # 样例 war
├── *.jsp / *.aspx / *.asp / *.txt      # 手工测试样本（1.jsp/aspx/asp、111.aspx、123.jsp、33.jsp、3333.aspx、64.aspx、aaa.aspx、logs.aspx、pdf.jsp、ws.jsp、test.jsp、test1.jsp、1.txt、2.txt、290.txt、11.txt …）
├── .idea\ / gsl.iml / .DS_Store        # IDE 工程文件
└── out\                                # 编译输出
```

## B.2 `src\` 完整源码树（143 个文件）

```text
src\
├── META-INF\MANIFEST.MF                          # jar 清单
├── core\                                         # ── 核心框架
│   ├── ApplicationContext.java                   #   全局上下文/注册中心：扫描 core/shellprocessor、shells/cryptions、shells/payloads、shells/plugins，
│   │                                            #   维护 payload/cryption/plugin 映射表；shell 列表、编码、日志、HTTP、代理、数据库(Db)、主题等全局服务（709 行）
│   ├── annotation\GenerateProcessor.java         #   注解：处理器显示名 DisplayName + 适用模板后缀 superTemplate（注册到 StartProcessor）
│   ├── imp\ShellProcessor.java                   #   处理器接口：doProcessor(byte[] shell, String suffix)（及带 pass 重载）
│   ├── shell\ShellEntity.java                    #   单个 Shell 配置实体与生命周期：url/password/secretKey/payload/cryption/encoding/headers/
│   │                                            #   reqLeft/reqRight/proxy/timeout/chunk/c2Profile/useCache；initShellOpertion() 装配 Cryption/Payload/
│   │                                            #   RequestChannel 并 check/test；openProxyPayloadClass 缓存代理
│   ├── shellprocessor\
│   │   ├── ChooseProcessor.java                  #   GUI 选择处理器对话框（按后缀列出可用处理器）
│   │   ├── StartProcessor.java                   #   处理器注册表：静态扫描并按后缀索引，process(bytes,suffix) 自动/交互调用
│   │   ├── jspescapes\ChooseEscapes.java         #   JSP 混淆选项对话框（转义方法/乱码/编码方式）
│   │   ├── jspescapes\JspEscapesProcessor.java   #   JSP/JSPX 超级混淆：<% %> → jsp:scriptlet/declaration，内容 \u / &#x; 转义、乱码、IBM037 等重编码
│   │   └── jspunicode\JSPUnicode.java            #   JSP 简单 Unicode 转义处理器
│   └── ui\                                       #   Swing 桌面 UI
│       ├── MainActivity.java                     #   主窗口入口
│       ├── ShellManage.java                      #   Shell 管理工作区面板
│       ├── component\RTextArea.java              #   自定义文本显示/编辑组件
│       ├── component\ShellFileManager.java       #   远程文件管理器 UI（目录树/列表/上传下载/右键操作）
│       ├── component\dialog\GFileChooser.java    #   本地文件选择对话框
│       ├── component\dialog\GenerateShellLoder.java # 生成 WebShell/加载器对话框（选 payload/cryption/编码/pass/key）
│       └── component\frame\ShellSetting.java     #   Shell 配置编辑对话框
├── shells\
│   ├── cryptions\                                # ── 加密器/流量伪装
│   │   ├── JavaAes\                              #   Java 系列
│   │   │   ├── Generate.java                     #     读 template 生成 Java 服务端（替换 pass/key/类名）
│   │   │   ├── JavaAesBase64.java                #     AES/ECB + Base64（secret_key_x = md5(secretKey)[..16]，标记=md5(pass+key) 两半）
│   │   │   ├── JavaAesRaw.java                   #     AES 原始字节变体
│   │   │   ├── JavaImageBypass.java              #     图片隐写流量绕过
│   │   │   ├── JavaJsonBypass.java               #     JSON 包裹变体
│   │   │   ├── JavaJsonImageBypass.java          #     JSON+图片隐写变体
│   │   │   ├── JavaJsonImageBypass1.java         #     JSON+图片隐写第二实现
│   │   │   ├── JavaJsonPdfBypass.java            #     JSON+PDF 隐写变体
│   │   │   ├── JavaRc2Base64.java                #     RC2 + Base64 加密器
│   │   │   ├── JavaSkyLogin.java                 #     SkyLogin 系 AES 变体
│   │   │   ├── encoder\jspencounter.java         #     JSP 编码/字符混淆辅助
│   │   │   └── template\                         #     27 个模板/资源：333.jsp、json1.jsp、*Code.bin / *GlobalCode.bin（解密/解码 Java 代码片段，base64/hex/image/javaC2/json*/rc2*/raw/sky）、
│   │   │                                         #     base64{spring,tomcat}.classs、jsonpdf{spring,tomcat}.classs、sky{spring,tomcat}.classs（loader 字节码模板）
│   │   ├── aspXor\                               #   ASP 系列
│   │   │   ├── Generate.java                     #     生成 ASP shell
│   │   │   └── template\AspBase64.bin / AspRaw.bin / AspXorBae64.bin / AspXorRaw.bin / evalRequest.bin / shell.asp / shell.cer / shell.png
│   │   ├── cshapAes\                             #   C#/.NET 系列
│   │   │   ├── CShapAesBase64.java               #     AES-CBC(IV=key)+Base64
│   │   │   ├── CShapAesRaw.java                  #     AES 原始变体
│   │   │   ├── CShapAesXorDes.java               #     AES+XOR+DES 组合
│   │   │   ├── CShapAes3DesRaw.java              #     AES+3DES 原始变体
│   │   │   ├── CShap3DesUnicodeXor.java          #     3DES+Unicode+XOR
│   │   │   ├── CShap3DesRc4UnicodeRaw.java       #     3DES+RC4+Unicode 原始变体
│   │   │   ├── CShapJsonPdf.java                 #     JSON+PDF 隐写
│   │   │   ├── CShapRc2Raw.java                  #     RC2 原始变体
│   │   │   ├── CSharpEvalAesBase64.java          #     eval 型 AES+Base64
│   │   │   ├── Generate.java                     #     生成 .aspx/.pdf/.png 等
│   │   │   └── template\3desraw.bin / jsonPdf.bin / rc2base64.bin / shell.aspx / shell.pdf / shell.png / sky.aspx / unicode.bin / unicodexor.bin / xordes.bin
│   │   └── phpXor\                               #   PHP 系列
│   │       ├── PhpXor.java                       #     XOR+Base64
│   │       ├── PhpXorRaw.java                    #     XOR 原始变体
│   │       ├── Php_C2.java                       #     C2Profile 模式 PHP 加密器
│   │       ├── Generate.java                     #     生成 PHP shell
│   │       └── template\（空/资源不入 src）
│   ├── payloads\                                 # ── 远端 Payload 实现（客户端侧封装）
│   │   ├── csharp\CShapShell.java                #   C# Payload：evalFunc(Parameter 序列化+gzip) 生成 payload.dll 指令、execCommand/getFile/readFile/uploadFile/… 解析
│   │   ├── java\JavaShell.java                   #   Java Payload：evalFunc/动态模块类 payloadBytes 上传（Map 协议）、getFile/execSql/大文件等
│   │   ├── java\DynamicUpdateClass.java          #   动态类名表加载（classNames.txt）与随机类名防特征
│   │   └── java\assets\classNames.txt / wsinstall.classs / wspayload.classs   # 类名池 + 安装/主 payload 字节码模板（.classs）
│   └── plugins\                                  # ── 插件（本机 JVM 执行，向远端下发指令）
│       ├── asp\Useradd.java                      #   ASP 加用户
│       ├── cshap\BypassRasp.java / EfsPotato.java / NewCmd.java / Useradd.java
│       ├── generic\                              #   跨语言通用插件
│       │   ├── BypassRasp.java / ISECUREController.java / Mimikatz.java / NewCmd.java / PeLoader.java / PetitPotam.java / ShellcodeLoader.java / SuperTerminal.java / Useradd.java
│       │   ├── assets\1.py / a.py / InvokeAssembly-64.exe / useradd.exe
│       │   ├── model\DotNetGenerateInfo.java     #     .NET 生成信息模型
│       │   └── terminaladapter\JeditermAdapter.java / RawTerminalAdapter.java / ShellTerminalAdapter.java
│       │       └── rawterminal\Main.java / RawTerminal.java
│       ├── java\BypassRasp.java / NewCmd.java / PostConfluencePlugin.java / ShellcodeLoader.java / Suo5V2MemShell.java / Useradd.java
│       │   └── assets\1.bin / StartRdp.exe / gpt.exe / kill360.exe / Suo5JBossFilter.java / Suo5JettyFilter.java / Suo5TomcatFilter.java / Suo5TomcatServlet.java / Suo5WebLogicFilter.java
│       └── php\Useradd.java
└── util\                                         # ── 工具层
    ├── ByteBuffer.java                           #   字节缓冲：indexOf/replace/subMiddleBytes 等
    ├── TemplateEx.java                           #   模板占位符替换
    ├── UiFunction.java                           #   Swing UI 辅助
    ├── functions.java                            #   通用函数：md5/base64/hex/随机/流读写/gzip/字节转换(intToBytes/bytesToInt)/文件等
    └── http\
        ├── Http.java                             #   OkHttp 客户端封装（代理/cookie/chunked/超时）
        ├── HttpResponse.java                     #   响应接口
        ├── OkHttpHttpResponse.java               #   OkHttp 响应实现
        ├── Parameter.java                        #   参数容器 + serialize/deserialize（线格式：key ASCII + type(1=map,2=bytes) + len LE u32 + data）
        └── ReqParameter.java                     #   请求参数封装：format()（pass=urlencode(b64) 文本）/formatEx()（=serialize 二进制）/createInvokeMethodReqParameter
```

## B.3 `gsl.jar` 中还有、但 `src\` 未反编译的包（对照 654 个条目）

```text
gsl.jar 内 core/、shells/、util/ 下额外/更完整的类（`src\` 仅含上述 143 个文件）：
- core\c2profile\*（~15 项：C2Profile 模型/上下文/chain 等）
- core\socksServer\*（~10 项：SOCKS 代理服务端）
- core\shell\cache\*（~6 项：CachePayload 缓存模式/枚举）
- core\annotation\*（CryptionAnnotation/PayloadAnnotation/PluginAnnotation/PropertyAnnotation 等 ~10 项）
- core\imp\*（AbstractPayload、Cryption、Payload、Plugin 等接口实现，反编译时归入 shells/ 或未在 src 展开）
- core\db、core\Encoding、core\Eas***、core\ProxyT 等基础类
- shells\plugins\generic\gui\dialog\*（~11 项：插件 GUI 对话框）
- shells\plugins\php\assets\*（~35 项）、shells\plugins\cshap\assets\*（~12）、shells\plugins\asp\assets\*（~15）、shells\plugins\java\assets\*（~38）
- shells\cryptions\phpXor\template\*（~8 项）、cshapAes\template\*（~21）、JavaAes\template\*（~33）、aspXor\template\*（~10）
→ 需要看完整实现时直接 `unzip -l gsl.jar` / `javap -c -p` 查对应 class（或再跑 CFR）。
```

## B.4 其他变体（本机同源目录）

| 目录 | 文件量 | 说明 |
| :--- | :--- | :--- |
| `D:\tool\gsl4\src` | 52 个文件（`META-INF/ core/ data/ shells/ util/`） | 较早/精简版 Godzilla 系源码（核心框架 + 少量 cryptions/plugins） |
| `D:\tool\gsl5\src` | 398 个文件（含 `data/ images/ META-INF/ core/ shells/ util/`；Java 源码约 194 个） | GSL5 服务端化版本源码（在 Godzilla 基础上加 `core/web`、`core/service`、`core/persist`、`core/collab`、MCP/harness 等，见 B.5） |
| `D:\tool\gsl5-web\src` | 194 个 Java 文件（+ `web-ui/`、`profile/*.profile`、`config.yaml.example`、`lib/`、`build.ps1`） | GSL5 Web/headless 工程（`gsl5-web/out/artifacts/gsl5_jar/gsl5.jar`）——完整结构已在 `docs/COMPARISON.md` 中逐包说明；要点：`core/Gsl5Main`(GUI/web/mcp 三模式)、`shells/{channel,cryptions,payloads,plugins}`、`core/{shellprocessor,c2profile,web/{api,auth,session,plugin,tunnel,harness}}`、`core/Db`、`core/persist`、`core/service`、`core/shell/ShellEntity` |

## B.5 Godzilla 关键结构速记（对照参考时用）

- 入口：`core.ui.MainActivity`（Swing GUI）；`core.ApplicationContext` 扫描 jar 内 `core.shellprocessor.*` / `shells.cryptions.*` / `shells.payloads.*` / `shells.plugins.*` 中的注解类完成注册。
- Shell 模型：`core.shell.ShellEntity`（url/password/secretKey/payload/cryption/encoding/headers/reqLeft/reqRight/proxy/timeouts/c2ProfileName…），`initShellOpertion()` 依次 `Payload` → `Cryption.init/check` → `Payload.test`。
- 传输：`shells.channel.RequestChannel`（`HttpRequestChannel` 直连 POST；`C2ProfileHttpRequestChannel` 按 profile 模板）；`util.http.Http/ReqParameter`。
- 加解密：`shells.cryptions.<family>.<Name>` 实现 `Cryption`（`encode/decode`，`secretKeyX=md5(secretKey)[..16]`，响应用 `md5(pass+key)` 上下半区做标记夹取）；服务端脚本由 `Generate` + `template/` 生成。
- 载荷：`shells.payloads.java.JavaShell` / `csharp.CShapShell`（`evalFunc` 发 `Parameter.serialize→gzip`，服务端 `payload.classs`/`payload.dll` 反序列化后按 `methodName` 分发：`execCommand/getFile/readFile/uploadFile/recvFile/…`；`payloadBytes` 可动态加载模块类）。
- 处理器：`core.shellprocessor.StartProcessor`（按后缀注册/调用）+ `jspescapes/JspEscapesProcessor`、`jspunicode/JSPUnicode`。
- 插件：`shells.plugins.{generic,java,cshap,asp,php}.*` 实现 `Plugin`，经由 `Payload.evalFunc`/反射在远端执行或操作内置资产（generic/assets、java/assets 等）。
