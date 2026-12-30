# OA 配置读取 + AES 解密（热加载 native 插件示例）

这是一个**外部 native 插件**（Rust `cdylib`），放进 ws-next 插件目录后由宿主热加载，
类似哥斯拉把 jar 丢进插件目录。区别是 ws-next 用动态库（.dll/.so/.dylib）+ C ABI。

插件本身不读本机文件：它通过宿主回调 `WsHostApi::shell_exec`（sidecar 插件对应
`host.shell` JSON-RPC）在**当前目标 shell 会话**上执行 `file_list` / `file_read`，
再从读到的文件里找 AES key/iv 并解密加密字段或整份加密配置。

## 构建

```powershell
cd examples\plugins\oa-config-decrypt
cargo build --release
```

产物：`target\release\oa_config_hot.dll`（Windows）、`liboa_config_hot.so`（Linux）、
`liboa_config_hot.dylib`（macOS）。

## 安装（热加载）

1. 创建目录 `%APPDATA%\ws-next\plugins\oa-config-decrypt\`
2. 把 `plugin.toml` 和编译产物放进去（其它平台请把 `.so`/`.dylib` 改名为
   `oa_config_hot.dll`，或修改 `plugin.toml` 里的 `path`）
3. ws-next 桌面端插件监听器（700ms 轮询）会自动发现并加载，也可在“插件管理”页点“重载”。
   加载后：
   - 目标工作台后渗透侧栏会出现“外部插件”（有可用工具时）
   - MCP `tools/list` 会出现 `ext.oa.config.hot.decrypt`
   - 插件管理页可看到插件状态 / 工具列表 / JSON 调用面板

## 调用

工具 id：`oa.config.hot.decrypt`（MCP 中为 `ext.oa.config.hot.decrypt`；或 `plugin.invoke`）

```json
{
  "shell_id": "target-id",
  "dir": "D:\xxxOA\WEB-INF\classes",
  "depth": 4,
  "mode": "auto"
}
```

可选参数：`key` / `iv` 显式指定 AES 密钥（hex/base64/ascii），`mode` = `auto|cbc|ecb`，
`max_files` 限制读取文件数。

返回：`success / files_scanned / keys_found / ivs_found / decrypted_values / decrypted_files / warnings`。

## 原理

宿主加载 native 插件时优先调用导出符号：

```c
char* ws_plugin_call_v2(const char* tool, const char* params_json, const WsHostApi* api);
```

`WsHostApi` 提供同步的 `shell_exec(host_ctx, shell_id, op_json)` 回调：插件传入
ws-shell 的 Operation JSON（如 `{"file_list":{"path":"/opt/oa"}}`、
`{"file_read":{"path":"/opt/oa/WEB-INF/classes/aes.properties"}}`），宿主在当前目标的
`ShellSession` 上执行并把 `OperationResult` JSON 返回。旧的 `ws_plugin_call(tool, params)`
仍然保留兼容（无 host 回调时只能做本地处理）。
