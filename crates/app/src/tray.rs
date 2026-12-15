//! Minimal Windows tray icon (show / quit) without a UI framework.
//! Uses a hidden message-only window owned by a dedicated thread.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    Quit,
}

#[cfg(not(windows))]
pub fn spawn(_callback: Box<dyn Fn(TrayEvent) + Send + Sync>) -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
pub fn set_window_visible(_visible: bool) {}

#[cfg(windows)]
/// Shows/hides the eframe main window by Win32 call. eframe reveals the viewport
/// after its first frame, so viewport commands alone cannot keep --background hidden.
pub fn set_window_visible(visible: bool) {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, SW_HIDE,
        SW_SHOW, ShowWindow,
    };

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
        unsafe {
        let target_pid = std::process::id();
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == target_pid {
            let length = GetWindowTextLengthW(hwnd) as usize;
            if length > 0 {
                let mut buffer = vec![0u16; length + 1];
                GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
                let title = OsString::from_wide(&buffer).to_string_lossy().to_string();
                if title.contains("RustCatch Download Manager") {
                    let show = *(lparam as *const bool);
                    ShowWindow(hwnd, if show { SW_SHOW } else { SW_HIDE });
                    return 0;
                }
            }
        }
        TRUE
        }
    }

    let flag = visible;
    unsafe {
        EnumWindows(
            Some(enum_proc),
            &flag as *const bool as isize as LPARAM,
        );
    }
}

#[cfg(windows)]
mod imp {
    use super::TrayEvent;
    use std::mem::zeroed;
    use std::sync::OnceLock;
    use std::thread;
    use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
        GetCursorPos, GetMessageW, HICON, LoadIconW, MSG, PostQuitMessage, RegisterClassW, SetForegroundWindow,
        TrackPopupMenu, TranslateMessage, WNDCLASSW, CS_HREDRAW, CS_VREDRAW, MF_STRING, TPM_RETURNCMD,
        WM_APP, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP,
    };

    static CALLBACK: OnceLock<Box<dyn Fn(TrayEvent) + Send + Sync>> = OnceLock::new();

    fn emit(event: TrayEvent) {
        if let Some(callback) = CALLBACK.get() {
            callback(event);
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
        if msg == WM_APP + 1 {
            match lparam as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => emit(TrayEvent::Show),
                WM_RBUTTONUP => {
                    let menu = CreatePopupMenu();
                    if !menu.is_null() {
                        let show: Vec<u16> = "显示主窗口\0".encode_utf16().collect();
                        let quit: Vec<u16> = "退出 RustCatch\0".encode_utf16().collect();
                        AppendMenuW(menu, MF_STRING, 1, show.as_ptr());
                        AppendMenuW(menu, MF_STRING, 2, quit.as_ptr());
                        let mut cursor = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut cursor);
                        SetForegroundWindow(hwnd);
                        let chosen = TrackPopupMenu(
                            menu,
                            TPM_RETURNCMD,
                            cursor.x,
                            cursor.y,
                            0,
                            hwnd,
                            std::ptr::null(),
                        );
                        DestroyMenu(menu);
                        match chosen {
                            1 => emit(TrayEvent::Show),
                            2 => {
                                emit(TrayEvent::Quit);
                                PostQuitMessage(0);
                            }
                            _ => {}
                        }
                    }
                }
                WM_COMMAND => match (wparam as usize) & 0xffff {
                    1 => emit(TrayEvent::Show),
                    2 => {
                        emit(TrayEvent::Quit);
                        PostQuitMessage(0);
                    }
                    _ => {}
                },
                _ => {}
            }
            return 0;
        }
        if msg == WM_DESTROY {
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    pub fn spawn(callback: Box<dyn Fn(TrayEvent) + Send + Sync>) -> Result<(), String> {
        let _ = CALLBACK.set(callback);
        thread::Builder::new()
            .name("rustcatch-tray".to_string())
            .spawn(|| unsafe {
                let hinst: HINSTANCE = GetModuleHandleW(std::ptr::null());
                let class_name: Vec<u16> = "RustCatchTrayClass\0".encode_utf16().collect();
                let window_name: Vec<u16> = "RustCatch Tray\0".encode_utf16().collect();
                let mut wc: WNDCLASSW = zeroed();
                wc.style = CS_HREDRAW | CS_VREDRAW;
                wc.lpfnWndProc = Some(wnd_proc);
                wc.hInstance = hinst;
                wc.lpszClassName = class_name.as_ptr();
                RegisterClassW(&wc);
                // HWND_MESSAGE == -3; a message-only window has no visible chrome.
                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    window_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    -3isize as HWND,
                    std::ptr::null_mut(),
                    hinst,
                    std::ptr::null(),
                );
                if hwnd.is_null() {
                    return;
                }
                let hicon: HICON = LoadIconW(hinst, 1usize as *const u16);
                let mut nid: NOTIFYICONDATAW = zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = hwnd;
                nid.uID = 1;
                nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                nid.uCallbackMessage = WM_APP + 1;
                nid.hIcon = hicon;
                let tip: Vec<u16> = "RustCatch\0".encode_utf16().collect();
                for (slot, unit) in nid.szTip.iter_mut().zip(tip.iter()) {
                    *slot = *unit;
                }
                Shell_NotifyIconW(NIM_ADD, &nid);
                let mut msg: MSG = zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                Shell_NotifyIconW(NIM_DELETE, &nid);
            })
            .map_err(|err| format!("启动托盘线程失败: {}", err))?;
        Ok(())
    }
}

#[cfg(windows)]
pub use imp::spawn;
