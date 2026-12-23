//! Keeps the native window frame (resize borders, shadow, snapping) and only removes its title bar.
//! winit's undecorated windows have no frame at all, and the page views would cover every edge.

use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_TIMEOUT, WPARAM};
use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, SetCurrentProcessExplicitAppUserModelID, SetWindowSubclass,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, DefWindowProcW, GetCursorPos, GetWindowLongPtrW, GetWindowRect, IsZoomed, MessageBoxW,
    SetWindowPos, ShowWindow, GWL_STYLE, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_YESNO,
    NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER, SM_CYSIZEFRAME,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE, WA_ACTIVE, WM_ACTIVATE,
    WM_NCCALCSIZE, WS_THICKFRAME,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

type Callback = Box<dyn Fn()>;

pub fn hwnd(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// `on_activate` runs when the window becomes active without a mouse click (Alt+Tab, taskbar).
pub fn install(window: &Window, on_activate: impl Fn() + 'static) {
    let Some(hwnd) = hwnd(window) else { return };
    // Lives as long as the process, like the window itself.
    let data = Box::into_raw(Box::new(Box::new(on_activate) as Callback));
    unsafe {
        SetWindowSubclass(hwnd, Some(frame_proc), 1, data as usize);
        SetWindowPos(
            hwnd, 0, 0, 0, 0, 0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

unsafe extern "system" fn frame_proc(
    hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, data: usize,
) -> LRESULT {
    match msg {
        // Fullscreen windows have no thick frame; winit handles those.
        WM_NCCALCSIZE
            if wparam != 0 && GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME != 0 =>
        {
            let params = lparam as *mut NCCALCSIZE_PARAMS;
            let top = (*params).rgrc[0].top;
            DefWindowProcW(hwnd, msg, wparam, lparam);
            // A maximized window reaches past the screen by the width of its frame.
            let hidden = if IsZoomed(hwnd) != 0 {
                let dpi = GetDpiForWindow(hwnd);
                GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi)
                    + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
            } else {
                0
            };
            (*params).rgrc[0].top = top + hidden;
            0
        }
        WM_ACTIVATE => {
            let result = DefSubclassProc(hwnd, msg, wparam, lparam);
            if (wparam & 0xffff) as u32 == WA_ACTIVE {
                (*(data as *const Callback))();
            }
            result
        }
        _ => DefSubclassProc(hwnd, msg, wparam, lparam),
    }
}

/// Windows only lets a program come to the front if the active one agrees.
pub fn allow_foreground(pid: u32) {
    unsafe { AllowSetForegroundWindow(pid) };
}

/// True while the left mouse button is held down.
pub fn mouse_down() -> bool {
    unsafe { (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0 }
}

/// Moves the window with the mouse until the left button is released. Tern follows the cursor
/// itself (cursor deltas + SetWindowPos) instead of asking Windows or winit to start a move
/// loop: winit's drag_window keeps a one-shot flag that gets stuck forever when a laggy click
/// releases the button before the loop starts, and the OS loop did not start reliably from our
/// own message handler either. A maximized window is restored first, the same spot of it staying
/// under the cursor. The call returns when the drag ends, so the veil can be shown throughout.
pub fn drag_window(window: &Window) {
    let Some(hwnd) = hwnd(window) else { return };
    if !mouse_down() {
        return;
    }
    unsafe {
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        let mut frame: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut frame);
        let (mut left, mut top) = (frame.left, frame.top);
        if IsZoomed(hwnd) != 0 {
            let across = (cursor.x - frame.left) as f64 / (frame.right - frame.left).max(1) as f64;
            let down = (cursor.y - frame.top) as f64 / (frame.bottom - frame.top).max(1) as f64;
            ShowWindow(hwnd, SW_RESTORE);
            GetWindowRect(hwnd, &mut frame);
            let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
            left = cursor.x - (across * width as f64).round() as i32;
            top = cursor.y - (down * height as f64).round() as i32;
            SetWindowPos(hwnd, 0, left, top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let mut last = cursor;
        while mouse_down() {
            let mut now = POINT { x: 0, y: 0 };
            GetCursorPos(&mut now);
            if now.x != last.x || now.y != last.y {
                left += now.x - last.x;
                top += now.y - last.y;
                last = now;
                SetWindowPos(hwnd, 0, left, top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

/// Resizes the window with the mouse along an edge ("nw", "ne", "w", "e", "s", "sw", "se", "n")
/// until the button is released. Never below 480 x 320.
pub fn resize_window(window: &Window, edge: &str) {
    let Some(hwnd) = hwnd(window) else { return };
    if !mouse_down() || unsafe { IsZoomed(hwnd) } != 0 {
        return;
    }
    let (west, east, north, south) = (
        edge.contains('w'),
        edge.contains('e'),
        edge.contains('n') || edge.is_empty(),
        edge.contains('s'),
    );
    unsafe {
        let mut last = POINT { x: 0, y: 0 };
        GetCursorPos(&mut last);
        let mut frame: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut frame);
        let (mut left, mut top, mut right, mut bottom) = (frame.left, frame.top, frame.right, frame.bottom);
        while mouse_down() {
            let mut now = POINT { x: 0, y: 0 };
            GetCursorPos(&mut now);
            let (dx, dy) = (now.x - last.x, now.y - last.y);
            if dx != 0 || dy != 0 {
                last = now;
                if west {
                    left = (left + dx).min(right - 480);
                }
                if east {
                    right = (right + dx).max(left + 480);
                }
                if north {
                    top = (top + dy).min(bottom - 320);
                }
                if south {
                    bottom = (bottom + dy).max(top + 320);
                }
                SetWindowPos(
                    hwnd,
                    0,
                    left,
                    top,
                    right - left,
                    bottom - top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

/// Silent Tern gets its own button instead of joining the normal one.
pub fn use_own_taskbar_button(id: &str) {
    let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
    unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
}

pub fn process_runs(pid: u32) -> bool {
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process == 0 {
            return false;
        }
        let runs = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        CloseHandle(process);
        runs
    }
}

fn message_box(owner: HWND, text: &str, style: u32) -> i32 {
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    unsafe { MessageBoxW(owner, wide(text).as_ptr(), wide("Tern").as_ptr(), style) }
}

pub fn info_box(owner: HWND, text: &str) {
    message_box(owner, text, MB_ICONINFORMATION);
}

/// A yes/no question; "No" is preselected.
pub fn confirm_box(owner: HWND, text: &str) -> bool {
    message_box(owner, text, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES
}

/// There is no console, so a failed start has to be shown in a window.
pub fn error_box(text: &str) {
    message_box(0, text, MB_ICONERROR);
}
