//! Platform window integration for secondary egui viewports.
//!
//! Target workbench, tool, and shell-form viewports are independent top-level Win32
//! windows created by egui/eframe. By default Windows lists every one of them as its
//! own Alt+Tab entry. On Windows we style those secondary windows as tool windows
//! (`WS_EX_TOOLWINDOW`, without `WS_EX_APPWINDOW`) so Alt+Tab only shows the main
//! window; switching between app windows stays in the in-app `窗口` menu / status bar.
//!
//! Secondary windows are also set as owned windows of the main window
//! (`GWLP_HWNDPARENT`), so when the user switches away and reactivates the main window
//! (taskbar / Alt+Tab) the opened secondary windows are restored above it instead of
//! disappearing behind it, and minimize/restore together with the main window.

const EX_APPWINDOW: u32 = 0x0004_0000;
const EX_TOOLWINDOW: u32 = 0x0000_0080;
#[cfg(target_os = "windows")]
const APP_TITLE: &str = "Genshin Impact";

/// Compute the extended window style for a secondary viewport: keep existing flags
/// (e.g. accept-files / window edge), drop `WS_EX_APPWINDOW`, add `WS_EX_TOOLWINDOW`.
pub fn secondary_ex_style(ex_style: u32) -> u32 {
    (ex_style & !EX_APPWINDOW) | EX_TOOLWINDOW
}

/// Capture the main (root) window HWND from eframe's frame handle.
#[cfg(target_os = "windows")]
pub fn root_hwnd(frame: &eframe::Frame) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

#[cfg(not(target_os = "windows"))]
pub fn root_hwnd(_frame: &eframe::Frame) -> Option<isize> {
    None
}

/// On Windows, hide secondary viewports (target workbench / tool / shell form) from
/// Alt+Tab and the taskbar by marking them as tool windows. No-op on other platforms.
#[cfg(target_os = "windows")]
pub fn hide_secondary_windows_from_switcher(root: Option<isize>) {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
        SetWindowLongPtrW, SetWindowPos, GWLP_HWNDPARENT, GWL_EXSTYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    };

    struct EnumCtx {
        pid: u32,
        root: isize,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &*(lparam as *const EnumCtx) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != ctx.pid {
            return TRUE;
        }
        let handle = hwnd as isize;
        if ctx.root != 0 && handle == ctx.root {
            return TRUE;
        }
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return TRUE;
        }
        let mut buf = [0u16; 256];
        let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            return TRUE;
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        // Only touch our own viewport windows, never dialogs or unrelated windows.
        if !title.starts_with(APP_TITLE) || title == APP_TITLE {
            return TRUE;
        }
        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        let desired = secondary_ex_style(ex);
        let owner = unsafe { GetWindowLongPtrW(hwnd, GWLP_HWNDPARENT) } as isize;
        let need_owner = ctx.root != 0 && owner != ctx.root;
        if desired != ex || need_owner {
            unsafe {
                if desired != ex {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired as isize);
                }
                if need_owner {
                    SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, ctx.root);
                }
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
        TRUE
    }

    let ctx = EnumCtx {
        pid: std::process::id(),
        root: root.unwrap_or(0),
    };
    unsafe {
        EnumWindows(Some(enum_proc), &ctx as *const EnumCtx as LPARAM);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn hide_secondary_windows_from_switcher(_root: Option<isize>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_style_becomes_tool_window_without_appwindow() {
        let ex = EX_APPWINDOW | 0x100 | 0x10;
        let styled = secondary_ex_style(ex);
        assert_eq!(styled & EX_APPWINDOW, 0);
        assert_eq!(styled & EX_TOOLWINDOW, EX_TOOLWINDOW);
        assert_eq!(styled & 0x100, 0x100);
        assert_eq!(styled & 0x10, 0x10);
        // Already styled windows stay unchanged.
        assert_eq!(secondary_ex_style(styled), styled);
    }
}
