use serde::Deserialize;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, PhysicalPosition, WebviewWindow};

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, keybd_event, KEYEVENTF_KEYUP, VK_LBUTTON, VK_MENU,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetClassNameW, GetCursorPos, GetForegroundWindow,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, SM_CXSCREEN,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_RESTORE, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

const DWMWA_COLOR_NONE_VAL: u32 = 0xFFFFFFFE;
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractiveRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub scale_factor: f64,
}

pub struct OverlayController {
    pub island_hwnd: isize,
    pub rect: Mutex<InteractiveRect>,
    pub locked_interactive: AtomicBool,
    pub is_dragging: AtomicBool,
    pub last_external_hwnd: AtomicIsize,
}

impl OverlayController {
    pub fn new(island_hwnd: isize) -> Arc<Self> {
        Arc::new(Self {
            island_hwnd,
            rect: Mutex::new(InteractiveRect {
                x: 220.0,
                y: 0.0,
                width: 240.0,
                height: 38.0,
                scale_factor: 1.0,
            }),
            locked_interactive: AtomicBool::new(false),
            is_dragging: AtomicBool::new(false),
            last_external_hwnd: AtomicIsize::new(0),
        })
    }
}

pub fn configure_island_window(window: &WebviewWindow) -> Option<Arc<OverlayController>> {
    let raw_hwnd = window.hwnd().ok()?.0 as isize;
    let hwnd = raw_hwnd as HWND;

    unsafe {
        // 1. Center horizontally at the very top of primary screen (y = 0)
        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let scale = window.scale_factor().unwrap_or(1.0);
        let win_phys_w = (680.0 * scale).round() as i32;
        let x = ((screen_w - win_phys_w) / 2).max(0);
        let _ = window.set_position(PhysicalPosition::new(x, 0));

        // 2. Make it a layered tool window (no Alt+Tab ghost, click-through capable)
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new_style = (ex_style & !(WS_EX_APPWINDOW as isize))
            | (WS_EX_TOOLWINDOW as isize)
            | (WS_EX_LAYERED as isize)
            | (WS_EX_TRANSPARENT as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_style);

        // 3. Remove Windows 11 outer 1px DWM frame border on the transparent container
        let corner_pref: u32 = DWMWCP_DONOTROUND as u32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner_pref as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        let border_none: u32 = DWMWA_COLOR_NONE_VAL;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            &border_none as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );

        // 4. Pin to topmost without stealing focus
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }

    Some(OverlayController::new(raw_hwnd))
}

pub fn reset_top_center(window: &WebviewWindow) {
    unsafe {
        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let scale = window.scale_factor().unwrap_or(1.0);
        let win_phys_w = (680.0 * scale).round() as i32;
        let x = ((screen_w - win_phys_w) / 2).max(0);
        let _ = window.set_position(PhysicalPosition::new(x, 0));
    }
}

pub fn spawn_hit_test_loop(app: AppHandle, controller: Arc<OverlayController>) {
    tauri::async_runtime::spawn(async move {
        let mut was_passthrough = true;
        let mut was_cursor_inside = false;
        let mut tick_count: u32 = 0;

        loop {
            tokio::time::sleep(Duration::from_millis(28)).await;
            tick_count = tick_count.wrapping_add(1);

            let hwnd = controller.island_hwnd as HWND;
            unsafe {
                // Track whichever external window had focus most recently
                let fg = GetForegroundWindow() as isize;
                if fg != 0 && fg != controller.island_hwnd && IsWindow(fg as HWND) != 0 {
                    controller.last_external_hwnd.store(fg, Ordering::Relaxed);
                }

                // Periodically re-assert HWND_TOPMOST every ~2.5s so maximized windows never overlap
                if tick_count % 90 == 0 && !controller.is_dragging.load(Ordering::Relaxed) {
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }

                let mut pt = POINT { x: 0, y: 0 };
                let mut win_rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetCursorPos(&mut pt) == 0 || GetWindowRect(hwnd, &mut win_rect) == 0 {
                    continue;
                }

                let bounds = *controller.rect.lock().unwrap();
                let scale = if bounds.scale_factor > 0.1 {
                    bounds.scale_factor
                } else {
                    1.0
                };
                let pad = (6.0 * scale).round() as i32;
                let left = win_rect.left + (bounds.x * scale).round() as i32 - pad;
                let top = win_rect.top + (bounds.y * scale).round() as i32 - pad;
                let right =
                    win_rect.left + ((bounds.x + bounds.width) * scale).round() as i32 + pad;
                let bottom =
                    win_rect.top + ((bounds.y + bounds.height) * scale).round() as i32 + pad;

                let inside_rect =
                    pt.x >= left && pt.x <= right && pt.y >= top && pt.y <= bottom;
                let locked = controller.locked_interactive.load(Ordering::Relaxed)
                    || controller.is_dragging.load(Ordering::Relaxed);

                let should_passthrough = !(inside_rect || locked);

                if should_passthrough != was_passthrough {
                    let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                    let next_style = if should_passthrough {
                        ex_style | (WS_EX_TRANSPARENT as isize)
                    } else {
                        ex_style & !(WS_EX_TRANSPARENT as isize)
                    };
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_style);
                    was_passthrough = should_passthrough;
                }

                if inside_rect != was_cursor_inside {
                    was_cursor_inside = inside_rect;
                    let _ = app.emit("island-cursor-inside", inside_rect);
                }
            }
        }
    });
}

/// Smooth horizontal drag along y = 0 without triggering Windows Aero Snap full-screen maximize
pub fn begin_horizontal_drag(window: WebviewWindow, controller: Arc<OverlayController>) {
    if controller.is_dragging.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        unsafe {
            let hwnd = controller.island_hwnd as HWND;
            let mut start_pt = POINT { x: 0, y: 0 };
            let mut start_rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetCursorPos(&mut start_pt) != 0 && GetWindowRect(hwnd, &mut start_rect) != 0 {
                let screen_w = GetSystemMetrics(SM_CXSCREEN);
                let win_w = start_rect.right - start_rect.left;
                let min_x = -(win_w / 3);
                let max_x = screen_w - (win_w * 2 / 3);

                while (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0 {
                    let mut cur = POINT { x: 0, y: 0 };
                    if GetCursorPos(&mut cur) != 0 {
                        let dx = cur.x - start_pt.x;
                        let next_x = (start_rect.left + dx).clamp(min_x, max_x);
                        let _ = window.set_position(PhysicalPosition::new(next_x, 0));
                    }
                    tokio::time::sleep(Duration::from_millis(12)).await;
                }
            }
        }
        controller.is_dragging.store(false, Ordering::SeqCst);
    });
}

pub fn restore_previous_external_focus(controller: &OverlayController) {
    let prev = controller.last_external_hwnd.load(Ordering::Relaxed);
    if prev != 0 {
        unsafe {
            if IsWindow(prev as HWND) != 0 && IsWindowVisible(prev as HWND) != 0 {
                force_foreground(prev as HWND);
            }
        }
    }
}

unsafe fn force_foreground(target_hwnd: HWND) {
    if IsIconic(target_hwnd) != 0 {
        ShowWindow(target_hwnd, SW_RESTORE);
    }

    let fg_hwnd = GetForegroundWindow();
    if fg_hwnd == target_hwnd {
        return;
    }

    let fg_tid = GetWindowThreadProcessId(fg_hwnd, std::ptr::null_mut());
    let cur_tid = GetCurrentThreadId();
    let attached = if fg_tid != 0 && fg_tid != cur_tid {
        AttachThreadInput(cur_tid, fg_tid, 1) != 0
    } else {
        false
    };

    // Standard Windows foreground lock bypass (harmless synthetic Alt tap if needed)
    keybd_event(VK_MENU as u8, 0, 0, 0);
    BringWindowToTop(target_hwnd);
    let ok = SetForegroundWindow(target_hwnd);
    keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);

    if attached {
        AttachThreadInput(cur_tid, fg_tid, 0);
    }
    let _ = ok;
}

struct WindowCandidate {
    hwnd: isize,
    title: String,
    class_name: String,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return 1;
    }

    let mut title_buf = vec![0u16; (len + 1) as usize];
    let read_len = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), len + 1);
    if read_len <= 0 {
        return 1;
    }
    let title = OsString::from_wide(&title_buf[..read_len as usize])
        .to_string_lossy()
        .into_owned();

    let mut class_buf = [0u16; 128];
    let class_len = GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32);
    let class_name = if class_len > 0 {
        OsString::from_wide(&class_buf[..class_len as usize])
            .to_string_lossy()
            .into_owned()
    } else {
        String::new()
    };

    let vec_ptr = lparam as *mut Vec<WindowCandidate>;
    (*vec_ptr).push(WindowCandidate {
        hwnd: hwnd as isize,
        title,
        class_name,
    });
    1
}

/// Focuses the target VS Code window in <2ms via Win32 HWND matching,
/// falling back to `code --reuse-window <directory>` when multiple windows share the same folder basename.
pub fn focus_vscode_window(
    directory: &str,
    project_name: &str,
    active_file: Option<&str>,
    island_hwnd: isize,
) -> Result<String, String> {
    let mut candidates: Vec<WindowCandidate> = Vec::new();
    unsafe {
        EnumWindows(
            Some(enum_windows_proc),
            &mut candidates as *mut Vec<WindowCandidate> as LPARAM,
        );
    }

    let proj_lower = project_name.trim().to_lowercase();
    let file_base_lower = active_file
        .and_then(|f| std::path::Path::new(f).file_name())
        .map(|n| n.to_string_lossy().to_lowercase());

    let mut matches: Vec<(i32, isize, String)> = Vec::new();

    for c in candidates {
        if c.hwnd == island_hwnd || c.class_name != "Chrome_WidgetWin_1" {
            continue;
        }
        let t_low = c.title.to_lowercase();
        let is_code_editor = t_low.contains("visual studio code")
            || t_low.contains("cursor")
            || t_low.contains("windsurf")
            || t_low.ends_with("- code");
        if !is_code_editor {
            continue;
        }

        // VS Code window titles have segments separated by " - ", e.g.:
        // "verify.ts - payment-service - Visual Studio Code"
        // or "payment-service - Visual Studio Code"
        let segments: Vec<&str> = t_low.split(" - ").map(|s| s.trim()).collect();
        let mut score = 0;

        if segments.iter().any(|&seg| seg == proj_lower) {
            score += 100;
        } else if segments
            .iter()
            .any(|&seg| seg.starts_with(&format!("{} ", proj_lower)) || seg.contains(&proj_lower))
        {
            score += 50;
        }

        if score > 0 {
            if let Some(ref fb) = file_base_lower {
                if segments.first().map(|s| s.contains(fb)).unwrap_or(false) {
                    score += 25;
                }
            }
            matches.push((score, c.hwnd, c.title));
        }
    }

    matches.sort_by(|a, b| b.0.cmp(&a.0));

    // If we found a clear single best match (or unique top score), activate it via Win32 immediately!
    let unambiguous = match (matches.get(0), matches.get(1)) {
        (Some(first), None) => Some(first),
        (Some(first), Some(second)) if first.0 > second.0 => Some(first),
        _ => None,
    };

    if let Some((_, target_hwnd, title)) = unambiguous {
        unsafe {
            force_foreground(*target_hwnd as HWND);
        }
        return Ok(format!("Activated window via Win32: {}", title));
    }

    // Fallback when 2+ windows have the exact same project folder name or custom title:
    // Ask VS Code itself to focus the exact workspace path!
    if !directory.is_empty() && std::path::Path::new(directory).exists() {
        let dir_owned = directory.to_string();
        std::thread::spawn(move || {
            let _ = Command::new("cmd")
                .args(["/C", "code", "--reuse-window", &dir_owned])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        });
        if let Some((_, target_hwnd, title)) = matches.first() {
            unsafe {
                force_foreground(*target_hwnd as HWND);
            }
            return Ok(format!("Activated via Win32 + code CLI: {}", title));
        }
        return Ok(format!("Requested VS Code reuse-window for {}", directory));
    }

    Err(format!("未找到项目 [{}] 对应的打开窗口", project_name))
}

pub fn is_pid_alive(pid: u32) -> bool {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            false
        } else {
            windows_sys::Win32::Foundation::CloseHandle(handle);
            true
        }
    }
}
