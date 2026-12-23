//! WebView2 features that wry does not wrap. The browser engine reports address, history, sound,
//! favicon, fullscreen, zoom and shortcuts itself, so pages need no polling scripts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, CallDevToolsProtocolMethodCompletedHandler,
    DevToolsProtocolEventReceivedEventHandler, GetCookiesCompletedHandler, ContainsFullScreenElementChangedEventHandler,
    FaviconChangedEventHandler, HistoryChangedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler, SourceChangedEventHandler,
    GetProcessExtendedInfosCompletedHandler, NewWindowRequestedEventHandler, TrySuspendCompletedHandler,
    ZoomFactorChangedEventHandler,
};
use serde_json::{json, Value};
use windows_core::{Interface, BOOL, HSTRING, PWSTR};
use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_MENU, VK_RMENU, VK_SHIFT,
};
use wry::{WebView, WebViewExtWindows};

use crate::downloads::Notice;
use crate::memory::EngineProcess;
use crate::persona::Persona;

#[derive(Debug)]
pub enum ViewEvent {
    /// Silent Tern: the time zone is in place, pages may load now.
    Prepared,
    /// Silent Tern: a page wanted this plain http address.
    Http(String),
    Url(String),
    History { back: bool, forward: bool },
    Audio(bool),
    Favicon(String),
    Fullscreen(bool),
    Zoom(f64),
    Download(Notice),
    /// A page wants something the user has not decided yet.
    Permission { request: u64, origin: String, kind: &'static str },
    /// A page opens a window; `by_user` after a click or key press.
    NewWindow { url: String, by_user: bool },
    Action(String),
}

/// Shortcut ("ctrl+t") to action, shared by all tabs.
pub type Keymap = Rc<RefCell<HashMap<String, String>>>;

pub fn attach(
    view: &WebView,
    keymap: Keymap,
    emit: impl Fn(ViewEvent) + Clone + 'static,
) -> windows_core::Result<()> {
    let webview = view.webview();
    let controller = view.controller();
    let mut token = 0i64;
    unsafe {
        let send = emit.clone();
        webview.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |view, _| {
                if let Some(view) = view {
                    let mut url = PWSTR::null();
                    view.Source(&mut url)?;
                    send(ViewEvent::Url(take_pwstr(url)));
                }
                Ok(())
            })),
            &mut token,
        )?;

        let send = emit.clone();
        webview.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |view, _| {
                if let Some(view) = view {
                    let (mut back, mut forward) = (BOOL(0), BOOL(0));
                    view.CanGoBack(&mut back)?;
                    view.CanGoForward(&mut forward)?;
                    send(ViewEvent::History {
                        back: back.as_bool(),
                        forward: forward.as_bool(),
                    });
                }
                Ok(())
            })),
            &mut token,
        )?;

        let send = emit.clone();
        webview.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |view, _| {
                if let Some(view) = view {
                    let mut on = BOOL(0);
                    view.ContainsFullScreenElement(&mut on)?;
                    send(ViewEvent::Fullscreen(on.as_bool()));
                }
                Ok(())
            })),
            &mut token,
        )?;

        let send = emit.clone();
        controller.add_ZoomFactorChanged(
            &ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
                if let Some(controller) = controller {
                    let mut zoom = 1.0;
                    controller.ZoomFactor(&mut zoom)?;
                    send(ViewEvent::Zoom(zoom));
                }
                Ok(())
            })),
            &mut token,
        )?;

        // Works in every frame and before the page sees the key.
        let send = emit.clone();
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                {
                    return Ok(());
                }
                let mut key = 0;
                args.VirtualKey(&mut key)?;
                let action = combo(key).and_then(|combo| keymap.borrow().get(&combo).cloned());
                if let Some(action) = action {
                    args.SetHandled(true)?;
                    send(ViewEvent::Action(action));
                }
                Ok(())
            })),
            &mut token,
        )?;

        // Newer interfaces: skip quietly on an old WebView2 Runtime.
        if let Ok(webview) = webview.cast::<ICoreWebView2_8>() {
            let send = emit.clone();
            webview.add_IsDocumentPlayingAudioChanged(
                &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |view, _| {
                    if let Some(view) = view.and_then(|v| v.cast::<ICoreWebView2_8>().ok()) {
                        let mut on = BOOL(0);
                        view.IsDocumentPlayingAudio(&mut on)?;
                        send(ViewEvent::Audio(on.as_bool()));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        if let Ok(webview) = webview.cast::<ICoreWebView2_15>() {
            webview.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |view, _| {
                    if let Some(view) = view.and_then(|v| v.cast::<ICoreWebView2_15>().ok()) {
                        let mut url = PWSTR::null();
                        view.FaviconUri(&mut url)?;
                        emit(ViewEvent::Favicon(take_pwstr(url)));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
    }
    Ok(())
}

/// The pressed shortcut as written in the settings, for example "ctrl+shift+t".
fn combo(key: u32) -> Option<String> {
    let down = |vk: u16| unsafe { GetKeyState(vk as i32) } < 0;
    // AltGr types characters such as @ and must never trigger a shortcut.
    if down(VK_RMENU) && down(VK_CONTROL) {
        return None;
    }
    let (ctrl, alt, shift) = (down(VK_CONTROL), down(VK_MENU), down(VK_SHIFT));
    let name = match key {
        0x30..=0x39 | 0x41..=0x5A => (key as u8 as char).to_ascii_lowercase().to_string(),
        0x60..=0x69 => (key - 0x60).to_string(),
        0x70..=0x87 => format!("f{}", key - 0x6F),
        0x09 => "tab".into(),
        0x21 => "pageup".into(),
        0x22 => "pagedown".into(),
        0x23 => "end".into(),
        0x24 => "home".into(),
        0x25 => "left".into(),
        0x26 => "up".into(),
        0x27 => "right".into(),
        0x28 => "down".into(),
        0xBB | 0x6B => "plus".into(),
        0xBD | 0x6D => "minus".into(),
        _ => return None,
    };
    // Editing keys stay with the page.
    if ctrl && !alt && !shift && matches!(name.as_str(), "a" | "c" | "v" | "x" | "y" | "z") {
        return None;
    }
    let mut out = String::new();
    for (on, prefix) in [
        (ctrl, "ctrl+"),
        (alt, "alt+"),
        (shift && name != "plus" && name != "minus", "shift+"),
    ] {
        if on {
            out.push_str(prefix);
        }
    }
    Some(out + &name)
}

/// Reports every window a page wants to open. wry itself refuses them all and does not tell
/// whether the user clicked, so the decision is made from this event.
pub fn attach_new_window(webview: &ICoreWebView2, emit: impl Fn(ViewEvent) + 'static) -> windows_core::Result<()> {
    let mut token = 0i64;
    unsafe {
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut by_user = BOOL(0);
                args.IsUserInitiated(&mut by_user)?;
                let mut url = PWSTR::null();
                args.Uri(&mut url)?;
                emit(ViewEvent::NewWindow { url: take_pwstr(url), by_user: by_user.as_bool() });
                Ok(())
            })),
            &mut token,
        )
    }
}

/// The engine's own task manager: every tab, frame and service with its memory and CPU use.
pub fn open_task_manager(view: &WebView) -> windows_core::Result<()> {
    unsafe { view.webview().cast::<ICoreWebView2_6>()?.OpenTaskManagerWindow() }
}

/// Calls a DevTools protocol method; `done` gets the answer as JSON, empty after an error.
pub fn call_devtools(webview: &ICoreWebView2, method: &str, params: &Value, done: impl FnOnce(String) + 'static) {
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, answer| {
        done(answer);
        Ok(())
    }));
    let (method, params) = (HSTRING::from(method), HSTRING::from(params.to_string()));
    if let Err(err) = unsafe { webview.CallDevToolsProtocolMethod(&method, &params, &handler) } {
        eprintln!("tern: devtools call error: {err}");
    }
}

/// Opens the WebView2 developer tools for a tab.
pub fn open_devtools(view: &WebView) {
    if let Err(err) = unsafe { view.webview().OpenDevToolsWindow() } {
        eprintln!("tern: devtools error: {err}");
    }
}

/// Lets the CSS property app-region mark the title bar, so Windows itself moves the window.
/// Takes effect with the next page load.
pub fn enable_drag_regions(view: &WebView) {
    unsafe {
        if let Ok(settings) = view.webview().Settings().and_then(|s| s.cast::<ICoreWebView2Settings9>()) {
            let _ = settings.SetIsNonClientRegionSupportEnabled(true);
        }
    }
}

/// Login cookies without an end date vanish when the browser closes. Tern brings the tabs back, so
/// they get 30 more days, like in other browsers that restore the last session.
pub fn keep_session_cookies(view: &WebView, done: impl FnOnce() + 'static) -> windows_core::Result<()> {
    unsafe {
        let manager = view.webview().cast::<ICoreWebView2_2>()?.CookieManager()?;
        let keeper = manager.clone();
        manager.GetCookies(
            &HSTRING::new(),
            &GetCookiesCompletedHandler::create(Box::new(move |_, list| {
                let expires = crate::config::unix_now() as f64 + 30.0 * 86_400.0;
                let mut count = 0;
                if let Some(list) = &list {
                    list.Count(&mut count)?;
                }
                for cookie in (0..count).filter_map(|i| list.as_ref()?.GetValueAtIndex(i).ok()) {
                    let mut session = BOOL(0);
                    cookie.IsSession(&mut session)?;
                    if session.as_bool() && cookie.SetExpires(expires).is_ok() {
                        let _ = keeper.AddOrUpdateCookie(&cookie);
                    }
                }
                done();
                Ok(())
            })),
        )
    }
}

fn devtools(
    webview: &ICoreWebView2,
    session: &str,
    method: &str,
    params: &Value,
    done: impl FnOnce() + 'static,
) -> windows_core::Result<()> {
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, _| {
        done();
        Ok(())
    }));
    let (method, params) = (HSTRING::from(method), HSTRING::from(params.to_string()));
    unsafe {
        if session.is_empty() {
            webview.CallDevToolsProtocolMethod(&method, &params, &handler)
        } else {
            webview.cast::<ICoreWebView2_11>()?.CallDevToolsProtocolMethodForSession(
                &HSTRING::from(session),
                &method,
                &params,
                &handler,
            )
        }
    }
}

/// Gives this view Silent Tern's time zone and closes the ways around the proxy. Frames and
/// workers run as separate targets: each one is stopped before its first script, gets the same
/// time zone and may continue then.
pub fn prepare(view: &WebView, persona: Rc<Persona>, done: impl FnOnce() + 'static) -> windows_core::Result<()> {
    let attach = json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true });
    let webview = view.webview();
    let mut token = 0i64;
    unsafe {
        let receiver = webview.GetDevToolsProtocolEventReceiver(&HSTRING::from("Target.attachedToTarget"))?;
        let (attach, persona) = (attach.clone(), persona.clone());
        receiver.add_DevToolsProtocolEventReceived(
            &DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |webview, args| {
                let (Some(webview), Some(args)) = (webview, args) else { return Ok(()) };
                let mut text = PWSTR::null();
                args.ParameterObjectAsJson(&mut text)?;
                let event: Value = serde_json::from_str(&take_pwstr(text)).unwrap_or_default();
                let session = event["sessionId"].as_str().unwrap_or("");
                if session.is_empty() {
                    return Ok(());
                }
                let call = |method: &str, params: &Value| {
                    let _ = devtools(&webview, session, method, params, || ());
                };
                for (method, params) in persona.overrides() {
                    call(method, &params);
                }
                call("Target.setAutoAttach", &attach);
                if event["targetInfo"]["type"].as_str().is_some_and(|kind| kind.contains("worker")) {
                    call("Runtime.evaluate", &json!({ "expression": persona.script() }));
                }
                call("Runtime.runIfWaitingForDebugger", &json!({}));
                Ok(())
            })),
            &mut token,
        )?;
    }
    for (method, params) in persona.overrides() {
        devtools(&webview, "", method, &params, || ())?;
    }
    // Calls are answered in order, so everything is in place after the last one.
    devtools(&webview, "", "Target.setAutoAttach", &attach, done)
}

pub fn set_muted(view: &WebView, muted: bool) {
    if let Ok(webview) = view.webview().cast::<ICoreWebView2_8>() {
        let _ = unsafe { webview.SetIsMuted(muted) };
    }
}

pub fn stop(view: &WebView) {
    let _ = unsafe { view.webview().Stop() };
}

/// Cuts `top` physical pixels off the view so the suggestion list below it becomes visible.
/// The page keeps its size, so it does not have to lay out again.
pub fn clip_top(view: &WebView, top: i32) {
    let hwnd = view.hwnd().0 as isize;
    unsafe {
        let region = if top > 0 { CreateRectRgn(0, top, 32_000, 32_000) } else { 0 };
        SetWindowRgn(hwnd, region, 1);
    }
}

/// Brings a page view above the other page views of the window (the chrome stays at the bottom).
pub fn raise(view: &WebView) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE};
    let hwnd = view.hwnd().0 as isize;
    unsafe {
        // hWndInsertAfter = NULL (HWND_TOP), same size and place, without activating it.
        SetWindowPos(hwnd, 0, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
    }
}

/// Moves a page view to (x, y) in physical pixels without touching its size, stacking order or
/// the WebView2 controller. Wry's `set_bounds` re-sends the bounds to the controller and forces
/// a region redraw; doing only the window move per frame keeps a sliding page from flickering.
pub fn move_view(view: &WebView, x: i32, y: i32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER};
    let hwnd = view.hwnd().0 as isize;
    unsafe {
        SetWindowPos(hwnd, 0, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Turns the WebView2 controller on for good while its window stays hidden. Tab views are then
/// shown and hidden through the window only (`show`), never through wry's `set_visible`: that
/// toggles the controller's own visibility, which makes a page re-show late and flash at the
/// edge it slides in from.
pub fn enable_controller(view: &WebView) {
    let _ = unsafe { view.controller().SetIsVisible(true) };
}

/// Tells the engine that nobody sees this view. It stops drawing and may let go of memory. The
/// page itself sees the same as in a background tab of any browser.
pub fn hide_controller(view: &WebView) {
    let _ = unsafe { view.controller().SetIsVisible(false) };
}

/// Freezes the page of a hidden view, like a sleeping tab in Edge: nothing in it is lost, and
/// `enable_controller` wakes it up. The engine refuses while a page is busy, for example with
/// sound, a call or an unfinished database write; `done` tells whether it agreed.
pub fn sleep(view: &WebView, done: impl FnOnce(bool) + 'static) {
    hide_controller(view);
    let Ok(webview) = view.webview().cast::<ICoreWebView2_3>() else {
        // A WebView2 Runtime without this feature: hidden is all there is.
        return done(true);
    };
    let handler = TrySuspendCompletedHandler::create(Box::new(move |result, agreed| {
        done(result.is_ok() && agreed);
        Ok(())
    }));
    if let Err(err) = unsafe { webview.TrySuspend(&handler) } {
        eprintln!("tern: sleep error: {err}");
    }
}

/// The Back/Forward list of the view as JSON, empty if it cannot be read.
pub fn navigation_history(view: &WebView, done: impl FnOnce(String) + 'static) {
    call_devtools(&view.webview(), "Page.getNavigationHistory", &json!({}), done);
}

fn describe_process(info: &ICoreWebView2ProcessInfo) -> windows_core::Result<EngineProcess> {
    let (mut pid, mut kind) = (0, COREWEBVIEW2_PROCESS_KIND::default());
    unsafe {
        info.ProcessId(&mut pid)?;
        info.Kind(&mut kind)?;
    }
    let kind = match kind {
        COREWEBVIEW2_PROCESS_KIND_BROWSER => "Engine core",
        COREWEBVIEW2_PROCESS_KIND_RENDERER => "Web pages",
        COREWEBVIEW2_PROCESS_KIND_GPU => "Graphics",
        COREWEBVIEW2_PROCESS_KIND_UTILITY => "Engine services (network, storage, audio)",
        _ => "Other engine process",
    };
    Ok(EngineProcess { pid: pid as u32, kind, pages: Vec::new() })
}

/// All processes of the engine behind `view`, with the pages in them if the runtime knows.
pub fn processes(view: &WebView, done: impl FnOnce(Vec<EngineProcess>) + 'static) -> windows_core::Result<()> {
    let env = view.environment();
    unsafe {
        let Ok(env13) = env.cast::<ICoreWebView2Environment13>() else {
            let list = env.cast::<ICoreWebView2Environment8>()?.GetProcessInfos()?;
            let mut count = 0;
            list.Count(&mut count)?;
            done((0..count).filter_map(|i| describe_process(&list.GetValueAtIndex(i).ok()?).ok()).collect());
            return Ok(());
        };
        env13.GetProcessExtendedInfos(&GetProcessExtendedInfosCompletedHandler::create(Box::new(move |_, list| {
            let mut found = Vec::new();
            let mut count = 0;
            if let Some(list) = &list {
                list.Count(&mut count)?;
            }
            for info in (0..count).filter_map(|i| list.as_ref()?.GetValueAtIndex(i).ok()) {
                let mut process = describe_process(&info.ProcessInfo()?)?;
                let frames = info.AssociatedFrameInfos()?.GetIterator()?;
                let mut more = BOOL(0);
                frames.HasCurrent(&mut more)?;
                while more.as_bool() {
                    let mut url = PWSTR::null();
                    frames.GetCurrent()?.Source(&mut url)?;
                    process.pages.push(take_pwstr(url));
                    frames.MoveNext(&mut more)?;
                }
                found.push(process);
            }
            done(found);
            Ok(())
        })))
    }
}

/// Shows or hides a page view through its window only (no controller visibility change).
pub fn show(view: &WebView, visible: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE, SW_SHOWNOACTIVATE};
    let hwnd = view.hwnd().0 as isize;
    unsafe {
        ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}

