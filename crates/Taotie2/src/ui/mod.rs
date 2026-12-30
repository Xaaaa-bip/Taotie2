//! Desktop UI shell and module contracts.
//!
//! The egui implementation has been replaced by the cpui implementation in
//! `next`; the legacy files remain on disk as porting references only and are
//! not part of the module tree.

pub mod next;

pub use next::app::{CliLaunchArgs, DesktopApp};
pub use next::state::{
    DesktopAppState, LogLevel, ModalOwner, ModuleStateStore, OpenTargetWindow, OpenToolWindow,
    PageKind, TargetConnState, TasksDrawerTab, ToastItem, ToastLevel, ToolWindowKind, UiEvent,
    UiLogLine, WorkbenchDomain, WorkbenchTab, WorkspaceTab, WorkspaceTabKind, ZipModalMode,
};
pub use next::theme::{Palette, ThemeMode};
