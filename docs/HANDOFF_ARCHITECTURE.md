# ws-next 完整架构与功能点说明（AI 交接文档）

> 工作区：`D:\tool\ws-next`（Rust workspace，当前 97 个测试全绿、`cargo clippy --all-targets -- -D warnings` 0 警告）
> 本文档面向接手实现的 AI：**每个 crate / 文件 / 类型 / 函数 / 协议 / 数据格式**都写清楚，以及**尚未完成的部分的精确规格**。
> 其他文档：`docs/COMPARISON.md`（glutton vs GSL5 对比）、`docs/ARCHITECTURE.md`（初版设计）、`docs/ROADMAP.md`、`docs/PROGRESS.md`（已实现进度流水）。
> **两个参考项目的完整源码目录树见 `docs/REFERENCE_REPO_TREES.md`**（Part A = glutton 逆向还原源码树 + 515 载荷/模板资源树；Part B = 哥斯拉 Godzilla `D:	ool\gsl\src` 143 文件源码树 + gsl4/gsl5 变体）。

---

## 0. 项目定位

`ws-next` 是全新的 Rust WebShell 管理器，**参考但不照搬**两个已有实现：

| 参考物 | 路径 | 作用 |
| :--- | :--- | :--- |
| **glutton**（Rust+Tauri 后渗透客户端，已完全逆向） | 架构报告 `D:\work\glutton_client_analysis_2.md`；伪代码 `D:\work\glutton_re\pseudo\`；解密载荷 515 个 `D:\work\glutton_re\payloads\`（清单 `D:\work\glutton_re\payloads_manifest.json`）；样本 `D:\tool\taotie\mcp\glutton-client.exe` | 吸收：Rust/Tauri 分层、GPAK/GOFF 加密资产包、流量编码矩阵、模板/混淆、**loader+按需模块加载**、BOF/反射 DLL 模块体系 |
| **GSL5**（Java WebShell 管理器，用户自有） | 源码 `D:\tool\gsl5-web\src\`；jar `D:\tool\gsl5-web\out\artifacts\gsl5_jar\gsl5.jar` | 吸收：多语言加密器、Shell 处理器(混淆)、C2Profile、插件/MCP 设计、Web/headless 三模式、导入源 |

**历史决策记录（重要）**：
1. 曾短暂按 GSL5/Godzilla `Parameter` 协议实现过 `GodzillaDriver` 并内嵌 GSL5 jar 的模块 class —— **已全部删除**（用户要求参考而非照搬，载荷必须自己写/用 glutton 的）。
2. 随后写了自研 WSNP v1 协议 + 自研 Java 运行时（`wsdriver.rs` + `runtime/java/`）—— 目前是默认驱动，**但用户明确更希望直接用 glutton 的载荷**（见 §6.3 待办：实现 `GluttonDriver`，协议已完全反出）。
3. 下面所有"已实现"均经过测试；"待实现"有明确规格。

---

## 1. 环境与构建

```powershell
# 工具链：rustup 装在 C:\Users\nox\.cargo（stable-x86_64-pc-windows-gnu，无 MSVC）
# 链接器：C:\Users\nox\.cargo\config.toml → D:/work/tools/w64devkit/w64devkit/bin/gcc.exe
# crates 镜像：同上 config.toml [source.crates-io] replace-with="rsproxy-sparse"
$env:PATH = "D:\work\tools\w64devkit\w64devkit\bin;C:\Users\nox\.cargo\bin;$env:PATH"
cd D:\tool\ws-next
cargo test --workspace -j 4          # 97 tests
cargo clippy --workspace --all-targets -- -D warnings
powershell -ExecutionPolicy Bypass -File .\scripts\check.ps1
```

- **坑**：首次编 proc-macro 偶发 `LoadLibraryExW failed ... os error 32`（文件被占用），重跑 cargo 即可。
- 本机有 JDK 1.8（`javac 1.8.0_431` / `java`），用于自研 Java 运行时的编译与 `scripts/test_java_runtime.py` 冒烟。
- 本机有 CFR：`/d/ehrlab/cfr.jar`（`java -jar /d/ehrlab/cfr.jar <class> --outputdir out --silent true`）。
- 工作区 `Cargo.toml` 的 `exclude = ["apps/ws-desktop"]`（Tauri 壳不参与 workspace 编译）。

---

## 2. 仓库目录树（ws-next 自身，逐目录逐文件功能说明）

> 参考项目（glutton / 哥斯拉）的目录树不在这里，见 `docs/REFERENCE_REPO_TREES.md`。
> 融合两参考仓库优点后的 **ws-next 目标目录树** 见 `docs/PROJECT_TREE.md`（本文 §2 为当前实际落地文件树）。

> 除 `target/`（Cargo 构建产物，已忽略）外，工作区全部文件如下。每行注释 = 该文件的职责、关键类型/函数、以及"改哪里时看它"。

```text
D:\tool\ws-next\
│
├── Cargo.toml                                   # workspace 根：members(10)=ws-core/ws-codec/ws-transport/ws-storage/ws-shell/ws-generator/
│                                                #   ws-plugin/ws-server/ws-mcp/ws-cli；exclude=["apps/ws-desktop"]；
│                                                #   [workspace.package] version=0.1.0 edition=2021；
│                                                #   [workspace.dependencies] 统一锁定全部第三方版本（serde/hkdf/aes-gcm/aes/md-5/
│                                                #   rc2? 否 rc2 在 ws-codec 单独写/serde_yaml/crc32fast/axum 0.8/tower-http/reqwest(json,stream,
│                                                #   rustls-tls,cookies,http2)/rusqlite(bundled)/argon2/uuid/clap 等）
│                                                #   [profile.dev] debug=0（加速编译）
├── Cargo.lock                                   # 依赖锁定（rsproxy 镜像解析生成，勿手改）
├── .gitignore                                   # 忽略 /target、*.pdb、*.i64、*.idb、.DS_Store
│
├── docs\                                        # 设计与交接文档（只读参考；改代码不依赖它们）
│   ├── COMPARISON.md                            # glutton vs GSL5 十维对比 + 整合决策表（每个设计点的来源）
│   ├── ARCHITECTURE.md                          # 初版架构设计：crate 布局、trait 草案、SQLite schema、数据流、三模式安全
│   ├── ROADMAP.md                               # P0/P1/P2 分阶段实施与验收标准
│   ├── PROGRESS.md                              # 进度流水：P0/P1/P2 已完成项、验证结果、WSNP v1 第三轮记录、环境备注
│   └── HANDOFF_ARCHITECTURE.md                  # ★本文件：交接给其他 AI 的完整架构与功能点说明（含 GluttonDriver 规格）
│
├── scripts\
│   ├── check.ps1                                # 构建门禁：设置 PATH( w64devkit + cargo bin ) → cargo fmt --check → clippy -D warnings → cargo test
│   └── test_java_runtime.py                     # 真 JVM 互操作冒烟：启动 `java -cp crates/ws-shell/assets/wsruntime wsnext.WsRuntime`，
│                                                #   批量喂 12 条 WSNP v1 JSON 请求（ping/未加载/load/exec/fileman 写读列删/坏 op），断言响应
│
├── runtime\java\src\wsnext\                     # ★自研 Java 运行时源码（WSNP v1；javac 1.8 编译 → crates\ws-shell\assets\wsruntime）
│   ├── WsRuntime.java                           #   loader 入口（默认包无依赖，单文件）：
│   │                                            #   - dispatch(byte[] req) -> byte[] resp：解析 JSON，op 分发 ping/load/call，异常转 {"ok":false,"code":"INTERNAL",...}
│   │                                            #   - ping()：{runtime:"java",version:1,os,arch,user,hostname,javaVersion,modules:[已加载名]}
│   │                                            #   - load(req)：Base64 解码 class，WsClassLoader.define(name, bytes) + MODULES.put
│   │                                            #   - call(id,req)：模块未加载→{"ok":false,"code":"MODULE_NOT_LOADED","module":...}；
│   │                                            #     否则 cls.newInstance() → getMethod(method, Map.class).invoke(args) → ok/json
│   │                                            #   - WsClassLoader extends ClassLoader：define(name,bytes)=defineClass
│   │                                            #   - Json 内部类：手写解析（object/array/string 转义/数字/布尔/null）与 stringify（Map/List/byte[]→base64/其它 toString）
│   │                                            #   - main(String[])：NDJSON stdin→stdout（每行一个请求/响应，保持 JVM 内模块状态，用于测试）
│   └── modules\
│       ├── CmdExec.java                         #   模块 wsnext.modules.CmdExec：exec(Map args)；args.cmd/command(必填)、args.cwd(可选)；
│       │                                        #   ProcessBuilder(cmd.exe /c | /bin/sh -c)，redirectErrorStream(true) 读完输出 waitFor；
│       │                                        #   返回 {exitCode:int, stdout:String}
│       └── FileMan.java                         #   模块 wsnext.modules.FileMan：list/read/write/mkdir/delete(Map args)
│                                                #   - list{path} → {path(绝对), entries:[{name,path,dir(bool),size(Long)}]}（手写插入排序，避免匿名内部类）
│                                                #   - read{path} → {data_b64, size}
│                                                #   - write{path,data_b64} → 自动建父目录，返回 {written}
│                                                #   - mkdir{path} → {ok} ; delete{path} → 递归删除 → {ok}
│                                                #   ⚠ 模块类必须"单 class 自包含"（不能有匿名/嵌套类，loader 只 define 一个 class 文件）
│
├── apps\ws-desktop\                             # Tauri 2 桌面壳（workspace.exclude，未在本机编译，需 VS Build Tools）
│   ├── Cargo.toml                               #   依赖 tauri 2、tokio、ws-core、ws-storage、ws-server（path）；build-deps tauri-build 2
│   ├── build.rs                                 #   tauri_build::build()
│   ├── tauri.conf.json                          #   productName ws-next / identifier com.wsnext.desktop / frontendDist "webui" / 窗口 1360x860 / csp null / bundle.active=false
│   ├── src\main.rs                              #   main()：数据目录 %APPDATA%\ws-next（建 data.db，machine_code→SecretBox→build_state）→
│   │                                            #   后台线程 tokio runtime 起 ws_server::serve(state,"127.0.0.1",17888) →
│   │                                            #   tauri::Builder::default().invoke_handler(generate_handler![server_url]).run(generate_context!())
│   │                                            #   #[tauri::command] server_url() -> "http://127.0.0.1:17888"
│   └── webui\index.html                         #   Web 控制台副本（与 ws-server/static/index.html 同源，API_BASE='http://127.0.0.1:17888'）
│
├── crates\ws-core\                              # ★零 I/O 基础层
│   ├── Cargo.toml                               #   deps: serde,serde_json,thiserror,sha2,hmac,hkdf,aes-gcm,aes,md-5,rand,base64,hex,encoding_rs
│   └── src\
│       ├── lib.rs                               #   pub mod assetpack/blockcipher/crypto/encoding/error/model；pub use error::{Result,WsError}
│       ├── error.rs                             #   WsError(thiserror)：Io/Json/Crypto/AssetPack/Validation/Encoding/Codec/Transport/
│       │                                        #   Storage/Session/Generator/NotFound(String)；pub type Result<T>
│       ├── model.rs                             #   RuntimeKind(Java/NetFramework/NetCore/NodeJs/Php/Asp/Aspx; as_str,FromStr 带别名)；
│       │                                        #   ServerMode(Mini/CompatibleMini/Integra)；TextEncoding(Auto/Utf8/Gbk/Gb2312)；
│       │                                        #   ShellAuth{password,secret_key,runtime_key}；ProxyConfig{kind,host,port,username,password;is_enabled}；
│       │                                        #   Timeouts{connect_ms,read_ms}(默认60000)；ChunkConfig{upload_bytes,download_bytes}(512KiB)；
│       │                                        #   ShellProfile{…全部字段…; validate(); default_request_headers()}；#[cfg(test)] 3 个测试
│       ├── crypto.rs                            #   sha256 / hkdf_sha256 / aes256_gcm_seal_with_nonce/seal/open (nonce12‖ct‖tag16)
│       │                                        #   machine_code_from_joined/from_parts / parse_wmic_uuid / parse_getmac_output /
│       │                                        #   collect_machine_code(windows: wmic→powershell 回退, getmac)
│       │                                        #   derive_offline_config_key / derive_online_config_key / derive_payload_key(seed,salt,"glutton-payload:name")
│       │                                        #   SecretBox{key}: new/from_machine_code/from_passphrase/seal/open/seal_json/open_json；7 个测试（RFC5869 向量等）
│       ├── blockcipher.rs                       #   md5_hex/md5_hex_str；BlockCipher 枚举(Box<Aes128|Aes256>)；
│       │                                        #   pkcs7_pad/unpad；aes_ecb_encrypt/decrypt；aes_cbc_encrypt/decrypt；3 个测试（FIPS-197 向量）
│       ├── encoding.rs                          #   b64_encode/b64_decode/b64_url_encode；take_base64_from；strip_utf8_bom；
│       │                                        #   decode_text(bytes,TextEncoding)（Auto: BOM→UTF-8 strict→GBK 回退）；encode_text；4 个测试
│       └── assetpack.rs                         #   GOFF v1 + GPAK v1 容器：GoffHeader/GpakHeader/GpakEntry/AssetPack；
│                                                #   parse_goff/build_goff/decrypt_outer_config/encrypt_outer_config/build_asset_pack；
│                                                #   AssetPack::parse/raw_entry/find/decrypt_entry/decrypt_entry_by_name/entry_names；3 个测试
│
├── crates\ws-codec\                             # ★流量编解码 + C2Profile + 加密/隐写链
│   ├── Cargo.toml                               #   deps: ws-core,serde,serde_json,serde_yaml,thiserror,flate2,png,crc32fast,rc2="0.8",base64,hex,rand
│   └── src\
│       ├── lib.rs                               #   pub mod c2profile/chain/gsl5/traffic；re-export C2Profile,C2RequestParts,ProfileCodec,
│       │                                        #   apply_decode,apply_encode,parse_chain,ChainKeys,ChainStep,codec_names,find_codec,
│       │                                        #   normalize_codec_name,CodecContext,TrafficCodec
│       ├── traffic.rs                           #   CodecContext{key,bind_key}；TrafficCodec trait；xor_cycle；gzip/gunzip；form_urlencode/
│       │                                        #   form_urldecode；json_wrap/json_unwrap；xor_png_encode_image/xor_png_decode_image(PNG RGB,pixels=XOR(data‖FF 88 00‖pad))；
│       │                                        #   6 个 codec：JsonCodec/XorCodec/XorPngCodec/XorPngJsonCodec/XorPngRawCodec/XorPngXmlCodec；
│       │                                        #   all_codecs()/canonical_name()/find_codec()/codec_names()；8 个测试（roundtrip+注册表）
│       ├── gsl5.rs                              #   GSL5 兼容加密器：secret_key_x(md5[..16])、markers_upper_halves/lower_halves/asp、
│       │                                        #   pass_param、extract_b64_body、add_key_cycle；13 个 codec：JavaAesBase64Codec/
│       │                                        #   NodeJsAesBase64Codec（AES-ECB）、CSharpAesBase64Codec/NetCoreAesBase64Codec（AES-CBC IV=key）、
│       │                                        #   JavaGzipCodec/CSharpGzipCodec、JavaXorImageCodec/CSharpXorImageCodec/AsmxXorImageCodec、
│       │                                        #   AspBase64Codec、PhpXorBase64Codec、PhpAesXorBase64Codec、NodeJsRc2HexCodec(RC2 PKCS5 hex)；6 个测试
│       ├── chain.rs                             #   ChainStep(枚举)+parse；ChainKeys{xor_key,aes128_key,aes256_key,aes256_iv}；
│       │                                        #   parse_chain("aes128->hex")；apply_encode/apply_decode(逆序)；step_encode/step_decode；
│       │                                        #   url_encode_bytes/url_decode_bytes；zlib_compress/decompress；pngidat_encode/decode(PNG+IDAT zlib)；
│       │                                        #   gifdata_encode/decode(GIF89a+灰度表+手写 LZW 编码/解码)；pdfstream_encode/decode；7 个测试
│       └── c2profile.rs                         #   C2Profile 结构+parse(yaml 子集)+build_request(base_url,channel_payload,basic_headers)->C2RequestParts
│                                                #   +extract_response(body)+encode_request/decode_response；ProfileCodec(impl TrafficCodec, id="c2profile")；
│                                                #   CHANNEL_TOKEN="@@@CHANNEL"；yaml 取值辅助 vstr/vbytes/vmap_pairs；5 个测试
│
├── crates\ws-transport\                         # ★HTTP 通道层
│   ├── Cargo.toml                               #   deps: ws-core,ws-codec,async-trait,reqwest,rand；dev: tokio
│   └── src\
│       ├── lib.rs                               #   RawRequest/RawResponse；RequestChannel trait；HttpClientConfig(connect/read timeout,proxy,
│       │                                        #   follow_redirects,default_headers; from_profile/from_parts)；proxy_url；assemble_body(left,enc,right)；
│       │                                        #   resolve_rand_path("/*"→随机 12 位)；PlainHttpChannel::new/client/config + impl RequestChannel；
│       │                                        #   4 个测试（本地 one-shot TCP mock HTTP、装配/通配路径/代理 URL）
│       └── profile.rs                           #   ProfileChannel{profile,inner:PlainHttpChannel,base_url,basic_headers}；
│                                                #   send()：profile.build_request → inner.send → profile.extract_response → RawResponse(body=channel)；
│                                                #   1 个测试（xor->hex 请求 / base64->gifdata 响应 回环 E2E）
│
├── crates\ws-storage\                           # ★SQLite 持久化 + 旧库导入
│   ├── Cargo.toml                               #   deps: ws-core,serde,serde_json,thiserror,rusqlite(bundled),chrono
│   └── src\
│       ├── lib.rs                               #   pub mod import/store；re-export ImportReport, Storage, WebUserRecord
│       ├── store.rs                             #   SCHEMA 常量（shells/shell_env/shell_groups/database_configs/settings/c2_profiles/
│       │                                        #   plugins_state/web_users/audit_log/tasks）；AuditEntry(serde)；WebUserRecord；
│       │                                        #   Storage{conn}：open/open_in_memory/migrate/schema_version/save_shell/get_shell/
│       │                                        #   list_shells/delete_shell/set_shell_env/get_shell_env/set_setting/get_setting/
│       │                                        #   save_c2_profile/get_c2_profile/list_c2_profiles/delete_c2_profile/
│       │                                        #   upsert_web_user/get_web_user/list_web_users/update_web_user_password/
│       │                                        #   write_audit/list_audit；4 个测试
│       └── import.rs                            #   ImportReport(serde)；open_read_only；parse_header_lines；runtime_from_gsl5_payload；
│                                                #   Storage::import_gsl5_db / import_glutton_db / import_c2_profiles_dir；4 个测试
│
├── crates\ws-shell\                             # ★Shell 模型 / 驱动 / 会话池
│   ├── Cargo.toml                               #   deps: ws-core,ws-codec,ws-transport,serde,serde_json,thiserror,async-trait,tokio,dashmap,flate2
│   ├── src\
│   │   ├── lib.rs                               #   pub mod client/driver/factory/operation/session/wsdriver；
│   │   │                                        #   re-export ShellClient, JsonDriver, RuntimeDriver, build_session, driver_for_runtime,
│   │   │                                        #   runtime_module, runtime_module_names, WsDriver, RUNTIME_CLASSES, BasicInfo, FileEntry,
│   │   │                                        #   Operation, OperationResult, SessionManager, ShellSession
│   │   ├── operation.rs                         #   BasicInfo/FileEntry/Operation/OperationResult（含 into_stdout/into_text）
│   │   ├── driver.rs                            #   RuntimeDriver trait；JsonDriver（Operation JSON ↔ OperationResult JSON）
│   │   ├── client.rs                            #   ShellClient{profile,codec,channel,codec_ctx,headers}；new(profile,codec,channel)；roundtrip(payload)
│   │   ├── session.rs                           #   ShellSession{id,client,driver,init_lock,basic}: new/ensure/execute/cmd/invalidate/is_initialized；
│   │   │                                        #   SessionManager{sessions,last_access,idle_ttl}: new/insert/get/remove/ensure/evict_idle/len/is_empty
│   │   ├── factory.rs                           #   driver_for_runtime(runtime)->Arc<WsDriver>；build_session(profile, Option<Arc<C2Profile>>)；
│   │   │                                        #   2 个测试（未知 codec 报错、每种 runtime 都能造驱动）
│   │   ├── wsdriver.rs                          #   WSNP v1 自研驱动：RuntimeModule 结构；RUNTIME_CLASSES(3 个 loader class)；
│   │   │                                        #   MODULES[cmdexec→wsnext.modules.CmdExec, fileman→wsnext.modules.FileMan]；
│   │   │                                        #   runtime_module/runtime_module_names/module_hash/resp_error/is_ok/as_text/basics_from_ping；
│   │   │                                        #   WsDriver{loaded}: new/loaded_modules/send_json/ping/load_module/call/call_raw；
│   │   │                                        #   impl RuntimeDriver：Test|Info→ping；Cmd→cmdexec.exec；Netstat→cmdexec.exec "netstat -an"；
│   │   │                                        #   FileList/Read/Write/Mkdir/Delete→fileman.*；ModuleInvoke→通用 call；
│   │   │                                        #   2 个测试（资产魔数 + MockWsChannel E2E 验证 MODULE_NOT_LOADED→load→retry、已加载不重传）
│   │   └── tests\loopback.rs                    #   本地 mock HTTP 服务器 + JsonDriver + xor codec：session_roundtrip_through_xor_channel、
│   │                                            #   session_manager_pool_and_eviction（2 个集成测试）
│   └── assets\wsruntime\wsnext\                 #   ★自研 Java 运行时编译产物（javac 1.8，include_bytes! 内嵌进 wsdriver.rs）
│       ├── WsRuntime.class                      #   wsnext.WsRuntime（dispatch/ping/load/call/main）
│       ├── WsRuntime$Json.class                 #   内部类：极简 JSON 解析/序列化
│       ├── WsRuntime$WsClassLoader.class        #   内部类：define(name,bytes)
│       └── modules\
│           ├── CmdExec.class                    #   wsnext.modules.CmdExec
│           └── FileMan.class                    #   wsnext.modules.FileMan
│
├── crates\ws-generator\                         # ★模板渲染 / 二进制修补 / 处理器
│   ├── Cargo.toml                               #   deps: ws-core,serde,serde_json,thiserror,rand,sha2,base64
│   └── src\
│       ├── lib.rs                               #   pub mod generator/patch/processor/template；re-export GenerateOutput/GenerateRequest/
│       │                                        #   GeneratorService, patch_dotnet_utf16/patch_java_class_utf8/patch_node_utf8/patch_text_bytes,
│       │                                        #   find_processor/processor_names/processors_for_extension/ShellProcessor, render_template/Vars
│       ├── template.rs                          #   Vars(HashMap; new/set/insert/get/with_core_keys(key,pass,runtime_key))；
│       │                                        #   glutton_placeholder_var(__GLUTTON_*__→变量名)；render_template({{var}} + __GLUTTON_*__)；
│       │                                        #   find_unresolved_placeholders；3 个测试
│       ├── patch.rs                             #   patch_java_class_utf8(常量池解析原位替换)；utf16le；find_subslice；patch_dotnet_utf16；
│       │                                        #   patch_node_utf8；patch_text_bytes；5 个测试（含构造 class fixture）
│       ├── processor.rs                         #   ShellProcessor trait；10 个处理器（none/jsp_escapes/jsp_none/aspx_unicode/aspx_junk/csharp_none/
│       │                                        #   asp_utf7/php_none/php_const_include/php_const_eval）；process_jsp_escapes、escape_xml_entities；
│       │                                        #   ASPX_KEYWORDS/aspx_unicode_escape/aspx_obfuscate_token；utf7_encode/utf7_decode；PHP_BYPASS_INCLUDE/
│       │                                        #   PHP_BYPASS_EVAL/php_xor_encrypt/extract_php_pass/random_junk_comment/random_upper_name/
│       │                                        #   replace_zs_junk；all_processors/processor_names/find_processor/processors_for_extension；7 个测试
│       └── generator.rs                         #   GenerateRequest{template,replacements,filename}；GenerateOutput{bytes,filename,warnings}；
│                                                #   GeneratorService{templates}：new/register_template/template_names/get_template/
│                                                #   render_text_template/generate_bytes(CAFEBABE/MZ/文本分派)/generate/generate_with_processor；2 个测试
│
├── crates\ws-plugin\                            # ★插件契约 + 异步任务 + 内建插件
│   ├── Cargo.toml                               #   deps: ws-core,ws-codec,ws-shell,serde,serde_json,thiserror,async-trait,tokio,dashmap；dev: ws-transport
│   ├── src\
│   │   ├── lib.rs                               #   pub mod builtin/registry/task；re-export AccessMode/McpToolMeta/Plugin/PluginCtx/
│   │   │                                        #   PluginMeta/PluginOutput/PluginRegistry/schema_object, TaskHandle/TaskManager/TaskPage/TaskState/TaskStatus
│   │   ├── registry.rs                          #   AccessMode(ReadOnly|Mutating)；McpToolMeta{name,description,long_running}；
│   │   │                                        #   PluginMeta{id,name,category,description,supported_payloads,access_mode,schema,mcp_tools}；
│   │   │                                        #   PluginOutput(Json|Text|File)+to_json；PluginCtx{session,shell_id}: new/exec(op)；
│   │   │                                        #   Plugin trait(meta, execute(ctx,params,task))；PluginRegistry: new/with_builtins/register/list/get/
│   │   │                                        #   len/is_empty/invoke(自动判断 long_running 或 params.async → 后台任务返回 task_id)；schema_object
│   │   ├── task.rs                              #   TaskState；TaskStatus；TaskPage；TaskSlot(status,pages,cancel)；TaskHandle(detached/progress/cancelled)；
│   │   │                                        #   TaskManager{tasks,ttl,page_size,next_id}: new/page_size/spawn_with/status/page/cancel/list/evict_expired；
│   │   │                                        #   3 个测试（分页 TTL 取消 过期清理）
│   │   └── builtin.rs                           #   14 个内建插件：DiagEcho/DiagSleep(长任务)/ShellInfo/CmdExec/Netstat/FileList/FileRead/
│   │                                            #   FileWrite/FileMkdir/FileDelete/FileUpload(chunk 写入)/ModuleInvoke/DbQuery/CodecTool；
│   │                                            #   builtin_plugins() 返回 Vec<Arc<dyn Plugin>>；每个插件用 meta(...) 造 PluginMeta + schema_object
│   └── tests\plugins.rs                         #   NullChannel + FakeDriver + fake_session()；4 个测试（注册表元数据、同步插件全量调用、
│                                                #   长任务 task_id+poll 分页、PluginCtx::exec）
│
├── crates\ws-server\                            # ★axum REST + WebSocket + 内嵌 WebUI
│   ├── Cargo.toml                               #   deps: ws-core/ws-codec/ws-transport/ws-storage/ws-shell/ws-plugin/ws-generator,
│   │                                            #   axum, tower-http, tokio, serde, serde_json, uuid, argon2, hmac, sha2, base64, hex, dashmap；dev: reqwest, async-trait
│   ├── src\
│   │   ├── lib.rs                               #   pub mod auth/routes/state/ws；re-export build_router, ApiError, AppState；
│   │   │                                        #   ServerConfig{bind,port=8088,require_auth,api_token,session_ttl_secs,task_ttl_secs,page_size}；
│   │   │                                        #   build_state(storage,vault,&cfg)->Arc<AppState>；serve(state,bind,port)
│   │   ├── state.rs                             #   ApiError{status,message}(IntoResponse JSON {error}; bad_request/unauthorized/forbidden/not_found/
│   │   │                                        #   internal; From<WsError> 状态映射)；Actor{name,role}(can_write/is_admin)；EventMessage；now_ms；
│   │   │                                        #   AppState{storage Mutex,vault,sessions:SessionManager,plugins:PluginRegistry,tasks:TaskManager,
│   │   │                                        #   generator Mutex, auth:AuthState, events:broadcast::Sender, started, version}：
│   │   │                                        #   new/emit/audit/authorize/authorize_write/authorize_admin/session(id)/get_profile/uptime_secs；
│   │   │                                        #   public_profile(&ShellProfile)（脱敏）；req_str(body,key)
│   │   ├── auth.rs                              #   hash_password(Argon2id PHC)；pbkdf2_hmac_sha256(Hmac<Sha256>)；
│   │   │                                        #   verify_password($argon2… | pbkdf2$iter$salt_b64$hash_b64)；TokenInfo{username,role}；
│   │   │                                        #   AuthState{tokens,require_auth,api_token}: new/issue_token/revoke_token/lookup/token_count；
│   │   │                                        #   constant_time_eq；extract_bearer(Authorization: Bearer / x-api-token)；4 个测试
│   │   ├── routes.rs                            #   build_router(state)->Router：全部路由（详见 §10）：
│   │   │                                        #   /、/ui → ui_index(内嵌 static/index.html)；
│   │   │                                        #   /api/health；/api/auth/{login,logout,me,register,password,users}；
│   │   │                                        #   /api/shells(GET/POST)、/api/shells/{id}(GET/PUT/DELETE)、{id}/test|close|note|cmd|info|netstat、
│   │   │                                        #   {id}/files(GET)、files/read|download|write|upload|mkdir|delete；
│   │   │                                        #   {id}/plugins/{plugin}/execute、/api/plugins、/api/tasks(GET)、tasks/evict、tasks/{id}、
│   │   │                                        #   tasks/{id}/page/{page}、tasks/{id}/cancel；
│   │   │                                        #   /api/generator/templates、/api/generator/register、/api/webshell/generate；
│   │   │                                        #   /api/c2profiles、/api/c2profiles/{name}(GET/PUT/DELETE)；
│   │   │                                        #   /api/settings/{key}(GET/PUT)、/api/audit(GET)；
│   │   │                                        #   /ws/events、/ws/terminal/{id}；DefaultBodyLimit 32MiB；audit_digest 辅助
│   │   ├── ws.rs                                #   events_ws（鉴权→broadcast 订阅→WS 文本 JSON 转发）；terminal_ws（鉴权→取 session→
│   │   │                                        #   收到文本行→Operation::Cmd→回 {ok,exit_code,stdout} / {ok:false,error}；处理 Ping/Pong/Close）
│   │   └── static\index.html                    #   单文件暗色 Web 控制台（vanilla JS）：token 输入(localStorage)、Shell 列表/新增/选中、
│   │                                            #   工作区 Tab（命令/文件/插件/任务/生成器/审计）、任务轮询/取消、生成器 base64 下载
│   └── tests\api.rs                             #   NullChannel+FakeDriver+make_state+start_server+get_json/post_json/put_json 辅助；
│                                                #   5 个测试：health_and_shell_crud（含 / 页面）、operations_plugins_tasks_and_generator、
│                                                #   c2_profiles_and_settings_endpoints、auth_flow_roles_and_token、b64 helper
│
├── crates\ws-mcp\                               # ★MCP 网关（Streamable HTTP + legacy SSE）
│   ├── Cargo.toml                               #   deps: ws-core/ws-codec/ws-storage/ws-shell/ws-plugin/ws-generator, ws-server(path),
│   │                                            #   axum, tokio, tokio-stream, serde, serde_json, uuid, dashmap, base64；dev: reqwest, async-trait, ws-transport
│   ├── src\
│   │   ├── lib.rs                               #   PROTOCOL_VERSION="2025-03-26"；McpConfig{bind,port=9123,token,read_only,allowed_hosts,
│   │   │                                        #   allowed_origins,max_body_bytes,page_size}；McpContext{state,config,sse_sessions}：
│   │   │                                        #   new/authorize(Host/Origin/token)/page_size/page_text/handle_rpc(initialize/ping/tools/list/
│   │   │                                        #   tools/call，通知无 id 返回 None，未知方法 -32601，结果包 {untrusted:true,...} 信封并截断分页)；
│   │   │                                        #   handlers: mcp_post(支持批处理数组)/mcp_get(405)/health/get_config/sse_handler/ message_post；
│   │   │                                        #   build_router(/mcp GET+POST, /sse, /message, /health, /config, DefaultBodyLimit)；
│   │   │                                        #   serve(ctx,bind,port)
│   │   └── tools.rs                             #   schema/arg_str/arg_usize/ensure_writable；core_tools() 23 个核心工具定义(名/描述/schema/mutating)；
│   │                                            #   list_tools(ctx)（核心 + 插件 mcp_tools，注入 shell_id 必填、annotations）；
│   │                                            #   call_tool(ctx,name,args)（插件优先：id 或 "id:tool"；核心 match：health/shell.*/文件/plugin.*/
│   │                                            #   task.*/webshell.generate/c2profile.*/settings.get/audit.list；read_only 拦截 Mutating；
│   │                                            #   ModuleInvoke 等映射；webshell.generate 直接调用 state.generator）
│   └── tests\mcp.rs                             #   NullChannel+FakeDriver+make_state+start_mcp+rpc/parse_envelope 辅助；5 个测试：
│                                                #   mcp_auth_initialize_and_tools_list、mcp_tools_call_core_plugin_tasks_and_generate、
│                                                #   mcp_read_only_blocks_mutating_tools、mcp_allowed_hosts_and_origins、mcp_legacy_sse_flow
│
└── crates\ws-cli\                               # ★`ws` 命令行
    ├── Cargo.toml                               #   deps: ws-core,ws-codec,ws-plugin,ws-storage,ws-server(path),ws-mcp(path),ws-generator,
    │                                            #   clap(derive), anyhow, serde_json, tokio, hex；[[bin]] name="ws"
    └── src\main.rs                              #   clap Cli/Command：Pack(Info/Extract)、Gen(Render/Patch)、Storage(Init)、Import(Gsl5/Glutton/Profiles)、
                                                 #   Serve、Mcp、List(Codecs/Processors/Plugins)；
                                                 #   辅助 parse_pairs、safe_relative_path、run_pack_info、run_pack_extract、run_gen_render、
                                                 #   run_gen_patch、run_storage_init、local_vault、open_storage、run_serve、run_mcp
│
（构建产物，不入库）
└── target\                                      # Cargo 构建目录（debug/release），忽略
```

---

## 3. 分层与依赖

```mermaid
flowchart TB
  CLI[ws-cli] --> SERVER[ws-server]
  CLI --> MCP[ws-mcp]
  CLI --> STOR[ws-storage]
  CLI --> GEN[ws-generator]
  MCP --> SERVER
  MCP --> PLUG[ws-plugin]
  SERVER --> PLUG
  SERVER --> SHELL[ws-shell]
  SERVER --> STOR
  SERVER --> GEN
  SERVER --> CODEC[ws-codec]
  PLUG --> SHELL
  SHELL --> CODEC
  SHELL --> TRANS[ws-transport]
  SHELL --> CORE[ws-core]
  TRANS --> CODEC
  CODEC --> CORE
  GEN --> CORE
  STOR --> CORE
  DESK[apps/ws-desktop Tauri2] -.内嵌.-> SERVER
```

依赖方向严格无环：`ws-core ← ws-codec ← ws-transport ← ws-shell ← ws-plugin / ws-generator ← {ws-server, ws-mcp, ws-storage} ← ws-cli / ws-desktop`。

---

## 4. 核心数据模型（`ws-core::model`）

`ShellProfile`（`crates/ws-core/src/model.rs`，serde 支持，所有字段带 `#[serde(default)]` 除 id/url/runtime）：

| 字段 | 类型 | 含义 |
| :--- | :--- | :--- |
| `id` | String | shell 主键 |
| `url` | String | 目标 URL（http/https） |
| `runtime` | `RuntimeKind` = java / net_framework / net_core / nodejs / php / asp / aspx | 目标语言（字符串解析支持别名：jsp/dotnet/aspx/csharp/core/node/js…） |
| `server_mode` | `ServerMode` = mini / compatible_mini / integra | 服务端模板形态 |
| `payload` | String | 载荷名（如 "java"） |
| `cryption` | String | 流量编码器名（见 §5.1） |
| `encoding` | `TextEncoding` = auto/utf-8/gbk/gb2312 | 目标文本编码 |
| `auth` | `ShellAuth { password, secret_key, runtime_key }` | password=bind key（GSL5 pass / glutton bind key），secret_key=流量 crypto key（16 字符） |
| `headers` | Vec<(String,String)> | 自定义请求头（为空时 `default_request_headers()` 给默认 Chrome UA） |
| `req_left` / `req_right` | String | 请求体前后拼接文本（GSL5 reqLeft/reqRight） |
| `c2_profile` | String | 绑定的 C2Profile 名（为空则用 cryption codec + PlainHttpChannel；非空则 factory 用 ProfileCodec + ProfileChannel） |
| `proxy` | `ProxyConfig { kind, host, port, username, password }` | kind=off/http/socks5；`is_enabled()` |
| `timeouts` | `Timeouts { connect_ms, read_ms }`（默认 60000） | |
| `chunk` | `ChunkConfig { upload_bytes, download_bytes }`（默认 512 KiB） | 大文件分块 |
| `remark` / `note` / `env: BTreeMap` / `extras: Value` | | 备注、环境变量（GSL5 shellEnv）、扩展 |

`ShellProfile::validate()`：id/url 非空、url http(s)、cryption 非空、chunk>0。

---

## 5. 编解码与传输层

### 5.1 `ws-codec::traffic` — `TrafficCodec` trait 与注册表

```rust
pub struct CodecContext { pub key: Vec<u8>, pub bind_key: String } // key = secret_key 原始 UTF-8 字节; bind_key = password
pub trait TrafficCodec: Send + Sync {
    fn id(&self) -> &'static str;
    fn encode(&self, ctx: &CodecContext, data: &[u8]) -> Result<Vec<u8>>;
    fn decode(&self, ctx: &CodecContext, data: &[u8]) -> Result<Vec<u8>>;
}
pub fn find_codec(name: &str) -> Option<Arc<dyn TrafficCodec>>  // normalize: 小写、'-'/' '→'_'
pub fn codec_names() -> &'static [&'static str]                 // 19 个
```

**glutton 系（6，`traffic.rs`）**：
| id | 编码（请求方向） | 解码（响应方向） |
| :--- | :--- | :--- |
| `xor` | `data XOR key`（循环） | 同 |
| `xor_png` | `buf = data‖FF 88 00`，补零到 3 倍数并按像素补齐；`pixels = XOR(key, buf)`；写成 RGB PNG（width=min(64,n)） | PNG 解码取 RGB → XOR(key) → 从尾找 `FF 88 00` → 截前 |
| `json` | `{"<bind_key>":"<base64(gzip(xor(data)))>"}` | 取 JSON 字段→b64→gunzip→xor |
| `xor_png_json` | `{"<bind_key>":"data:image/png;base64,<png>"}` | 取字段→去前缀→b64→png 解码 |
| `xor_png_raw` | form-urlencoded：`<bind>=urlencode("data:image/png;base64,<png>")` | urldecode→找 data URI→b64→png 解码（'+' 保留） |
| `xor_png_xml` | SOAP 信封：`<soap:Envelope…><soap:Body><BIND xmlns="http://tempuri.org/"><BIND></BIND><BIND>data:image/png;base64,<b64></BIND></soap:Body></soap:Envelope>`（含空的第一个 `<BIND>` 以兼容 Java mini 模板取"第二个 `<BIND>`"） | 找 `data:image/png;base64,`→取 base64 字符→png 解码 |

**GSL5 系（13，`gsl5.rs`）**——`secret_key_x = md5_hex(secret_key)[..16]`（16 字符）；响应标记 = `md5_hex(bind_key + secret_key_x)`：
| id | 语义 |
| :--- | :--- |
| `java_aes_base64` | key=secret_key_x(16B)，AES-128-ECB/PKCS7；请求 `bind=urlencode(b64(ct))`；响应在两段大写 16-hex 标记之间去 `\r\n` 后 b64+AES 解 |
| `nodejs_aes_base64` | 同上（AES-ECB） |
| `csharp_aes_base64` / `netcore_aes_base64` | AES-128-CBC/PKCS7，IV=key；标记同上 |
| `java_gzip` / `csharp_gzip` | `(data[i] + key[i%len]) mod 256` → gzip（原始字节，非 base64） |
| `java_xor_image` / `csharp_xor_image` | 像素格式同 `xor_png`，key=secret_key_x |
| `asmx_xor_image` | SOAP ASMX 模板 `<{pass} xmlns=...><{pass}>{b64(png)}</{pass}>`，png= xor_image(secret_key_x) |
| `asp_base64` | 纯 base64；标记 = md5[..6] / md5[20..26]（小写） |
| `php_xor_base64` | `data[i] ^ key[(i+1)%16]`（key=secret_key_x）→ `bind=urlencode(b64)`；标记 = 小写两半 |
| `php_aes_xor_base64` | 编码 AES-ECB；解码先试 AES 解（PKCS7 校验）失败则回退 XOR（同 php_xor 偏移 +1） |
| `nodejs_rc2_hex` | RC2-ECB/PKCS5（`rc2` crate，key=secret_key_x），hex 输出 `bind=<hex>`；标记大写两半 |

### 5.2 `ws-codec::chain` — 加密/隐写链

- `ChainStep`: `Raw, Base64, Hex, Url, Xor, Aes128(ECB), Aes256(CBC,iv=keys.aes256_iv), PngIdat, GifData, PdfStream`
- `parse_chain("aes128->hex") -> Vec<ChainStep>`（空/`raw` → `[Raw]`）
- `apply_encode(steps, keys, data)` 正序；`apply_decode(steps, keys, data)` 逆序。
- `ChainKeys { xor_key, aes128_key, aes256_key, aes256_iv }`（来自 profile `staticVars`）。
- 隐写容器：
  - `pngidat_encode/decode`：完整合法 PNG，IDAT 1~3 块含 zlib(data)（flate2 ZlibEncoder），解码合并所有 IDAT 再 inflate。
  - `gifdata_encode/decode`：GIF89a + 256 级灰度全局色表 + 手写 LZW（min code size 8；**encoder bump 规则 `next == (1<<size)+1`，decoder bump 规则 `next == 1<<size`**；dict 预留 clear/eoi 槽位；尾部 0 填充裁掉）。
  - `pdfstream_encode/decode`：最小 PDF `%PDF-1.4` + 1 号对象 `/Filter /FlateDecode` 流；解码找 `stream…endstream` 逐个尝试 zlib inflate。

### 5.3 `ws-codec::c2profile` — GSL5 `.profile` 子集

- `C2Profile::parse(name, yaml_text)` → 结构字段：`support_payloads, request_method, request_query, request_url_params/form_params/cookies/headers (Vec<(String,String)>), request_body, request_body_is_form, request_channel_start/end, response_body, response_body_start/end, response_channel_start/end, request_chain, response_chain, keys, merge_basic_header, merge_response_cookie, raw`。
- 解析 YAML 键：`supportPayload, staticVars.{xorKey,aes128Key,aes256Key,aes256IV}, basicConfig.{mergeBasicHeader,mergeResponseCookie}, requestEncryptionChain, responseDecryptionChain, request.{requestMethod,requestQueryString,requestBodyEnum(RAW|FormParameters),requestUrlParameters,requestFormParameters,requestCookies,requestHeaders,requestBody,requestChannelStartAppend,requestChannelEndAppend}, response.{responseBody,responseBodyStartAppend,responseBodyEndAppend,responseChannelStartAppend,responseChannelEndAppend}`。
- 通道占位符：`@@@CHANNEL`。
- `build_request(base_url, channel_payload, basic_headers) -> C2RequestParts { url, method, headers, body }`：channel blob = start+payload+end；替换 URL/query/headers/cookies/form 参数/body 里的 `@@@CHANNEL`。
- `extract_response(body)`：按 `response_body_start + response_body(prefix) + @@@CHANNEL + (suffix) + response_body_end` 找前后缀截 channel，再去 `response_channel_start/end`。
- `ProfileCodec`（实现 `TrafficCodec`，id=`c2profile`）：encode=request_chain；decode=response_chain。**用法**：`ShellProfile.c2_profile` 非空 → `factory::build_session` 自动用 `ProfileCodec` + `ProfileChannel`（`ws-transport/profile.rs`：`ProfileChannel::send` 把 body 交给 `profile.build_request`，响应 `extract_response` 后作为 RawResponse.body 返回，再由 codec.decode 走 response_chain）。

### 5.4 `ws-transport`

- `RawRequest { url, method, headers, body, timeout }`、`RawResponse { status, headers, body, cookies }`、`RequestChannel` trait (`async fn send`)。
- `PlainHttpChannel`（reqwest + rustls）：`HttpClientConfig { connect_timeout_ms, read_timeout_ms, proxy, follow_redirects, default_headers }`，`from_profile(&ShellProfile)`；cookie jar 合并；`assemble_body(req_left, encoded, req_right)`；`resolve_rand_path(url)` 把结尾 `/*` 换 12 位随机段；非 2xx 返回 `WsError::Transport`。
- `ProfileChannel { profile: Arc<C2Profile>, inner: PlainHttpChannel, base_url, basic_headers }`。

### 5.5 `ws-core` 其他

- **`crypto.rs`**：`sha256`；`hkdf_sha256(ikm,salt,info,len)`；`aes256_gcm_seal/open`（`nonce(12)‖ct‖tag(16)`，空/normal AAD）；`machine_code_from_joined/parts`（`sha256("glutton-machine-v1"‖uuid|mac)[..16]` hex）、`parse_wmic_uuid`、`parse_getmac_output`、`collect_machine_code()`（wmic → PowerShell 回退，getmac）；`derive_offline_config_key(machine_code)`（ikm=`offline:<mc>`, salt=sha256("glutton-offline-key-v1"), info=`glutton-offline-decrypt`）；`derive_online_config_key(auth_code, mc)`；`derive_payload_key(seed32, salt16, name)`（info=`glutton-payload:<name>`）；`SecretBox`（`from_machine_code(mc)` / `from_passphrase(pw, salt)`，HKDF salt=`ws-next-vault-v1` info=`ws-next-secret-store`；`seal/open/seal_json/open_json`）。
- **`blockcipher.rs`**：`md5_hex/md5_hex_str`；`aes_ecb_encrypt/decrypt`、`aes_cbc_encrypt/decrypt`（PKCS7，16/32 字节 key，手动 block 实现）。
- **`encoding.rs`**：`b64_encode/decode`、`b64_url_encode`、`take_base64_from(text) -> &str`（取首个连续 base64 字符段，保留 `=`）、`strip_utf8_bom`、`decode_text(bytes, TextEncoding)`（Auto: BOM→strict UTF-8→GBK）、`encode_text(text, enc)`。
- **`assetpack.rs`**：GOFF v1 + GPAK v1 容器（与 glutton `config.bin` 明文格式一致）：`parse_goff/build_goff`、`AssetPack::parse/entry_names/find/raw_entry/decrypt_entry/decrypt_entry_by_name`、`build_asset_pack(entries, seed, asset_key, goff)`、`decrypt_outer_config/encrypt_outer_config`；条目解密 `aes256_gcm_open(derive_payload_key(seed,salt,name), ct, b"")`。
- **`error.rs`**：`WsError` 枚举（Io/Json/Crypto/AssetPack/Validation/Encoding/Codec/Transport/Storage/Session/Generator/NotFound）+ `Result<T>`。

---

## 6. `ws-shell` —— Shell 会话与运行时驱动

### 6.1 组件

| 文件 | 功能 |
| :--- | :--- |
| `operation.rs` | `Operation`（serde `rename_all=snake_case` 外部标签）：`Test, Info, Cmd{command}, Netstat, FileList{path}, FileRead{path}, FileWrite{path,data_b64}, FileMkdir{path}, FileDelete{path}, ModuleInvoke{module, params_json}`；`OperationResult`：`Basic(BasicInfo)`, `Cmd{exit_code, stdout}`, `Files(Vec<FileEntry>)`, `FileData{data_b64}`, `Text{text}`, `Json{json}`, `Ok`。`BasicInfo{os,user,arch,hostname}`、`FileEntry{name,path,is_dir,size}`。 |
| `driver.rs` | `RuntimeDriver` trait：`async fn execute(&self, client: &ShellClient, op: Operation) -> Result<OperationResult>`；`JsonDriver` = 把 `Operation` JSON 发给 `client.roundtrip()` 再解析 `OperationResult`（测试/通用 JSON 端点）。 |
| `client.rs` | `ShellClient { profile, codec, channel, codec_ctx, headers }`；`roundtrip(payload)` = `codec.encode` → `assemble_body(req_left, encoded, req_right)` → `channel.send(RawRequest POST url, headers)` → 2xx 检查 → `codec.decode(resp.body)`。 |
| `session.rs` | `ShellSession { id, client, driver, init_lock: Mutex<()>, basic: Mutex<Option<BasicInfo>> }`：`new(profile,codec,channel,driver)`、`ensure()`（幂等串行执行 `Operation::Test` 缓存 BasicInfo）、`execute(op)`、`cmd(cmd)`、`invalidate()`、`is_initialized()`；`SessionManager { sessions: DashMap, last_access: DashMap, idle_ttl }`：`new(ttl)/insert/get/remove/ensure/evict_idle/len`。 |
| `factory.rs` | `driver_for_runtime(RuntimeKind) -> Arc<dyn RuntimeDriver>`（**当前返回 `WsDriver`**）；`build_session(profile, Option<Arc<C2Profile>>) -> ShellSession`：有 c2 → `ProfileCodec` + `ProfileChannel`（清空 req_left/right）；否则 `find_codec(cryption)` + `PlainHttpChannel`；用 `HttpClientConfig::from_profile`。 |
| `wsdriver.rs` | 见 §6.2（当前处理器协议 WSNP v1）。 |
| `tests/loopback.rs` | 本地 mock HTTP 服务器 + `JsonDriver` + `xor` codec 全链路。 |

### 6.2 当前驱动：`WsDriver`（WSNP v1 自研协议，`crates/ws-shell/src/wsdriver.rs`）

- **帧**：直接 UTF-8 JSON，经 `TrafficCodec` 加密/伪装后由 `ShellChannel` 发送；**无外层 JSON 包壳**（即 `client.roundtrip(json_bytes)`）。
- 请求：`{"v":1,"id":"<str>","op":"ping"}` / `{"v":1,"id":..,"op":"load","module":"cmdexec","class":"wsnext.modules.CmdExec","hash":"<sha256[:8]hex>","data":"<base64 class>"}` / `{"v":1,"id":..,"op":"call","module":"cmdexec","method":"exec","args":{...}}`
- 响应：`{"v":1,"id":..,"ok":true,"data":...}` / `{"ok":false,"code":..,"err":..}`；`MODULE_NOT_LOADED` 时带 `"module"`。
- `WsDriver { loaded: Mutex<HashSet<String>> }`：`call()` 发 call → 若 `code=="MODULE_NOT_LOADED"` → 从内嵌 `MODULES` 表（`cmdexec`→`wsnext.modules.CmdExec`，`fileman`→`wsnext.modules.FileMan`，`include_bytes!("../assets/wsruntime/wsnext/modules/*.class")`）发 `load` → 重试一次；缓存 `loaded_modules()`。
- `RUNTIME_CLASSES` 常量暴露 `wsnext/WsRuntime.class`、`WsRuntime$Json.class`、`WsRuntime$WsClassLoader.class`（给以后 JSP 生成器模板内嵌 loader 用）。
- Operation 映射：Test/Info→`ping`（`basics_from_ping`）；Cmd→`cmdexec.exec{"cmd":..}` 取 `exitCode/stdout`；Netstat→`cmdexec.exec{"cmd":"netstat -an"}`→Text；FileList→`fileman.list{"path"}` 读 `data.entries[] {name,path,dir,size}`；FileRead→`fileman.read{"path"}` 取 `data_b64`；FileWrite→校验 b64→`fileman.write{"path","data_b64"}`；FileMkdir→`fileman.mkdir`; FileDelete→`fileman.delete`; ModuleInvoke→解析 `params_json`：有 `method` 用它、`args` 为其对象（否则去掉 method 的剩余键），否则 method="handle"；`call_raw` → `OperationResult::Json{json: data.to_string()}`。
- 对应 Java 运行时源码 `runtime/java/src/wsnext/`（自研，可 javac 1.8 编到 `crates/ws-shell/assets/wsruntime/`）：`WsRuntime.dispatch(byte[])`、`WsClassLoader.define`、`Json` 极简 JSON 读写、`MODULES LinkedHashMap<String,Class>`；模块 `CmExec.exec(Map)`（ProcessBuilder 合并 stderr，返回 exitCode/stdout）、`FileMan.list/read/write/mkdir/delete`（返回 Map，异常抛出由 WsRuntime 转 `{"ok":false,"code":"INTERNAL","err":..}`）。**注意**：模块类不能含匿名/嵌套 class（loader 只 define 单 class）。

### 6.3 【待实现·重点】`GluttonDriver` —— 直接用 glutton 的 payload

> 用户明确要这个：**用 `D:\work\glutton_re\payloads\payload\java\` 下的 glutton 载荷（loader + 模块 .class）**，按需加载。协议已通过 CFR 反编译完全确认（反编译产物持久化在 `D:\work\glutton_re\decompiled_java\{loader,CmdExecModule,InfoModule,FileManagerModule}.java`；Java 序列化真样本在 `...\javaser_samples.txt`，生成器 `DumpSer.java`）。

#### 6.3.1 载荷文件
- 初始 loader：`D:\work\glutton_re\payloads\payload\java\loader\{json,xor,xor_png,xor_png_json,xor_png_raw}\loader.class`（按 codec 选择；模板 decode/*.template 负责用 `{{key}}` 解密并以 `{{runtimekey}}` 存入 application；后续请求调用 `l.equals(pageContext)`）。
- Java 模块（默认包，直接 loadmodule 上传）：
  - `payload\java\info.class` → `InfoModule`
  - `payload\java\cmdexec.class` → `CmdExecModule`
  - `payload\java\filemanager.class` → `FileManagerModule`
  - 其他可扩展：`taskmanager_{linux,win_x64,win_x86}.class`（`TaskManagerModule` 需核实）、`database.class`、`coderunner.class`、`jvm_process.class`、`bof_x64/x86.class`、`reflective_dll_x64/x86.class`、`tcp_proxy.class`、`memoryspider.class`、`peexec` 等（同名 `payload/java/*.class` 全在 515 解包内；`payload/net_core`、`net_framework`、`nodejs` 下也有对应 dll/js 模块）。

#### 6.3.2 传输包壳（loader.java 确认）
- **请求 HTTP 体**（经 `TrafficCodec` 编码后的明文）：
  ```
  {"<bind_key>":"<base64>"}
  ```
  - `bind_key` = `profile.auth.password`（生成时替换 loader 常量 `K`/`glutton-bind-key`）
  - `base64` = `base64( gzip( xor(crypto_key, java_serialized_object) ) )`
  - `crypto_key` = `profile.auth.secret_key` 的 UTF-8 字节（生成时替换 loader 常量 `CK`/`689d8c242be5f6f0`），循环 XOR。
  - `dpj()` 解析：trim → 必须以 `{` 开头 `}` 结尾 → 找 `"<bind>"` → 冒号 → 第一个引号后到第二个引号的内容 → b64decode → gunzip → XOR。
  - 注意：**不经过 `Parameter` 格式、不经过 Godzilla**；`req_left/req_right` 应为空（模板 decode 整包解密后整段就是上述 JSON）。
- **响应 HTTP 体**：
  ```
  {"message":"<随机伪装语 TIPS 之一>","result":"<base64>"}
  ```
  - `result` = `base64( gzip( xor(crypto_key, java_serialized_result) ) )`；解析时取 `result` 后 b64decode→gunzip→XOR→Java 反序列化。
  - loader `equals()` 用 `catch (Throwable) return false` — 出错时响应可能为空（模板会继续执行后面的空脚本 → HTTP 200 空体），驱动需把空响应当错误处理。

#### 6.3.3 命令对象（Java 序列化 `java.util.HashMap<String,Object>`）
| 字段 | 说明 |
| :--- | :--- |
| `op` | `"loadmodule"` / `"invokemodule"` / `"listmodules"` |
| `moduleName` | 模块名（客户端自定义 key，建议 `"info"`/`"cmdexec"`/`"filemanager"`） |
| `implClassName` | loadmodule：要实例化的类全名（默认包：`InfoModule`/`CmdExecModule`/`FileManagerModule`） |
| `classMap` | loadmodule：`HashMap<String, byte[]>`，key=类的内部名（与 implClassName 一致，如 `"CmdExecModule"`），value=该 .class 文件字节 |
| `action` | invokemodule：方法名（反射匹配不区分大小写） |
| `args` | invokemodule：`Map<Object,Object>`（String 键/值；可含 byte[]、Boolean、Integer 等） |
| `elevatedContextId` | 可选（提权上下文，先跳过） |
| `isolatedProcessId` | 可选（隔离转发给 jvm_process 模块，先跳过） |

- loader 行为要点：
  - `loadModuleFromBytes`：`ms` 已含 moduleName → 直接返回；否则对 classMap 每项 `ClassLoader.defineClass(name, bytes, 0, len)`（忽略 LinkageError），然后 `Class.forName(implClassName, true, classLoader).newInstance()`（失败则存 Class 对象）。所以 `classMap` 的 key 必须等于类的二进制名，且类必须是 public 无参构造。
  - `invokeModule`：`loader.iv(moduleInstance, action, args)`：在实例类 `getMethods()` 找名字 equalsIgnoreCase 的方法：
    1. 单参 `Map`（`param[0].isAssignableFrom(args.getClass())`）→ `invoke(instance, args)`；
    2. 否则记录无参候选 `method`；
    3. 否则按 `ga(map)` 位置参数（args `"0"`,`"1"`,… 依次）匹配参数个数并反射调用；
    4. 最后调用无参候选；都失败抛 `IllegalStateException("iv:类:action")`。
    → 驱动传 `args` 为 HashMap；对 `info.basic`/`info.ping` 传空 HashMap 或 `{}`（`basic()` 无参：Map 参数方法不存在，0 参被选中）。
  - 响应经 `oo(object)` 序列化 → `xx` → `gzip` → `b64e` → JSON。object 即模块返回值（Map/List/byte[]/String/Boolean/Integer…）。
  - `loadmodule` 返回 `LinkedHashMap<moduleName, K>`；`listmodules` 同。

#### 6.3.4 模块 action/args/返回规格（CFR 反编译源码在 `decompiled_java\`）
- **`InfoModule`**
  - `ping()` → `{status:"ok", timestamp:"<iso>"}`
  - `basic()` → `{machineName, userName, osVersion, javaVersion, is64BitProcess(bool), is64BitOS(bool), processId(String), processorCount(int), currentDir, tempDir, runtimeDir, javaHome, javaExecCandidates(List<String>), javaExecPath, webDir, serverSoftware, ips(List), env(Map), drives, systemProperties(Map), programArgs, threadStack, timestamp}` → 映射 `BasicInfo{os:osVersion, user:userName, arch: is64BitProcess?"64":"32", hostname:machineName}`。
- **`CmdExecModule`**
  - `exec(Map)` / `cmd(Map)`；args：`program`（默认按 OS：`cmd.exe /c` 或 `/bin/sh -c`，传空串也可）、`command`（要执行的命令字符串，会作为最后一个参数追加）、`workdir`（空=当前目录）、可选 env map。
  - 返回（成功）：`{success:true, program, command, workdir, exitCode:int, outputBytes:byte[]}`（合并 stdout+stderr）
  - 返回（失败）：`{success:false, error:{code:"access_denied|invalid_args|not_found|io_error|error", message, exception, operation, workdir, program, command}}`
  - → `Operation::Cmd` 映射：`CmdExecModule.exec {program:"", command:<cmd>, workdir:""}` → `exitCode` + `outputBytes` UTF-8。
- **`FileManagerModule`**
  - `list(Map {path})` → 成功 `ArrayList<Map>`，每项 `{name, path(绝对), isDir(bool), size(Long; 目录为0), modifiedAt(String 秒), permission(String 如 "rw-")}`；失败 `{success:false, error:{code,message,exception,operation,path}}`。
  - `read(Map {path, base64(默认 true), encoding})` → `{path, size(Long), data(String; base64=true 时 base64 字符串)}`；失败同 err 结构。
  - `write(Map {path, data(String base64 默认; 或 byte[]), append(bool 默认 false), base64(bool 默认 true), encoding})` → `{success:true, path, bytes(int)}`；`upload(Map)` 同 `write` 但默认 append=false、base64=true；`touch(Map)` 默认 base64=false 写空/文本。
  - `mkdir(Map {path})` → `{success:true, path}`
  - `delete(Map {path, recursive(bool 默认 true)})` → `{success:true, path}`
  - `rename(Map {path, newPath?})` / `move` / `copy`（参数名见 `FileManagerModule.java`，写驱动前用 CFR 文件确认）/ `pwd()` / `large_upload` / `large_download` 等。
  - 错误统一 `{success:false, error:{code, message, exception, operation, path, targetPath?}}`。
- 其他模块（`taskmanager_*` 等）按需查阅对应反编译/字节码后同样以 `invokemodule` 接入。

#### 6.3.5 Rust 侧最小 Java 序列化编解码（**必须新写**，建议 `crates/ws-shell/src/javaser.rs`）

- 样本：`D:\work\glutton_re\decompiled_java\javaser_samples.txt`（`linkedmap`/`hashmap`/`arraylist`/`err` 四条 hex，均由本机 JDK1.8 `ObjectOutputStream` 生成）。
- 建议值模型：
  ```rust
  pub enum JValue { Null, Bool(bool), Int(i32), Long(i64), Float(f32), Double(f64),
      String(String), Bytes(Vec<u8>), List(Vec<JValue>), Map(Vec<(JValue,JValue)>), Other(String) }
  pub fn serialize(&JValue) -> Result<Vec<u8>>;   // writer 只需支持 Map(HashMap), String, Bytes, Bool, Int, Long, Null
  pub fn deserialize(&[u8]) -> Result<JValue>;    // parser 需支持 HashMap/LinkedHashMap/ArrayList/String/byte[]/Integer/Long/Boolean/Null/引用
  ```
- 流：`AC ED 00 05`；handle 基址 `0x7e0000`，**每个 classdesc / object / string / array / class 都按出现顺序分配 handle**：
  - `TC_CLASSDESC(0x72)`：分配 desc handle → name(utf u16) → suid 8B → flags 1B → fieldCount u16 → 每字段 `typecode(1B) + name(utf)`（`L`/`[` 字段还有 className1 = 一个 TC_STRING 对象）→ `TC_ENDBLOCKDATA(0x78)` → superClassDesc（TC_CLASSDESC 或 TC_REFERENCE 或 TC_NULL）。
  - `TC_OBJECT(0x73)`：写/读 classdesc（**已写过的 desc 用 `TC_REFERENCE(0x71)+handle`**）→ 分配 object handle → 按**父类→子类**顺序写各层 classdata（每类先默认字段，再若该类 flags&0x01(SC_WRITE_METHOD) 其 writeObject 数据直到 `TC_ENDBLOCKDATA`）。
  - `TC_STRING(0x74)` u16+modified UTF-8 / `TC_LONGSTRING(0x7C)`；`TC_ARRAY(0x75)` classdesc → array handle → int len → 元素；`TC_NULL(0x70)`；`TC_BLOCKDATA(0x77)` u8 len+bytes / `TC_BLOCKDATALONG(0x7A)` u32 len+bytes；`TC_REFERENCE(0x71)` u32 handle；`TC_ENUM(0x7E)` 等。
- 关键类描述符（来自样本）：
  - `java.util.HashMap`：suid `0507dac1c31660d1`，flags `03`，2 字段 `F loadFactor` `I threshold`，super=`TC_NULL`；classdata：float `3f400000`(0.75)、int `0000000c`(12)，然后 blockdata `77 08` + `00000010`(capacity 16)+`0000000N`(size) + N 对 key/value 对象 + `78`。**写请求用 HashMap 即可**。
  - `java.util.LinkedHashMap`：suid `34c04e5c106cc0fb`，flags `02`，1 字段 `Z accessOrder`，super=HashMap desc；classdata 顺序：HashMap 层(loadFactor/threshold + writeObject 数据含全部 entries) → LinkedHashMap 层 `accessOrder` 1 字节。
  - `java.util.ArrayList`：suid `7881d21d99c7619d`，flags `03`，字段 `I size`，super null；classdata：int size → blockdata `77 04` + int size → elements → `78`。
  - `[B` 数组：suid `acf317f8060854e0`，flags `02`，0 字段，super null；`TC_ARRAY` + int len + 原始字节。
  - `java.lang.Integer`：suid `12e2a0a4f7818738`，字段 `I value`，super=`java.lang.Number`(suid `86ac951d0b94e08b`, 0 字段, super null)；`java.lang.Long`：suid `3b8be490cc8f23df`，字段 `J value`，super=Number；`java.lang.Boolean`：suid `cd207280d59cfaee`，字段 `Z value`，super null。
  - 解析响应时 LinkedHashMap 的 entries 必须读懂；`modified UTF-8` 编码 `0x0000` 和 `0x0080..0x07FF` 2 字节、`0x0800..0xFFFF` 3 字节（代理对）。
- 验证方法：用本机 `java` 跑个小验证器（`ObjectInputStream` 读 Rust `serialize` 输出并打印），或用 `javaser_samples.txt` 做解析单测。

#### 6.3.6 `GluttonDriver` 接线建议
- `crates/ws-shell/assets/glutton_java/{cmdexec,info,filemanager}.class` ← 从 `D:\work\glutton_re\payloads\payload\java\` 复制 3 个 class（原始字节，经 `include_bytes!`）。
- `driver_for_runtime`：按 `profile.payload` 或 `cryption` 选择（例如 `profile.payload` 为 `glutton`/`java` 默认走 `GluttonDriver`；旧 WSNP 可保留给自研 `runtime/java` 模板，或直接删除 WsDriver）。
- `GluttonDriver { loaded: Mutex<HashSet<String>> }`：`ensure_loaded(module)` 发 `loadmodule`（仅第一次或未加载时）→ `invoke(module, action, args_map)`。
- 映射建议同 §6.2 但改调用 glutton 模块：
  - Test/Info → load `info` → `invoke("info","basic",{})`（或先 `ping`）
  - Cmd → load `cmdexec` → `invoke("cmdexec","exec",{program:"",command,workdir:""})`
  - FileList → load `filemanager` → `invoke("filemanager","list",{path})`
  - FileRead → `read {path, base64: true}` → `data_b64 = data`
  - FileWrite → `write {path, data: b64, append:false}`（`base64` 默认 true）
  - FileMkdir → `mkdir {path}`；FileDelete → `delete {path, recursive:true}`
  - Netstat → `cmdexec.exec` command=`netstat -an`（或后续 taskmanager 模块）
  - ModuleInvoke → `invoke(module, action, args)` 直接透传。
- 单测：可用纯 Rust mock channel 模拟 loader（按 §6.3.2/6.3.3 解析请求并返回 Java 序列化的 HashMap），并用 `javaser_samples.txt` 测真实序列化；更好：写一个小 Java 测试程序（本机 JDK）把 `loader.java`/模块跑起来做真机互操作（类似 `test_java_runtime.py`）。
- 参考实现时的注意事项：响应若为空（loader equals 抛异常）→ 报错；`classMap` value 必须是 `byte[]`（`JValue::Bytes`）；args 里布尔值传 `JValue::Bool`（`recursive`）；字符串一律 `JValue::String`。

---

## 7. `ws-generator` —— 模板与处理管线

- **`template.rs`**：`Vars { HashMap }`（`set/insert/get/with_core_keys(key,pass,runtime_key)`）；`render_template(template,&vars)` 替换 `{{name}}` 与 `__GLUTTON_*__`（映射：`BIND_KEY→bind_key, CRYPTO_KEY→crypto_key, RUNTIME_KEY→runtime_key, INJECTED_MARKER→injected_marker, TRIGGER_HEADER/VALUE, GZIP/GZIP_→gzip, PROFILE→profile, URL_PATTERN, FILTER_NAME`）；`find_unresolved_placeholders(text)`。
- **`patch.rs`**：`patch_java_class_utf8(&mut class, &[(&str,&str)]) -> Result<usize>`（解析 cp tag 1/3/4/5/6/7/8/9/10/11/12/15/16/17/18/19/20，原位替换 Utf8 字符串，超长报错、短了补空格）；`patch_dotnet_utf16`（UTF-16LE 原位替换，超长报错、短补 0）；`patch_node_utf8`、`patch_text_bytes`。
- **`processor.rs`**：`ShellProcessor` trait（`id/extensions/process`）；10 个 id：`none`、`jsp_escapes`（解析 `<%@…%>` 原样、`<%!…%>`→`<jsp:declaration>`、`<%…%>`→`<jsp:scriptlet>`，内容转 `&#x..;` 实体，外包 `<jsp:root xmlns:jsp=… version="1.2">`）、`jsp_none`、`aspx_unicode`（28 个 ASPX 关键字逐字符 `\uXXXX`，`.` 除外）、`aspx_junk`（含点关键字 `.` → `./**/`，无点关键字首字符 `\uXXXX`）、`csharp_none`、`asp_utf7`（去 `<%`/`%>`，前置 `\nResponse.codepage=65001:\n`，base64(UTF-16BE) 去 `=`、`/`→`,`，包 `<%\0@codepage='65000'0000%><%+…-%>`）、`php_none`、`php_const_include`（内嵌 bypass 模板，`xorEncrypt=data XOR sha256(pass)` base64 填入 `8WRl51GXKPkn8kusti7u8M8zWg==`，替换 MYPATH 随机名、`/*zs*/` 随机注释；`extract_php_pass` 解析 `$pass='x'` 或 `$_POST['x']`）、`php_const_eval`（模板2，`<?php` 后 XOR sha256(PHP_URL_* 对应值 0..7)，`eval` 执行）。`find_processor(name, ext)`、`processor_names()`、`processors_for_extension(ext)`。
- **`generator.rs`**：`GeneratorService { templates: HashMap<String, Vec<u8>> }`：`register_template/get_template/template_names/render_text_template(name,&Vars)/generate_bytes(name,&[(String,String)])`（按魔数分派：CAFEBABE→Java CP 修补、MZ→.NET UTF-16、否则文本）、`generate(&GenerateRequest{template,replacements,filename}) -> GenerateOutput{bytes,filename,warnings}`、`generate_with_processor(&req, processor)`。
- **缺口**：没有内置模板资源。可从 `D:\work\glutton_re\payloads\template\server\**`（51 个模板）或 GSL5 jar 资源复制并启动时注册；`ws pack extract` 可解密 glutton config.bin 得到全部模板。

---

## 8. `ws-storage` —— SQLite

- `Storage { conn: rusqlite::Connection }`：`open(path)`、`open_in_memory()`、`migrate()`（WAL + foreign_keys + schema + user_version=1）、`schema_version()`。
- **表结构（`store.rs` 中 `SCHEMA` 常量）**：
  - `shells(id PK, url, runtime, server_mode, payload, cryption, encoding, auth_enc BLOB, headers_json, req_left, req_right, c2_profile, proxy_json, timeouts_json, chunk_json, remark, note, extras_json, created_at, updated_at)` —— `auth_enc` 用 `SecretBox::seal_json(&auth, aad=shell_id)`。
  - `shell_env(shell_id, key, value, PK(shell_id,key))`
  - `shell_groups(group_id PK, name)`
  - `database_configs(id PK, shell_id, name, db_type, access_mode, host, port, username, password_enc, driver, connection_mode, connection_string, service_name, oracle_connect_mode, file_path, datasource_* …, created_at, updated_at)`
  - `settings(key PK, value)`
  - `c2_profiles(name PK, body, updated_at)`
  - `plugins_state(plugin_id PK, enabled, config_json, updated_at)`
  - `web_users(username PK, password_hash, role, enabled, created_at, updated_at)`
  - `audit_log(id AUTOINCREMENT, ts, actor, shell_id, action, params_digest, result_status, detail)`
  - `tasks(id PK, kind, shell_id, status, created_at, finished_at, summary)`
- 仓储方法：`save_shell(profile, vault)`（upsert，validate，密封 auth）、`get_shell(id, vault)`（解密 auth + 载入 env）、`list_shells(vault)`、`delete_shell`、`set_shell_env/get_shell_env`、`set_setting/get_setting`、`save_c2_profile/get_c2_profile/list_c2_profiles/delete_c2_profile`、`upsert_web_user/get_web_user/list_web_users/update_web_user_password`、`write_audit/list_audit(limit) -> Vec<AuditEntry>`（AuditEntry 可 serde）。
- `import.rs`：
  - `parse_header_lines(text)`（`Name: value` 行→Vec）
  - `import_gsl5_db(path, vault)` 只读打开旧 `shell`/`shellEnv`/`seting`/`web_users` → 映射（`runtime_from_gsl5_payload`：JavaDynamicPayload→java, CSharp→net_framework, NetCore→net_core, NodeJS→nodejs, Php→php, Asp→asp；cryption 小写；encoding；proxyType NO_PROXY→off；env 的 `c2Profile` 回填 profile.c2_profile；web_users 原样存 pbkdf2 hash）。
  - `import_glutton_db(path, vault)` 只读 `servers`/`settings` → id=`glutton-<id>`、runtime/server_mode/cryption(algorithm)/auth(pass/key)/headers(header_text)/proxy/timeouts(秒×1000)/chunk。
  - `import_c2_profiles_dir(dir)` 读 `*.profile` 存 c2_profiles。
  - `ImportReport { source, shells, env, settings, users, profiles, skipped }`。

---

## 9. `ws-plugin` —— 插件与异步任务

- **`registry.rs`**：
  - `AccessMode { ReadOnly, Mutating }`；`McpToolMeta { name, description, long_running }`
  - `PluginMeta { id, name, category, description, supported_payloads, access_mode, schema: serde_json::Value (JSON Schema), mcp_tools }`
  - `PluginOutput { Json(Value), Text{content,truncated}, File{name,data} }` + `to_json()`
  - `PluginCtx { session: Arc<ShellSession>, shell_id }`：`new(session)`、`exec(op) -> OperationResult`
  - `#[async_trait] pub trait Plugin: Send + Sync { fn meta(&self)->PluginMeta; async fn execute(&self, ctx:&PluginCtx, params: Value, task:&TaskHandle)->Result<PluginOutput>; }`
  - `PluginRegistry { plugins: Vec<Arc<dyn Plugin>> }`：`new/with_builtins/register/list(按 id 排序)/get(id)/len/invoke(session, plugin_id, params, tasks)`（`params.async==true` 或任一 mcp_tool.long_running → `tasks.spawn_with` 返回 `{task_id, status:"queued"}`，否则同步执行返回 `output.to_json()`）。
  - `schema_object(properties, required)` 辅助。
- **`task.rs`**：`TaskState { Queued, Running, Done, Failed, Cancelled }`；`TaskStatus { id, kind, shell_id, state, created_at_ms, finished_at_ms, progress_done, progress_total, message, pages, total_chars, error, preview }`；`TaskPage { id, page, pages, content, state }`；`TaskHandle { progress(done,total,msg), cancelled(), is_cancelled(), detached() }`；`TaskManager::new(ttl, page_size)`：`page_size()`、`spawn_with(kind, shell_id, f: FnOnce(TaskHandle)->Fut<Result<Value>>) -> id`、`status(id)`、`page(id, page)`、`cancel(id)`、`list()`、`evict_expired()`；结果超过 page_size 字符按字符切片分页，否则存 preview。
- **`builtin.rs` 14 个内建插件**（id / access / schema）：
  `diag.echo`(RO,{message}), `diag.sleep`(RO, 长任务, {ms}), `sys.info`(RO), `sys.cmd`(M,{command}), `net.netstat`(RO), `file.list`(RO,{path}), `file.read`(RO,{path}), `file.write`(M,{path,data_b64}), `file.mkdir`(M,{path}), `file.delete`(M,{path}), `file.upload_b64`(M,长任务,{path,data_b64}，按 chunk 分块 FileWrite), `module.invoke`(M,{module,params_json}), `db.query`(RO,{sql,connection})，`util.codec`(RO,{codec,mode,key,bind_key,data_b64})。每个插件映射到 `Operation`（或本地 codec）。

---

## 10. `ws-server` —— REST/WS/WebUI

- **`lib.rs`**：`ServerConfig { bind, port(8088), require_auth, api_token, session_ttl_secs(1800), task_ttl_secs(600), page_size(12000) }`；`build_state(storage, vault, &cfg) -> Arc<AppState>`；`serve(state, bind, port)`。
- **`state.rs`**：`AppState { storage: Mutex<Storage>, vault: SecretBox, sessions: Arc<SessionManager>, plugins: PluginRegistry, tasks: TaskManager, generator: Mutex<GeneratorService>, auth: AuthState, events: broadcast::Sender<EventMessage>, started, version }`：
  - `emit(event, shell_id, data)` 广播；`audit(actor, shell_id, action, params_digest, status, detail)` 写库；
  - `authorize(&HeaderMap)->Actor{name,role}`（require_auth=false 一律 `local/admin`；否则 Bearer token 查 `AuthState`）、`authorize_write`（非 viewer）、`authorize_admin`；
  - `session(id)`：会话池命中否则从 storage 读 profile + 可选 c2 profile(`C2Profile::parse`) → `build_session` → 入池；`get_profile(id)`；
  - `public_profile(&ShellProfile)`：对外隐藏密文（`auth.has_password/...`）；`req_str(body,key)`。
  - `ApiError{status,message}` + `IntoResponse` 输出 `{"error":...}` + `From<WsError>` 映射（NotFound→404，Validation/Codec/Generator→400，其它 500）。
- **`auth.rs`**：`hash_password`（Argon2id PHC）、`pbkdf2_hmac_sha256`、`verify_password`（支持 `$argon2…` 与 GSL5 `pbkdf2$iter$salt_b64$hash_b64`）、`AuthState { tokens: DashMap<token,TokenInfo>, require_auth, api_token }`（`issue_token/revoke_token/lookup`，api_token 常量时间比较）、`extract_bearer`、`constant_time_eq`。
- **`routes.rs`（所有路由，`:id` 为 `{id}`）**：
  - 页面：`GET /`、`GET /ui` → 内嵌 `static/index.html`。
  - `GET /api/health`（开放）
  - Auth：`POST /api/auth/login {username,password}→{token,username,role}`；`POST /api/auth/logout`；`GET /api/auth/me`；`POST /api/auth/register {username,password,role?}`（首个用户无鉴权即 admin，否则需 admin）；`PUT /api/auth/password {old_password?,new_password,username?}`；`GET /api/auth/users`（admin）
  - Shells：`GET /api/shells`；`POST /api/shells`（body=ShellProfile JSON → 201）；`GET/PUT/DELETE /api/shells/{id}`（PUT 时 auth 留空则保留旧值；PUT/DELETE 清会话）；`POST /api/shells/{id}/test`→`{shell_id,connected,info}`；`POST /api/shells/{id}/close`；`GET/PUT /api/shells/{id}/note`
  - 操作：`POST /api/shells/{id}/cmd {command}→{exit_code,stdout}`；`GET /api/shells/{id}/info`；`GET /api/shells/{id}/netstat→{text}`
  - 文件：`GET /api/shells/{id}/files?path=→{entries}`；`GET …/files/read?path=→{path,data_b64,size,text}`；`GET …/files/download?path=`(同上)；`POST …/files/write {path,data_b64}→{ok,size}`；`POST …/files/upload {path,data_b64}`（按 profile.chunk.upload_bytes 分块 FileWrite→`{ok,size,chunks}`）；`POST …/files/mkdir`；`POST …/files/delete`
  - 插件/任务：`GET /api/plugins→{plugins:[PluginMeta]}`；`POST /api/shells/{id}/plugins/{plugin}/execute {params}`（按 access_mode 校验写权限）；`GET /api/tasks`；`POST /api/tasks/evict`；`GET /api/tasks/{id}`；`GET /api/tasks/{id}/page/{page}`；`POST /api/tasks/{id}/cancel`
  - 生成器：`GET /api/generator/templates`；`POST /api/generator/register {name,data_b64}`；`POST /api/webshell/generate {template, vars?{k:v}|replacements?[[k,v]], filename?, processor?}` → `{filename,size,warnings,data_b64}`
  - C2Profiles：`GET /api/c2profiles→{profiles}`；`GET/PUT/DELETE /api/c2profiles/{name}`（PUT {body} 先 `C2Profile::parse` 校验）
  - 设置/审计：`GET/PUT /api/settings/{key}`（PUT {value}）；`GET /api/audit?limit=`
  - 每个写操作 `audit()` + `emit("shells", id, …)`；Body 上限 32 MiB。
- **`ws.rs`**：`GET /ws/events`（鉴权后订阅 `events` broadcast，转发 `{event,shell_id,data,ts_ms}`）；`GET /ws/terminal/{id}`（文本帧一行命令→`Operation::Cmd`→回 `{ok,exit_code,stdout}`/`{ok:false,error}`）。
- **`static/index.html`**：单文件暗色控制台（token 存储 localStorage、Shell 列表/新增/测试、工作区 Tab：命令/文件/插件/任务/生成器/审计）。

---

## 11. `ws-mcp` —— MCP 网关

- **`lib.rs`**：`McpConfig { bind(127.0.0.1), port(9123), token: Option<String>, read_only, allowed_hosts: Vec, allowed_origins: Vec, max_body_bytes(1MiB), page_size(12000) }`；`McpContext { state: Arc<AppState>, config, sse_sessions: DashMap<sessionId, mpsc::Sender<Event>> }`：
  - `authorize(headers)`：allowed_hosts 校验 Host、allowed_origins 校验 Origin（非空才校验）→ 若 config.token 非空用常量时间 Bearer 校验，否则回退 `state.authorize`。
  - `handle_rpc(Value) -> Option<Value>`：无 `id` 即通知返回 None；方法：`initialize`（protocolVersion 回显/默认 `2025-03-26`，capabilities.tools，serverInfo `ws-next`）、`ping`、`tools/list`（`tools::list_tools`）、`tools/call`（`{name,arguments}` → `tools::call_tool`；成功/失败都包成 `result: { content:[{type:"text", text: envelope_json}], isError }`，envelope = `{"untrusted":true,"source":"ws-next","tool":name,"result"|"error":…}`，文本超过 page_size 截断为 `{"untrusted":true,"truncated":true,"total_chars","pages","page":0,"content"}`）；未知方法 → JSON-RPC error `-32601`。
  - HTTP：`POST /mcp`（支持 JSON 数组批处理；通知→202 空体）、`GET /mcp`→405、`GET /sse`（SSE：首事件 `event: endpoint` data `/message?sessionId=<uuid>`；keepAlive）、`POST /message?sessionId=`（JSON-RPC → 结果以 `event: message` 推回 SSE，200 `{ok:true}`）、`GET /health`（开放）、`GET /config`（鉴权）。Body 限制 `max_body_bytes`。
- **`tools.rs`**：`core_tools()` 23 个核心工具（name/desc/inputSchema/mutating）：`health`、`shell.list`、`shell.get`、`shell.test`、`shell.info`、`shell.cmd`、`shell.netstat`、`shell.files.list`、`shell.files.read`、`shell.files.write`、`shell.files.mkdir`、`shell.files.delete`、`plugin.list`、`plugin.invoke`、`task.list`、`task.status`、`task.page`、`task.cancel`、`webshell.generate`、`c2profile.list`、`c2profile.get`、`settings.get`、`audit.list`；`list_tools(ctx)` 合并核心 + 所有插件 `mcp_tools`（名字=插件 id 或 `<id>:<tool>`，schema 自动插入 `shell_id` 必填项，annotations readOnlyHint/destructiveHint/longRunning）；`call_tool(ctx, name, args)`：先查插件（id 或 `id:tool`，Mutating 在 read_only 下拒绝；`shell_id` 取 `state.session`），否则核心 match（写类工具先 `ensure_writable`）。

---

## 12. `ws-cli`（`ws` 二进制）

| 子命令 | 功能 |
| :--- | :--- |
| `ws pack info <file>` | 解析明文 GOFF/GPAK，打印版本/entry 列表 |
| `ws pack extract <config.bin> --machine-code <hex> --out <dir>` | 离线密钥解密外层→解析→逐条解密落盘（路径安全校验）→`manifest.json` |
| `ws gen render <template> [--var k=v]… [-o out] [--processor id] [--filename x.jsp]` | 文本模板渲染 + 可选处理器 |
| `ws gen patch <file> [--replace from=to]… [-o out]` | 按魔数分派 Java/.NET/文本修补 |
| `ws storage init <db>` | 建库/迁移 schema |
| `ws import gsl5|glutton <path> --db <db>` | 调 `ws_storage` 导入器，打印 ImportReport JSON |
| `ws import profiles <dir> --db <db>` | 导入 *.profile |
| `ws serve --db <db> [--bind] [--port 8088] [--token x] [--require-auth]` | 起 ws-server（token 设置则启用鉴权） |
| `ws mcp --db <db> [--bind] [--port 9123] [--token x] [--read-only] [--allowed-host] [--allowed-origin]` | 起 ws-mcp |
| `ws list codecs|processors|plugins` | 打印注册表 JSON |

vault 密钥：`local_vault()` = `collect_machine_code()` 或退化固定字符串 `ws-next-local-machine`。

---

## 13. 桌面端 `apps/ws-desktop`（P2 源码级）

- Tauri 2 壳：`main.rs` 先起线程 tokio runtime `ws_server::serve(state, "127.0.0.1", 17888)`（state 由 `%APPDATA%\ws-next\data.db` + `SecretBox::from_machine_code` 构建），再 `tauri::Builder::default().invoke_handler(generate_handler![server_url]).run(generate_context!())`。
- `tauri.conf.json`：`frontendDist: "webui"`、窗口 1360×860、csp null。
- `webui/index.html`：控制台副本，`API_BASE='http://127.0.0.1:17888'`。
- **未编译**（本机 GNU 工具链无 MSVC/Tauri 依赖），需在装有 VS Build Tools 的机器 `cargo tauri build`。

---

## 14. 测试与验证现状（2026-12-21）

- `cargo test --workspace`：**97 通过** — ws-core 17、ws-codec 25、ws-generator 15、ws-transport 5、ws-storage 8、ws-shell 6（unit 4 + loopback 2）、ws-plugin 7、ws-server 9、ws-mcp 5。
- `cargo clippy --workspace --all-targets -- -D warnings`：0 告警；`cargo fmt --check` 通过。
- `ws pack extract D:\tool\taotie\mcp\config.bin --machine-code 68aabe04c2f547951c778ff27af524a7`：**515/515** 与 `D:\work\glutton_re\payloads_manifest.json` 名称/size/sha256 **0 差异**。
- `python scripts/test_java_runtime.py`：真 JVM 跑 WSNP v1 12 条请求全部通过。

---

## 15. 待办总清单（按优先级）

| # | 任务 | 规格位置 | 涉及文件 |
| :--- | :--- | :--- | :--- |
| 1 | **Java 序列化编解码**（writer: HashMap/String/byte[]/Bool/Int/Long；parser: HashMap/LinkedHashMap/ArrayList/byte[]/Integer/Long/Boolean/String/引用） | §6.3.5 + `D:\work\glutton_re\decompiled_java\javaser_samples.txt` | 新建 `crates/ws-shell/src/javaser.rs` |
| 2 | **`GluttonDriver`**：用 glutton `payload/java/{cmdexec,info,filemanager}.class` 按需 `loadmodule` + `invokemodule`；外层 JSON（bind_key）+ b64/gzip/xor(secret_key) | §6.3.1–6.3.6 | 新建 `crates/ws-shell/src/glutton.rs`、assets、`factory.rs` 选择逻辑、`lib.rs` 导出；可删或保留 `wsdriver.rs`（按 `profile.payload`/`cryption` 分流：glutton 载荷走 GluttonDriver） |
| 3 | 其余 glutton 模块接入（taskmanager/database/coderunner/jvm_process/bof/reflective_dll/tcp_proxy…）与非 Java 语言（net_core/net_framework/nodejs/php/asp 对应 515 解包里 payload/*） | `D:\work\glutton_re\payloads\payload\` + 伪代码 `pseudo\` | ws-shell driver + 新模块封装（插件） |
| 4 | 生成器模板：把 loader（glutton `template/server/java/mini/*` 或自研模板）与 `WsRuntime`/GluttonLoader 装载流程串起来；内置模板资源（从 config.bin 解出的 51 个 `template/server/**` 加载）| §7 + `D:\work\glutton_re\payloads\template\` | ws-generator（新增 `load_templates_from_dir`/AssetPack 读取）、ws-server 启动加载 |
| 5 | Tunnel（SOCKS5 / 端口转发 / 反向）与 PTY 流式终端（现只有行级 cmd WS） | 参考 GSL5 `TunnelManager/TunnelApi`、glutton `port_forward` | 新模块（ws-plugin/ws-server）+ Operation 扩展 |
| 6 | 前端 Vue3 化（现为单文件 vanilla JS 控制台）+ Tauri 实编译 | `apps/ws-desktop`、`crates/ws-server/static/index.html` | apps/ws-desktop、frontend |
| 7 | MCP 细节补齐：`Mcp-Session-Id` 会话头、Streamable HTTP 的 GET SSE 流、外部 MCP 客户端、更多工具（c2profile 写、settings 写、shell CRUD） | §11 | ws-mcp |
| 8 | 删除/整理历史残留：确认不再引用的 WSNP 自研线（`runtime/java/`、`assets/wsruntime/`、`scripts/test_java_runtime.py`、`wsdriver.rs`）是否保留（建议：保留为「自有协议/自有载荷」备选驱动，`factory` 按 payload 名分流） | — | ws-shell/ws-generator |

---

## 16. 关键参考文件速查

- glutton 完整架构报告（含 §7 config.bin 加密格式、§8 伪代码索引、§9 载荷表）：`D:\work\glutton_client_analysis_2.md`
- glutton Hex-Rays 伪代码（36 份）：`D:\work\glutton_re\pseudo\`（traffic_encoders / runtime_payload / runtime_payload_decrypt / runtime_payload_generate / runtime_server_template / runtime_gpak / runtime_crypto / runtime_client / module_bof / module_reflective_dll / tauri_* …）
- glutton 515 解密载荷：`D:\work\glutton_re\payloads\`（`payload/java/loader/*/loader.class`、`payload/java/{cmdexec,info,filemanager,taskmanager_*,database,coderunner,jvm_process,bof_*,reflective_dll_*,tcp_proxy,memoryspider,...}.class`、`payload/{net_core,net_framework,nodejs,...}/`、`template/server/**`）
- glutton loader/模块反编译 Java 源码：`D:\work\glutton_re\decompiled_java\{loader,CmdExecModule,InfoModule,FileManagerModule}.java`
- Java 序列化真样本：`D:\work\glutton_re\decompiled_java\javaser_samples.txt`（+生成器 `DumpSer.java`）
- GSL5 源码：`D:\tool\gsl5-web\src\`；jar：`D:\tool\gsl5-web\out\artifacts\gsl5_jar\gsl5.jar`；旧库 `...\data.db`、`profile\*.profile`
- 当前项目文档：`docs\COMPARISON.md`、`ARCHITECTURE.md`、`ROADMAP.md`、`PROGRESS.md`、本文档
