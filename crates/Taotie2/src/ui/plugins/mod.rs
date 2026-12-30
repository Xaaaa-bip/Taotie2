//! Family-scoped desktop tool plugins (the UI half of the Godzilla-style plugin model).
//!
//! Each runtime family (`java`, `csharp`, `net_core`) declares its post-exploitation
//! tools here: the tool id shared with [`ws_family`], its workbench tab, and the render
//! function that draws the tool's own panel. The workbench sidebar and tab dispatch are
//! derived from [`tools_for_runtime`], which intersects the family's implemented tools
//! with the UI plugins available for that family. A tool the runtime cannot execute is
//! therefore absent from the sidebar and never dispatched — no `if is_netcore` lists in
//! the workbench shell.

use egui::Ui;

use crate::ui::state::{DesktopAppState, WorkbenchTab};

pub mod csharp;
pub mod external;
pub mod java;
pub mod netcore;

/// Function that renders one tool's UI panel for the active target.
pub type ToolRenderFn = fn(&mut Ui, &str, &mut DesktopAppState);

/// A family's UI plugin for a tool id from [`ws_family::ToolSpec`].
#[derive(Clone, Copy)]
pub struct ToolUiPlugin {
    pub id: &'static str,
    pub tab: WorkbenchTab,
    pub render: ToolRenderFn,
}

impl ToolUiPlugin {
    pub const fn new(id: &'static str, tab: WorkbenchTab, render: ToolRenderFn) -> Self {
        Self { id, tab, render }
    }
}

/// Ordering + rendered item produced for a runtime by the registry.
#[derive(Clone, Copy)]
pub struct FamilyUiTool {
    pub id: &'static str,
    pub title: &'static str,
    pub tab: WorkbenchTab,
    pub render: ToolRenderFn,
}

pub fn family_ui_plugins(family: ws_family::FamilyId) -> &'static [ToolUiPlugin] {
    match family {
        ws_family::FamilyId::Java => java::PLUGINS,
        ws_family::FamilyId::CSharp => csharp::PLUGINS,
        ws_family::FamilyId::NetCore => netcore::PLUGINS,
        ws_family::FamilyId::NodeJs => &[],
    }
}

fn lookup(family: ws_family::FamilyId, id: &str) -> Option<&'static ToolUiPlugin> {
    family_ui_plugins(family).iter().find(|p| p.id == id)
}

fn lookup_any(id: &str) -> Option<&'static ToolUiPlugin> {
    ws_family::FamilyId::ALL.iter().find_map(|f| lookup(*f, id))
}

/// Post-exploitation tools for a runtime string (`RuntimeKind` debug name), in registry
/// order and already filtered to what the runtime family implements.
pub fn tools_for_runtime(runtime: &str) -> Vec<FamilyUiTool> {
    match ws_family::family_for_runtime(runtime) {
        Some(fam) => fam
            .available_tools()
            .into_iter()
            .filter_map(|spec| {
                let ui = lookup(fam.id, spec.id)?;
                Some(FamilyUiTool {
                    id: spec.id,
                    title: spec.title,
                    tab: ui.tab,
                    render: ui.render,
                })
            })
            .collect(),
        None => ws_family::generic_tools()
            .into_iter()
            .filter_map(|spec| {
                let ui = lookup_any(spec.id)?;
                Some(FamilyUiTool {
                    id: spec.id,
                    title: spec.title,
                    tab: ui.tab,
                    render: ui.render,
                })
            })
            .collect(),
    }
}

/// Render the UI plugin registered for `tab`, if any. Returns `false` when no plugin
/// owns the tab (caller falls back to its own rendering).
pub fn render_tool(
    ui: &mut Ui,
    shell_id: &str,
    tab: WorkbenchTab,
    state: &mut DesktopAppState,
) -> bool {
    let plugin = ws_family::FamilyId::ALL
        .iter()
        .flat_map(|f| family_ui_plugins(*f).iter())
        .find(|p| p.tab == tab);
    match plugin {
        Some(p) => {
            (p.render)(ui, shell_id, state);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_lists_have_no_duplicate_tabs_or_ids() {
        for fam in ws_family::FamilyId::ALL {
            let list = family_ui_plugins(fam);
            for (i, a) in list.iter().enumerate() {
                for b in &list[i + 1..] {
                    assert_ne!(a.id, b.id, "duplicate tool id {} in {:?}", a.id, fam);
                    assert_ne!(a.tab, b.tab, "duplicate tab for {} in {:?}", a.id, fam);
                }
            }
        }
    }

    #[test]
    fn every_family_tool_has_ui_plugin_and_vice_versa() {
        for fam in ws_family::builtin_families() {
            let ui_ids: Vec<&str> = family_ui_plugins(fam.id).iter().map(|p| p.id).collect();
            for spec in fam.available_tools() {
                assert!(
                    ui_ids.contains(&spec.id),
                    "family {} tool {} has no UI plugin",
                    fam.id.as_str(),
                    spec.id
                );
            }
            for id in ui_ids {
                if !fam.available_tools().iter().any(|s| s.id == id) {
                    // UI plugins may exist for a tool whose module list filters it out,
                    // but the sidebar must never list it for this family.
                    assert!(tools_for_runtime(fam.id.as_str())
                        .iter()
                        .all(|t| t.id != id));
                }
            }
        }
    }

    #[test]
    fn netcore_sidebar_hides_unported_tools() {
        let ids: Vec<&str> = tools_for_runtime("netcore").iter().map(|t| t.id).collect();
        assert!(!ids.contains(&"code_runner"));
        assert!(!ids.contains(&"memshell_injector"));
        assert!(ids.contains(&"csharp_tools"));
        let title = |id: &str| {
            tools_for_runtime("netcore")
                .into_iter()
                .find(|t| t.id == id)
                .map(|t| t.title)
        };
        assert_eq!(title("csharp_tools"), Some(".NET Core 工具"));
        assert_eq!(title("java_tools"), Some("杀软识别"));
    }

    #[test]
    fn java_sidebar_keeps_jvm_tools() {
        let ids: Vec<&str> = tools_for_runtime("java").iter().map(|t| t.id).collect();
        assert!(ids.contains(&"java_tools"));
        assert!(ids.contains(&"jvm_child_process"));
        assert!(ids.contains(&"memshell_injector"));
        assert!(!ids.contains(&"jvm_child_process_typo"));
        let cs: Vec<&str> = tools_for_runtime("netframework")
            .iter()
            .map(|t| t.id)
            .collect();
        assert!(!cs.contains(&"java_tools"));
        assert!(!cs.contains(&"jvm_child_process"));
        assert!(cs.contains(&"code_runner"));
    }
}
