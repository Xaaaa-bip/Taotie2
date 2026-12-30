//! Runtime family plugin model.
//!
//! Core only knows about abstract capabilities: a payload family (Java, C#/.NET
//! Framework, .NET Core, ...) is a self-describing plugin bundle that contributes its
//! containers, cryptions, runtime modules and post-exploitation tools. The generator,
//! runtime drivers and desktop workbench read these descriptors from this registry
//! instead of hard-coding `if runtime == ...` branches.
//!
//! External plugins register into the same model: a plugin manifest names the family
//! (`families = ["java", "csharp", "net_core"]`) and the tools it contributes, so
//! unsupported tools simply do not exist for a target family.

use serde::{Deserialize, Serialize};

/// Payload family ids. Kept as a string-backed enum so plugin manifests can carry
/// additional family names without breaking the built-in set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FamilyId {
    Java,
    CSharp,
    NetCore,
    NodeJs,
}

impl FamilyId {
    pub const ALL: [FamilyId; 4] = [
        FamilyId::Java,
        FamilyId::CSharp,
        FamilyId::NetCore,
        FamilyId::NodeJs,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            FamilyId::Java => "java",
            FamilyId::CSharp => "csharp",
            FamilyId::NetCore => "net_core",
            FamilyId::NodeJs => "nodejs",
        }
    }

    /// Tolerant parse used by manifests, runtime strings and shell profiles.
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().to_ascii_lowercase();
        match s.as_str() {
            "java" | "jsp" | "jspx" => Some(FamilyId::Java),
            "csharp" | "c#" | "cs" | "dotnet" | "net_framework" | "netframework" | "aspx"
            | "ashx" | "asmx" | "soap" => Some(FamilyId::CSharp),
            "net_core" | "netcore" | "dotnetcore" | "cshtml" => Some(FamilyId::NetCore),
            "nodejs" | "node" | "js" | "javascript" | "cjs" | "mjs" => Some(FamilyId::NodeJs),
            _ => None,
        }
    }

    /// Resolve the family a `RuntimeKind` debug/display string belongs to.
    pub fn from_runtime(runtime: &str) -> Option<Self> {
        let lower = runtime.to_ascii_lowercase();
        if lower.contains("netcore") || lower.contains("net_core") {
            Some(FamilyId::NetCore)
        } else if lower.contains("nodejs") || lower.contains("node_js") {
            Some(FamilyId::NodeJs)
        } else if lower.contains("java") || lower.contains("jsp") {
            Some(FamilyId::Java)
        } else if lower.contains("dotnet")
            || lower.contains("net_framework")
            || lower.contains("netframework")
            || lower.contains("csharp")
            || lower.contains("aspx")
        {
            Some(FamilyId::CSharp)
        } else {
            None
        }
    }
}

/// How a container turns a template into a deployable artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerKind {
    /// Self-developed wsnext payload template (`wsnext/<family>/payload.tpl`).
    Wsnext,
    /// Java memshell template (`wsnext/java/memshell/payload.tpl`).
    Memshell,
}

#[derive(Debug, Clone, Copy)]
pub struct ContainerSpec {
    pub ext: &'static str,
    pub label: &'static str,
    /// Template name registered in `GeneratorService`.
    pub template: &'static str,
    pub kind: ContainerKind,
}

/// One tool/plugin entry in a family's post-exploitation toolkit (the Godzilla
/// "plugin" analogue). `requires` lists runtime modules the tool depends on; a tool
/// whose requirements are not all in the family's runtime module list never appears
/// in that family's UI or MCP metadata.
#[derive(Debug, Clone, Copy)]
pub struct ToolSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub order: u16,
    pub requires: &'static [&'static str],
}

/// Complete description of one runtime family.
#[derive(Debug, Clone)]
pub struct FamilySpec {
    pub id: FamilyId,
    pub display_name: &'static str,
    pub payload_id: &'static str,
    pub template_prefix: &'static str,
    pub containers: &'static [ContainerSpec],
    pub cryptions: &'static [&'static str],
    pub obfuscation: bool,
    pub runtime_modules: &'static [&'static str],
    pub tools: &'static [ToolSpec],
}

impl FamilySpec {
    /// Compact UI label ("Java", "C#", ".NET Core").
    pub fn short_name(&self) -> &'static str {
        match self.id {
            FamilyId::Java => "Java",
            FamilyId::CSharp => "C#",
            FamilyId::NetCore => ".NET Core",
            FamilyId::NodeJs => "Node.js",
        }
    }

    /// Extensions accepted by wsnext payload templates of this family.
    pub fn payload_exts(&self) -> Vec<&'static str> {
        self.containers
            .iter()
            .filter(|c| c.kind == ContainerKind::Wsnext)
            .map(|c| c.ext)
            .collect()
    }

    /// Backend plugin id exposing this family's target info (`java.info` / `dotnet.info` / `netcore.info`).
    pub fn info_plugin_id(&self) -> &'static str {
        match self.id {
            FamilyId::Java => "java.info",
            FamilyId::CSharp => "dotnet.info",
            FamilyId::NetCore => "netcore.info",
            FamilyId::NodeJs => "nodejs.info",
        }
    }

    /// Backend plugin id exposing this family's runtime module dispatch.
    pub fn module_plugin_id(&self) -> &'static str {
        match self.id {
            FamilyId::Java => "java.module",
            FamilyId::CSharp => "dotnet.module",
            FamilyId::NetCore => "netcore.module",
            FamilyId::NodeJs => "nodejs.module",
        }
    }

    /// Label for the runtime info probe button on this family's tools page.
    pub fn probe_label(&self) -> &'static str {
        match self.id {
            FamilyId::Java => "探测 Java 信息",
            FamilyId::CSharp => "探测 .NET 信息",
            FamilyId::NetCore => "探测 .NET Core 信息",
            FamilyId::NodeJs => "探测 Node.js 信息",
        }
    }

    pub fn container(&self, ext: &str) -> Option<&'static ContainerSpec> {
        let ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        self.containers.iter().find(|c| c.ext == ext)
    }

    /// Resolve the container from a template name (`wsnext/net_core/payload.tpl`,
    /// `wsnext/java/memshell/payload.tpl`).
    pub fn container_for_template(&self, template: &str) -> Option<&'static ContainerSpec> {
        self.containers.iter().find(|c| c.template == template)
    }

    /// Whether the family's runtime implements `module` (canonical or alias name).
    pub fn supports_module(&self, module: &str) -> bool {
        let raw = module.trim().to_ascii_lowercase();
        if self.runtime_modules.contains(&raw.as_str()) {
            return true;
        }
        let canonical = canonical_module_name(&raw);
        canonical != raw && self.runtime_modules.contains(&canonical)
    }

    /// Tools that can actually run on this family: dependencies satisfied by the
    /// family's runtime module list, sorted by `order`.
    pub fn available_tools(&self) -> Vec<&'static ToolSpec> {
        let mut tools: Vec<&'static ToolSpec> = self
            .tools
            .iter()
            .filter(|t| t.requires.iter().all(|m| self.supports_module(m)))
            .collect();
        tools.sort_by_key(|t| t.order);
        tools
    }

    pub fn tool(&self, id: &str) -> Option<&'static ToolSpec> {
        self.tools.iter().find(|t| t.id == id)
    }

    /// Template names owned by this family (used by the generator to decide which
    /// templates belong to which family and whether a container is allowed).
    pub fn owns_template(&self, template: &str) -> bool {
        template == self.template_prefix
            || template.starts_with(&format!("{}/", self.template_prefix))
    }
}

/// Map backend-facing runtime module aliases to canonical names.
pub fn canonical_module_name(module: &str) -> &str {
    match module.trim() {
        "filemanager" => "fileman",
        other => other,
    }
}

// ---------------------------------------------------------------------------
// Built-in family bundles
// ---------------------------------------------------------------------------

const JAVA_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "filemanager",
    "fileman",
    "database",
    "coderunner",
    "classloader",
    "jvm_process",
    "tcp_proxy",
    "taskmanager",
    "taskmanager_linux",
    "taskmanager_win_x64",
    "taskmanager_win_x86",
    "process_list",
    "memoryspider",
    "bof",
    "bof_x64",
    "bof_x86",
    "reflective_dll",
    "reflective_dll_x64",
    "reflective_dll_x86",
    "memshell",
    "tokenmanager",
    "screen",
    "portscan",
    "socks5",
    "zip",
    "interactive_shell",
    "avscan",
    "shellcode",
    "shellcode_loader",
    "jna",
];

const CSHARP_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "fileman",
    "taskmanager",
    "interactive_shell",
    "tcp_proxy",
    "socks5",
    "http_proxy",
    "zip",
    "database",
    "portscan",
    "avscan",
    "peexec",
    "reflective_dll",
    "screen",
    "tokenmanager",
    "shellcode",
    "bof",
    "memoryspider",
    "evalcode",
    "memshell",
    "ghostwebshell",
    "mimikatz",
    "policyprobe",
    "machinekey",
    "enumdatabaseconn",
    "kingdee",
    "sharpweb",
    "process_inject",
    "presets",
];

const NETCORE_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "fileman",
    "taskmanager",
    "interactive_shell",
    "tcp_proxy",
    "socks5",
    "http_proxy",
    "zip",
    "database",
    "portscan",
    "avscan",
    "peexec",
    "memoryspider",
    "bof",
    "reflective_dll",
    "shellcode",
    "tokenmanager",
    "process_inject",
    "sharpweb",
    "mimikatz",
    "policyprobe",
    "presets",
];

const JAVA_CONTAINERS: &[ContainerSpec] = &[
    ContainerSpec {
        ext: "jsp",
        label: "JSP",
        template: "wsnext/java/payload.tpl",
        kind: ContainerKind::Wsnext,
    },
    ContainerSpec {
        ext: "jspx",
        label: "JSPX",
        template: "wsnext/java/payload.tpl",
        kind: ContainerKind::Wsnext,
    },
    ContainerSpec {
        ext: "class",
        label: "内存马 (.class)",
        template: "wsnext/java/memshell/payload.tpl",
        kind: ContainerKind::Memshell,
    },
];

const CSHARP_CONTAINERS: &[ContainerSpec] = &[
    ContainerSpec {
        ext: "aspx",
        label: "ASPX",
        template: "wsnext/csharp/payload.tpl",
        kind: ContainerKind::Wsnext,
    },
    ContainerSpec {
        ext: "ashx",
        label: "ASHX",
        template: "wsnext/csharp/payload.tpl",
        kind: ContainerKind::Wsnext,
    },
    ContainerSpec {
        ext: "asmx",
        label: "ASMX",
        template: "wsnext/csharp/payload.tpl",
        kind: ContainerKind::Wsnext,
    },
    ContainerSpec {
        ext: "soap",
        label: "SOAP",
        template: "wsnext/csharp/payload.tpl",
        kind: ContainerKind::Wsnext,
    },
];

const NETCORE_CONTAINERS: &[ContainerSpec] = &[ContainerSpec {
    ext: "cshtml",
    label: ".NET Core (.cshtml)",
    template: "wsnext/net_core/payload.tpl",
    kind: ContainerKind::Wsnext,
}];

const CRYPTION_CHAINS: &[&str] = &["xor", "aes", "aes128", "rc4", "base64"];

const CSHARP_TOOLS: &[ToolSpec] = &[
    ToolSpec {
        id: "csharp_tools",
        title: "C# 工具",
        order: 10,
        requires: &[],
    },
    ToolSpec {
        id: "code_runner",
        title: "代码执行",
        order: 20,
        requires: &["evalcode"],
    },
    ToolSpec {
        id: "bof_loader",
        title: "BOF 加载",
        order: 30,
        requires: &["bof"],
    },
    ToolSpec {
        id: "reflective_dll",
        title: "反射 DLL",
        order: 40,
        requires: &["reflective_dll"],
    },
    ToolSpec {
        id: "shellcode_loader",
        title: "Shellcode 加载",
        order: 50,
        requires: &["shellcode"],
    },
    ToolSpec {
        id: "memory_spider",
        title: "内存凭据",
        order: 60,
        requires: &["memoryspider"],
    },
    ToolSpec {
        id: "memshell_injector",
        title: "内存马注入",
        order: 70,
        requires: &["memshell"],
    },
    ToolSpec {
        id: "potato_tool",
        title: "土豆提权",
        order: 90,
        requires: &["presets"],
    },
    ToolSpec {
        id: "mimikatz",
        title: "Mimikatz",
        order: 100,
        requires: &["mimikatz"],
    },
    ToolSpec {
        id: "net_recon",
        title: "内网信息获取",
        order: 110,
        requires: &[],
    },
    ToolSpec {
        id: "useradd",
        title: "useradd",
        order: 120,
        requires: &["presets"],
    },
];

/// Java family uses the same tool ids in JVM-oriented order and includes the
/// JVM-only tools (`java_tools`, `jvm_child_process`).
const JAVA_TOOLS: &[ToolSpec] = &[
    ToolSpec {
        id: "code_runner",
        title: "代码执行",
        order: 10,
        requires: &["coderunner"],
    },
    ToolSpec {
        id: "java_tools",
        title: "Java 工具",
        order: 20,
        requires: &[],
    },
    ToolSpec {
        id: "jvm_child_process",
        title: "JVM 子进程",
        order: 30,
        requires: &[],
    },
    ToolSpec {
        id: "memshell_injector",
        title: "内存马注入",
        order: 40,
        requires: &["memshell"],
    },
    ToolSpec {
        id: "memory_spider",
        title: "内存凭据",
        order: 50,
        requires: &["memoryspider"],
    },
    ToolSpec {
        id: "csharp_tools",
        title: "C# 工具",
        order: 60,
        requires: &[],
    },
    ToolSpec {
        id: "bof_loader",
        title: "BOF 加载",
        order: 70,
        requires: &["bof"],
    },
    ToolSpec {
        id: "reflective_dll",
        title: "反射 DLL",
        order: 80,
        requires: &["reflective_dll"],
    },
    ToolSpec {
        id: "shellcode_loader",
        title: "Shellcode 加载",
        order: 90,
        requires: &["shellcode"],
    },
    ToolSpec {
        id: "potato_tool",
        title: "土豆提权",
        order: 100,
        requires: &["jna"],
    },
    ToolSpec {
        id: "mimikatz",
        title: "Mimikatz",
        order: 110,
        requires: &["jna"],
    },
    ToolSpec {
        id: "net_recon",
        title: "内网信息获取",
        order: 120,
        requires: &[],
    },
    ToolSpec {
        id: "useradd",
        title: "useradd",
        order: 130,
        requires: &["jna"],
    },
];

/// .NET Core family: same plugin set as C# minus evalcode/memshell (not yet ported),
/// with per-family title overrides (e.g. the Java tools tab is the AV/screen page).
const NETCORE_TOOLS: &[ToolSpec] = &[
    ToolSpec {
        id: "csharp_tools",
        title: ".NET Core 工具",
        order: 10,
        requires: &[],
    },
    ToolSpec {
        id: "bof_loader",
        title: "BOF 加载",
        order: 30,
        requires: &["bof"],
    },
    ToolSpec {
        id: "reflective_dll",
        title: "反射 DLL",
        order: 40,
        requires: &["reflective_dll"],
    },
    ToolSpec {
        id: "shellcode_loader",
        title: "Shellcode 加载",
        order: 50,
        requires: &["shellcode"],
    },
    ToolSpec {
        id: "memory_spider",
        title: "内存凭据",
        order: 60,
        requires: &["memoryspider"],
    },
    ToolSpec {
        id: "java_tools",
        title: "杀软识别",
        order: 80,
        requires: &["avscan"],
    },
    ToolSpec {
        id: "potato_tool",
        title: "土豆提权",
        order: 90,
        requires: &["presets"],
    },
    ToolSpec {
        id: "mimikatz",
        title: "Mimikatz",
        order: 100,
        requires: &["mimikatz"],
    },
    ToolSpec {
        id: "net_recon",
        title: "内网信息获取",
        order: 110,
        requires: &[],
    },
    ToolSpec {
        id: "useradd",
        title: "useradd",
        order: 120,
        requires: &["presets"],
    },
];

const NODEJS_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "filemanager",
    "fileman",
    "taskmanager",
    "interactive_shell",
    "portscan",
    "database",
    "zip",
];

const NODEJS_CRYPTIONS: &[&str] = &[
    "xor", "rc4", "base64", "hex", "url", "gzip", "json", "form", "aes128", "aes256",
];

const NODEJS_CONTAINERS: &[ContainerSpec] = &[ContainerSpec {
    ext: "js",
    label: "Node.js (.js)",
    template: "wsnext/nodejs/payload.tpl",
    kind: ContainerKind::Wsnext,
}];

/// Node.js targets only expose basic management modules (no post-exploitation plugins).
const NODEJS_TOOLS: &[ToolSpec] = &[];

static BUILTIN_FAMILIES: [FamilySpec; 4] = [
    FamilySpec {
        id: FamilyId::Java,
        display_name: "Java",
        payload_id: "wsnext",
        template_prefix: "wsnext/java",
        containers: JAVA_CONTAINERS,
        cryptions: CRYPTION_CHAINS,
        obfuscation: true,
        runtime_modules: JAVA_MODULES,
        tools: JAVA_TOOLS,
    },
    FamilySpec {
        id: FamilyId::CSharp,
        display_name: "C# (.NET Framework)",
        payload_id: "wsnext",
        template_prefix: "wsnext/csharp",
        containers: CSHARP_CONTAINERS,
        cryptions: CRYPTION_CHAINS,
        obfuscation: true,
        runtime_modules: CSHARP_MODULES,
        tools: CSHARP_TOOLS,
    },
    FamilySpec {
        id: FamilyId::NetCore,
        display_name: ".NET Core",
        payload_id: "wsnext",
        template_prefix: "wsnext/net_core",
        containers: NETCORE_CONTAINERS,
        cryptions: CRYPTION_CHAINS,
        obfuscation: true,
        runtime_modules: NETCORE_MODULES,
        tools: NETCORE_TOOLS,
    },
    FamilySpec {
        id: FamilyId::NodeJs,
        display_name: "Node.js",
        payload_id: "wsnext",
        template_prefix: "wsnext/nodejs",
        containers: NODEJS_CONTAINERS,
        cryptions: NODEJS_CRYPTIONS,
        obfuscation: false,
        runtime_modules: NODEJS_MODULES,
        tools: NODEJS_TOOLS,
    },
];

pub fn builtin_families() -> &'static [FamilySpec] {
    &BUILTIN_FAMILIES
}

pub fn family(id: FamilyId) -> &'static FamilySpec {
    &BUILTIN_FAMILIES[id as usize]
}

pub fn family_for_runtime(runtime: &str) -> Option<&'static FamilySpec> {
    FamilyId::from_runtime(runtime).map(family)
}

pub fn family_for_container(ext: &str) -> Option<&'static FamilySpec> {
    builtin_families()
        .iter()
        .find(|f| f.container(ext).is_some())
}

pub fn family_for_template(template: &str) -> Option<&'static FamilySpec> {
    builtin_families()
        .iter()
        .find(|f| f.owns_template(template))
}

/// Tools available for a runtime string (`RuntimeKind` debug name). Unknown runtimes
/// get the generic tool set plus any tool the fallback family supports.
pub fn tools_for_runtime(runtime: &str) -> Vec<&'static ToolSpec> {
    match family_for_runtime(runtime) {
        Some(f) => f.available_tools(),
        None => generic_tools(),
    }
}

/// Ordered generic post-exploitation tool list used for runtimes without an explicit
/// family plugin (Node.js, PHP, ASP, ASpX fallbacks).
pub fn generic_tools() -> Vec<&'static ToolSpec> {
    static GENERIC: [ToolSpec; 13] = [
        ToolSpec {
            id: "code_runner",
            title: "代码执行",
            order: 10,
            requires: &[],
        },
        ToolSpec {
            id: "bof_loader",
            title: "BOF 加载",
            order: 20,
            requires: &[],
        },
        ToolSpec {
            id: "reflective_dll",
            title: "反射 DLL",
            order: 30,
            requires: &[],
        },
        ToolSpec {
            id: "shellcode_loader",
            title: "Shellcode 加载",
            order: 40,
            requires: &[],
        },
        ToolSpec {
            id: "memshell_injector",
            title: "内存马注入",
            order: 50,
            requires: &[],
        },
        ToolSpec {
            id: "memory_spider",
            title: "内存凭据",
            order: 60,
            requires: &[],
        },
        ToolSpec {
            id: "java_tools",
            title: "Java 工具",
            order: 70,
            requires: &[],
        },
        ToolSpec {
            id: "jvm_child_process",
            title: "JVM 子进程",
            order: 80,
            requires: &[],
        },
        ToolSpec {
            id: "csharp_tools",
            title: "C# 工具",
            order: 90,
            requires: &[],
        },
        ToolSpec {
            id: "potato_tool",
            title: "土豆提权",
            order: 100,
            requires: &[],
        },
        ToolSpec {
            id: "mimikatz",
            title: "Mimikatz",
            order: 110,
            requires: &[],
        },
        ToolSpec {
            id: "net_recon",
            title: "内网信息获取",
            order: 120,
            requires: &[],
        },
        ToolSpec {
            id: "useradd",
            title: "useradd",
            order: 130,
            requires: &[],
        },
    ];
    GENERIC.iter().collect()
}

/// Runtime module ids supported by a family, in canonical order.
pub fn modules_for_runtime(runtime: &str) -> Vec<&'static str> {
    match family_for_runtime(runtime) {
        Some(f) => f.runtime_modules.to_vec(),
        None => Vec::new(),
    }
}

/// Whether `module` is implemented by the runtime family behind `runtime`.
pub fn runtime_supports_module(runtime: &str, module: &str) -> Option<bool> {
    family_for_runtime(runtime).map(|f| f.supports_module(module))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_family_has_jvm_tools_and_no_netcore_only_filtering() {
        let f = family(FamilyId::Java);
        let ids: Vec<&str> = f.available_tools().iter().map(|t| t.id).collect();
        assert_eq!(ids.first(), Some(&"code_runner"));
        assert!(ids.contains(&"java_tools"));
        assert!(ids.contains(&"jvm_child_process"));
        assert!(ids.contains(&"memshell_injector"));
    }

    #[test]
    fn netcore_family_hides_unported_modules_from_tools() {
        let f = family(FamilyId::NetCore);
        let ids: Vec<&str> = f.available_tools().iter().map(|t| t.id).collect();
        assert!(!ids.contains(&"code_runner"));
        assert!(!ids.contains(&"memshell_injector"));
        assert!(ids.contains(&"csharp_tools"));
        assert!(ids.contains(&"bof_loader"));
        let title = |id: &str| f.tool(id).unwrap().title;
        assert_eq!(title("csharp_tools"), ".NET Core 工具");
        assert_eq!(title("java_tools"), "杀软识别");
    }

    #[test]
    fn csharp_family_excludes_jvm_only_tools() {
        let f = family(FamilyId::CSharp);
        let ids: Vec<&str> = f.available_tools().iter().map(|t| t.id).collect();
        assert!(!ids.contains(&"java_tools"));
        assert!(!ids.contains(&"jvm_child_process"));
        assert!(ids.contains(&"code_runner"));
        assert!(ids.contains(&"memshell_injector"));
    }

    #[test]
    fn runtime_and_container_resolution() {
        assert_eq!(
            family_for_runtime("NetCore").map(|f| f.id),
            Some(FamilyId::NetCore)
        );
        assert_eq!(
            family_for_runtime("NetFramework").map(|f| f.id),
            Some(FamilyId::CSharp)
        );
        assert_eq!(
            family_for_container("cshtml").map(|f| f.id),
            Some(FamilyId::NetCore)
        );
        assert_eq!(
            family_for_container(".JSP").map(|f| f.id),
            Some(FamilyId::Java)
        );
        assert!(family_for_container("php").is_none());
        assert_eq!(
            family_for_runtime("NodeJs").map(|f| f.id),
            Some(FamilyId::NodeJs)
        );
        assert_eq!(
            family_for_container("js").map(|f| f.id),
            Some(FamilyId::NodeJs)
        );
    }

    #[test]
    fn templates_are_owned_by_exactly_one_family() {
        for f in builtin_families() {
            for c in f.containers {
                let owners: Vec<FamilyId> = builtin_families()
                    .iter()
                    .filter(|x| x.owns_template(c.template))
                    .map(|x| x.id)
                    .collect();
                assert!(
                    owners.contains(&f.id),
                    "{} must own {}",
                    f.id.as_str(),
                    c.template
                );
            }
        }
        assert_eq!(
            family_for_template("wsnext/net_core/payload.tpl").map(|f| f.id),
            Some(FamilyId::NetCore)
        );
        assert_eq!(
            family_for_template("wsnext/java/memshell/payload.tpl").map(|f| f.id),
            Some(FamilyId::Java)
        );
    }

    #[test]
    fn module_alias_and_capabilities() {
        let nc = family(FamilyId::NetCore);
        assert!(nc.supports_module("filemanager"));
        assert!(nc.supports_module("fileman"));
        assert!(!nc.supports_module("evalcode"));
        assert!(!nc.supports_module("memshell"));
        let cs = family(FamilyId::CSharp);
        assert!(cs.supports_module("screen"));
        assert!(cs.supports_module("machinekey"));
        assert_eq!(runtime_supports_module("Java", "coderunner"), Some(true));
        assert_eq!(runtime_supports_module("Php", "info"), None);
        let node = family(FamilyId::NodeJs);
        assert!(node.supports_module("filemanager"));
        assert!(node.supports_module("interactive_shell"));
        assert!(node.supports_module("portscan"));
        assert!(node.supports_module("database"));
        assert!(node.supports_module("zip"));
        assert!(!node.supports_module("mimikatz"));
        assert!(!node.supports_module("bof"));
        assert!(node.available_tools().is_empty());
    }

    #[test]
    fn generic_tools_have_stable_order() {
        let ids: Vec<&str> = tools_for_runtime("Php").iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), 13);
        assert_eq!(ids[0], "code_runner");
        assert_eq!(ids[12], "useradd");
    }
}
