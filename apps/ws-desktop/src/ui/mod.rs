//! Desktop UI shell and module contracts.

pub mod app;
pub mod components;
pub mod fonts;
pub mod pages;
pub mod plugins;
pub mod state;
pub mod statusbar;
pub mod tasks_drawer;
pub mod theme;
pub mod topbar;
pub mod window_chrome;
pub mod workbench;

pub use app::{CliLaunchArgs, DesktopApp};
pub use state::{
    DesktopAppState, LogLevel, ModalOwner, ModuleStateStore, OpenTargetWindow, OpenToolWindow,
    PageKind, TargetConnState, TasksDrawerTab, ToastItem, ToastLevel, ToolWindowKind, UiEvent,
    UiLogLine, WorkbenchDomain, WorkbenchTab, WorkspaceTab, WorkspaceTabKind, ZipModalMode,
};
pub use theme::{Palette, ThemeMode};
