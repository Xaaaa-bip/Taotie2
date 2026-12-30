//! C# / .NET Framework runtime family: ASPX/ASHX/ASMX/SOAP payloads, .NET Framework
//! runtime modules and the tools that run on them.

use crate::ui::state::WorkbenchTab;
use crate::ui::workbench::{code_runner, post_ex, runtime_tools};

use super::{ToolRenderFn, ToolUiPlugin};

pub const PLUGINS: &[ToolUiPlugin] = &[
    ToolUiPlugin::new(
        "csharp_tools",
        WorkbenchTab::CSharpTools,
        runtime_tools::render_csharp as ToolRenderFn,
    ),
    ToolUiPlugin::new(
        "code_runner",
        WorkbenchTab::CodeRunner,
        code_runner::render as ToolRenderFn,
    ),
    ToolUiPlugin::new(
        "bof_loader",
        WorkbenchTab::BofLoader,
        post_ex::render_bof as ToolRenderFn,
    ),
    ToolUiPlugin::new(
        "reflective_dll",
        WorkbenchTab::ReflectiveDll,
        post_ex::render_reflective_dll as ToolRenderFn,
    ),
    ToolUiPlugin::new(
        "shellcode_loader",
        WorkbenchTab::ShellcodeLoader,
        post_ex::render_shellcode as ToolRenderFn,
    ),
    ToolUiPlugin::new(
        "memory_spider",
        WorkbenchTab::MemorySpider,
        post_ex::render_memory_spider as ToolRenderFn,
    ),
    ToolUiPlugin::new(
        "memshell_injector",
        WorkbenchTab::MemshellInjector,
        post_ex::render_memshell_injector as ToolRenderFn,
    ),
    ToolUiPlugin::new(
        "potato_tool",
        WorkbenchTab::PotatoTool,
        post_ex::render_potato as ToolRenderFn,
    ),
    ToolUiPlugin::new(
        "mimikatz",
        WorkbenchTab::Mimikatz,
        post_ex::render_mimikatz as ToolRenderFn,
    ),
    ToolUiPlugin::new(
        "net_recon",
        WorkbenchTab::NetRecon,
        post_ex::render_netrecon as ToolRenderFn,
    ),
    ToolUiPlugin::new(
        "useradd",
        WorkbenchTab::Useradd,
        post_ex::render_useradd as ToolRenderFn,
    ),
];
