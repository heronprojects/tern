//! Keeps the native window frame (resize borders, shadow, snapping) and only removes its title bar.
//! winit's undecorated windows have no frame at all, and the page views would cover every edge.

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WAIT_TIMEOUT, WPARAM};
use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, SetCurrentProcessExplicitAppUserModelID, SetWindowSubclass,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, DefWindowProcW, GetCursorPos, GetWindowLongPtrW, IsZoomed, MessageBoxW, SendMessageW,
    SetWindowPos, GWL_STYLE, HTCAPTION, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT,
    HTTOPRIGHT, MB_ICONERROR, NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER, SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WA_ACTIVE, WM_ACTIVATE, WM_NCCALCSIZE, WM_NCLBUTTONDOWN, WS_THICKFRAME,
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

/// The Windows border hit code for a resize edge ("nw", "ne", "w", "e", "s", "sw", "se", else north).
pub fn border_hit(edge: &str) -> usize {
    (match edge {
        "nw" => HTTOPLEFT,
        "ne" => HTTOPRIGHT,
        "w" => HTLEFT,
        "e" => HTRIGHT,
        "s" => HTBOTTOM,
        "sw" => HTBOTTOMLEFT,
        "se" => HTBOTTOMRIGHT,
        _ => HTTOP,
    }) as usize
}

/// Moves the window with the mouse until the button is released, or resizes it when `border` is
/// a border hit code. Sends WM_NCLBUTTONDOWN straight to Windows, which runs its own move or
/// resize loop. winit's `drag_window` / `drag_resize_window` are not used: they keep a one-shot
/// "dragging" flag that only clears when such a loop ends, so one laggy click whose button was
/// already released leaves the window impossible to drag for the rest of the run. The check
/// below also stops a late "drag" message from moving the window after the button is gone.
pub fn drag_or_resize(window: &Window, border: Option<usize>) {
    let Some(hwnd) = hwnd(window) else { return };
    if !mouse_down() {
        return;
    }
    unsafe {
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        let lparam = (((point.y as u16 as usize) << 16) | (point.x as u16 as usize)) as LPARAM;
        let hit = border.unwrap_or(HTCAPTION as usize) as WPARAM;
        SendMessageW(hwnd, WM_NCLBUTTONDOWN, hit, lparam);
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

/// There is no console, so a failed start has to be shown in a window.
pub fn error_box(text: &str) {
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    unsafe { MessageBoxW(0, wide(text).as_ptr(), wide("Tern").as_ptr(), MB_ICONERROR) };
}
