//! Shared desktop application state, tab/navigation models, and cross-module UI events.

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::backend::{
    BackendEvent, BackendHandle, BackendResult, BasicInfo, ExternalPluginsSnapshot,
    FileTransferRecord, HealthResponse, PendingResult, PluginMeta, PublicShellProfile, TaskState,
    TaskStatus,
};
use crate::ui::next::fonts::FontLoadReport;
use crate::ui::next::theme::{palette, Palette, ThemeMode};

const MAX_LOG_LINES: usize = 500;
const MAX_TOASTS: usize = 5;

pub const LOG_PANEL_DEFAULT_HEIGHT: f32 = 156.0;
pub const LOG_PANEL_MIN_HEIGHT: f32 = 110.0;
pub const LOG_PANEL_MAX_HEIGHT: f32 = 380.0;

/// Five primary functional domains for Window 2 (`ws-next` original two-tier navigation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WorkbenchDomain {
    Console,
    FilesData,
    NetProxy,
    Plugins,
    Advanced,
}

impl WorkbenchDomain {
    pub const ALL: &'static [WorkbenchDomain] = &[
        WorkbenchDomain::Console,
        WorkbenchDomain::FilesData,
        WorkbenchDomain::NetProxy,
        WorkbenchDomain::Plugins,
        WorkbenchDomain::Advanced,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WorkbenchDomain::Console => "控制台",
            WorkbenchDomain::FilesData => "文件与数据",
            WorkbenchDomain::NetProxy => "网络与代理",
            WorkbenchDomain::Plugins => "插件与脚本",
            WorkbenchDomain::Advanced => "高级模块",
        }
    }

    pub fn tabs(self) -> &'static [WorkbenchTab] {
        match self {
            WorkbenchDomain::Console => &[
                WorkbenchTab::BaseInfo,
                WorkbenchTab::CmdExec,
                WorkbenchTab::InteractiveShell,
                WorkbenchTab::TaskManager,
                WorkbenchTab::Note,
            ],
            WorkbenchDomain::FilesData => &[WorkbenchTab::FileManager, WorkbenchTab::Database],
            WorkbenchDomain::NetProxy => &[
                WorkbenchTab::Network,
                WorkbenchTab::Tunnels,
                WorkbenchTab::PortForward,
                WorkbenchTab::Repeater,
            ],
            WorkbenchDomain::Plugins => &[WorkbenchTab::CodeRunner, WorkbenchTab::ExternalTools],
            WorkbenchDomain::Advanced => &[
                WorkbenchTab::JavaTools,
                WorkbenchTab::JvmChildProcess,
                WorkbenchTab::CSharpTools,
                WorkbenchTab::BofLoader,
                WorkbenchTab::ReflectiveDll,
                WorkbenchTab::ShellcodeLoader,
                WorkbenchTab::MemshellInjector,
                WorkbenchTab::MemorySpider,
                WorkbenchTab::PotatoTool,
                WorkbenchTab::Mimikatz,
                WorkbenchTab::NetRecon,
                WorkbenchTab::Useradd,
                WorkbenchTab::Audit,
            ],
        }
    }

    pub fn default_tab(self) -> WorkbenchTab {
        self.tabs()[0]
    }

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}

/// All 25 Target Workbench sub-tabs organized into 5 primary `WorkbenchDomain` workspaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WorkbenchTab {
    BaseInfo,
    CmdExec,
    InteractiveShell,
    FileManager,
    TaskManager,
    Database,
    Network,
    Tunnels,
    PortForward,
    Repeater,
    Audit,
    BofLoader,
    ReflectiveDll,
    ShellcodeLoader,
    CSharpTools,
    JavaTools,
    CodeRunner,
    MemorySpider,
    MemshellInjector,
    JvmChildProcess,
    PotatoTool,
    Mimikatz,
    NetRecon,
    Useradd,
    ExternalTools,
    Note,
}

impl WorkbenchTab {
    pub const ALL: &'static [WorkbenchTab] = &[
        WorkbenchTab::BaseInfo,
        WorkbenchTab::CmdExec,
        WorkbenchTab::InteractiveShell,
        WorkbenchTab::FileManager,
        WorkbenchTab::TaskManager,
        WorkbenchTab::Database,
        WorkbenchTab::Network,
        WorkbenchTab::Tunnels,
        WorkbenchTab::PortForward,
        WorkbenchTab::Repeater,
        WorkbenchTab::Audit,
        WorkbenchTab::Note,
        WorkbenchTab::CodeRunner,
        WorkbenchTab::MemshellInjector,
        WorkbenchTab::JavaTools,
        WorkbenchTab::JvmChildProcess,
        WorkbenchTab::CSharpTools,
        WorkbenchTab::BofLoader,
        WorkbenchTab::ReflectiveDll,
        WorkbenchTab::ShellcodeLoader,
        WorkbenchTab::MemorySpider,
        WorkbenchTab::PotatoTool,
        WorkbenchTab::Mimikatz,
        WorkbenchTab::NetRecon,
        WorkbenchTab::Useradd,
        WorkbenchTab::ExternalTools,
    ];

    /// 13 top-level horizontal tabs in Window 2 (`ShellManage`), where `CodeRunner` opens the
    /// `后渗透` hub (`PostExPluginHub`) hosting all 13 post-exploitation modules.
    pub const TOP_BAR_TABS: &'static [WorkbenchTab] = &[
        WorkbenchTab::BaseInfo,
        WorkbenchTab::CmdExec,
        WorkbenchTab::InteractiveShell,
        WorkbenchTab::FileManager,
        WorkbenchTab::Database,
        WorkbenchTab::Network,
        WorkbenchTab::Tunnels,
        WorkbenchTab::PortForward,
        WorkbenchTab::Repeater,
        WorkbenchTab::CodeRunner,
        WorkbenchTab::TaskManager,
        WorkbenchTab::Audit,
        WorkbenchTab::Note,
    ];

    pub const POST_EX_TABS: &'static [WorkbenchTab] = &[
        WorkbenchTab::CodeRunner,
        WorkbenchTab::JavaTools,
        WorkbenchTab::JvmChildProcess,
        WorkbenchTab::CSharpTools,
        WorkbenchTab::BofLoader,
        WorkbenchTab::ReflectiveDll,
        WorkbenchTab::ShellcodeLoader,
        WorkbenchTab::MemshellInjector,
        WorkbenchTab::MemorySpider,
        WorkbenchTab::PotatoTool,
        WorkbenchTab::Mimikatz,
        WorkbenchTab::NetRecon,
        WorkbenchTab::Useradd,
        WorkbenchTab::ExternalTools,
    ];

    /// Six high-frequency core workbench tools mapped to `Ctrl+1..6` in Window 2.
    pub const CORE_SIX: [WorkbenchTab; 6] = [
        WorkbenchTab::BaseInfo,
        WorkbenchTab::CmdExec,
        WorkbenchTab::InteractiveShell,
        WorkbenchTab::FileManager,
        WorkbenchTab::Database,
        WorkbenchTab::Repeater,
    ];

    /// Full Window 2 left IDEA navigation rail order (25 modules, synced with `RAIL_GROUPS`).
    pub const RAIL_ORDER: &'static [WorkbenchTab] = &[
        WorkbenchTab::BaseInfo,
        WorkbenchTab::CmdExec,
        WorkbenchTab::InteractiveShell,
        WorkbenchTab::FileManager,
        WorkbenchTab::Database,
        WorkbenchTab::Repeater,
        WorkbenchTab::Network,
        WorkbenchTab::Tunnels,
        WorkbenchTab::PortForward,
        WorkbenchTab::TaskManager,
        WorkbenchTab::CodeRunner,
        WorkbenchTab::JavaTools,
        WorkbenchTab::JvmChildProcess,
        WorkbenchTab::CSharpTools,
        WorkbenchTab::BofLoader,
        WorkbenchTab::ReflectiveDll,
        WorkbenchTab::ShellcodeLoader,
        WorkbenchTab::MemshellInjector,
        WorkbenchTab::MemorySpider,
        WorkbenchTab::PotatoTool,
        WorkbenchTab::Mimikatz,
        WorkbenchTab::NetRecon,
        WorkbenchTab::Useradd,
        WorkbenchTab::ExternalTools,
        WorkbenchTab::Audit,
        WorkbenchTab::Note,
    ];

    /// IDEA New UI left rail sections: `(section_title, default_collapsed, tabs)`.
    pub const RAIL_GROUPS: &'static [(&'static str, bool, &'static [WorkbenchTab])] = &[
        (
            "核心工具",
            false,
            &[
                WorkbenchTab::BaseInfo,
                WorkbenchTab::CmdExec,
                WorkbenchTab::InteractiveShell,
                WorkbenchTab::FileManager,
                WorkbenchTab::Database,
                WorkbenchTab::Repeater,
            ],
        ),
        (
            "网络与扩展",
            false,
            &[
                WorkbenchTab::Network,
                WorkbenchTab::Tunnels,
                WorkbenchTab::PortForward,
                WorkbenchTab::TaskManager,
            ],
        ),
        (
            "高级模块",
            true,
            &[
                WorkbenchTab::CodeRunner,
                WorkbenchTab::JavaTools,
                WorkbenchTab::JvmChildProcess,
                WorkbenchTab::CSharpTools,
                WorkbenchTab::BofLoader,
                WorkbenchTab::ReflectiveDll,
                WorkbenchTab::ShellcodeLoader,
                WorkbenchTab::MemshellInjector,
                WorkbenchTab::MemorySpider,
                WorkbenchTab::PotatoTool,
                WorkbenchTab::Mimikatz,
                WorkbenchTab::NetRecon,
                WorkbenchTab::Useradd,
                WorkbenchTab::ExternalTools,
            ],
        ),
        ("记录", false, &[WorkbenchTab::Audit, WorkbenchTab::Note]),
    ];

    pub const GROUPS: &'static [(&'static str, &'static [WorkbenchTab])] = &[
        (
            "核心管理",
            &[
                WorkbenchTab::BaseInfo,
                WorkbenchTab::CmdExec,
                WorkbenchTab::InteractiveShell,
                WorkbenchTab::FileManager,
                WorkbenchTab::TaskManager,
                WorkbenchTab::Database,
                WorkbenchTab::Note,
            ],
        ),
        (
            "网络与审计",
            &[
                WorkbenchTab::Network,
                WorkbenchTab::Tunnels,
                WorkbenchTab::PortForward,
                WorkbenchTab::Repeater,
                WorkbenchTab::Audit,
            ],
        ),
        (
            "后渗透与执行",
            &[
                WorkbenchTab::CodeRunner,
                WorkbenchTab::MemshellInjector,
                WorkbenchTab::JavaTools,
                WorkbenchTab::JvmChildProcess,
                WorkbenchTab::CSharpTools,
                WorkbenchTab::BofLoader,
                WorkbenchTab::ReflectiveDll,
                WorkbenchTab::ShellcodeLoader,
                WorkbenchTab::MemorySpider,
                WorkbenchTab::PotatoTool,
                WorkbenchTab::Mimikatz,
                WorkbenchTab::NetRecon,
                WorkbenchTab::Useradd,
                WorkbenchTab::ExternalTools,
            ],
        ),
    ];

    pub fn is_post_ex(self) -> bool {
        Self::POST_EX_TABS.contains(&self)
    }

    pub fn domain(self) -> WorkbenchDomain {
        match self {
            WorkbenchTab::BaseInfo
            | WorkbenchTab::CmdExec
            | WorkbenchTab::InteractiveShell
            | WorkbenchTab::TaskManager
            | WorkbenchTab::Note => WorkbenchDomain::Console,
            WorkbenchTab::FileManager | WorkbenchTab::Database => WorkbenchDomain::FilesData,
            WorkbenchTab::Network
            | WorkbenchTab::Tunnels
            | WorkbenchTab::PortForward
            | WorkbenchTab::Repeater => WorkbenchDomain::NetProxy,
            WorkbenchTab::CodeRunner | WorkbenchTab::ExternalTools => WorkbenchDomain::Plugins,
            WorkbenchTab::JavaTools
            | WorkbenchTab::JvmChildProcess
            | WorkbenchTab::CSharpTools
            | WorkbenchTab::BofLoader
            | WorkbenchTab::ReflectiveDll
            | WorkbenchTab::ShellcodeLoader
            | WorkbenchTab::MemshellInjector
            | WorkbenchTab::MemorySpider
            | WorkbenchTab::PotatoTool
            | WorkbenchTab::Mimikatz
            | WorkbenchTab::NetRecon
            | WorkbenchTab::Useradd
            | WorkbenchTab::Audit => WorkbenchDomain::Advanced,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            WorkbenchTab::BaseInfo => "base-info",
            WorkbenchTab::CmdExec => "cmd-exec",
            WorkbenchTab::InteractiveShell => "interactive-shell",
            WorkbenchTab::FileManager => "file-manager",
            WorkbenchTab::TaskManager => "task-manager",
            WorkbenchTab::Database => "database",
            WorkbenchTab::Network => "network",
            WorkbenchTab::Tunnels => "tunnels",
            WorkbenchTab::PortForward => "port-forward",
            WorkbenchTab::Repeater => "repeater",
            WorkbenchTab::Audit => "audit",
            WorkbenchTab::Note => "note",
            WorkbenchTab::BofLoader => "bof-loader",
            WorkbenchTab::ReflectiveDll => "reflective-dll",
            WorkbenchTab::ShellcodeLoader => "shellcode-loader",
            WorkbenchTab::CSharpTools => "csharp-tools",
            WorkbenchTab::JavaTools => "java-tools",
            WorkbenchTab::CodeRunner => "code-runner",
            WorkbenchTab::MemorySpider => "memory-spider",
            WorkbenchTab::MemshellInjector => "memshell-injector",
            WorkbenchTab::JvmChildProcess => "jvm-child-process",
            WorkbenchTab::PotatoTool => "potato-tool",
            WorkbenchTab::Mimikatz => "mimikatz",
            WorkbenchTab::NetRecon => "net-recon",
            WorkbenchTab::Useradd => "useradd",
            WorkbenchTab::ExternalTools => "external-tools",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WorkbenchTab::BaseInfo => "基础信息",
            WorkbenchTab::CmdExec => "命令执行",
            WorkbenchTab::InteractiveShell => "交互终端",
            WorkbenchTab::FileManager => "文件管理",
            WorkbenchTab::TaskManager => "进程管理",
            WorkbenchTab::Database => "数据库",
            WorkbenchTab::Network => "网络诊断",
            WorkbenchTab::Tunnels => "隧道代理",
            WorkbenchTab::PortForward => "端口转发",
            WorkbenchTab::Repeater => "HTTP 重放",
            WorkbenchTab::Audit => "操作审计",
            WorkbenchTab::Note => "目标笔记",
            WorkbenchTab::BofLoader => "BOF 加载",
            WorkbenchTab::ReflectiveDll => "反射 DLL",
            WorkbenchTab::ShellcodeLoader => "Shellcode 加载",
            WorkbenchTab::CSharpTools => "C# 工具",
            WorkbenchTab::JavaTools => "Java 工具",
            WorkbenchTab::CodeRunner => "代码执行",
            WorkbenchTab::MemorySpider => "内存凭据",
            WorkbenchTab::MemshellInjector => "内存马注入",
            WorkbenchTab::JvmChildProcess => "JVM 子进程",
            WorkbenchTab::PotatoTool => "土豆提权",
            WorkbenchTab::Mimikatz => "Mimikatz",
            WorkbenchTab::NetRecon => "内网信息获取",
            WorkbenchTab::Useradd => "useradd",
            WorkbenchTab::ExternalTools => "外部插件",
        }
    }

    pub fn top_label(self) -> &'static str {
        match self {
            WorkbenchTab::BaseInfo => "基础信息",
            WorkbenchTab::CmdExec => "命令执行",
            WorkbenchTab::InteractiveShell => "交互终端",
            WorkbenchTab::FileManager => "文件管理",
            WorkbenchTab::Database => "数据库",
            WorkbenchTab::Network => "网络",
            WorkbenchTab::Tunnels => "隧道",
            WorkbenchTab::PortForward => "端口转发",
            WorkbenchTab::Repeater => "HTTP 重放",
            WorkbenchTab::TaskManager => "进程",
            WorkbenchTab::Audit => "审计",
            WorkbenchTab::Note => "笔记",
            _ if self.is_post_ex() => "后渗透",
            other => other.label(),
        }
    }

    pub fn group(self) -> &'static str {
        match self {
            WorkbenchTab::BaseInfo
            | WorkbenchTab::CmdExec
            | WorkbenchTab::InteractiveShell
            | WorkbenchTab::FileManager
            | WorkbenchTab::TaskManager
            | WorkbenchTab::Database
            | WorkbenchTab::Note => "核心管理",
            WorkbenchTab::Network
            | WorkbenchTab::Tunnels
            | WorkbenchTab::PortForward
            | WorkbenchTab::Repeater
            | WorkbenchTab::Audit => "网络与审计",
            WorkbenchTab::CodeRunner
            | WorkbenchTab::MemshellInjector
            | WorkbenchTab::JavaTools
            | WorkbenchTab::JvmChildProcess
            | WorkbenchTab::CSharpTools
            | WorkbenchTab::BofLoader
            | WorkbenchTab::ReflectiveDll
            | WorkbenchTab::ShellcodeLoader
            | WorkbenchTab::MemorySpider
            | WorkbenchTab::PotatoTool
            | WorkbenchTab::Mimikatz
            | WorkbenchTab::NetRecon
            | WorkbenchTab::Useradd
            | WorkbenchTab::ExternalTools => "后渗透与执行",
        }
    }

    pub fn from_str_lossy(s: &str) -> Option<Self> {
        let norm = s.trim().to_ascii_lowercase().replace('_', "-");
        if let Some(exact) = Self::ALL.iter().copied().find(|t| t.id() == norm) {
            return Some(exact);
        }
        match norm.as_str() {
            "info" | "overview" | "baseinfo" | "basic-info" => Some(WorkbenchTab::BaseInfo),
            "cmd" | "console" | "exec" | "cmdexec" => Some(WorkbenchTab::CmdExec),
            "terminal" | "shell" | "tty" | "interactiveshell" | "interactive" => {
                Some(WorkbenchTab::InteractiveShell)
            }
            "files" | "file" | "fm" | "filemanager" => Some(WorkbenchTab::FileManager),
            "tasks" | "proc" | "process" | "processes" | "taskmanager" => {
                Some(WorkbenchTab::TaskManager)
            }
            "plugins" | "pluginrunner" | "plugin-runner" | "plugin" => {
                Some(WorkbenchTab::CodeRunner)
            }
            "db" => Some(WorkbenchTab::Database),
            "net" | "netstat" => Some(WorkbenchTab::Network),
            "tunnel" | "socks5" => Some(WorkbenchTab::Tunnels),
            "forward" | "portforward" | "pf" => Some(WorkbenchTab::PortForward),
            "http" => Some(WorkbenchTab::Repeater),
            "bof" | "bofloader" => Some(WorkbenchTab::BofLoader),
            "dll" | "rdll" | "reflectivedll" => Some(WorkbenchTab::ReflectiveDll),
            "sc" | "shellcode" | "shellcodeloader" => Some(WorkbenchTab::ShellcodeLoader),
            "csharp" | "cs" | "csharptools" => Some(WorkbenchTab::CSharpTools),
            "java" | "javatools" => Some(WorkbenchTab::JavaTools),
            "code" | "coderunner" => Some(WorkbenchTab::CodeRunner),
            "spider" | "memoryspider" => Some(WorkbenchTab::MemorySpider),
            "memshell" | "memshellinjector" => Some(WorkbenchTab::MemshellInjector),
            "jvm" | "jvmchildprocess" => Some(WorkbenchTab::JvmChildProcess),
            "potato" | "potatotool" | "privesc" => Some(WorkbenchTab::PotatoTool),
            "mimikatz" | "mimi" | "sekurlsa" | "lsadump" => Some(WorkbenchTab::Mimikatz),
            "netrecon" | "net-recon" | "recon" | "intranet" | "netinfo" | "内网信息获取" => {
                Some(WorkbenchTab::NetRecon)
            }
            "useradd" | "adduser" | "用户添加" => Some(WorkbenchTab::Useradd),
            "external" | "external-tools" | "external-plugins" | "外部插件" => {
                Some(WorkbenchTab::ExternalTools)
            }
            "postex" | "post-ex" => Some(WorkbenchTab::CodeRunner),
            "notes" | "memo" => Some(WorkbenchTab::Note),
            _ => None,
        }
    }
}

/// Global (non-target) pages rendered in central workspace tabs via `ui::pages::render`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PageKind {
    Home,
    Generator,
    Profiles,
    Mcp,
    Plugins,
    AuditTasks,
    Tasks,
    Settings,
    About,
}

impl PageKind {
    pub fn tab_id(self) -> &'static str {
        match self {
            PageKind::Home => "page:home",
            PageKind::Generator => "page:generator",
            PageKind::Profiles => "page:profiles",
            PageKind::Mcp => "page:mcp",
            PageKind::Plugins => "page:plugins",
            PageKind::AuditTasks => "page:audit-tasks",
            PageKind::Tasks => "page:tasks",
            PageKind::Settings => "page:settings",
            PageKind::About => "page:about",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            PageKind::Home => "目标总览",
            PageKind::Generator => "载荷生成",
            PageKind::Profiles => "流量配置",
            PageKind::Mcp => "MCP 服务",
            PageKind::Plugins => "插件管理",
            PageKind::AuditTasks => "审计与任务",
            PageKind::Tasks => "任务与传输",
            PageKind::Settings => "系统设置",
            PageKind::About => "关于",
        }
    }

    pub fn from_str_lossy(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "home" | "targets" => Some(PageKind::Home),
            "generator" | "gen" => Some(PageKind::Generator),
            "profiles" | "profile" | "c2" | "c2profile" => Some(PageKind::Profiles),
            "mcp" => Some(PageKind::Mcp),
            "plugins" | "plugin" => Some(PageKind::Plugins),
            "audit" | "audit-tasks" => Some(PageKind::AuditTasks),
            "tasks" | "transfers" | "task" | "drawer" => Some(PageKind::Tasks),
            "settings" | "setting" => Some(PageKind::Settings),
            "about" => Some(PageKind::About),
            _ => None,
        }
    }
}

/// Global tool destinations mapped to main-window page tabs (menu/CLI shortcuts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToolWindowKind {
    Generator,
    Profiles,
    Mcp,
    Plugins,
    AuditTasks,
    Tasks,
    Settings,
    About,
}

impl ToolWindowKind {
    pub const ALL: &'static [ToolWindowKind] = &[
        ToolWindowKind::Generator,
        ToolWindowKind::Profiles,
        ToolWindowKind::Mcp,
        ToolWindowKind::Plugins,
        ToolWindowKind::AuditTasks,
        ToolWindowKind::Tasks,
        ToolWindowKind::Settings,
        ToolWindowKind::About,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ToolWindowKind::Generator => "tool:generator",
            ToolWindowKind::Profiles => "tool:profiles",
            ToolWindowKind::Mcp => "tool:mcp",
            ToolWindowKind::Plugins => "tool:plugins",
            ToolWindowKind::AuditTasks => "tool:audit-tasks",
            ToolWindowKind::Tasks => "tool:tasks",
            ToolWindowKind::Settings => "tool:settings",
            ToolWindowKind::About => "tool:about",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            ToolWindowKind::Generator => "载荷生成",
            ToolWindowKind::Profiles => "流量配置",
            ToolWindowKind::Mcp => "MCP 服务",
            ToolWindowKind::Plugins => "插件管理",
            ToolWindowKind::AuditTasks => "审计与任务",
            ToolWindowKind::Tasks => "任务与传输",
            ToolWindowKind::Settings => "系统设置",
            ToolWindowKind::About => "关于",
        }
    }

    pub fn window_title(self) -> String {
        format!("Genshin Impact — {}", self.title())
    }

    pub fn default_size(self) -> [f32; 2] {
        match self {
            ToolWindowKind::Generator => [1080.0, 740.0],
            ToolWindowKind::Profiles => [1040.0, 700.0],
            ToolWindowKind::Mcp => [1040.0, 700.0],
            ToolWindowKind::Plugins => [1040.0, 700.0],
            ToolWindowKind::AuditTasks => [1080.0, 720.0],
            ToolWindowKind::Tasks => [800.0, 480.0],
            ToolWindowKind::Settings => [880.0, 560.0],
            ToolWindowKind::About => [580.0, 256.0],
        }
    }

    pub fn min_size(self) -> [f32; 2] {
        match self {
            ToolWindowKind::Generator => [860.0, 560.0],
            ToolWindowKind::Profiles => [800.0, 520.0],
            ToolWindowKind::Mcp => [800.0, 520.0],
            ToolWindowKind::Plugins => [760.0, 480.0],
            ToolWindowKind::AuditTasks => [840.0, 540.0],
            ToolWindowKind::Tasks => [680.0, 440.0],
            ToolWindowKind::Settings => [700.0, 520.0],
            ToolWindowKind::About => [520.0, 236.0],
        }
    }

    pub fn from_page(page: PageKind) -> Option<Self> {
        match page {
            PageKind::Home => None,
            PageKind::Generator => Some(ToolWindowKind::Generator),
            PageKind::Profiles => Some(ToolWindowKind::Profiles),
            PageKind::Mcp => Some(ToolWindowKind::Mcp),
            PageKind::Plugins => Some(ToolWindowKind::Plugins),
            PageKind::AuditTasks => Some(ToolWindowKind::AuditTasks),
            PageKind::Tasks => Some(ToolWindowKind::Tasks),
            PageKind::Settings => Some(ToolWindowKind::Settings),
            PageKind::About => Some(ToolWindowKind::About),
        }
    }

    pub fn to_page(self) -> Option<PageKind> {
        match self {
            ToolWindowKind::Generator => Some(PageKind::Generator),
            ToolWindowKind::Profiles => Some(PageKind::Profiles),
            ToolWindowKind::Mcp => Some(PageKind::Mcp),
            ToolWindowKind::Plugins => Some(PageKind::Plugins),
            ToolWindowKind::AuditTasks => Some(PageKind::AuditTasks),
            ToolWindowKind::Tasks => Some(PageKind::Tasks),
            ToolWindowKind::Settings => Some(PageKind::Settings),
            ToolWindowKind::About => Some(PageKind::About),
        }
    }

    pub fn from_str_lossy(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "generator" | "gen" => Some(ToolWindowKind::Generator),
            "profiles" | "profile" | "c2" | "c2profile" => Some(ToolWindowKind::Profiles),
            "mcp" => Some(ToolWindowKind::Mcp),
            "plugins" | "plugin" => Some(ToolWindowKind::Plugins),
            "audit" | "audit-tasks" => Some(ToolWindowKind::AuditTasks),
            "tasks" | "transfers" | "task" | "drawer" => Some(ToolWindowKind::Tasks),
            "settings" | "setting" => Some(ToolWindowKind::Settings),
            "about" => Some(ToolWindowKind::About),
            _ => None,
        }
    }
}

/// Identifies which OS viewport owns a toast or in-window modal overlay.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ModalOwner {
    #[default]
    Main,
    Target(String),
}

#[derive(Debug, Clone)]
pub struct OpenTargetWindow {
    pub shell_id: String,
    pub title: String,
    pub active_tab: WorkbenchTab,
    pub focus_requested: bool,
    pub cascade_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceTabKind {
    Page(PageKind),
    Workbench { shell_id: String },
}

#[derive(Debug, Clone)]
pub struct WorkspaceTab {
    pub id: String,
    pub title: String,
    pub kind: WorkspaceTabKind,
    pub closable: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum TargetConnState {
    #[default]
    Unknown,
    Testing,
    Online {
        info: BasicInfo,
        latency_ms: Option<u64>,
        checked_at_ms: u64,
    },
    Offline {
        error: String,
        checked_at_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TasksDrawerTab {
    #[default]
    Tasks,
    Transfers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZipModalMode {
    Inspect,
    Compress,
    Extract,
}

#[derive(Debug, Clone, Default)]
pub struct BatchTestProgress {
    pub total: usize,
    pub completed: usize,
    pub online: usize,
    pub offline: usize,
    pub cancelled: bool,
    pub remaining_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastLevel {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastLevel {
    pub fn default_duration_secs(self) -> f64 {
        match self {
            ToastLevel::Info | ToastLevel::Success => 3.0,
            ToastLevel::Warning => 5.0,
            ToastLevel::Error => 8.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToastItem {
    pub id: u64,
    pub level: ToastLevel,
    pub message: String,
    pub expires_at_secs: f64,
    pub duration_secs: f64,
    pub repeat_count: u32,
    pub owner: ModalOwner,
}

impl ToastItem {
    pub fn toast_remaining_secs(&self, now: f64) -> f64 {
        (self.expires_at_secs - now).max(0.0)
    }

    pub fn refresh_expiry(&mut self, now: f64) {
        self.expires_at_secs = now + self.duration_secs;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Info => "信息",
            LogLevel::Warn => "警告",
            LogLevel::Error => "错误",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "warn" | "warning" => LogLevel::Warn,
            "error" | "err" => LogLevel::Error,
            _ => LogLevel::Info,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UiLogLine {
    pub ts_ms: u64,
    pub level: LogLevel,
    pub message: String,
}

/// Cross-module UI events dispatched by pages, workbench tabs, and Window 1 topbar.
#[derive(Debug, Clone)]
pub enum UiEvent {
    OpenPage(PageKind),
    OpenTool(ToolWindowKind),
    OpenWorkbench {
        shell_id: String,
        tab: Option<WorkbenchTab>,
    },
    CloseTab(String),
    CopyShellLink(String),
    ImportShellLink(String),
    CloseTargetWindow(String),
    FocusTargetWindow(String),
    CloseAllTargetWindows,
    CloseAllTabs,
    FocusMainWindow,
    OpenCreateShellModal,
    OpenCreateDatabaseShellModal,
    OpenCreateShellModalPrefilled {
        pass: String,
        key: String,
        c2_profile: String,
        filename: String,
    },
    OpenEditShellModal(String),
    OpenCloneShellModal(String),
    TestShell(String),
    OpenTestShellModal(String),
    BatchTestAllShells,
    BatchTestShells(Vec<String>),
    CancelBatchTests,
    ConfirmDeleteShell(String),
    CloseShellSession(String),
    OpenTasksDrawer {
        tab: TasksDrawerTab,
    },
    OpenZipModal {
        shell_id: String,
        mode: ZipModalMode,
        path: String,
    },
    OpenShortcutsModal,
    ToggleSidebar,
    ToggleTargetNav,
    FocusSearch,
    ExportShellsJson,
    ExportSelectedShellsJson(Vec<String>),
    ImportShellsJson,
    SetTheme(ThemeMode),
    RefreshShells,
    RefreshTasks,
    RefreshHealth,
    RefreshC2Profiles,
    RefreshPlugins,
    Toast {
        level: ToastLevel,
        message: String,
    },
    Log {
        level: LogLevel,
        message: String,
    },
    CopyText(String),
    /// Shell form window: save the draft (Ctrl+Enter / 保存 / Enter in a field).
    ShellFormSave,
    /// Shell form window: test the draft (Ctrl+T / 测试连接).
    ShellFormTest,
    /// Shell form window: close (Escape / 取消).
    ShellFormClose,
}

/// Type-erased per-module persistent UI state store so `ui::workbench` and `ui::pages`
/// can maintain isolated state keyed by `shell_id` or page key without editing `state.rs`.
#[derive(Default)]
pub struct ModuleStateStore {
    slots: HashMap<(TypeId, String), Box<dyn Any + Send>>,
}

impl ModuleStateStore {
    pub fn get_or_default<T: Default + Send + 'static>(&mut self, key: &str) -> &mut T {
        self.get_or_insert_with(key, T::default)
    }

    pub fn get_or_insert_with<T: Send + 'static>(
        &mut self,
        key: &str,
        init: impl FnOnce() -> T,
    ) -> &mut T {
        let map_key = (TypeId::of::<T>(), key.to_string());
        let entry = self
            .slots
            .entry(map_key)
            .or_insert_with(|| Box::new(init()));
        entry
            .downcast_mut::<T>()
            .expect("TypeId mismatch in ModuleStateStore")
    }

    pub fn get<T: 'static>(&self, key: &str) -> Option<&T> {
        let map_key = (TypeId::of::<T>(), key.to_string());
        self.slots.get(&map_key)?.downcast_ref::<T>()
    }

    pub fn remove<T: 'static>(&mut self, key: &str) {
        let map_key = (TypeId::of::<T>(), key.to_string());
        self.slots.remove(&map_key);
    }

    pub fn clear(&mut self) {
        self.slots.clear();
    }
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Top-level shared state passed into Window 1, Window 2+ (`ShellManage`), and tool windows.
pub struct DesktopAppState {
    pub backend: BackendHandle,
    pub theme: ThemeMode,
    pub shells: Vec<PublicShellProfile>,
    pub shell_states: BTreeMap<String, TargetConnState>,
    pub selected_shell_id: Option<String>,
    pub selected_shell_ids: BTreeSet<String>,
    pub batch_test_progress: Option<BatchTestProgress>,
    /// Collapsible left category/status filter rail visibility in Window 1 (`Ctrl+B`).
    pub sidebar_open: bool,
    /// Collapsible left IDEA navigation rail state in Window 2 (`172px` vs `44px`, `Ctrl+B`).
    pub target_nav_collapsed: bool,
    /// Unified target filter synchronized across topbar (`Ctrl+F`) and Home table.
    pub global_search: String,
    pub focus_search_requested: bool,

    pub tabs: Vec<WorkspaceTab>,
    pub active_tab_id: String,
    pub active_workbench_tabs: BTreeMap<String, WorkbenchTab>,
    pub last_domain_tabs: BTreeMap<(String, WorkbenchDomain), WorkbenchTab>,

    /// Open independent OS windows for connected targets (`ShellManage`, Window 2+).
    pub open_target_windows: BTreeMap<String, OpenTargetWindow>,
    /// Viewport currently rendering so newly emitted toasts land inside the active window.
    pub current_viewport_owner: ModalOwner,
    pub main_focus_requested: bool,
    next_cascade_index: usize,

    pub tasks: Vec<TaskStatus>,
    pub transfers: Vec<FileTransferRecord>,
    pub tasks_drawer_open: bool,
    pub tasks_drawer_tab: TasksDrawerTab,

    pub health: Option<HealthResponse>,
    pub c2_profiles: Vec<String>,
    pub plugins: Vec<PluginMeta>,
    /// Latest snapshot of externally loaded plugins (hot-reloaded; drives the
    /// "外部插件" workbench tab for the active target runtime family).
    pub external_plugins: ExternalPluginsSnapshot,

    pub logs: VecDeque<UiLogLine>,
    pub log_panel_open: bool,
    pub log_level_filter: Option<LogLevel>,
    pub log_panel_height: f32,
    pub log_search: String,
    pub log_auto_scroll: bool,
    pub unread_error_logs: usize,
    pub last_op_duration_ms: Option<u64>,
    pub last_op_label: Option<String>,

    pub toasts: Vec<ToastItem>,
    pub error_banner: Option<String>,
    pub font_report: FontLoadReport,

    /// Dedicated UI state storage for `ui::workbench::*` modules.
    pub workbench_store: ModuleStateStore,
    /// Dedicated UI state storage for `ui::pages::*` modules.
    pub pages_store: ModuleStateStore,

    next_toast_id: u64,
    pending_events: VecDeque<UiEvent>,

    // Shared background refresh slots polled each frame
    pub(crate) pending_shells: Option<PendingResult<Vec<PublicShellProfile>>>,
    pub(crate) pending_tasks: Option<PendingResult<Vec<TaskStatus>>>,
    pub(crate) pending_transfers: Option<PendingResult<Vec<FileTransferRecord>>>,
    pub(crate) pending_health: Option<PendingResult<HealthResponse>>,
    pub(crate) pending_c2_profiles: Option<PendingResult<Vec<String>>>,
    pub(crate) pending_plugins: Option<PendingResult<Vec<PluginMeta>>>,
    pub(crate) pending_external_plugins: Option<PendingResult<ExternalPluginsSnapshot>>,
    external_plugins_refresh_at: Instant,
    pub(crate) pending_theme_load: Option<PendingResult<Option<String>>>,
}

impl DesktopAppState {
    pub fn new(backend: BackendHandle) -> Self {
        let home_tab = WorkspaceTab {
            id: PageKind::Home.tab_id().to_string(),
            title: PageKind::Home.title().to_string(),
            kind: WorkspaceTabKind::Page(PageKind::Home),
            closable: false,
        };
        Self {
            backend,
            theme: ThemeMode::Light,
            shells: Vec::new(),
            shell_states: BTreeMap::new(),
            selected_shell_id: None,
            selected_shell_ids: BTreeSet::new(),
            batch_test_progress: None,
            sidebar_open: true,
            target_nav_collapsed: false,
            global_search: String::new(),
            focus_search_requested: false,
            tabs: vec![home_tab],
            active_tab_id: PageKind::Home.tab_id().to_string(),
            active_workbench_tabs: BTreeMap::new(),
            last_domain_tabs: BTreeMap::new(),
            open_target_windows: BTreeMap::new(),
            current_viewport_owner: ModalOwner::Main,
            main_focus_requested: false,
            next_cascade_index: 0,
            tasks: Vec::new(),
            transfers: Vec::new(),
            tasks_drawer_open: false,
            tasks_drawer_tab: TasksDrawerTab::Tasks,
            health: None,
            c2_profiles: Vec::new(),
            plugins: Vec::new(),
            external_plugins: ExternalPluginsSnapshot::default(),
            logs: VecDeque::new(),
            log_panel_open: true,
            log_level_filter: None,
            log_panel_height: LOG_PANEL_DEFAULT_HEIGHT,
            log_search: String::new(),
            log_auto_scroll: true,
            unread_error_logs: 0,
            last_op_duration_ms: None,
            last_op_label: None,
            toasts: Vec::new(),
            error_banner: None,
            font_report: FontLoadReport::default(),
            workbench_store: ModuleStateStore::default(),
            pages_store: ModuleStateStore::default(),
            next_toast_id: 1,
            pending_events: VecDeque::new(),
            pending_shells: None,
            pending_tasks: None,
            pending_transfers: None,
            pending_health: None,
            pending_c2_profiles: None,
            pending_plugins: None,
            pending_external_plugins: None,
            external_plugins_refresh_at: Instant::now(),
            pending_theme_load: None,
        }
    }

    pub fn palette(&self) -> Palette {
        palette(self.theme)
    }

    pub fn find_shell(&self, id: &str) -> Option<&PublicShellProfile> {
        self.shells.iter().find(|s| s.id == id)
    }

    pub fn online_shell_count(&self) -> usize {
        self.shell_states
            .values()
            .filter(|st| matches!(st, TargetConnState::Online { .. }))
            .count()
    }

    pub fn active_session_count(&self) -> usize {
        let from_health = self.health.as_ref().map(|h| h.active_sessions).unwrap_or(0);
        from_health.max(self.online_shell_count())
    }

    pub fn open_target_count(&self) -> usize {
        self.open_target_windows.len()
    }

    /// Extra open windows/tabs besides the fixed Home tab (target windows + closable tabs).
    pub fn open_window_total(&self) -> usize {
        self.open_target_windows.len() + self.tabs.iter().filter(|t| t.closable).count()
    }

    pub fn ordered_open_target_ids(&self) -> Vec<String> {
        let mut entries: Vec<(usize, &str)> = self
            .open_target_windows
            .iter()
            .map(|(id, win)| (win.cascade_index, id.as_str()))
            .collect();
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        entries.into_iter().map(|(_, id)| id.to_string()).collect()
    }

    pub fn is_target_window_open(&self, shell_id: &str) -> bool {
        self.open_target_windows.contains_key(shell_id)
    }

    pub fn is_page_open(&self, page: PageKind) -> bool {
        self.tabs
            .iter()
            .any(|t| matches!(&t.kind, WorkspaceTabKind::Page(p) if *p == page))
    }

    /// The global page shown in the main window's active tab (Home if none).
    pub fn active_page(&self) -> PageKind {
        self.tabs
            .iter()
            .find(|t| t.id == self.active_tab_id)
            .and_then(|t| match &t.kind {
                WorkspaceTabKind::Page(page) => Some(*page),
                WorkspaceTabKind::Workbench { .. } => None,
            })
            .unwrap_or(PageKind::Home)
    }

    pub fn is_tool_window_open(&self, kind: ToolWindowKind) -> bool {
        kind.to_page().is_some_and(|page| self.is_page_open(page))
    }

    pub fn select_single_shell(&mut self, id: Option<String>) {
        self.selected_shell_ids.clear();
        if let Some(ref sid) = id {
            self.selected_shell_ids.insert(sid.clone());
        }
        self.selected_shell_id = id;
    }

    pub fn prune_selected_shells(&mut self) {
        let valid: HashSet<&str> = self.shells.iter().map(|s| s.id.as_str()).collect();
        self.selected_shell_ids
            .retain(|id| valid.contains(id.as_str()));
        if let Some(ref sel) = self.selected_shell_id {
            if !valid.contains(sel.as_str()) {
                self.selected_shell_id = self
                    .selected_shell_ids
                    .iter()
                    .next()
                    .cloned()
                    .or_else(|| self.shells.first().map(|s| s.id.clone()));
            }
        }
    }

    pub fn clamp_log_panel_height(height: f32) -> f32 {
        height.clamp(LOG_PANEL_MIN_HEIGHT, LOG_PANEL_MAX_HEIGHT)
    }

    pub fn set_log_panel_height(&mut self, height: f32) {
        self.log_panel_height = Self::clamp_log_panel_height(height);
    }

    pub fn set_log_panel_open(&mut self, open: bool) {
        self.log_panel_open = open;
        if open {
            self.unread_error_logs = 0;
        }
    }

    pub fn toggle_log_panel(&mut self) {
        self.set_log_panel_open(!self.log_panel_open);
    }

    pub fn target_window_title(&self, shell_id: &str) -> String {
        match self.find_shell(shell_id) {
            Some(s) => {
                let remark = s.remark.trim();
                if remark.is_empty() {
                    format!("Genshin Impact — {}", s.url)
                } else {
                    format!("Genshin Impact — {remark} ({})", s.url)
                }
            }
            None => format!(
                "Genshin Impact — 目标 {}",
                &shell_id[..shell_id.len().min(8)]
            ),
        }
    }

    pub fn mark_shell_online(
        &mut self,
        shell_id: &str,
        info: Option<BasicInfo>,
        latency_ms: Option<u64>,
    ) {
        let prev = self.shell_states.get(shell_id).cloned();
        let resolved_info = info.unwrap_or_else(|| match &prev {
            Some(TargetConnState::Online { info, .. }) => info.clone(),
            _ => BasicInfo {
                os: String::new(),
                user: String::new(),
                arch: String::new(),
                hostname: String::new(),
            },
        });
        let prev_latency = match prev {
            Some(TargetConnState::Online { latency_ms, .. }) => latency_ms,
            _ => None,
        };
        let resolved_latency = latency_ms.map(|ms| ms.max(1)).or(prev_latency);
        self.shell_states.insert(
            shell_id.to_string(),
            TargetConnState::Online {
                info: resolved_info,
                latency_ms: resolved_latency,
                checked_at_ms: now_ms(),
            },
        );
    }

    pub fn mark_shell_offline(&mut self, shell_id: &str, error: impl Into<String>) {
        self.shell_states.insert(
            shell_id.to_string(),
            TargetConnState::Offline {
                error: error.into(),
                checked_at_ms: now_ms(),
            },
        );
    }

    pub fn running_task_count(&self) -> usize {
        let t = self
            .tasks
            .iter()
            .filter(|t| matches!(t.state, TaskState::Queued | TaskState::Running))
            .count();
        let f = self
            .transfers
            .iter()
            .filter(|r| matches!(r.status.as_str(), "queued" | "running"))
            .count();
        t + f
    }

    pub fn active_workbench_tab(&mut self, shell_id: &str) -> &mut WorkbenchTab {
        self.active_workbench_tabs
            .entry(shell_id.to_string())
            .or_insert(WorkbenchTab::BaseInfo)
    }

    pub fn record_domain_tab(&mut self, shell_id: &str, tab: WorkbenchTab) {
        self.last_domain_tabs
            .insert((shell_id.to_string(), tab.domain()), tab);
    }

    pub fn switch_workbench_domain(
        &mut self,
        shell_id: &str,
        domain: WorkbenchDomain,
    ) -> WorkbenchTab {
        let next = self
            .last_domain_tabs
            .get(&(shell_id.to_string(), domain))
            .copied()
            .unwrap_or_else(|| domain.default_tab());
        self.active_workbench_tabs
            .insert(shell_id.to_string(), next);
        if let Some(win) = self.open_target_windows.get_mut(shell_id) {
            win.active_tab = next;
        }
        next
    }

    pub fn open_page(&mut self, page: PageKind) {
        let tab_id = page.tab_id();
        if !self.tabs.iter().any(|tab| tab.id == tab_id) {
            self.tabs.push(WorkspaceTab {
                id: tab_id.to_string(),
                title: page.title().to_string(),
                kind: WorkspaceTabKind::Page(page),
                closable: page != PageKind::Home,
            });
        }
        self.active_tab_id = tab_id.to_string();
        if page == PageKind::Tasks {
            self.tasks_drawer_open = true;
        }
        self.main_focus_requested = true;
    }

    /// Global tools are main-window tabs; kept as a compatibility entry for events/CLI.
    pub fn open_tool(&mut self, kind: ToolWindowKind) {
        if let Some(page) = kind.to_page() {
            self.open_page(page);
        }
    }

    pub fn close_tool_window(&mut self, kind: ToolWindowKind) {
        if let Some(page) = kind.to_page() {
            self.close_tab(page.tab_id());
        }
    }

    /// Closes every closable tab, leaving the fixed Home tab active.
    pub fn close_all_tabs(&mut self) {
        self.tabs.retain(|tab| !tab.closable);
        self.tasks_drawer_open = false;
        if !self.tabs.iter().any(|tab| tab.id == self.active_tab_id) {
            self.active_tab_id = PageKind::Home.tab_id().to_string();
        }
    }

    pub fn open_workbench(&mut self, shell_id: &str, tab: Option<WorkbenchTab>) {
        self.selected_shell_id = Some(shell_id.to_string());
        let resolved_tab = if let Some(wb_tab) = tab {
            self.active_workbench_tabs
                .insert(shell_id.to_string(), wb_tab);
            wb_tab
        } else {
            *self
                .active_workbench_tabs
                .entry(shell_id.to_string())
                .or_insert(WorkbenchTab::BaseInfo)
        };

        let win_title = self.target_window_title(shell_id);
        if let Some(existing) = self.open_target_windows.get_mut(shell_id) {
            existing.title = win_title;
            if tab.is_some() {
                existing.active_tab = resolved_tab;
            }
            existing.focus_requested = true;
        } else {
            let cascade_index = self.next_cascade_index;
            self.next_cascade_index = self.next_cascade_index.wrapping_add(1);
            self.open_target_windows.insert(
                shell_id.to_string(),
                OpenTargetWindow {
                    shell_id: shell_id.to_string(),
                    title: win_title,
                    active_tab: resolved_tab,
                    focus_requested: true,
                    cascade_index,
                },
            );
        }
    }

    pub fn close_target_window(&mut self, shell_id: &str) {
        self.open_target_windows.remove(shell_id);
    }

    pub fn close_all_target_windows(&mut self) {
        self.open_target_windows.clear();
    }

    pub fn close_tab(&mut self, tab_id: &str) {
        if let Some(shell_id) = tab_id.strip_prefix("workbench:") {
            self.close_target_window(shell_id);
        }
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        if !self.tabs[idx].closable {
            return;
        }
        let was_tasks = matches!(&self.tabs[idx].kind, WorkspaceTabKind::Page(PageKind::Tasks));
        self.tabs.remove(idx);
        if was_tasks {
            self.tasks_drawer_open = false;
        }
        if self.active_tab_id == tab_id {
            let fallback_idx = idx.saturating_sub(1).min(self.tabs.len().saturating_sub(1));
            self.active_tab_id = self
                .tabs
                .get(fallback_idx)
                .map(|t| t.id.clone())
                .unwrap_or_else(|| PageKind::Home.tab_id().to_string());
        }
    }

    pub fn emit_event(&mut self, ev: UiEvent) {
        self.pending_events.push_back(ev);
    }

    /// Whether queued UI events wait for the next `App::update`, used to request one.
    pub fn has_pending_events(&self) -> bool {
        !self.pending_events.is_empty()
    }

    pub fn drain_events(&mut self) -> Vec<UiEvent> {
        self.pending_events.drain(..).collect()
    }

    pub fn toast(&mut self, level: ToastLevel, message: impl Into<String>) {
        let owner = self.current_viewport_owner.clone();
        self.toast_for_owner(owner, level, message);
    }

    pub fn toast_for_owner(
        &mut self,
        owner: ModalOwner,
        level: ToastLevel,
        message: impl Into<String>,
    ) {
        let msg = message.into();
        let now = now_secs();
        let duration_secs = level.default_duration_secs();

        self.toasts.retain(|t| t.expires_at_secs > now);

        if let Some(existing) = self
            .toasts
            .iter_mut()
            .find(|t| t.owner == owner && t.level == level && t.message == msg)
        {
            existing.repeat_count = existing.repeat_count.saturating_add(1);
            existing.duration_secs = duration_secs;
            existing.refresh_expiry(now);
            return;
        }

        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(ToastItem {
            id,
            level,
            message: msg,
            expires_at_secs: now + duration_secs,
            duration_secs,
            repeat_count: 1,
            owner,
        });

        while self.toasts.len() > MAX_TOASTS {
            if let Some(idx) = self
                .toasts
                .iter()
                .position(|t| t.level != ToastLevel::Error)
            {
                self.toasts.remove(idx);
            } else {
                self.toasts.remove(0);
            }
        }
    }

    pub fn toast_info(&mut self, msg: impl Into<String>) {
        self.toast(ToastLevel::Info, msg);
    }

    pub fn toast_success(&mut self, msg: impl Into<String>) {
        self.toast(ToastLevel::Success, msg);
    }

    pub fn toast_warning(&mut self, msg: impl Into<String>) {
        self.toast(ToastLevel::Warning, msg);
    }

    pub fn toast_error(&mut self, msg: impl Into<String>) {
        self.toast(ToastLevel::Error, msg);
    }

    pub fn push_log(&mut self, level: LogLevel, message: impl Into<String>) {
        if level == LogLevel::Error && !self.log_panel_open {
            self.unread_error_logs = self.unread_error_logs.saturating_add(1);
        }
        self.logs.push_back(UiLogLine {
            ts_ms: now_ms(),
            level,
            message: message.into(),
        });
        while self.logs.len() > MAX_LOG_LINES {
            self.logs.pop_front();
        }
    }

    pub fn record_op(&mut self, label: impl Into<String>, duration_ms: u64) {
        self.last_op_label = Some(label.into());
        self.last_op_duration_ms = Some(duration_ms);
    }

    pub fn set_error_banner(&mut self, msg: Option<String>) {
        self.error_banner = msg;
    }

    pub fn request_refresh_all(&mut self) {
        if self.pending_shells.is_none() {
            self.pending_shells = Some(self.backend.list_shells());
        }
        if self.pending_tasks.is_none() {
            self.pending_tasks = Some(self.backend.list_tasks());
        }
        if self.pending_transfers.is_none() {
            self.pending_transfers = Some(self.backend.list_transfers());
        }
        if self.pending_health.is_none() {
            self.pending_health = Some(self.backend.health());
        }
        if self.pending_c2_profiles.is_none() {
            self.pending_c2_profiles = Some(self.backend.list_available_c2_profiles());
        }
        if self.pending_plugins.is_none() {
            self.pending_plugins = Some(self.backend.list_plugins());
        }
        if self.pending_external_plugins.is_none() {
            self.pending_external_plugins = Some(self.backend.external_plugins_list());
        }
    }

    /// Non-blocking per-frame poll of background tasks and backend events.
    pub fn poll_backend(&mut self) {
        let now = now_secs();
        self.toasts.retain(|t| t.expires_at_secs > now);
        if self.log_panel_open && self.unread_error_logs > 0 {
            self.unread_error_logs = 0;
        }

        if let Some(Ok(Some(mode_str))) = PendingResult::poll_slot(&mut self.pending_theme_load) {
            self.theme = ThemeMode::from_str_lossy(&mode_str);
        }

        if let Some(res) = PendingResult::poll_slot(&mut self.pending_shells) {
            match res {
                Ok(list) => {
                    self.shells = list;
                    self.prune_selected_shells();
                    if self.selected_shell_id.is_none() {
                        self.selected_shell_id = self.shells.first().map(|s| s.id.clone());
                    }
                    self.sync_workbench_tab_titles();
                }
                Err(err) => {
                    self.push_log(LogLevel::Error, format!("加载目标列表失败: {err}"));
                }
            }
        }

        if let Some(Ok(list)) = PendingResult::poll_slot(&mut self.pending_tasks) {
            self.tasks = list;
        }

        if let Some(Ok(list)) = PendingResult::poll_slot(&mut self.pending_transfers) {
            self.transfers = list;
        }

        if let Some(Ok(h)) = PendingResult::poll_slot(&mut self.pending_health) {
            self.health = Some(h);
        }

        if let Some(Ok(list)) = PendingResult::poll_slot(&mut self.pending_c2_profiles) {
            self.c2_profiles = list;
        }

        if let Some(Ok(list)) = PendingResult::poll_slot(&mut self.pending_plugins) {
            self.plugins = list;
        }

        if let Some(Ok(snap)) = PendingResult::poll_slot(&mut self.pending_external_plugins) {
            self.external_plugins = snap;
        }
        // External plugins hot-reload from disk in the backend watcher; poll a light
        // snapshot periodically so workbench sidebars pick up new plugins.
        if self.pending_external_plugins.is_none()
            && self.external_plugins_refresh_at.elapsed() >= Duration::from_secs(2)
        {
            self.external_plugins_refresh_at = Instant::now();
            self.pending_external_plugins = Some(self.backend.external_plugins_list());
        }

        let events = self.backend.poll_events();
        for ev in events {
            self.apply_backend_event(ev);
        }
    }

    fn apply_backend_event(&mut self, ev: BackendEvent) {
        match ev {
            BackendEvent::ShellsChanged { shell_id, action } => {
                self.push_log(
                    LogLevel::Info,
                    format!("目标 {}: {}", shell_id.as_deref().unwrap_or("*"), action),
                );
                if self.pending_shells.is_none() {
                    self.pending_shells = Some(self.backend.list_shells());
                }
                if self.pending_health.is_none() {
                    self.pending_health = Some(self.backend.health());
                }
            }
            BackendEvent::FileTransferProgress(rec) => {
                if let Some(existing) = self.transfers.iter_mut().find(|t| t.id == rec.id) {
                    *existing = rec;
                } else {
                    self.transfers.insert(0, rec);
                }
            }
            BackendEvent::TaskUpdated(task) => {
                if let Some(existing) = self.tasks.iter_mut().find(|t| t.id == task.id) {
                    *existing = task;
                } else {
                    self.tasks.insert(0, task);
                }
            }
            BackendEvent::Log {
                level,
                message,
                ts_ms,
            } => {
                let parsed_level = LogLevel::from_str_lossy(&level);
                if parsed_level == LogLevel::Error && !self.log_panel_open {
                    self.unread_error_logs = self.unread_error_logs.saturating_add(1);
                }
                self.logs.push_back(UiLogLine {
                    ts_ms,
                    level: parsed_level,
                    message,
                });
                while self.logs.len() > MAX_LOG_LINES {
                    self.logs.pop_front();
                }
            }
            BackendEvent::AuthChanged(_)
            | BackendEvent::TunnelChanged(_)
            | BackendEvent::TunnelLog(_)
            | BackendEvent::TerminalOutput { .. }
            | BackendEvent::AuditAppended(_) => {}
        }
    }

    fn sync_workbench_tab_titles(&mut self) {
        let titles: Vec<(String, String)> = self
            .open_target_windows
            .keys()
            .cloned()
            .map(|id| {
                let t = self.target_window_title(&id);
                (id, t)
            })
            .collect();
        for (id, title) in titles {
            if let Some(win) = self.open_target_windows.get_mut(&id) {
                win.title = title;
            }
        }
        if self.tabs.len() <= 1 {
            return;
        }
        let map: HashMap<&str, &PublicShellProfile> =
            self.shells.iter().map(|s| (s.id.as_str(), s)).collect();
        for tab in &mut self.tabs {
            if let WorkspaceTabKind::Workbench { shell_id } = &tab.kind {
                if let Some(profile) = map.get(shell_id.as_str()) {
                    let label = if !profile.remark.trim().is_empty() {
                        profile.remark.trim()
                    } else {
                        profile.url.as_str()
                    };
                    tab.title = truncate_label(label, 26);
                }
            }
        }
    }

    pub fn handle_backend_err(&mut self, context: &str, err: BackendResult<()>) {
        if let Err(e) = err {
            let msg = format!("{context}: {e}");
            self.toast_error(msg.clone());
            self.push_log(LogLevel::Error, msg);
        }
    }
}

pub fn truncate_label(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}...")
    } else {
        collected
    }
}

/// Truncate long paths or identifiers in the middle (`head...tail`) preserving start and end.
pub fn truncate_middle(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars {
        return s.to_string();
    }
    if max_chars <= 5 {
        return truncate_label(s, max_chars);
    }
    let keep = max_chars - 3;
    let head_len = keep / 3;
    let tail_len = keep - head_len;
    let head: String = s.chars().take(head_len).collect();
    let tail: String = s
        .chars()
        .rev()
        .take(tail_len)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}...{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workbench_tabs_cover_all_twenty_items_and_aliases() {
        assert_eq!(WorkbenchTab::ALL.len(), 26);
        assert_eq!(WorkbenchTab::CORE_SIX.len(), 6);
        assert_eq!(WorkbenchTab::RAIL_ORDER.len(), 26);
        let rail_sum: usize = WorkbenchTab::RAIL_GROUPS
            .iter()
            .map(|(_, _, tabs)| tabs.len())
            .sum();
        assert_eq!(rail_sum, 26);
        assert_eq!(WorkbenchDomain::ALL.len(), 5);
        let domain_sum: usize = WorkbenchDomain::ALL.iter().map(|d| d.tabs().len()).sum();
        assert_eq!(domain_sum, 26);
        for &tab in WorkbenchTab::ALL {
            assert!(tab.domain().tabs().contains(&tab));
        }
        assert_eq!(WorkbenchTab::BaseInfo.domain(), WorkbenchDomain::Console);
        assert_eq!(
            WorkbenchTab::FileManager.domain(),
            WorkbenchDomain::FilesData
        );
        assert_eq!(WorkbenchTab::Repeater.domain(), WorkbenchDomain::NetProxy);
        assert_eq!(WorkbenchTab::CodeRunner.domain(), WorkbenchDomain::Plugins);
        assert_eq!(WorkbenchTab::Audit.domain(), WorkbenchDomain::Advanced);
        assert_eq!(WorkbenchTab::TOP_BAR_TABS.len(), 13);
        assert_eq!(WorkbenchTab::POST_EX_TABS.len(), 14);
        let group_count: usize = WorkbenchTab::GROUPS
            .iter()
            .map(|(_, list)| list.len())
            .sum();
        assert_eq!(group_count, 26);
        assert_eq!(
            WorkbenchTab::from_str_lossy("shellcode-loader"),
            Some(WorkbenchTab::ShellcodeLoader)
        );
        assert_eq!(
            WorkbenchTab::from_str_lossy("shellcode"),
            Some(WorkbenchTab::ShellcodeLoader)
        );
        assert_eq!(
            WorkbenchTab::from_str_lossy("sc"),
            Some(WorkbenchTab::ShellcodeLoader)
        );
        assert_eq!(
            WorkbenchTab::from_str_lossy("interactive-shell"),
            Some(WorkbenchTab::InteractiveShell)
        );
        assert_eq!(
            WorkbenchTab::from_str_lossy("terminal"),
            Some(WorkbenchTab::InteractiveShell)
        );
        assert_eq!(
            WorkbenchTab::from_str_lossy("files"),
            Some(WorkbenchTab::FileManager)
        );
        assert_eq!(
            WorkbenchTab::from_str_lossy("cmd"),
            Some(WorkbenchTab::CmdExec)
        );
        assert_eq!(
            WorkbenchTab::from_str_lossy("note"),
            Some(WorkbenchTab::Note)
        );
        assert_eq!(
            WorkbenchTab::from_str_lossy("postex"),
            Some(WorkbenchTab::CodeRunner)
        );
        assert_eq!(
            PageKind::from_str_lossy("profiles"),
            Some(PageKind::Profiles)
        );
        assert_eq!(
            ToolWindowKind::from_str_lossy("tasks"),
            Some(ToolWindowKind::Tasks)
        );
        assert_eq!(
            ToolWindowKind::from_str_lossy("audit"),
            Some(ToolWindowKind::AuditTasks)
        );
    }

    #[test]
    fn multi_window_open_focus_and_close_lifecycle() {
        let backend = BackendHandle::new_in_memory().expect("in-memory");
        let mut state = DesktopAppState::new(backend);
        assert_eq!(state.open_target_count(), 0);

        state.open_workbench("s1", Some(WorkbenchTab::CmdExec));
        state.open_workbench("s2", Some(WorkbenchTab::FileManager));
        assert_eq!(state.open_target_count(), 2);
        assert!(state.is_target_window_open("s1"));
        assert!(state.is_target_window_open("s2"));

        state.open_workbench("s1", None);
        assert_eq!(
            state.open_target_windows.get("s1").map(|w| w.active_tab),
            Some(WorkbenchTab::CmdExec)
        );
        assert!(state
            .open_target_windows
            .get("s1")
            .is_some_and(|w| w.focus_requested));

        state.close_target_window("s1");
        assert!(!state.is_target_window_open("s1"));
        assert!(state.is_target_window_open("s2"));

        state.open_page(PageKind::Generator);
        state.open_tool(ToolWindowKind::Tasks);
        assert!(state.is_tool_window_open(ToolWindowKind::Generator));
        assert!(state.is_tool_window_open(ToolWindowKind::Tasks));
        assert_eq!(state.active_page(), PageKind::Tasks);
        assert_eq!(state.tabs.len(), 3);
        state.close_tool_window(ToolWindowKind::Tasks);
        assert!(!state.is_tool_window_open(ToolWindowKind::Tasks));
        assert_eq!(state.active_page(), PageKind::Generator);
    }

    #[test]
    fn mark_shell_online_updates_count_and_preserves_existing_info() {
        let backend = BackendHandle::new_in_memory().expect("in-memory");
        let mut state = DesktopAppState::new(backend);
        assert_eq!(state.online_shell_count(), 0);

        let info = BasicInfo {
            os: "Windows 11".into(),
            user: "nox".into(),
            arch: "amd64".into(),
            hostname: "HOST".into(),
        };
        state.mark_shell_online("s1", Some(info.clone()), Some(42));
        assert_eq!(state.online_shell_count(), 1);

        state.mark_shell_online("s1", None, None);
        match state.shell_states.get("s1") {
            Some(TargetConnState::Online {
                info: stored,
                latency_ms,
                ..
            }) => {
                assert_eq!(stored.hostname, "HOST");
                assert_eq!(*latency_ms, Some(42));
            }
            other => panic!("unexpected state: {other:?}"),
        }

        state.mark_shell_online("s2", None, None);
        match state.shell_states.get("s2") {
            Some(TargetConnState::Online { latency_ms, .. }) => {
                assert_eq!(*latency_ms, None);
            }
            other => panic!("unexpected state: {other:?}"),
        }
    }

    #[test]
    fn module_state_store_isolates_types_and_keys() {
        let mut store = ModuleStateStore::default();
        *store.get_or_default::<String>("a") = "alpha".into();
        *store.get_or_default::<u64>("a") = 42;
        assert_eq!(store.get::<String>("a").map(String::as_str), Some("alpha"));
        assert_eq!(store.get::<u64>("a").copied(), Some(42));
        store.remove::<String>("a");
        assert!(store.get::<String>("a").is_none());
        assert_eq!(store.get::<u64>("a").copied(), Some(42));
    }

    #[test]
    fn truncate_middle_preserves_prefix_and_suffix() {
        assert_eq!(truncate_middle("short.db", 20), "short.db");
        let long_path = r"C:\Users\tester\AppData\Roaming\ws-next\database\data.db";
        let out = truncate_middle(long_path, 28);
        assert!(out.chars().count() <= 28);
        assert!(out.contains("..."));
        assert!(out.starts_with(r"C:\Users"));
        assert!(out.ends_with("data.db"));
    }

    #[test]
    fn toast_deduplicates_and_preserves_errors_over_info() {
        let backend = BackendHandle::new_in_memory().expect("in-memory");
        let mut state = DesktopAppState::new(backend);

        assert!((ToastLevel::Info.default_duration_secs() - 3.0).abs() < 1e-6);
        assert!((ToastLevel::Success.default_duration_secs() - 3.0).abs() < 1e-6);
        assert!((ToastLevel::Warning.default_duration_secs() - 5.0).abs() < 1e-6);
        assert!((ToastLevel::Error.default_duration_secs() - 8.0).abs() < 1e-6);

        state.toast_info("重复提示");
        state.toast_info("重复提示");
        state.toast_info("重复提示");
        assert_eq!(state.toasts.len(), 1);
        assert_eq!(state.toasts[0].repeat_count, 3);
        assert!((state.toasts[0].duration_secs - 3.0).abs() < 1e-6);
        assert!(state.toasts[0].toast_remaining_secs(now_secs()) > 0.0);

        // Same message on a different owner or level does not merge.
        state.current_viewport_owner = ModalOwner::Target("s1".into());
        state.toast_info("重复提示");
        state.current_viewport_owner = ModalOwner::Main;
        state.toast_warning("重复提示");
        assert_eq!(state.toasts.len(), 3);
        assert!((state.toasts[2].duration_secs - 5.0).abs() < 1e-6);

        // Adding 6+ Info toasts must never evict an active Error toast.
        state.toasts.clear();
        state.toast_error("关键连接错误");
        assert!((state.toasts[0].duration_secs - 8.0).abs() < 1e-6);
        for i in 0..7 {
            state.toast_info(format!("普通通知 #{i}"));
        }
        assert_eq!(state.toasts.len(), MAX_TOASTS);
        assert!(state
            .toasts
            .iter()
            .any(|t| t.level == ToastLevel::Error && t.message == "关键连接错误"));

        // When all 5 slots hold Error toasts, Info does not evict any Error,
        // while a 6th distinct Error evicts the oldest Error.
        state.toasts.clear();
        for i in 0..MAX_TOASTS {
            state.toast_error(format!("错误 #{i}"));
        }
        state.toast_info("低优先级提示");
        assert_eq!(state.toasts.len(), MAX_TOASTS);
        assert!(state.toasts.iter().all(|t| t.level == ToastLevel::Error));

        state.toast_error("错误 #5");
        assert_eq!(state.toasts.len(), MAX_TOASTS);
        assert!(!state.toasts.iter().any(|t| t.message == "错误 #0"));
        assert!(state.toasts.iter().any(|t| t.message == "错误 #5"));

        // Explicit owner routing overrides current_viewport_owner and dedups per owner.
        state.toasts.clear();
        state.current_viewport_owner = ModalOwner::Main;
        state.toast_for_owner(
            ModalOwner::Target("s-async".into()),
            ToastLevel::Error,
            "连接测试失败: timeout",
        );
        state.toast_for_owner(
            ModalOwner::Target("s-async".into()),
            ToastLevel::Error,
            "连接测试失败: timeout",
        );
        assert_eq!(state.toasts.len(), 1);
        assert_eq!(state.toasts[0].owner, ModalOwner::Target("s-async".into()));
        assert_eq!(state.toasts[0].repeat_count, 2);
    }

    #[test]
    fn unread_error_log_counter_and_ordered_open_targets() {
        use crate::backend::{
            ChunkConfig, ProxyConfig, RuntimeKind, ServerMode, ShellAuth, ShellProfile,
            TextEncoding, Timeouts,
        };

        let backend = BackendHandle::new_in_memory().expect("in-memory");
        let mut state = DesktopAppState::new(backend);

        assert!(state.sidebar_open);
        assert!(state.log_panel_open);
        assert!((state.log_panel_height - 156.0).abs() < 1e-6);
        assert!(state.log_auto_scroll);
        assert_eq!(state.unread_error_logs, 0);
        assert_eq!(ToolWindowKind::About.default_size(), [580.0, 256.0]);
        assert!((DesktopAppState::clamp_log_panel_height(40.0) - 110.0).abs() < 1e-6);
        assert!((DesktopAppState::clamp_log_panel_height(600.0) - 380.0).abs() < 1e-6);
        state.set_log_panel_height(240.0);
        assert!((state.log_panel_height - 240.0).abs() < 1e-6);

        // Collapsed log panel counts Error logs only.
        state.set_log_panel_open(false);
        assert!(!state.log_panel_open);
        state.push_log(LogLevel::Info, "启动完成");
        state.push_log(LogLevel::Warn, "连接较慢");
        assert_eq!(state.unread_error_logs, 0);
        state.push_log(LogLevel::Error, "首次失败");
        state.push_log(LogLevel::Error, "二次失败");
        assert_eq!(state.unread_error_logs, 2);

        // Opening clears unread errors; new errors while open do not increment.
        state.set_log_panel_open(true);
        assert!(state.log_panel_open);
        assert_eq!(state.unread_error_logs, 0);
        state.push_log(LogLevel::Error, "展开态错误");
        assert_eq!(state.unread_error_logs, 0);

        // Toggling closed resumes counting unread errors.
        state.toggle_log_panel();
        assert!(!state.log_panel_open);
        state.push_log(LogLevel::Error, "再次折叠后错误");
        assert_eq!(state.unread_error_logs, 1);

        // Deterministic opening order preserved regardless of lexicographical ID order.
        state.open_workbench("s-z", None);
        state.open_workbench("s-a", None);
        state.open_workbench("s-m", None);
        assert_eq!(state.ordered_open_target_ids(), vec!["s-z", "s-a", "s-m"]);
        // Re-focusing an existing target preserves its slot order.
        state.open_workbench("s-a", Some(WorkbenchTab::CmdExec));
        assert_eq!(state.ordered_open_target_ids(), vec!["s-z", "s-a", "s-m"]);

        state.open_tool(ToolWindowKind::Tasks);
        state.open_tool(ToolWindowKind::Settings);
        assert!(state.tasks_drawer_open);
        assert_eq!(state.open_window_total(), 5);
        assert_eq!(state.active_page(), PageKind::Settings);

        state.close_all_target_windows();
        assert!(state.ordered_open_target_ids().is_empty());
        assert_eq!(state.open_window_total(), 2);

        state.close_all_tabs();
        assert_eq!(state.open_window_total(), 0);
        assert!(!state.tasks_drawer_open);
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.active_page(), PageKind::Home);

        // Single-shell selection sync & pruning against current shells list.
        let make_shell = |id: &str| {
            let p = ShellProfile {
                id: id.into(),
                url: format!("http://127.0.0.1/{id}.jsp"),
                runtime: RuntimeKind::Java,
                server_mode: ServerMode::Mini,
                payload: "wsnext".into(),
                cryption: "xor".into(),
                encoding: TextEncoding::Auto,
                auth: ShellAuth::default(),
                headers: Vec::new(),
                req_left: String::new(),
                req_right: String::new(),
                c2_profile: String::new(),
                proxy: ProxyConfig::default(),
                timeouts: Timeouts::default(),
                chunk: ChunkConfig::default(),
                err_retry_num: 0,
                remark: String::new(),
                note: String::new(),
                env: BTreeMap::new(),
                extras: serde_json::Value::Null,
            };
            PublicShellProfile::from_profile(&p)
        };

        state.shells = vec![make_shell("s1"), make_shell("s2")];
        state.select_single_shell(Some("s1".into()));
        assert_eq!(state.selected_shell_id.as_deref(), Some("s1"));
        assert_eq!(state.selected_shell_ids.len(), 1);
        assert!(state.selected_shell_ids.contains("s1"));

        state.selected_shell_ids.insert("s2".into());
        state.selected_shell_ids.insert("ghost".into());
        state.shells = vec![make_shell("s2")];
        state.prune_selected_shells();
        assert_eq!(state.selected_shell_ids.len(), 1);
        assert!(state.selected_shell_ids.contains("s2"));
        assert_eq!(state.selected_shell_id.as_deref(), Some("s2"));

        state.select_single_shell(None);
        assert!(state.selected_shell_id.is_none());
        assert!(state.selected_shell_ids.is_empty());
    }
}
