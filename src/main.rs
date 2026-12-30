//! Taotie2 GUI launcher.
//!
//! Windowed subsystem on Windows: no console window, fatal errors are surfaced
//! through a native message box. The command line toolkit lives in the separate
//! `Taotie2-cli` binary.

#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    if let Err(err) = ws_next_desktop_lib::run() {
        fatal_messagebox("Taotie2", &format!("桌面客户端启动失败: {err}"));
        std::process::exit(1);
    }
}

/// Report a fatal launch error: message box on Windows (no stderr on the
/// windowed subsystem), plain eprintln elsewhere.
#[allow(unused_variables)]
fn fatal_messagebox(title: &str, message: &str) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }

        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                wide(message).as_ptr(),
                wide(title).as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    eprintln!("{title}: {message}");
}
