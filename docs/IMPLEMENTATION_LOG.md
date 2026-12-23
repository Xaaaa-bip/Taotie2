# ws-next Implementation Log

Tracks incremental milestone execution against `docs/PROJECT_TREE.md` §5 and §8 without modifying existing design documents.

---

## Step ① — `crates/ws-protocol` (Completed in Prior Session)

- **Scope**: Wire-protocol encoding/decoding decoupled from HTTP transport.
- **Files**:
  - `crates/ws-protocol/src/lib.rs`
  - `crates/ws-protocol/src/javaser.rs`
  - `crates/ws-protocol/src/glutton/{mod,envelope,command,result}.rs`
- **Verification**: Included in workspace regression (`cargo test --workspace -j 4`, all passing).

---

## Step ②a — `crates/ws-runtime` Skeleton & Drivers (Completed in Prior Session)

- **Scope**: Language-neutral operation model, runtime driver trait/registry, JSON / WSNP / runtime drivers.
- **Files**:
  - `crates/ws-runtime/src/{lib,operation,traits,registry,json_driver}.rs`
  - `crates/ws-runtime/src/wsnp/mod.rs`
  - `crates/ws-runtime/src/glutton/{mod,assets,java,net_framework,net_core,nodejs}.rs`
- **Integration**: Re-exported from `crates/ws-shell/src/lib.rs` to avoid circular dependencies (`ws-core <- ws-runtime <- ws-shell`).
- **Verification**: Included in workspace regression (`113 tests` green).

---

## Step ③ — Directory & Module Split Refactoring (Completed in Prior Session)

- **Scope**: File-level modular split across traffic codecs, generator processors/obfuscators/patchers, builtin plugins, and axum server routes/WebSockets:
  - `crates/ws-traffic/src/{lib,c2profile,chain,context,registry}.rs`, `codec/{mod,glutton/*,gsl5/*}.rs`
  - `crates/ws-generator/src/{lib,generator,loader_pack,template}.rs`, `{patch,processor,obfuscate}/*.rs`
  - `crates/ws-plugin/src/builtin/{mod,system,file,database,module,utility}.rs`
  - `crates/ws-server/src/routes/{mod,ui,health,auth,shells,ops,files,plugins,tasks,generator,c2profiles,settings,audit}.rs` and `ws/{mod,events,terminal}.rs`
- **Verification**: Included in workspace regression (`cargo fmt --all`, `cargo test --workspace -j 4`, `cargo clippy --workspace --all-targets -j 4 -- -D warnings` all green).

---

## Step ⑥ — `apps/ws-desktop` Tauri 2 + Vue 3 Frontend Migration

### 1. Structural Changes

- Root `Cargo.toml` unchanged (`apps/ws-desktop` remains in `exclude`).
- `crates/` untouched (0 modifications).
- Existing `docs/*.md` untouched (only created `docs/IMPLEMENTATION_LOG.md`).
- Legacy transition UI `apps/ws-desktop/webui/index.html` preserved untouched.
- Removed legacy root-level desktop Rust files (`apps/ws-desktop/{Cargo.toml,build.rs,tauri.conf.json,src/main.rs}`) after migrating them into `apps/ws-desktop/src-tauri/`.

### 2. Rust Tauri 2 Crate (`apps/ws-desktop/src-tauri/` — 37 files)

- **Manifest & Config**:
  - `Cargo.toml` (standalone `[workspace]`, `ws-next-desktop` bin + `ws_next_desktop_lib` lib, Tauri 2 deps, path links to `../../../crates/ws-{core,storage,server,shell,plugin,generator,traffic}`)
  - `build.rs` (`tauri_build::build()`)
  - `tauri.conf.json` (Tauri 2 schema, `frontendDist: "../frontend/dist"`, `devUrl: "http://127.0.0.1:5173"`, main window `1360x860`, icons configured)
  - `icons/{32x32.png,128x128.png,icon.png,icon.ico}`
- **Runtime Entry & State**:
  - `src/main.rs`: launches embedded `ws-server` on `127.0.0.1:17888` with `%APPDATA%\ws-next\data.db`, builds `DesktopState`, runs `ws_next_desktop_lib::run(...)`.
  - `src/lib.rs`: initializes `main` window `WindowInitPayload`, manages `DesktopState`, registers all IPC commands in `tauri::generate_handler![...]`.
  - `src/state.rs`: `DesktopState` wrapping `Arc<ws_server::AppState>`, `WindowOwnership`, `LocalAuthState`, `AssetHandler`, transfer/tunnel state maps, clipboard cache.
- **SQLite Adapters (`src/adapters/sqlite/`)**:
  - `mod.rs`, `migrations.rs`, `settings.rs`, `shell_repo.rs` — thin repositories reusing `ws_storage::Storage` and `ws_core::crypto::SecretBox`.
- **Services (`src/services/`)**:
  - `mappers.rs` — DTO conversion aligned with `ws_server::state::public_profile` and frontend TypeScript contracts.
  - `windowing/{mod,ownership,payload}.rs` — multi-window parent/child ownership registry, per-target manager deduplication, and `window.__WS_INIT__` JS injection script generator.
  - `auth/{mod,state,asset_handler}.rs` — local unlock/session status + `ws_core::assetpack::AssetPack` asset resolution.
- **Commands (`src/commands/`)**:
  - `mod.rs`, `server.rs`, `shell.rs`, `files.rs`, `plugins.rs`, `generator.rs`, `c2profile.rs`, `auth.rs`, `settings.rs`, `window.rs`, `clipboard.rs`, `audit.rs`, `tunnels.rs` — thin `#[tauri::command]` forwarders delegating to `DesktopState` / `ws-*` crates.

### 3. Vue 3 + Vite + TypeScript Frontend (`apps/ws-desktop/frontend/` — 92 source/config files)

- **Config & Multi-Window HTML Entries**:
  - `package.json`, `vite.config.ts`, `tsconfig.json`, `src/env.d.ts`, `src/styles/theme.css`, `src/assets/fonts/source-han-sans-sc/{fonts.css,README.md}`
  - 7 HTML entries: `index.html`, `auth.html`, `manager.html`, `generator.html`, `editor.html`, `dialog.html`, `utility.html` (all declaring `<meta name="color-scheme" content="light dark">`).
- **Core Bootstrap & Windows**:
  - `src/main.ts` (Pinia, Element Plus + dark vars, AG Grid `AllCommunityModule`, theme sync, event bus)
  - `src/App.vue` (dispatches `auth` gate and the 6 window root components from `window.__WS_INIT__` / URL / `data-window`)
  - `src/windows/{MainWindowApp,ManagerWindowApp,GeneratorWindowApp,EditorWindowApp,DialogWindowApp,UtilityWindowApp}.vue`
- **Types, Services, Stores**:
  - `src/types/{index,shell,plugin,task,window,api}.ts`
  - `src/services/{index,ipc,http,events,tasks,plugins}.ts` — unified `ControlClient` auto-selecting Tauri IPC (`ipc.ts`) vs REST+WebSocket (`http.ts`)
  - `src/stores/{shellStore,taskStore,pluginStore,windowStore,authStore,settingsStore}.ts`
- **Shared Components (`src/components/` — 11 components)**:
  - `WindowShell.vue`, `AppEmptyState.vue`, `AppInstanceTabs.vue`, `AppLogPanel.vue`, `SystemContextMenu.vue`, `TokenManagerPanel.vue`, `PluginDynamicForm.vue`, `TaskDrawer.vue`, `CodeEditor.vue` (CodeMirror 6), `FileIcon.vue`, `Terminal.vue` (`/ws/terminal/{id}` + RPC fallback)
- **Pages (`src/pages/` — 20 pages)**:
  - `ServerFormPage.vue`, `ServerTestPage.vue`, `ServerConnectPage.vue`, `ServerManagerPage.vue`, `ServerGeneratorPage.vue`, `MemshellGeneratorPage.vue`, `FileTransferPage.vue`, `FilePickerPage.vue`, `FileActionPage.vue`, `DatabaseConfigPage.vue`, `MessageBoxPage.vue`, `SettingsPage.vue`, `AboutPage.vue`, `ZipCompressTaskPage.vue`, `ZipViewerPage.vue`, `InteractiveShellSettingsPage.vue`, `PortForwardLogPage.vue`, `C2ProfileManagePage.vue`, `McpManagePage.vue`, `AuditTasksPage.vue`
- **Target Workbench Tabs (`src/pages/server-manager/` — 20 tabs)**:
  - `BaseInfoTab.vue`, `CmdExecTab.vue`, `FileManagerTab.vue`, `TaskManagerTab.vue`, `BofLoaderTab.vue`, `ReflectiveDllTab.vue`, `CSharpToolsTab.vue`, `JavaToolsTab.vue`, `CodeRunnerTab.vue`, `DatabaseTab.vue`, `MemorySpiderTab.vue`, `MemshellInjectorTab.vue`, `PluginTab.vue`, `NetworkTab.vue`, `PortForwardTab.vue`, `RepeaterTab.vue`, `JvmChildProcessTab.vue`, `InteractiveShellTab.vue`, `TunnelsTab.vue`, `AuditTab.vue`

---

## Verification Results

### 1. Frontend (`apps/ws-desktop/frontend`)

- **Environment**: Node `v24.13.0`, npm `11.6.2` (`D:\cc\node`).
- **`npm install --no-audit --no-fund`**: **PASS** (`added 103 packages in 47s`, exit code `0`).
- **`npm run build`** (`vue-tsc --noEmit && vite build`):
  - Initial run flagged 1 TypeScript strict-mode implicit `any` in `src/pages/SettingsPage.vue:56` (`@change` handler parameter); fixed by adding explicit union type annotation.
  - Re-run: **PASS** (`✓ 1757 modules transformed`, `✓ built in 6.86s`, exit code `0`).
- **Build Artifacts (`apps/ws-desktop/frontend/dist/`)**:
  - `dist/index.html` (512 B)
  - `dist/auth.html` (504 B)
  - `dist/manager.html` (516 B)
  - `dist/generator.html` (511 B)
  - `dist/editor.html` (505 B)
  - `dist/dialog.html` (505 B)
  - `dist/utility.html` (507 B)
  - `dist/assets/main-BSAJg2t4.css` (378.42 kB / gzip 52.07 kB)
  - `dist/assets/main-Bo_OsJKR.js` (2,581.12 kB / gzip 800.46 kB)

### 2. Desktop Rust Crate (`apps/ws-desktop/src-tauri`)

- **Syntax & Format Check (`rustfmt --edition 2021` on all 30 `.rs` files)**: **PASS** (exit code `0`, zero syntax errors).
- **JSON Config Check (`tauri.conf.json`)**: **PASS** (valid JSON).
- **`cargo check -j 4`**: **BLOCKED BY UPSTREAM MIRROR 504**.
  - Dependency resolution succeeded and generated `apps/ws-desktop/src-tauri/Cargo.lock`.
  - Crate download failed repeatedly against configured mirror `https://rsproxy.cn/api/v1/crates/.../download` with `HTTP 504 Gateway Time-out` (e.g. `regex 1.13.2`, `rustc_version 0.4.1`, `schemars_derive 0.8.22`).
  - `cargo check --offline -j 4` exited `101` because Tauri 2 transitive dependencies (e.g. `aho-corasick v1.1.5`) are not yet cached locally.

### 3. Workspace Regression (`D:\tool\ws-next`)

- **`cargo fmt --all`**: **PASS** (exit code `0`).
- **`cargo test --workspace -j 4`**: **PASS** (`113 passed; 0 failed; 0 ignored`, exit code `0`).
- **`cargo clippy --workspace --all-targets -j 4 -- -D warnings`**: **PASS** (0 warnings, exit code `0`).

---

## Residual / Follow-up Items

1. **Tauri 2 Full Compile/Link**: Re-run `cargo check -j 4` inside `apps/ws-desktop/src-tauri` once crates.io / `rsproxy.cn` mirror recovers (or when Tauri 2 crates are populated in local Cargo cache) to verify full Tauri 2 macro expansion and WebView2 linking on Windows.
2. **Workbench Tab Wiring**: `ServerManagerPage.vue` currently mounts `BaseInfoTab`, `CmdExecTab`, and `FileManagerTab` directly and renders lightweight placeholders for the remaining tab views (`PortForwardTab`, `RepeaterTab`, `JvmChildProcessTab`, `InteractiveShellTab`, `TunnelsTab`, `AuditTab`, etc. exist as standalone Vue files ready to be wired into `ServerManagerPage.vue` and backed by Step ⑤ tunnels/PTY APIs).
3. **Bundle Splitting**: Vite emitted a chunk-size advisory (`main-*.js` > 500 kB due to Element Plus + AG Grid + CodeMirror 6 in one entry chunk); add `rollupOptions.output.manualChunks` or async route splitting when optimizing startup time.
4. **`ws-server` Static Hosting**: `crates/ws-server/src/routes/ui.rs` was kept untouched per constraints (still serves `crates/ws-server/static/index.html`); switch to serving `apps/ws-desktop/frontend/dist` when transitioning off the legacy single-file UI.
5. **Bundled Fonts**: `apps/ws-desktop/frontend/src/assets/fonts/source-han-sans-sc/` contains `fonts.css` with local/system fallback stack; add `.woff2` font files during release packaging.

---

## Step ⑤a — `crates/ws-server` Generic TCP / SOCKS5 Tunnel Facilities (2026-12-21)

- **Scope**: Generic local TCP tunnel runtime (`TunnelManager`, `TunnelConnector`, RFC 1928/1929 SOCKS5 server + client CONNECT helper, TCP port forwarder) and REST management routes (`/api/tunnels/{list,start,stop}`), decoupled from upstream transport/business logic.
- **Files Created**:
  - `crates/ws-server/src/tunnels/mod.rs` — `TunnelManager`, `TunnelConnector` async trait (`TunnelStream = Box<dyn AsyncStream>` with blanket impl for `AsyncRead + AsyncWrite + Unpin + Send`), `DirectTcpConnector`, `TargetAddr`, `TunnelStats` real-time rx/tx byte counters, graceful listener/connection shutdown.
  - `crates/ws-server/src/tunnels/socks5.rs` — RFC 1928 SOCKS5 server (no-auth `0x00` + optional RFC 1929 username/password `0x02`, CONNECT IPv4/domain/IPv6 parsing, reply codes, bidirectional relay) and `client_handshake` / `client_connect` helpers.
  - `crates/ws-server/src/tunnels/forward.rs` — Local TCP port forwarder (`TcpListener::accept` <-> `TunnelConnector::connect`).
  - `crates/ws-server/src/routes/tunnels.rs` — `GET /api/tunnels/list`, `POST /api/tunnels/start`, `POST /api/tunnels/stop` with `authorize` / `authorize_write`, `ApiError`, audit & event emission.
  - `crates/ws-server/tests/tunnels.rs` — 6 integration tests covering `TargetAddr::parse`, SOCKS5 no-auth (IPv4/domain/IPv6), injected minimal `TunnelConnector`, RFC 1929 auth & protocol error replies, TCP port forwarding + rx/tx byte stats, post-stop port closure, and REST `/api/tunnels/{list,start,stop}` with auth/roles.
- **Files Modified**:
  - `crates/ws-server/Cargo.toml` — promoted `async-trait` from `[dev-dependencies]` to `[dependencies]`.
  - `crates/ws-server/src/lib.rs` — exported `pub mod tunnels` and `pub use tunnels::TunnelManager`.
  - `crates/ws-server/src/state.rs` — added `pub tunnels: TunnelManager` to `AppState` (default-initialized in `AppState::new`).
  - `crates/ws-server/src/routes/mod.rs` — registered `tunnels::router()`.
- **Verification**:
  - `cargo fmt --all`: **PASS** (exit code `0`).
  - `cargo test --workspace -j 4`: **PASS** (`119 passed; 0 failed; 0 ignored` — 113 existing + 6 new tunnel tests).
  - `cargo clippy --workspace --all-targets -j 4 -- -D warnings`: **PASS** (0 warnings, exit code `0`).

---

## Top-Level `assets/` Layout & Runtime Asset Migration (2026-12-21)

- **Scope**: Establish top-level `assets/` hierarchy per `docs/PROJECT_TREE.md` §2/§4/§6, migrate WSNP v1 Java runtime sources and compiled `.class` files out of `runtime/` and `crates/ws-shell/assets/wsruntime/`, add unified config example, Draft-07 JSON Schemas, `assets/manifest.json`, `ws-cli pack build`, and PowerShell 5.1 asset/frontend build scripts.
- **Files Created / Migrated**:
  - `assets/runtime/java/src/wsnext/{WsRuntime.java,modules/{CmdExec.java,FileMan.java}}` (migrated from `runtime/java/src/wsnext/**`; old `runtime/` removed).
  - `assets/runtime/java/classes/wsnext/{WsRuntime*.class,modules/{CmdExec.class,FileMan.class}}` (migrated from `crates/ws-shell/assets/wsruntime/wsnext/**` and rebuilt with JDK 1.8; old `crates/ws-shell/assets/wsruntime` removed).
  - Placeholder directories: `assets/payloads/{java,net_framework,net_core,nodejs,lib}/.gitkeep`, `assets/templates/{java,net_core,net_framework,nodejs}/.gitkeep`, `assets/fonts/source-han-sans-sc/.gitkeep`, `assets/fonts/README.md`.
  - `assets/config.yaml.example` — aligned with `ws-server::ServerConfig` and `ws-mcp::McpConfig`.
  - `assets/schemas/{assetpack-manifest,config,plugin-schema,mcp-tool}.schema.json` — valid JSON Schema Draft-07 specifications.
  - `assets/manifest.json` — inventory of the 5 compiled Java runtime `.class` files (name/path/size/sha256/type/runtime/class/actions).
  - `scripts/build-assets.ps1` — PowerShell 5.1 script compiling Java runtime via JDK 1.8 `javac` and packing `assets/payloads` + `assets/templates` into GOFF/GPAK via `ws-cli pack build`.
  - `scripts/build-frontend.ps1` — PowerShell 5.1 script running `npm run build` in `apps/ws-desktop/frontend` without overwriting `crates/ws-server/static/index.html`.
- **Files Modified**:
  - `crates/ws-runtime/src/wsnp/mod.rs` — updated `include_bytes!` paths to `../../../../assets/runtime/java/classes/...`.
  - `scripts/test_java_runtime.py` — updated `CP`/`SRC` to `assets/runtime/java/{classes,src}` with optional `--rebuild` compilation.
  - `crates/ws-cli/src/main.rs` — added `ws pack build` subcommand (handling empty/placeholder-only dirs cleanly) plus 2 unit tests.
- **Verification**:
  - `python scripts/test_java_runtime.py`: **PASS** (`12` requests OK).
  - `scripts/build-assets.ps1` & `scripts/build-frontend.ps1`: **PASS** (0 PS 5.1 syntax errors; GPAK & Vite `dist` built cleanly).
  - JSON Schema Draft-07 validation (`config.yaml.example`, `assets/manifest.json`, `out/pack-manifest.json`, and all 14 builtin plugins): **PASS**.
  - `cargo fmt --all`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`121 passed; 0 failed; 0 ignored` — 119 existing + 2 new `ws-cli` tests).
  - `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (0 warnings).

---

## Assets Directory Landing, Manifest Generator & GPAK Packaging Verification (2026-12-21)

- **Scope**: Populate `assets/payloads` and `assets/templates` from `D:\work\glutton_re\payloads` (read-only) per `docs/PROJECT_TREE.md` §4, implement `scripts/gen-manifest.py` to generate and schema-validate `assets/manifest.json`, and verify end-to-end GPAK packing via `scripts/build-assets.ps1` and `ws-cli pack info`.
- **Files Copied / Cleaned**:
  - Copied `515` files (`466` under `assets/payloads/**`: `java`=258, `net_framework`=82, `net_core`=46, `nodejs`=73, `lib`=3, root stubs/CSVs=4; `49` under `assets/templates/**`: `java`=17, `net_framework`=14, `net_core`=11, `nodejs`=7).
  - Removed `9` conflicting `.gitkeep` placeholders under non-empty `assets/payloads/{java,lib,net_core,net_framework,nodejs}` and `assets/templates/{java,net_core,net_framework,nodejs}` directories (retained `assets/fonts/source-han-sans-sc/.gitkeep`).
- **Scripts & Manifest**:
  - `scripts/gen-manifest.py` — Python 3.12 standard-library generator indexing `assets/payloads`, `assets/templates`, and `assets/runtime/java/classes` with schema-aligned `type`/`runtime` inference and built-in Draft-07 validation against `assets/schemas/assetpack-manifest.schema.json`.
  - `assets/manifest.json` — regenerated with `520` entries (`17,010,203` bytes: `466` payloads + `49` templates + `5` WSNP Java runtime classes).
  - `scripts/build-assets.ps1` — hardened PowerShell 5.1 UTF-8 output and `EnumerateFiles` counting for large asset sets, and wired `-UpdateManifest` to invoke `scripts/gen-manifest.py`.
- **Verification**:
  - `scripts/gen-manifest.py --summary` & `jsonschema.Draft7Validator`: **PASS** (`assets/manifest.json` 520 entries + `out/pack-manifest.json` 515 entries, 100% SHA-256/size match).
  - `scripts/build-assets.ps1 -UpdateManifest`: **PASS** (`5` Java classes compiled; `out/assets.gpak` packed `515` entries / `17,048,710` bytes, `GOFF v1` / `GPAK v1`, `ws-cli pack info` verified); `out/` temporary directory cleaned afterwards.
  - `cargo fmt --all`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`121 passed; 0 failed; 0 ignored`).
  - `cargo clippy --workspace --all-targets -j 4 -- -D warnings`: **PASS** (0 warnings).

---

## Glutton Java Payload & Loader Asset Readers (2026-12-21)

- **Scope**: Complete `crates/ws-runtime/src/glutton/assets.rs` file readers aligned with staged `assets/payloads/` layout.
- **Changes**:
  - Updated all `15` `JAVA_MODULE_SPECS` `asset_rel_path` entries from `payload/java/*.class` to `java/*.class` (all 15 `.class` files verified present with `CAFEBABE` headers).
  - Implemented `load_module_bytes(runtime, module_name)` using `env!("CARGO_MANIFEST_DIR")/../../assets/payloads` with component validation and `canonicalize` containment checks; returns `WsError::NotFound` for unknown modules, missing files, or non-Java runtimes.
  - Implemented `load_loader_bytes(runtime, codec)` reading `assets/payloads/java/loader/<canonical_codec>/loader.class` across the `5` verified loader codecs (`json`, `xor`, `xor_png`, `xor_png_json`, `xor_png_raw`) with case/`-`/compact alias normalization (`xorpng`, `xorpngjson`, `xorpngraw`); explicitly returns `WsError::NotFound` for un-staged codecs such as `xor_png_xml`/`soap` and non-Java runtimes.
  - Added 4 unit tests in `glutton::assets::tests` covering all 15 Java modules, all 5 loader codecs + aliases, missing module/file/codec `NotFound`, path traversal rejection, and non-Java runtime `NotFound`.
- **Verification**:
  - `cargo fmt --all`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`125 passed; 0 failed; 0 ignored` — 121 existing + 4 new `ws-runtime` tests).
  - `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (0 warnings).

---

## Glutton `GluttonDriver::send_command` Wire Roundtrip (2026-12-21)

- **Scope**: Implement `GluttonDriver::send_command` and mock-channel unit tests in `crates/ws-runtime/src/glutton/mod.rs` per `docs/HANDOFF_ARCHITECTURE.md` §6.3.2 / §6.3.3.
- **Changes**:
  - Added private `derive_keys(client)` helper deriving `bind_key = client.profile.auth.password` and `crypto_key = client.profile.auth.secret_key.as_bytes()`.
  - Implemented `GluttonDriver::send_command(&self, client, command)`: serializes `JValue` via `ws_protocol::javaser::serialize`, wraps via `ws_protocol::glutton::encode_request`, executes `client.roundtrip(&req).await?`, rejects empty or whitespace-only responses with `WsError::Session`, and decodes responses via `ws_protocol::glutton::decode_response` (mapping `ProtocolError` via `From<ProtocolError> for WsError`).
  - Added `MockChannel` (`ws_transport::RequestChannel`) and 3 unit tests in `glutton::tests` covering full `XorCodec` + `ShellClient` roundtrip (mixed `Bool`/`String`/`Int`/`Long`/`Bytes`/`List`/`Null` values and `decode_request` verification of captured request body), empty & whitespace-only response rejection, and empty-key / malformed-JSON error mapping.
- **Verification**:
  - `cargo fmt --all`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`128 passed; 0 failed; 0 ignored` — 125 existing + 3 new `ws-runtime` tests).
  - `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (0 warnings).

---

## Glutton Java Operation Mapping & Response Parsers (2026-12-21)

- **Scope**: Complete all `TODO` placeholders in `crates/ws-runtime/src/glutton/java.rs` per `docs/HANDOFF_ARCHITECTURE.md` §6.3.4 / §6.3.6 without modifying other source files.
- **Changes**:
  - Implemented all module invocation builders (`build_info_ping`, `build_info_basic`, `build_cmd_exec`, `build_file_list`, `build_file_read`, `build_file_write`, `build_file_mkdir`, `build_file_delete`) returning `JavaModuleCall` aligned with §6.3.4 argument contracts.
  - Implemented `map_operation(&Operation) -> Result<JavaModuleCall>` covering `Test`, `Info`, `Cmd`, `Netstat`, `FileList`, `FileRead`, `FileWrite` (`append=false`), `FileMkdir`, `FileDelete` (`recursive=true`), and `ModuleInvoke` (JSON object parsing, `method` defaulting to `"handle"`, `args` object extraction or remaining keys fallback, and JSON-to-`JValue` conversion).
  - Implemented response parsers (`parse_info_ping`, `parse_basic_info`, `parse_cmd_result` using `ws_protocol::glutton::decode_bytes_field` + lossy UTF-8 decoding, `parse_file_list` supporting direct `JValue::List` and wrapper maps, `parse_file_read` supporting base64 `String` and raw `Bytes`) plus `jvalue_to_json_value` conversion.
  - Implemented `execute(driver, client, op)` invoking `map_operation` -> `driver.ensure_loaded` -> `driver.invoke` and dispatching response parsing into `OperationResult`.
  - Added 11 pure-`JValue` unit tests in `glutton::java::tests` covering all builders, `map_operation` variants (including `ModuleInvoke` valid/invalid inputs), valid response parsing, JSON conversion, and invalid/missing-field/type-mismatch error handling.
- **Verification**:
  - `cargo fmt --all`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`144 passed; 0 failed; 0 ignored` — 133 existing + 11 new `ws-runtime` tests).
  - `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (0 warnings).

---

## `ws-shell::ops` Module Implementation (2026-12-21)

- **Scope**: Add `crates/ws-shell/src/ops/` business operation wrappers per `docs/PROJECT_TREE.md` §3.6 (`file_ops`, `shell_ops`, `tunnel_ops`) on top of `ShellSession` and `ws_runtime::Operation`.
- **Changes**:
  - Created `crates/ws-shell/src/ops/mod.rs` exporting and re-exporting `file_ops`, `shell_ops`, and `tunnel_ops`.
  - Created `crates/ws-shell/src/ops/file_ops.rs` implementing `list_dir`, `read_file_b64`, `read_file_bytes`, `write_file_b64`, `write_file_bytes`, `mkdir`, `delete_file`, `split_b64_chunks`, `join_b64_chunks`, `upload_file_chunked`, `download_file_chunks`, and `download_file_chunked`. Because `Operation::FileWrite` has no `append` flag and `Operation::FileRead` has no range parameters, chunked transfer validates and splits/reassembles by `chunk_size` raw bytes while committing via single `FileWrite` / `FileRead` to preserve exact file integrity across overwrite-only drivers.
  - Created `crates/ws-shell/src/ops/shell_ops.rs` implementing `test`, `info`, `ensure_info`, `cmd`, `cmd_stdout`, `netstat`, and `invoke_module`.
  - Created `crates/ws-shell/src/ops/tunnel_ops.rs` defining `TunnelConfig`, `TunnelState`, `TunnelHandle`, and placeholder `open`/`send`/`recv`/`close` & free functions returning `WsError::Session` unimplemented errors without performing network I/O.
  - Exported `pub mod ops;` in `crates/ws-shell/src/lib.rs`.
  - Added 3 end-to-end loopback tests in `crates/ws-shell/tests/loopback.rs` (`shell_ops_end_to_end`, `file_ops_end_to_end_and_chunked_transfer`, `tunnel_ops_placeholders_return_unimplemented`).
- **Verification**:
  - `cargo fmt --all`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`151 passed; 0 failed; 0 ignored` — 148 existing + 3 new `ws-shell` loopback tests).
  - `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (0 warnings).

---

## `/ws/terminal/{id}` Structured Frame Protocol Upgrade (Step 5c, 2026-12-21)

- **Scope**: Upgrade `/ws/terminal/{id}` to a structured JSON frame protocol backed by `interactive_shell` (`InteractiveShellModule`) via `Operation::ModuleInvoke`, register the module spec in `ws-runtime`, and keep legacy plain-text `Operation::Cmd` compatibility.
- **Changes**:
  - `crates/ws-runtime/src/glutton/assets.rs`: Registered `interactive_shell` (`InteractiveShellModule`, `java/plugin/interactive_shell.class`) in `JAVA_MODULE_SPECS`. Verified `load_module_bytes(RuntimeKind::Java, "interactive_shell")` succeeds with `CAFEBABE` magic via existing `ws-runtime` tests.
  - `crates/ws-server/src/ws/terminal.rs`: Rewrote the terminal WebSocket handler using a single-task `tokio::select!` loop (no lock held across `session.execute`, serialized sends) with:
    - Auth, session lookup, and audit preserved (`st.authorize`, `st.session`, `st.audit`).
    - Structured frames: client `start` / `stdin` / `resize` / `interrupt` / `close`; server `started` / `stdout` / `resized` / `exit` / `closed` / `error`.
    - `outputBase64` decoded as lossy UTF-8; 150ms poll interval (`MissedTickBehavior::Skip`) emitting `stdout` only when non-empty and emitting `exit` once per finished command (`awaiting_exit` guard).
    - Auto-start on `stdin` when no session is active; non-fatal handling for `submitLine` busy responses; local dimension tracking + ack for `resize` (module has no real PTY resize); `stop` invoked on `close` and disconnect.
    - Legacy fallback: non-JSON text (and JSON values without a `type` field) still execute `Operation::Cmd` and return `{"ok":true,"exit_code":...,"stdout":...}` / `{"ok":false,"error":...}`.
    - Added 8 unit tests covering frame classification, `start`/`submitLine`/`poll` response parsing, base64 error handling, single `exit` emission, `build_start_args`, and JSON shapes.
  - `crates/ws-server/tests/terminal.rs`: Added 3 end-to-end integration tests with a local mock `interactive_shell` HTTP server and minimal RFC 6455 loopback client (no new crate dependencies) covering full lifecycle + busy handling, auto-start on `stdin` + stop on disconnect, and legacy plain-text compatibility.
- **Verification**:
  - `cargo fmt --all`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`196 passed; 0 failed; 0 ignored` — 185 existing + 8 `ws-server` unit tests + 3 `ws-server` terminal integration tests).
  - `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (0 warnings).

---

## Workspace-Level E2E Tests (`tests/` per `PROJECT_TREE.md` §6, 2026-12-21)

- **Scope**: Add the top-level `tests/` workspace member (`ws-e2e-tests`, `publish = false`, `edition = "2021"`) with fixtures, a local `JsonDriver` mock runtime server, and an end-to-end REST/runtime/generator/audit/javaser integration test.
- **Changes**:
  - `Cargo.toml`: Added `"tests"` to `[workspace].members`. No changes were needed to `crates/ws-server/src/lib.rs` (`build_state`, `build_router`, and `ServerConfig` are already publicly exported).
  - `tests/Cargo.toml`: Standalone test package `ws-e2e-tests` (`publish = false`, `edition = "2021"`) with `[[test]] name = "e2e_flow" path = "e2e_flow.rs"`.
  - `tests/fixtures/javaser_samples.json`: Converted JDK `ObjectOutputStream` hex samples (`linkedmap`, `hashmap`, `arraylist`, `err`) from read-only reference `D:\work\glutton_re\decompiled_java\javaser_samples.txt` (verified exact match).
  - `tests/fixtures/README.md`: Documented fixtures and in-place references to `assets/templates/java/mini/server.jsp` and `server.jspx` (no large binaries copied).
  - `tests/mock_runtime/mod.rs`: Local `tokio::net::TcpListener` HTTP/1.1 mock runtime server speaking `JsonDriver` (`Operation` <-> `OperationResult`) over the `xor` codec with `req_left`/`req_right` framing; handles `test`/`info`/`cmd`/`netstat`/`file.list`/`file.read`/`file.write`/`file.mkdir`/`file.delete`/`module.invoke`; exposes `spawn() -> MockRuntime { addr, handle }`.
  - `tests/e2e_flow.rs`: Single end-to-end test `e2e_flow_full_stack` covering temp SQLite (`Storage::open` with automatic migration) + `ws-server` on an ephemeral port, auth enforcement + first-admin registration/login, shell creation (`payload = "json"`) pointing at `mock_runtime`, `test`/`info`/`cmd`/`netstat`, `file.mkdir`/`write`/`list`/`read`/`delete`, `diag.echo` plugin execution, `diag.sleep` task polling & page retrieval, rendering real template `assets/templates/java/mini/server.jsp` via both `ws_generator::render_template` (`Vars`) and `/api/generator/register` + `/api/webshell/generate`, audit log verification, and `ws_protocol::javaser::deserialize` checks against `tests/fixtures/javaser_samples.json`.
- **Verification**:
  - Fixture hex check vs `javaser_samples.txt`: **PASS** (`FIXTURE_MATCH_OK`).
  - `cargo fmt --all`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`202 passed; 0 failed; 0 ignored` — 201 existing + 1 new `ws-e2e-tests::e2e_flow_full_stack`).
  - `cargo clippy --workspace --all-targets -j 4 -- -D warnings`: **PASS** (0 warnings).

---

## Language & Network Built-in Plugins (`ws-plugin/src/builtin/{java,dotnet,nodejs,network}.rs` per `PROJECT_TREE.md` §3.9, 2026-12-21)

- **Scope**: Add 8 built-in language/network plugins on top of `Plugin` trait and `Operation::ModuleInvoke`, register them in `builtin_plugins()`, and add unit + mock-session integration tests.
- **Changes**:
  - `crates/ws-plugin/src/builtin/java.rs`: Added `JavaInfoPlugin` (`java.info`, `ReadOnly`) and `JavaModulePlugin` (`java.module`, `Mutating`, module enum `["info","cmdexec","filemanager","database","coderunner","jvm_process","tcp_proxy","memoryspider"]`, `method`, `args` default `{}`).
  - `crates/ws-plugin/src/builtin/dotnet.rs`: Added `DotnetInfoPlugin` (`dotnet.info`, `ReadOnly`) and `DotnetModulePlugin` (`dotnet.module`, `Mutating`, free string `module`, `method`, `args` default `{}`).
  - `crates/ws-plugin/src/builtin/nodejs.rs`: Added `NodejsInfoPlugin` (`nodejs.info`, `ReadOnly`) and `NodejsModulePlugin` (`nodejs.module`, `Mutating`, free string `module`, `method`, `args` default `{}`).
  - `crates/ws-plugin/src/builtin/network.rs`: Added `parse_ports` (`1..=200` ports with comma/range parsing, deduplication, and `WsError::Validation` enforcement), `NetworkPortScanPlugin` (`network.port_scan`, `Mutating`, sequential `tcp_proxy` `connect` + immediate `close` on `channelId`, `task.progress(..., "scanning")`, `task.cancelled()`), and `NetworkTcpProbePlugin` (`network.tcp_probe`, `ReadOnly`, single-port `tcp_proxy` `connect` + immediate `close`), plus 3 unit tests for `parse_ports`.
  - `crates/ws-plugin/src/builtin/mod.rs`: Exported `java`, `dotnet`, `nodejs`, `network`, added shared `param_object_or_empty` and `invoke_module_method` helpers, and registered all 8 plugins in `builtin_plugins()` (total 22 built-in plugins).
  - `crates/ws-plugin/tests/plugins.rs`: Updated built-in count assertions to `22` and added 4 integration tests covering meta/schema checks, language plugin `ModuleInvoke` payloads, `tcp_proxy` connect/close handling for `network.tcp_probe` and `network.port_scan`, port limit validation, async progress reporting, and cancellation.
- **Verification**:
  - `cargo fmt --all`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`247 passed; 0 failed; 0 ignored` — 240 existing + 3 `ws-plugin` unit tests + 4 `ws-plugin` integration tests).
  - `cargo clippy --workspace --all-targets -j 4 -- -D warnings`: **PASS** (0 warnings).

---

## Pure Rust `egui` Desktop Migration & Legacy Cleanup (2026-12-21)

- **Scope**: Replace the legacy Tauri 2 + Vue 3 + WebUI desktop wrapper (`apps/ws-desktop/{src-tauri,frontend,webui}`) with the standalone pure Rust `eframe`/`egui` (`glow` backend) desktop crate `apps/ws-desktop` calling workspace crates directly in-process (no embedded `ws-server`, no `127.0.0.1:17888` listener, no WebView2/Node runtime; `crates/ws-server` and prior `docs/` files untouched).
- **Desktop Crate Architecture (`apps/ws-desktop/`)**:
  - `apps/ws-desktop/Cargo.toml`: Standalone `[workspace]` crate (`ws-next-desktop` binary + `ws_next_desktop_lib` `rlib`) using `eframe`/`egui`/`egui_extras`/`rfd` and path dependencies on `crates/ws-{core,protocol,traffic,transport,runtime,shell,plugin,storage,generator}` (remains excluded from root `Cargo.toml` workspace).
  - `apps/ws-desktop/src/backend/`: In-process `tokio` runtime + `BackendHandle`/`PendingResult` bridge (`mod`, `types`, `bridge`, `auth`, `shells`, `ops`, `files`, `plugins`, `generator`, `profiles`, `tunnels`, `system`, `tests`) preserving `%APPDATA%\ws-next\data.db` compatibility with local ready desktop session (no login gate).
  - `apps/ws-desktop/src/ui/`: Native `egui`/`eframe` desktop shell (`main.rs`, `lib.rs`, `ui/{mod,app,theme,fonts,state,components,topbar,sidebar,statusbar,tasks_drawer}.rs`), global management pages (`ui/pages/`), and 20 target workbench tabs (`ui/workbench/`); migrated window icon to `apps/ws-desktop/assets/icon.png`.
- **Legacy Cleanup & Scripts**:
  - Removed `apps/ws-desktop/src-tauri`, `apps/ws-desktop/frontend`, and `apps/ws-desktop/webui` after confirming 1:1 migration coverage and icon migration.
  - Rewrote `scripts/build-frontend.ps1` as a PowerShell 5.1 deprecation notice script pointing to `cargo build --manifest-path apps/ws-desktop/Cargo.toml -j 4` (keeping `crates/ws-server/static/index.html` untouched).
  - Updated `scripts/check.ps1` to enforce `-j 4` on workspace gates and also run `fmt`, `clippy --all-targets -j 4 -- -D warnings`, and `test -j 4` on `apps/ws-desktop/Cargo.toml`.
- **Verification (at Cleanup Handoff)**:
  - Residual directory check (`apps/ws-desktop`, excluding `target`): **PASS** (`0` `node_modules` / `dist` / `webui` / `src-tauri` entries; top-level contains `assets`, `Cargo.lock`, `Cargo.toml`, `src`, `target`).
  - `scripts/build-frontend.ps1`: **PASS** (exit `0`, prints deprecation notice).
  - PowerShell 5.1 AST syntax check (`scripts/build-frontend.ps1`, `scripts/check.ps1`): **PASS** (`0` syntax errors).
  - `cargo fmt --all -- --check`: **PASS**.
  - `cargo clippy --workspace --all-targets -j 4 -- -D warnings`: **PASS** (`0` warnings).
  - `cargo test --workspace -j 4`: **PASS** (`247 passed; 0 failed; 0 ignored` across 30 suites).
  - `cargo fmt --manifest-path apps/ws-desktop/Cargo.toml --all -- --check`: **PASS** (final `apps/ws-desktop` `clippy`/`test`/`build` pass in `scripts/check.ps1` follows completion of concurrent UI multi-window updates).

---

## Pure Rust `egui` Desktop Reference-First V2 UI Redesign & E2E Verification (2026-12-22)

- **Scope**: Reference-first desktop UI redesign for `apps/ws-desktop` aligning layout, hierarchy, and multi-window ergonomics with Glutton, GSL5, and Godzilla desktop clients (`15` `ref-*.png` captures and `reference-layout-spec.md`), operating exclusively against the real local database `%APPDATA%\ws-next\data.db` with zero demo target injection, zero login gate, zero embedded HTTP listener (`127.0.0.1:17888` unused), and live end-to-end verification against `http://127.0.0.1:8080/wsnext_test.jsp` (`crates/` and all other `docs/*.md` files remained untouched).
- **Backend & UI Changes (`apps/ws-desktop/src/`)**:
  - `apps/ws-desktop/src/backend/{ops,files,profiles,tests}.rs`: Hardened live runtime command execution, interactive terminal session prompt/output handling, remote filesystem directory listing/browsing, profile persistence, and desktop backend test coverage (`57` desktop tests passing).
  - `apps/ws-desktop/src/ui/**`: Rebuilt main console window with native menu bar, compact action toolbar, full-bleed sortable target table with row-level right-click context menu, collapsible bottom log drawer, and compact status bar; aligned standalone dialogs (`New Shell`, `Generator`, `Tasks & Transfers`, `Profiles`, `MCP`, `Audit`, `Settings`, `About`) in both Dark and Light themes with flush table headers, crisp `▼` dropdown triangles (zero missing-glyph boxes), unclipped paths/controls, and high-contrast Light-mode status strip.
  - `apps/ws-desktop/src/ui/workbench/**`: Replaced nested chrome with 10 top horizontal workbench tabs (`BaseInfo`, `CmdExec`, `Terminal`, `Files`, `Database`, `Network`, `Process`, `PluginRunner`, `PostEx`, `Audit&Note`) matching Glutton/GSL5 split-pane patterns (including 2-pane File Manager, 3-region Database workspace, sub-tabbed Network/Repeater, and single-prompt Interactive Terminal).
- **Multi-Agent Review & Iteration History**:
  - **Round 1**: **REJECT** (`ui-designer` 5/10, web-console layout drift and missing desktop structure).
  - **Round 2**: **REJECT** + User **3/10** hard reject (still deviated from Glutton/GSL5/Godzilla desktop ergonomics; established 3/10 calibration baseline and authored `reference-layout-spec.md` + `15` `ref-*.png` references).
  - **V2R1**: **REJECT** (`ui-designer` 8/10; flagged row right-click menu target hit-testing, header divider gaps, Light status strip contrast, dropdown glyph fallback, Settings/About clipping, and duplicate terminal prompt).
  - **V2R2**: **Unanimous PASS (>= 9/10)** across all 3 independent calibrated reviewers: `ui-designer` (**9.5/10**), `red-team` (**9/10**), and `gate-verifier` (**9.3/10**).
- **Verification**:
  - `cargo fmt --all -- --check`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`247 passed; 0 failed; 0 ignored` across 30 suites).
  - `cargo clippy --workspace --all-targets -- -D warnings`: **PASS** (0 warnings).
  - `cargo fmt --manifest-path apps/ws-desktop/Cargo.toml --all -- --check`: **PASS**.
  - `cargo clippy --manifest-path apps/ws-desktop/Cargo.toml --all-targets -j 4 -- -D warnings`: **PASS** (0 warnings).
  - `cargo test --manifest-path apps/ws-desktop/Cargo.toml -j 4`: **PASS** (`57 passed; 0 failed; 0 ignored` across 3 suites).
  - `cargo build --manifest-path apps/ws-desktop/Cargo.toml -j 4`: **PASS**.
  - **Live `127.0.0.1:8080/wsnext_test.jsp` 4-step E2E**: **PASS** (`BaseInfo` host details `Windows 11 10.0` / `nox` / `DESKTOP-7N7RJ4Q`, `CmdExec` `echo wsnext-egui-ok` -> `wsnext-egui-ok` exit `0`, `Files` `C:\Windows` listing, `Terminal` `D:\cc\tomcat>` `echo wsnext-term-ok` -> `wsnext-term-ok` exit `0`).
  - **Runtime & Boundary Invariants**: **PASS** (real `%APPDATA%\ws-next\data.db` intact with single `tomcat-glutton` target and `0` demo rows; launching `apps/ws-desktop/target/debug/ws-next-desktop.exe` confirmed TCP port `17888` not listening and `0` process-owned listening ports, exiting cleanly with code `0`; `0` modifications to `crates/` or other `docs/*.md`).
  - **Final Verification Screenshots (`26` captures)**: `C:\Users\nox\.gemini\antigravity-cli\brain\8d57b433-733f-40ca-9491-4f5470e6c512\v2r2-*.png`.

---

## Self-Developed JSP Payload-Only Migration (`2026-12-22`)

- **Scope**: Drop reliance on legacy glutton templates/options in the desktop generator and target connections; make the self-developed `wsnext/java/payload.tpl` single-file JSP payload the only built-in generator template, resolve preset codecs into chain specs on payload generation, fix BaseInfo runtime probes for the native `wsnext.modules.Info` module, and migrate the local Tomcat 8080 target link to the self-developed payload.
- **Changes**:
  - `crates/ws-traffic/src/registry.rs` + `lib.rs`: Added `codec_chain_spec(name)` (preset/alias -> full chain spec, e.g. `json` -> `xor->gzip->base64->json`) and `java_chain_preset_names()` (`xor`, `json`, `base64`, `hex`, `url`, `gzip`, `rc4`, `aes128`, `aes256`, excluding image/PDF container primitives unsupported by `wsnext.ChainCodec`).
  - `crates/ws-generator/Cargo.toml` + `src/generator.rs`: Added `ws-traffic` dependency; `generate_wsnext_payload` now resolves preset names/aliases to chain specs before embedding `req_chain`/`resp_chain` and rejects Java-unsupported chain steps (`pngpixels`, `pngidat`, `gifdata`, `pdfstream`).
  - `apps/ws-desktop/src/backend/generator.rs`: `generator_catalog` filters out legacy glutton-derived templates (`java/`, `net_core/`, `net_framework/`, `nodejs/`), exposes only Java-compatible chain presets, and returns empty `java_loader_codecs`; `apps/ws-desktop/src/backend/tests.rs` updated to assert `wsnext/java/payload.tpl` default, no legacy `java/` templates, and `json` codec expanding to `xor->gzip->base64->json`.
  - `apps/ws-desktop/src/ui/pages/generator.rs`: Default/self-developed template `wsnext/java/payload.tpl`; output defaults to `server.jsp`; codec selector uses the compatible preset list (default `xor`); internal vars (`loader_bundle`, `req_chain`, `resp_chain`) hidden from the vars editor; removed legacy `__GLUTTON_*` token mapping; category tabs (内存马/解码器) shown only when catalog templates match.
  - `apps/ws-desktop/src/ui/app.rs`: New Target dialog payload preset list reduced to `wsnext`, server mode selector to `mini`, cryption presets sourced from `ws_traffic::java_chain_preset_names()`.
  - `apps/ws-desktop/src/ui/workbench/base_info.rs`: System-property probe calls `info.props` (`Info.java` `props(Map)`) and env probe `info.env`; probe rows drop the `success` flag and strip `properties.`/`env.` wrapper prefixes before rendering.
- **Deployment / Link Migration (local Tomcat 8080)**:
  - Backed up `%APPDATA%\ws-next\data.db` to `data.db.bak-20261222-141602`; updated `tomcat-glutton` record to `url=http://127.0.0.1:8080/wsnext_test.jsp`, `payload=wsnext`, `server_mode=mini`, `remark=local tomcat wsnext test`; removed agy test-artifact records (`wsnext_v2.jsp`, `tmp_del.jsp`).
  - Regenerated `D:\cc\tomcat\webapps\ROOT\wsnext_test.jsp` (19,147 bytes, runtimeKey `wsnext_test_rt_2212`, chain `xor`, same key/bind-key as stored auth) with `ws.exe gen wsnext`; moved old glutton-loader template backup out of webroot to `D:\work\ws_verify\wsnext_test.jsp.glutton.bak`.
- **Live GUI Verification (real `data.db`, Tomcat 8080, screenshots in `D:\work\ws_verify\`)**:
  - `20-main-after-migration.png`: single clean target `local tomcat wsnext test` (`java / wsnext / xor`).
  - `21-test-wsnext.png`: Test connection online (`117 ms`).
  - `22-wb-open.png`: Workbench BaseInfo auto-loaded (`Windows 11 10.0`, `nox`, `DESKTOP-7N7RJ4Q`, `amd64`, `payload wsnext`, `mini`).
  - `26-after-props-click.png`: 探测系统属性 -> `系统属性 (70)` real JVM properties.
  - `27-env-result.png`: 探测环境变量 -> `环境变量 (62)` real process env.
  - `30-generator.png`: Generator defaults to `wsnext/java/payload.tpl`, codec `xor`, output `server.jsp`, auto-preview `18.7 KB / 45 行`; only WebShell/全部 categories.
  - `31-new-shell.png` / `32-new-shell-config.png`: New Target dialog shows payload preset `wsnext`, server mode `mini`, cryption presets from compatible chain list.
  - `34-cmdexec-result.png`: `echo wsnext-native-ok` -> `wsnext-native-ok`, exit `0` (43 ms).
  - `36-files-refresh.png`: Files tab lists `C:\` on self-developed runtime (35 entries, 256.0 MB) after refresh (initial auto-list skipped when `--test-shell` completes after tab init).
  - `38-term-result.png`: Interactive terminal session started, `echo wsnext-term-ok` -> `wsnext-term-ok`.
- **Verification**:
  - `cargo fmt --all -- --check`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`247 passed; 0 failed; 0 ignored`).
  - `cargo clippy --workspace --all-targets -j 4 -- -D warnings`: **PASS** (0 warnings).
  - `cargo fmt --manifest-path apps/ws-desktop/Cargo.toml --all -- --check`: **PASS**.
  - `cargo clippy --manifest-path apps/ws-desktop/Cargo.toml --all-targets -j 4 -- -D warnings`: **PASS**.
  - `cargo test --manifest-path apps/ws-desktop/Cargo.toml -j 4`: **PASS** (`58 passed; 0 failed; 0 ignored`).
  - `cargo build --manifest-path apps/ws-desktop/Cargo.toml -j 4`: **PASS**.

---

## GSL5-Style C2Profile Code Generation, Godzilla Obfuscation & Compact On-Demand Payload (`2026-12-22`)

- **Scope**: Replace the inlined-runtime payload with a compact GSL5/Godzilla-style generated JSP/JSPX: only selected chain-step methods, generated request/response channel code and a tiny ClassLoader bootstrap are emitted; `WsRuntime` dispatcher classes upload on demand on first request. Remove the generator's standalone codec selector and add Godzilla/JSP obfuscation processors.
- **Generator / Runtime Changes**:
  - `crates/ws-generator/src/wsnext_c2.rs` (new): GSL5 `core.c2profile`-style generator. Loads per-step Java snippets from `assets/runtime/java/steps/<step>.properties` (`xor`, `rc4`, `base64`, `hex`, `url`, `gzip`, `json`, `form`, `datauri`, `xml`, `aes128`, `aes256`, plus GSL5 `pngidat`/`gifdata`/`pdfstream` snippets), substitutes effective keys as Base64, emits request-channel extraction (raw body/form/url/query/header/cookie + channel appends/template prefix-suffix), request decryption chain (reversed) and response encryption chain (profile order), response wrapping (body/header/cookie, status, append wrappers) and only the helper methods actually referenced.
  - `crates/ws-runtime/src/wsnp/mod.rs`: Added `runtime_bootstrap_bundle()` (magic `WSN1`, count + names + class bytes for `WsRuntime`, `WsRuntime$Json`, `WsRuntime$WsClassLoader`). `WsDriver::send_json` retries through a one-time runtime bundle upload when the first response is empty; JSP validates the `WSN1` magic before defining classes.
  - `crates/ws-runtime/src/traits.rs`: `ShellClient::roundtrip` treats an empty response channel body as `Ok(vec![])` before codec decoding so strict chains (json/aes) do not fail on the bootstrap probe.
  - `crates/ws-traffic/src/c2profile.rs`: `C2Profile` now stores `response_headers`/`response_cookies`; `vbytes` decodes GSL5 `\xNN`-escaped binary staticVars strings (aes/xor keys).
  - `crates/ws-generator/src/processor/jsp_obfuscate.rs` (new) + `processor/mod.rs`: Ported Godzilla processors: `jsp_unicode` (JSPUnicode with 3..10 padding `u`s), `jsp_escapes_unicode`, `jsp_escapes_decimal`, `jsp_escapes_hex`, `jsp_escapes_xml_label`, `jsp_escapes_random`, `jsp_escapes_random_double`, plus `convert_jsp_to_jspx_plain` (CDATA XML JSP document) for plain `.jspx` output.
  - `crates/ws-generator/src/generator.rs`: `render_wsnext_payload` renders `wsnext/java/payload.tpl` from generated vars; plain `.jspx` without processor is converted to `<jsp:root>` XML; processors receive the suffix.
  - `assets/templates/wsnext/java/payload.tpl`: compact scriptlet template (`{{globalCode}}`, `{{requestChannel}}`, `{{requestDecryptionChain}}`, `{{runtimeBootstrap}}`, `{{responseEncryptionChain}}`, `{{responseChannel}}`).
  - `apps/ws-desktop/src/ui/pages/generator.rs` + `backend/{types,generator}.rs`: Removed 编码器/处理器 controls; Row 1 = 当前模板 / 流量模板(C2Profile) / 文件类型(jsp/jspx); Row 3 = 运行时键 / 混淆方式 (Godzilla list); auto-selects first catalog C2 profile; `GeneratePayloadRequest.c2_profile` wired for wsnext; catalog exposes stored+sample C2 profile names; hidden template placeholders updated.
  - CLI: `ws.exe gen wsnext --profile <yaml>` binds profile chains/keys/envelope; cache classes recompiled (`WsRuntime.handle` removed, no ChainCodec dependency in generated payload).
- **Generated Size Comparison**: simple xor payload 2.4 KB / ~45 lines (previously 22 KB / 535 lines with inlined runtime); `default_json` profile payload 4.6–5.3 KB / 59 lines; `pngC2` 6.9 KB, `gifC2` 5.6 KB, `pdfC2` 6.2 KB; obfuscated variants grow proportionally.
- **Live Verification (Tomcat 8080, real `data.db`, `tomcat-glutton` → `wsnext_c2.jsp` + `default_json`)**:
  - Desktop GUI: target online (`49 ms`), `echo compact-payload-ok` → `compact-payload-ok` exit 0 (`86/87-compact-ok*.png`); generator UI shows 流量模板/文件类型/混淆方式 and compact preview (`90-generator-compact.png`).
  - Direct client (`ws-shell` example, removed after test): `default_json` JSP, `.jspx`, `jsp_unicode`, `jsp_escapes_decimal`, `pngC2`, `gifC2`, `pdfC2` and simple xor payload all returned `INFO OK` + `CMD OK: live-ok`; temp JSPs cleaned.
  - Tomcat compile checks (HTTP 200) passed for plain/obfuscated/jspx/container-profile payloads.
- **Verification Gates**:
  - `cargo fmt --all -- --check`: **PASS**.
  - `cargo test --workspace -j 4`: **PASS** (`254 passed; 0 failed; 0 ignored`).
  - `cargo clippy --workspace --all-targets -j 4 -- -D warnings`: **PASS** (0 warnings).
  - `cargo fmt --manifest-path apps/ws-desktop/Cargo.toml --all -- --check`: **PASS**.
  - `cargo clippy --manifest-path apps/ws-desktop/Cargo.toml --all-targets -j 4 -- -D warnings`: **PASS**.
  - `cargo test --manifest-path apps/ws-desktop/Cargo.toml -j 4`: **PASS** (`58 passed`).
  - `cargo build --manifest-path apps/ws-desktop/Cargo.toml -j 4`: **PASS**.

---

## Shared `C2ProfileContext` Pipeline (`2026-12-22`)

- **Scope**: Make the C2 profile "context pipeline" explicit and shared between client traffic and payload generation (mirrors GSL5 `core.c2profile.C2ProfileContext` + chain pipeline).
- **Changes**:
  - `crates/ws-traffic/src/c2profile.rs`: Added `C2ProfileContext` (profile + request/response chain pipeline, `effective_keys(CodecContext)`, `resolve_keys(user_key, user_bind_key)`, `request_carrier()` → `RequestCarrier{kind, name, template}`), `RequestCarrierKind`, `ResolvedChainKeys`; re-exported from `ws_traffic`.
  - `ProfileCodec` and `ProfileChannel` (`crates/ws-transport/src/profile.rs`) now hold `C2ProfileContext` instead of a bare `C2Profile`, executing encode/decode and HTTP envelope build/extract through the shared context pipeline.
  - `crates/ws-generator/src/wsnext_c2.rs`: generator builds the same `C2ProfileContext` for `build_profile_vars`, consuming `context.request_chain()`, `context.response_chain()`, `context.resolve_keys()` and `context.request_carrier()` — no duplicate carrier/key resolution logic; only response-envelope details remain profile fields.
- **Live Verification**: rebuilt `wsnext_c2.jsp` (runtimeKey `wsnext_c2_ctx1`, default_json) → GUI target online, commands `whoami` (`desktop-7n7rj4q\nox`) and `dir` executed successfully through the context-pipeline payload (`91/92/94-*.png`).
- **Gates**: `cargo fmt --all -- --check` PASS; `cargo test --workspace -j 4` PASS (`254 passed`); `cargo clippy --workspace --all-targets -j 4 -- -D warnings` PASS (0 warnings); desktop fmt/clippy PASS, `58 passed`, build PASS.

---

## Godzilla-Style Command Execution Console UI (`2026-12-22`)

- **Scope**: Rework `apps/ws-desktop/src/ui/workbench/cmd_exec.rs` to match Godzilla `ShellExecCommandPanel` ergonomics instead of a separate bottom input box/execute button.
- **Changes**:
  - Added Godzilla-style top config bar: `命令执行模式` (`EASY` / `NO_MODE`) + `命令执行模板` (auto-default `cmd /c "{command}"` on Windows targets, `sh -c "{command}"` on others; auto-updates until manually edited) + `保存配置`.
  - Removed `TopBottomPanel` bottom input box and 执行 button; console is now a single dark surface containing Godzilla-style header lines (`currentUser:`, `osInfo:`, `hostName:`) → scrolling output → inline prompt row (`user@host $` + borderless TextEdit) at the bottom of the console; Enter submits, `↑/↓` history, `cls`/`clear` clears locally.
  - `EASY` mode wraps commands with the configured template; `NO_MODE` sends the raw command.
  - Existing behavior retained: 常用命令 quick menu, history dropdown, exit/duration badges, 复制输出, 清屏, pending cancel, auto-focus.
- **Live Verification**: GUI on `tomcat-glutton` (`wsnext_c2.jsp` default_json) online 48 ms; typed `echo godzilla-style-ok` inline at prompt → output `godzilla-style-ok` exit 0 (`95/96/97-cmdexec-godzilla*.png`).
- **Gates**: desktop `cargo fmt --check` PASS, `clippy -D warnings` PASS, `cargo test` PASS (`58 passed`), build PASS.

---

## CmdExec Inline Console Input, Mode Removal & Auto-Encoding Fix (`2026-12-22`)

- **Scope**: Follow-up on Godzilla-style command execution: prompt input now lives inside the console document itself (no docked bottom input row), removed the unused `EASY / NO_MODE` selector, and fixed Chinese/GBK output garbling in auto encoding mode.
- **UI (`apps/ws-desktop/src/ui/workbench/cmd_exec.rs`)**:
  - Removed the `命令执行模式 (EASY/NO_MODE)` combo and standalone config bar; `命令执行模板` moved into a compact `执行模板 ▼` toolbar menu (defaults `cmd /c "{command}"` on Windows / `sh -c "{command}"` elsewhere, auto-updates until manually edited, `保存配置` menu action).
  - Prompt (`user@host $` + borderless input) is rendered inline inside the single scrollable console document right after the output (scrolls naturally; no separate bottom panel); output `TextEdit` height now follows actual line count instead of reserving the full viewport.
  - Command template is applied when it contains `{command}`; otherwise raw command is sent.
- **Encoding fix**:
  - `assets/runtime/java/src/wsnext/modules/CmdExec.java`: added `decodeOutput` auto-detection (strict UTF-8 validation, fallback GBK; honors optional `encoding` arg) and recompiled `assets/runtime/java/classes/wsnext/modules/CmdExec.class` (source file `crates/ws-runtime/src/wsnp/mod.rs` now prefers `outputBase64`/`outputBytes` and decodes with `decode_text(..., client.profile.encoding)` for `Cmd` and `Netstat`).
- **Live Verification**: `dir` output Chinese renders correctly (`驱动器 D 中的卷没有标签… D:\cc\tomcat 的目录 … 个文件/个目录/可用字节`); `echo 中文编码测试` echoes `中文编码测试` (`102-dir-encoding.png`, `103-echo-encoding.png`); console prompt inline inside scroll area (`100/101-cmdexec-inline*.png`).
- **Gates**: workspace fmt PASS, `254 passed`, clippy `-D warnings` PASS; desktop fmt/clippy PASS, tests `58 passed` (one tunnel loopback test flaked under parallel run and passed on immediate rerun), build PASS.

---

## FileManager Godzilla-Style Metadata, Properties, 1 MiB Read Cap & Large File Transfers (`2026-12-22`)

- **Scope**: Fix File Manager missing modified time / permissions (payload-level), make file properties (FileAttr) editable like Godzilla, set text/preview file read cap to 1 MiB, and implement streaming chunked large-file upload/download.
- **Payload / Runtime**:
  - `assets/runtime/java/src/wsnext/modules/FileMan.java`: `list` now returns `lastModified` (`yyyy-MM-dd HH:mm:ss`) and Godzilla-style `permission` (`R/W/X`, `F` when empty); `read` supports ranged reads (`offset`/`maxBytes`/`full`), defaults/caps plain reads at 1 MiB and returns full `size`, `bytesRead`, `truncated`; added `attr` and `setattr` (`fileBasicAttr` R/W/X, `fileTimeAttr` `yyyy-MM-dd HH:mm:ss` or epoch) — recompiled `FileMan.class`.
  - `ws-runtime::operation::FileEntry` extended with `modified_at: Option<i64>`, `modified: Option<String>`, `permission: Option<String>` (`Default` derived); parsed in `WsDriver` (JSON entries) and glutton Java/.NET/Node.js JSON drivers.
- **Desktop Backend**:
  - `backend/files.rs`: `read_file` uses ranged `filemanager.read` with `MAX_FILE_READ_BYTES = 1 MiB` (falls back to `Operation::FileRead` for legacy/mocks), reports `FileReadResult.{size,truncated}` and auto-detects UTF-8/GBK text (`ws_core::encoding::sniff_text_encoding` + `decode_text`, `text_encoding` carried for save re-encode).
  - `upload_file`: streams local files chunk-by-chunk from disk (no full-file memory load), appends chunks via `filemanager.write append=true`, progress/cancel preserved.
  - `download_file`: ranged chunked `filemanager.read` (offset/maxBytes by profile `chunk.download_bytes`) streamed to disk with progress/cancel, fallback full read for mock/legacy drivers.
  - Added `files::set_file_attr` + `BackendHandle::set_file_attr` (`BackendCommand::SetFileAttr`) invoking `filemanager.setattr`; audit `file.attr`.
- **Desktop UI (`ui/workbench/file_manager.rs`)**:
  - Godzilla layout: always-editable top path field (`dirField`) with 前往/Enter navigation, filter at right; bottom operation toolbar (上传/大文件上传/刷新/新建文件/新建目录/重命名/删除/编辑/下载/大文件下载/复制路径/属性/压缩/查看压缩包/传输队列).
  - Table renders real 修改时间 and 权限 columns from `FileEntry` metadata.
  - 文件属性 window now matches Godzilla FileAttr: path/type/size + editable 文件权限 (`RWX`) with 修改 + editable 文件修改时间 (`yyyy-MM-dd HH:mm:ss`) with 修改, progress spinner, 复制路径/关闭; success closes dialog, toasts and refreshes listing.
  - Inline editor: truncated preview (>1 MiB) shows `仅读取前 1 MB（只读）` badge and disables editing/save; GBK files load as text and save back in the detected encoding; new-file content uses profile encoding.
- **Live Backend Verification (real `%APPDATA%\ws-next\data.db`, `tomcat-glutton` → regenerated `wsnext_c2.jsp`, runtimeKey `wsnext_c2_fm3`)**:
  - `read_file` on 1,515,290-byte UTF-8 file → `size=1515290 data_len=1048576 truncated=true`, Chinese text head decoded correctly.
  - Upload 2,600,000-byte local file → `status=done done=2600000 total=2600000`, remote SHA-256 matches local.
  - Download 2,600,000 bytes to disk → `size=2600000`, SHA-256 matches source (`d4189107a3b86cb1…`).
  - `set_file_attr` time → `2026-12-22 12:34:56` set on file; permission `RW` accepted (`permission=RWX`).
- **Gates**: workspace fmt PASS, `254 passed`, clippy `-D warnings` PASS; desktop fmt/clippy PASS, `58 passed`, build PASS; `ws-cli` build PASS.

---

## File Read Limit Raised to 5 MiB (`2026-12-22`)

- Changed text/preview file read cap from 1 MiB to **5 MiB**: `apps/ws-desktop/src/backend/files.rs` (`MAX_FILE_READ_BYTES = 5 * 1024 * 1024`), `assets/runtime/java/src/wsnext/modules/FileMan.java` (default/cap `5242880` bytes, recompiled `FileMan.class`), and UI truncated badge now `仅读取前 5 MB（只读）`.
- Regenerated/deployed `wsnext_c2.jsp` with fresh runtimeKey `wsnext_c2_fm5`; Tomcat compiles (HTTP 200).
- Gates: workspace fmt PASS, `254 passed`, clippy PASS; desktop fmt/clippy PASS, `58 passed`, build PASS.

---

## Remove JSP Page Directive from Self-Developed Payload (`2026-12-22`)

- Removed `<%@ page trimDirectiveWhitespaces="true" import="..." %>` from `assets/templates/wsnext/java/payload.tpl`; generated file now starts directly with `<%!` and ends at `%>` with no template text whitespace (all Java types used are `java.lang` or fully qualified).
- Verified Tomcat compilation (HTTP 200) and live connection for directive-free payloads: `default_json` JSP (5,105 bytes), `jsp_unicode` JSP, `jsp_escapes_decimal` JSPX, and an all-chain-steps profile covering xor/rc4/aes128/aes256/base64/hex/url/gzip/json/form/datauri/xml/pngidat/gifdata/pdfstream.
- GUI live check on `tomcat-glutton` → `wsnext_c2.jsp` (runtimeKey `wsnext_c2_nodir1`): online 165 ms, base info loaded (`Windows 11 10.0 / nox / DESKTOP-7N7RJ4Q / amd64`).
- Gates: workspace fmt PASS, `254 passed`, clippy PASS; desktop clippy PASS, `58 passed`.

---

## Runtime Dispatcher Cache Switched to JSP Static Field (Godzilla-style, no application attribute key) (`2026-12-22`)

- **Scope**: Remove the `application` attribute "runtime key" (`WSNEXT_RUNTIME_KEY` / `getServletPath()` derived key) from the generated payload; cache the `WsRuntime.dispatch` reflective entry in a JSP declaration static field instead, matching Godzilla payloads that carry no servlet-context attribute key.
- **Changes (`crates/ws-generator/src/wsnext_c2.rs`, `crates/ws-generator/src/generator.rs`)**:
  - JSP declaration now starts with `private static volatile java.lang.reflect.Method _WSNEXT_H;` and `private static final class LoaderLock {}`.
  - `bootstrap_code()` no longer takes or embeds a key: checks `_WSNEXT_H`, on null synchronizes on `LoaderLock.class`, validates the `WSN1` magic, defines `WsRuntime`/`Json`/`WsClassLoader` via the nested `ClassLoader`, resolves `dispatch(byte[])`, stores it in `_WSNEXT_H`, and returns; subsequent requests invoke `_WSNEXT_H` directly.
  - `effective_runtime_key()` now only trims the supplied value (random-key generation and servlet-path derivation removed); `--runtimekey` in `ws.exe gen wsnext` remains optional and ignored when empty; generator UI keeps no runtime-key field.
- **Generated size**: `default_json` profile payload 4,984 bytes (5.0 KB) with no runtime key constant or `application.getAttribute`/`setAttribute` calls.
- **Live Verification (real `data.db`, Tomcat 8080, `tomcat-glutton` → `wsnext_c2.jsp`)**: page compiles (HTTP 200); GUI target online 154 ms; inline prompt `echo static-holder-ok` → `static-holder-ok` exit 0 in 59 ms (`170~177-*.png`).
- **Gates**: workspace fmt PASS, `254 passed`, clippy `-D warnings` PASS; desktop fmt/clippy PASS, `57 passed`, build PASS; `ws-cli` build PASS.

---

## 目标连接表单/主表精简：统一由流量配置 (C2Profile) 驱动（2026-12-22）

- **背景**：自研载荷的请求/响应加密链、密钥（staticVars 或 key/pass）、HTTP 封装、通道都由 C2Profile 决定；目标表单里的「服务端模式 / 有效载荷 / 加密器 / 运行时密钥 / 请求前缀 / 请求后缀」在绑定流量配置后已无意义。
- **改动**：
  - `apps/ws-desktop/src/ui/app.rs`：新建/编辑目标表单删除 服务端模式、有效载荷、加密器、运行时密钥、请求前缀、请求后缀 控件与对应 `ShellFormModal` 字段；基础配置只保留 目标地址 / 运行时 / 字符编码 / 连接密码 / 通信密钥 / 备注；请求配置页改为 **必选「流量配置 (C2 Profile)」+ 自定义请求头**；`to_shell_profile` 固定写兼容默认值 `server_mode=Mini, payload=wsnext, cryption=xor, runtime_key=""`；校验要求必须选流量配置（`c2_error`，自动跳转请求配置页）。
  - `apps/ws-desktop/src/ui/pages/home.rs`：主表去掉「加密」列和「运行时 / 载荷」里的载荷部分，列为 状态/备注/URL/运行时/流量配置/代理/延迟；排序/搜索/右键复制摘要同步。
  - `apps/ws-desktop/src/ui/workbench/base_info.rs`：基础与通道只显示 运行时代码、字符编码、流量配置（去掉 运行时 / 载荷、加密方案、服务端模式 行）。
  - `apps/ws-desktop/src/backend/{bridge,shells}.rs`：会话/草稿测试解析 C2Profile 时若数据库没有则回退内置样例（`default_json` 等），旧记录无流量配置时仍走旧 cryption 直连兼容路径。
  - `apps/ws-desktop/src/ui/pages/generator.rs`：流量配置保存/删除后全局 `c2_profiles` 变化会自动刷新生成器 catalog；已选流量模板被删时回落到第一个。
  - 数据库误删恢复：`%APPDATA%\ws-next\data.db` 中 `custom_2` 之前被覆盖丢失，已从 WAL/页面残留恢复（含原保存时间 `2026-12-22T06:55:26Z`）；保留现有 `custom_3`。
- **实测（本机 Tomcat 8080，`tomcat-glutton` → `wsnext_c2.jsp` + `default_json`）**：主表仅 状态/备注/URL/运行时/流量配置/代理/延迟；生成器流量模板下拉显示 `custom_2 / custom_3 / default_json`；新建目标对话框基础配置只有 目标地址/运行时/字符编码/连接密码/通信密钥/备注，请求配置为必选流量配置+自定义请求头；目标在线 163 ms，基础信息正常（`193/194/185/186/188/189/192-*.png`）。
- **门禁**：workspace fmt PASS、254 tests PASS、clippy PASS；desktop fmt/clippy PASS、57 tests PASS、build PASS。

---

## 清理非自研资产与旧协议代码（2026-12-22）

- **范围**：按用户要求移除所有从 glutton / Godzilla / GSL5 拷贝或兼容的资产与协议实现，仅保留 ws-next 自研 Java 运行时、自研载荷模板与自研协议。
- **删除资产**：`assets/payloads/java/`、`assets/payloads/net_core/`、`assets/payloads/net_framework/`、`assets/payloads/nodejs/`、`assets/payloads/lib/net_core/`、`assets/payloads/lib/net_framework/`、`assets/payloads/process_linux.csv`、`assets/payloads/process_windows.csv`、`assets/payloads/stub32.bin`、`assets/payloads/stub64.bin`、`assets/templates/java|net_core|net_framework|nodejs/`、`assets/payloads/lib/java/commons-compress-1.12.jar`。
- **删除代码**：`crates/ws-runtime/src/glutton/`、`crates/ws-protocol/src/glutton/`、`crates/ws-protocol/src/{gsl5_parameter,javaser}.rs`、`crates/ws-core/src/assetpack.rs`、`crates/ws-storage/src/import.rs`、`crates/ws-generator/src/obfuscate/{net_framework,nodejs}.rs`、`crates/ws-generator/src/patch/{dotnet,nodejs}.rs`、`crates/ws-generator/src/processor/{asp,aspx,php}.rs`、`scripts/test_glutton_protocol.py`、`tests/fixtures/`。
- **代码调整**：`ws-runtime` 仅保留 `WsDriver`/`JsonDriver`；`ws-protocol` 仅保留 `json_wire`；`ws-generator` 删除旧 compose/dotnet/nodejs/php/asp 处理器与模板，只保留自研 `wsnext/java/payload.tpl`、JSP 混淆处理器、Java class patch；`ws-cli` 删除 `pack`/`import` 与 `gen compose`；桌面后渗透 BOF/反射 DLL/内存马/C# 工具移除 `discover_payload_presets` 旧资产内置预设，仅保留用户选择本地自研载荷文件（BOF/DLL/内存马 class 均为用户自备或后续自研实现）；`ws-desktop` 流量配置样例 `supportPayload` 仅保留 `java`；默认 bind 占位改为 `wsnext-bind-key!`，生成器默认密钥改为 `0123456789abcdef`；`scripts/build-assets.ps1` 删除 GPAK 打包步骤；`scripts/gen-manifest.py` 仅索引自研 assets；`assets/manifest.json` 重新生成（22 条，schema OK）。
- **保留说明**：`crates/ws-core/src/crypto.rs` 中 `glutton-machine-v1` 仅作为本机 secret vault 机器码派生标签保留，避免破坏已有 `%APPDATA%\ws-next\data.db` 的密钥解密；其余代码/资产/注释不再引用 glutton/GSL5/Godzilla。
- **门禁**：workspace `cargo test` 156 passed/0 failed；desktop `cargo test` 55 passed/0 failed；workspace/desktop `cargo clippy --all-targets -- -D warnings` 通过；`assets/manifest.json` 校验通过。

---

## 自研 Tomcat 内存马模块 (`MemshellModule`)（2026-12-22）

- **新增自研运行时模块**：`assets/runtime/java/src/wsnext/modules/MemshellModule.java`（纯 JDK 反射 + `java.lang.reflect.Proxy` 动态 `javax.servlet.Filter`，不依赖 servlet-api 编译期依赖，不使用任何第三方内存马 class）。
  - 自动发现 Tomcat `StandardContext`（webapp classloader 的 `resources.context` + 容器线程 `children` 遍历）。
  - 通过容器自身的 `FilterDef` / `FilterMap` / `ApplicationFilterConfig` 注册动态 Filter 到全部 context：`inject`、`remove`、`list`、`info` 四个方法；重复注入返回 `skipped`。
  - 自研请求协议：请求头 `headerName == password` 校验（可留空关闭），请求体 JSON（`secretKey` 非空时按 UTF-8 字节循环 XOR），`{"op":"ping"}` 返回 os/user，`{"op":"exec","cmd":"..."}` 执行命令返回 exitCode/stdout。
- **驱动/模块表**：`crates/ws-runtime/src/wsnp/mod.rs` 的 `MODULES` 新增 `memshell` → `wsnext.modules.MemshellModule`；`canonical_module_name` 与 `normalize_module_call` 支持 `memshell` / `memshell_inject` / `filter_shell` 别名，默认方法 `inject`。
- **桌面 UI**：`apps/ws-desktop/src/ui/workbench/post_ex.rs` 的「内存马注入」改为自研专用表单：路由路径 / Filter 名称 / 连接密码 / 通信密钥 / 请求头 + `列出` / `卸载` / `注入内存马` 三个操作，直接调用 `memshell` 模块；移除旧本地 class / 目标模块 / 调用方法 / 额外参数通用输入。
- **清单**：`assets/manifest.json` 重新生成：23 entries（运行时类 19，其中 runtime_module 14），schema OK。
- **实测（本机 Tomcat 8.0.41，`http://127.0.0.1:8080/wsnext_c2.jsp` / `tomcat-glutton`）**：
  - `memshell.list` 发现 `/`、`/manager`、`/docs` 三个 context，`injected=false`。
  - `memshell.inject`（`/wsnext-ms`、`wsnext_ms`、`X-Wsnext-Bind: pass`）成功注入 3 个 context。
  - `POST /wsnext-ms` + 请求头 `X-Wsnext-Bind: pass` + `{"op":"ping"}` 返回 `200 {"ok":true,"pong":true,"os":"Windows 11 10.0","user":"nox"}`。
  - `{"op":"exec","cmd":"echo memshell-ok"}` 返回 `{"ok":true,"exitCode":0,"stdout":"memshell-ok\r\n"}`。
  - `memshell.remove` 成功卸载 3 个 context，之后请求 `/wsnext-ms` 返回 Tomcat 404。
- **门禁**：workspace fmt PASS、clippy `-D warnings` PASS、156 passed/0 failed；desktop fmt PASS、clippy `-D warnings` PASS、55 passed/0 failed。

---

## 自研 Java 运行时 JDK 6–17 全版本兼容（2026-12-23）

- **目标**：自研 Java 运行时（loader + 14 个模块 + 生成的 JSP 载荷）在 JDK 6/7/8/9/10/11/12/13/14/15/16/17 全部可编译、可加载、可调用，不依赖 `java.util.Base64`（JDK8+）、`java.nio.charset.StandardCharsets`（JDK7+）、`Process.isAlive()` / `destroyForcibly()`（JDK8+）等新 API。
- **运行时改动**：
  - 新增自研 `assets/runtime/java/src/wsnext/Wb64.java`（标准 Base64 编解码，无外部依赖），替换 `WsRuntime`、`ChainCodec`、`CmdExec`、`DatabaseModule`、`FileMan`、`InteractiveShell`、`MemorySpider`、`TaskManagerModule`、`TcpProxy` 中的 `java.util.Base64`。
  - `StandardCharsets.UTF_8` 全部替换为 `Charset.forName("UTF-8")`（含 `assets/runtime/java/steps/url.properties` 生成片段）。
  - `InteractiveShell` / `JvmProcess` 新增 JDK6 安全的 `isAlive(Process)`（`exitValue()` 抛 `IllegalThreadStateException` 判活）和反射版 `destroyForcibly`（JDK6 回退 `destroy()`）。
  - `WsRuntime.WsClassLoader` 父加载器改为 `WsRuntime.class.getClassLoader()`，避免线程上下文类加载器在容器线程中为空/不可用时找不到 `wsnext.*`。
  - `Wb64.class` 纳入 `RUNTIME_CLASSES`、WSN1 bootstrap bundle（`ws-runtime/src/wsnp/mod.rs`）与 `ws-generator/src/loader_pack.rs`。
  - `MemshellModule` 兼容 Tomcat 7：`FilterDef` / `FilterMap` 依次尝试 `org.apache.tomcat.util.descriptor.web.*`（Tomcat 8+）与 `org.apache.catalina.deploy.*`（Tomcat 7）；因 `WsRuntime` 每次调用新建模块实例，改为静态 `lastFilterName` 记住最近一次 inject 的 filterName，`list`/`remove` 未显式传 `filterName` 时沿用，修复 JDK6/Tomcat7 上 remove 找不到过滤器的问题。
- **生成器改动**：`crates/ws-generator/src/wsnext_c2.rs` 的 `HELPER_BASE64_DECODE` / `HELPER_BASE64_ENCODE` 改为纯 Java 查表实现，生成的 JSP 不再引用 `java.util.Base64` / `sun.misc.BASE64Decoder`。
- **JDBC 驱动**：内置 H2 驱动由 `h2-1.4.200.jar`（classfile 54，需 Java 10+）替换为 `h2-1.3.176.jar`（classfile 50，JDK 6–17 可用）；`ws-runtime` 的 `H2_DRIVER_JAR` 与 `assets/manifest.json` 同步更新（24 entries，schema OK）。
- **构建脚本**：`scripts/build-assets.ps1` 与 `scripts/test_java_runtime.py` 改用 `-source 1.6 -target 1.6` 编译；全部 20 个运行时 class 均为 classfile 50.0。
- **新增测试**：`crates/ws-runtime/tests/jdk_matrix_probe.rs`（`#[ignore]` 现场探针，读取 `WSNEXT_PROBE_URL`，默认 `http://127.0.0.1:18080/wsnext_jdk.jsp`），通过 `default_json` C2 Profile 依次验证：ping/cmdexec、`info.basic/props/env`、`fileman` 读写删、`interactive_shell` 会话、`tcp_proxy`、`jvm_process`、`taskmanager`、`memoryspider`、`memshell`（info/list + 可选 `WSNEXT_PROBE_MEMSHELL=1` 注入/ping/exec/卸载/404）、`bof`/`reflective_dll`、`database`（含 H2 CRUD 往返）、`coderunner`、`zip` 压缩/列目录/解压。
- **实测矩阵（每项用全新生成 JSP + 独立 Tomcat 实例 18080）**：
  - JDK 6.0.119 + Tomcat 7.0.109：22 项探针 0 失败；`WSNEXT_PROBE_MEMSHELL=1` 注入 `/manager` 等 5 个 context、ping/exec 200、remove 后 404。
  - JDK 7.0.352 + Tomcat 7.0.109：0 失败。
  - JDK 8u431 + Tomcat 8.0.41：0 失败；memshell 生命周期通过。
  - JDK 9.0.7 / 10.0.2 / 11.0.32.1 / 12.0.2 / 13.0.14 / 14.0.2 / 15.0.10 / 16.0.2 / 17.0.20.1 + Tomcat 9.0.107：全部 0 失败。
  - `scripts/test_java_runtime.py` 在 JDK 6/7/11/17 均通过 12 条请求。
- **本机部署恢复**：`D:\cc\tomcat\webapps\ROOT\wsnext_c2.jsp` 已替换为新生成的 JDK6–17 兼容载荷（`default_json` profile、key `689d8c242be5f6f0`、pass `wsnext-bind-key!`），测试用 `wsnext_jdk_test.jsp` 已清理。
- **门禁**：workspace fmt PASS、clippy `-D warnings` PASS、`cargo test --workspace` 全通过；desktop fmt/clippy PASS、55 tests PASS、build PASS；`ws-cli` build PASS。

---

## 载荷协议精简：去掉 WSN1 引导握手与 load 操作（Godzilla 式单请求）（2026-12-23）

- **问题**：原方案生成 16 KB 的小 JSP，但每次会话首次请求要先发一个 WSN1 引导包（空响应探测 → 上传 loader bundle → 重试），调用模块又走 `call → MODULE_NOT_LOADED → load → retry` 两轮，链路和代码都偏复杂、"花里胡哨"。
- **改动**：
  - 删除 `ChainCodec.java`（未被载荷使用，链加密由生成器内联）以及 `ChainCodec.class` / `ChainCodec$Keys.class`。
  - `WsRuntime` 恢复 `WsClassLoader` 并改为 **单请求协议**：`{"op":"call","module":"cmdexec","method":"exec","args":{...},"data":"<base64 class>"}`。仅 `WsRuntime` 调度器（约 7.5 KB gzip / 10 KB base64）以 gzip+base64 内嵌在生成的 JSP 中；模块 class 字节随首次 `call` 的 `data` 字段附带，运行时 `defineClass` 一次后缓存复用，后续调用不再携带 —— 与 Godzilla 动态载荷一致，无单独 `load` 操作、无空包探测、无 `MODULE_NOT_LOADED` 重试。
  - `crates/ws-runtime/src/wsnp/mod.rs`：`WsDriver` 删除 `load_module` / WSN1 探测；`MODULES` 保留各模块 class 字节随首次 `call` 发送；若运行时返回 `MODULE_NOT_FOUND`（如 Tomcat 重启后丢失已加载类）自动带 `data` 重试一次；未知模块在客户端直接返回 `NotFound`，不发网络请求。
  - `crates/ws-generator/src/wsnext_c2.rs`：`RUNTIME_BUNDLE_CLASSES` 仅包含 `WsRuntime` / `WsRuntime$Json` / `WsRuntime$WsClassLoader` / `Wb64` 4 个调度器类；新增 `runtimeBundle()` 解 gzip 辅助方法；删除 `crates/ws-generator/src/loader_pack.rs`（不再需要的 loader bundle 打包工具）。
  - `scripts/test_java_runtime.py`、`crates/ws-runtime/src/wsnp/mod.rs` 单测均已按单请求协议更新（10 条请求，首次 call 带 data、后续不带）。
  - 运行时 class 使用 JDK6 `javac -g:none -source 1.6 -target 1.6` 编译，classfile 50.0，去掉调试信息以进一步减小载荷。
- **生成载荷大小**：`default_json` profile 生成 JSP 从 5.7 KB + 首次额外 100 KB bundle 变为 **16,303 字节单文件**，零引导请求。
- **实测**：JDK 6（Tomcat 7.0.109，含 memshell 注入/ping/exec/卸载）、JDK 7（Tomcat 7）、JDK 8（Tomcat 8.0.41）、JDK 9–17（Tomcat 9.0.107）全矩阵探针 0 失败；`scripts/test_java_runtime.py` 在 JDK 6/7/11/17 均通过 10 条请求。
- **门禁**：workspace fmt/clippy PASS、154 passed/0 failed/2 ignored；desktop fmt/clippy PASS、55 passed、build PASS；`assets/manifest.json` 重新生成（22 entries，schema OK）；`D:\cc\tomcat\webapps\ROOT\wsnext_c2.jsp` 已替换为精简版载荷。

---

## 去 Base64：XOR 纯二进制流量与明文密钥（2026-12-23）

- **目标**：用户要求「能不用 base64 就不用」。生成器与运行时不再把 base64 作为密钥/通道/内嵌 class 的默认编码。
- **生成器（`crates/ws-generator/src/wsnext_c2.rs`、`assets/runtime/java/steps/*.properties`）**：
  - 链密钥由 `base64Decode("...")` 改为 `java_bytes_expr`：可打印 ASCII 生成 `utf8("key")`，否则 `new byte[]{...}`；`bindKey` 直接生成 Java 字符串字面量。
  - 请求/响应通道的前后缀同样改为 `new byte[]{...}` / `utf8("...")`，不再调用 base64Decode。
  - 内嵌调度器 bundle 由 gzip+base64 改为 gzip+hex，`runtimeBundle()` 改为 hex 解码（`Integer.parseInt(...,16)`），不再依赖 base64 解码。
  - 新增 `utf8(String)` 辅助方法避免 `getBytes("UTF-8")` 的受检异常。
  - 当链本身不含 `base64` 步骤时，生成的 JSP 中完全不出现 `base64Decode` / `base64Encode`。
- **运行时与驱动**：`WsRuntime` 的模块 class 数据 `data` 字段由 base64 改为 hex；`ws-runtime` 驱动首发 `call` 用 `hex::encode` 发送模块字节；`Wb64` 仅保留给模块内部协议字段（`data_b64`/`outputBase64` 等），不参与 JSP 壳或密钥。
- **结果**：`xor` profile 生成的 `wsnext_xor.jsp` 为 **17,656 字节，全文 0 处 base64**；流量为纯 XOR 二进制。`default_json` profile（链中含 `base64` 步骤）仍按 profile 使用 base64，这是配置选择。
- **实测**：无 base64 的 XOR JSP 在 JDK 6 + Tomcat 7.0.109、JDK 8 + Tomcat 8.0.41、JDK 17 + Tomcat 9.0.107 均通过 ping / 首次 call 带 class 数据 / 二次 call 不带数据；`default_json` 新版 JSP 在 JDK 6 与 JDK 17 探针 0 失败；`scripts/test_java_runtime.py`（hex 模块数据）JDK 6 通过 10 条请求。
- **门禁**：workspace fmt/clippy PASS、154 passed/0 failed；desktop fmt/clippy PASS、55 passed；manifest 重新生成（schema OK）；`D:\cc\tomcat\webapps\ROOT\wsnext_c2.jsp`（21,592 B）与 `wsnext_xor.jsp`（17,656 B）已更新。

---

## 更正：恢复 WSN1 客户端引导并合并首包（2026-12-23）

- **更正内容**：撤销上一轮「把调度器 class 内嵌进 JSP（gzip+hex）」的做法，恢复薄 JSP + 客户端发 runtime 的方案；JSP 不再包含任何 class 字节（`1f8b…` / `_sb.append` 数量为 0）。
- **合并首包**：原先首连需 3 次往返（JSON 探测 → 独立 WSN1 帧 → 重试 JSON），现在 `WsDriver::send_json` 在收到空响应时把 `WSN1` 二进制帧与当前 JSON 请求**拼成同一个请求体**发送；JSP 的 loader 定义完类后读取剩余字节并继续 `dispatch`，首次连接仅 1 次往返，后续请求为纯 JSON。
- **生成器/运行时**：`wsnext_c2.rs` 恢复 `bootstrap_code` 的 WSN1 解析并在末尾读取 `_dis.available()` 作为本次请求；`ws-runtime` 恢复 `runtime_bootstrap_bundle()`（`WSN1` + 类数量 + `[name_len][name][class_len][class]`，裸二进制，无 base64）；模块 class 仍随首次 `call` 的 `data` 字段以 hex 发送。
- **体积**：`wsnext_c2.jsp`（default_json）5,789 B；`wsnext_xor.jsp`（纯 xor，无 base64）1,853 B。对比：哥斯拉 `shell.jsp` 约 2.6 KB（同样采用薄 JSP + 首包 class 字节，但首次连接把 class 字节直接当请求体，后续才是业务数据）。
- **注**：glutton 的 `mini` 模板（226 B）同样只有 `application.getAttribute(runtimeKey)` + `defineClass`，首次请求体就是 loader class 字节（解码模板 `xor.template` 1,341 B 解出 class 并 `newInstance` + `application.setAttribute`），与恢复后的方案一致；`integra` 模板（1,616 B）则把 gzip+hex 的 loader 内嵌在 JSP 中，体积与当前薄 JSP 相近。
- **实测**：JDK 6 + Tomcat 7.0.109、JDK 17 + Tomcat 9.0.107 探针 0 失败；JDK6 的 xor-only 用例首包 `WSN1 + ping` 一次成功、首次 call 带 hex class 数据执行成功、二次 call 成功；workspace 154 passed、desktop 55 passed、fmt/clippy 通过。
