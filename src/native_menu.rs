//! Native popup menus.
//!
//! Page content lives in separate WebView2 child windows that cover everything below the
//! toolbar, so an HTML menu drawn in the chrome view would be clipped by the page. A native
//! Win32 popup menu floats above all child windows and also follows the light/dark theme.

use winit::window::Window;

pub enum Entry<'a> {
    /// Command id (non-zero), label, enabled.
    Item(u32, &'a str, bool),
    Separator,
    /// Text only.
    Label(String),
    /// Command id, label, checked.
    Check(u32, String, bool),
    Sub(String, Vec<Entry<'a>>),
}

/// Fills a menu. Submenus are destroyed together with it.
unsafe fn fill(menu: isize, entries: &[Entry<'_>]) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    };
    // A single & would underline the next letter.
    let wide = |label: &str| label.replace('&', "&&").encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    for entry in entries {
        match entry {
            Entry::Item(id, label, enabled) => {
                let flags = if *enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
                AppendMenuW(menu, flags, *id as usize, wide(label).as_ptr());
            }
            Entry::Separator => {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            }
            Entry::Label(label) => {
                AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, wide(label).as_ptr());
            }
            Entry::Check(id, label, checked) => {
                let flags = if *checked { MF_STRING | MF_CHECKED } else { MF_STRING };
                AppendMenuW(menu, flags, *id as usize, wide(label).as_ptr());
            }
            Entry::Sub(label, entries) => {
                let sub = CreatePopupMenu();
                if sub != 0 {
                    fill(sub, entries);
                    AppendMenuW(menu, MF_POPUP, sub as usize, wide(label).as_ptr());
                }
            }
        }
    }
}

#[cfg(windows)]
pub fn popup(window: &Window, dark: bool, entries: &[Entry<'_>]) -> Option<u32> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow, TrackPopupMenu, TPM_LEFTALIGN,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, TPM_TOPALIGN, WM_NULL,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let hwnd = match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => handle.hwnd.get(),
        _ => return None,
    };

    apply_menu_theme(hwnd, dark);

    unsafe {
        let menu = CreatePopupMenu();
        if menu == 0 {
            return None;
        }
        fill(menu, entries);
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        // Required so the menu closes when the user clicks elsewhere.
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_TOPALIGN,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        if chosen > 0 {
            Some(chosen as u32)
        } else {
            None
        }
    }
}

/// Uses the (undocumented but stable since Windows 10 1903) uxtheme exports that Explorer,
/// Notepad and most native apps use to get dark popup menus. Missing exports are ignored.
#[cfg(windows)]
fn apply_menu_theme(hwnd: isize, dark: bool) {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type AllowDarkModeForWindow = unsafe extern "system" fn(isize, i32) -> i32;
    type FlushMenuThemes = unsafe extern "system" fn();

    unsafe {
        let name: Vec<u16> = "uxtheme.dll\0".encode_utf16().collect();
        let lib = LoadLibraryW(name.as_ptr());
        if lib == 0 {
            return;
        }
        let ordinal = |n: usize| GetProcAddress(lib, n as *const u8);
        if let Some(f) = ordinal(135) {
            let set_mode: SetPreferredAppMode = std::mem::transmute(f);
            // 2 = ForceDark, 3 = ForceLight
            set_mode(if dark { 2 } else { 3 });
        }
        if let Some(f) = ordinal(133) {
            let allow: AllowDarkModeForWindow = std::mem::transmute(f);
            allow(hwnd, dark as i32);
        }
        if let Some(f) = ordinal(136) {
            let flush: FlushMenuThemes = std::mem::transmute(f);
            flush();
        }
    }
}

#[cfg(not(windows))]
pub fn popup(_window: &Window, _dark: bool, _entries: &[Entry<'_>]) -> Option<u32> {
    None
}
