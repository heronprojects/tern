//! Download manager. The engine does the transfer; Tern decides where the file goes, keeps the
//! list and controls running downloads. Files are only ever opened when the user asks for it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{take_pwstr, DownloadStartingEventHandler, StateChangedEventHandler};
use windows_core::{Interface, BOOL, HSTRING, PWSTR};
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, BFFM_INITIALIZED, BFFM_SETSELECTIONW, BIF_EDITBOX, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, SW_SHOWNORMAL};

use crate::config::{load_json, save_json, unix_now};

pub const DEFAULT_DIR: &str = r"C:\Download";
const MAX_ENTRIES: usize = 500;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub id: u64,
    pub url: String,
    pub path: String,
    /// 0 = the server did not say.
    pub total: i64,
    pub received: i64,
    /// "active", "paused", "done", "cancelled" or "failed"
    pub state: String,
    /// Why it failed.
    pub detail: String,
    pub started: u64,
    pub finished: u64,
}

struct Running {
    tab: u64,
    operation: ICoreWebView2DownloadOperation,
}

/// A download that cannot be saved until the user picks another folder.
struct Stuck {
    tab: u64,
    name: String,
    args: ICoreWebView2DownloadStartingEventArgs,
    deferral: ICoreWebView2Deferral,
}

#[derive(Default)]
pub struct Hub {
    pub dir: PathBuf,
    /// Silent Tern refuses downloads unless its settings allow them.
    pub allowed: bool,
    pub entries: Vec<Entry>,
    running: HashMap<u64, Running>,
    stuck: HashMap<u64, Stuck>,
    next: u64,
}

pub type SharedHub = Rc<RefCell<Hub>>;

/// What the browser window has to know.
#[derive(Debug)]
pub enum Notice {
    Started(u64),
    Changed(u64),
    Refused,
    /// The folder cannot be used: number of the waiting download, and why.
    NoFolder(u64, String),
}

fn file(dir: &Path) -> PathBuf {
    dir.join("downloads.json")
}

impl Hub {
    /// `profile` is where the list is kept, `dir` where files go.
    pub fn load(profile: &Path, dir: &str) -> Self {
        let mut entries: Vec<Entry> = load_json(&file(profile));
        for entry in entries.iter_mut().filter(|entry| matches!(entry.state.as_str(), "active" | "paused")) {
            entry.state = "failed".into();
            entry.detail = "Tern was closed before it was finished".into();
        }
        let next = entries.iter().map(|entry| entry.id).max().unwrap_or(0);
        Self { dir: dir.into(), allowed: true, entries, next, ..Self::default() }
    }

    pub fn store(&self, profile: &Path) -> Result<(), String> {
        save_json(&file(profile), &self.entries)
    }

    pub fn entry(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    fn unfinished(&self, id: u64) -> bool {
        self.entry(id).is_some_and(|entry| matches!(entry.state.as_str(), "active" | "paused"))
    }

    /// Unfinished downloads that belong to a tab; its page view must stay until they are done.
    pub fn active_in(&self, tab: u64) -> usize {
        self.running.iter().filter(|(id, item)| item.tab == tab && self.unfinished(**id)).count()
            + self.stuck.values().filter(|item| item.tab == tab).count()
    }

    pub fn active(&self) -> usize {
        self.running.keys().filter(|id| self.unfinished(**id)).count()
    }

    /// Reads how far the running downloads are.
    fn measure(&mut self) {
        for (id, item) in &self.running {
            let (mut received, mut total) = (0i64, 0i64);
            unsafe {
                let _ = item.operation.BytesReceived(&mut received);
                let _ = item.operation.TotalBytesToReceive(&mut total);
            }
            if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == *id) {
                entry.received = received;
                entry.total = total.max(0);
            }
        }
    }

    /// The list for tern://downloads, newest first.
    pub fn json(&mut self) -> Value {
        self.measure();
        let rows: Vec<Value> = self
            .entries
            .iter()
            .rev()
            .map(|entry| {
                let path = Path::new(&entry.path);
                let resumable = self.running.get(&entry.id).is_some_and(|item| {
                    let mut can = BOOL(0);
                    unsafe { item.operation.CanResume(&mut can) }.is_ok() && can.as_bool()
                });
                json!({
                    "id": entry.id,
                    "url": entry.url,
                    "name": path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default(),
                    "folder": path.parent().map(|dir| dir.to_string_lossy()).unwrap_or_default(),
                    "total": entry.total,
                    "received": entry.received,
                    "state": entry.state,
                    "detail": entry.detail,
                    "started": entry.started,
                    "finished": entry.finished,
                    "resumable": resumable,
                    "exists": entry.state == "done" && path.is_file(),
                    "program": is_program(path),
                })
            })
            .collect();
        json!({ "items": rows, "dir": self.dir.to_string_lossy() })
    }

    pub fn remove(&mut self, id: u64) {
        if !self.unfinished(id) {
            self.running.remove(&id);
            self.entries.retain(|entry| entry.id != id);
        }
    }

    /// Clears the list. Running downloads and all files stay.
    pub fn clear(&mut self) {
        let done: Vec<u64> = self.entries.iter().map(|entry| entry.id).filter(|id| !self.unfinished(*id)).collect();
        for id in done {
            self.remove(id);
        }
    }

    /// `name`, or `name (1)` and so on if that file exists or is being written right now.
    fn free_path(&self, name: &str) -> PathBuf {
        let name = Path::new(name).file_name().map_or("download".into(), |name| name.to_string_lossy().into_owned());
        let (stem, ext) = match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
            _ => (name.clone(), String::new()),
        };
        let taken = |path: &Path| {
            path.exists()
                || self.entries.iter().any(|entry| {
                    matches!(entry.state.as_str(), "active" | "paused") && Path::new(&entry.path) == path
                })
        };
        let mut path = self.dir.join(&name);
        let mut number = 0;
        while taken(&path) {
            number += 1;
            path = self.dir.join(format!("{stem} ({number}){ext}"));
        }
        path
    }
}

/// Makes sure files can be written to the folder. Creates it if it is missing.
pub fn check_folder(dir: &Path) -> Result<(), String> {
    let name = dir.display();
    if !dir.is_absolute() {
        return Err(format!("{name} is not a full folder path"));
    }
    std::fs::create_dir_all(dir).map_err(|err| match err.kind() {
        io::ErrorKind::PermissionDenied => format!("Windows does not allow Tern to create {name}"),
        io::ErrorKind::NotFound => format!("{name} does not exist and its drive cannot be found"),
        _ => format!("{name} cannot be used ({err})"),
    })?;
    let probe = dir.join(format!(".tern-{:x}.tmp", crate::tools::random_u64()));
    std::fs::File::create_new(&probe).map_err(|_| format!("Tern is not allowed to save files in {name}"))?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

fn text(read: impl FnOnce(*mut PWSTR) -> windows_core::Result<()>) -> windows_core::Result<String> {
    let mut value = PWSTR::null();
    read(&mut value)?;
    Ok(take_pwstr(value))
}

/// Takes over the downloads of a view. Without a hub (command line mode) they are refused.
pub fn attach(
    webview: &ICoreWebView2,
    tab: u64,
    hub: Option<SharedHub>,
    emit: impl Fn(Notice) + Clone + 'static,
) -> windows_core::Result<()> {
    let mut token = 0i64;
    unsafe {
        webview.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                // Tern shows downloads itself.
                args.SetHandled(true)?;
                let Some(hub) = &hub else { return args.SetCancel(true) };
                if !hub.borrow().allowed {
                    emit(Notice::Refused);
                    return args.SetCancel(true);
                }
                let suggested = text(|value| args.ResultFilePath(value))?;
                let name = Path::new(&suggested).file_name().unwrap_or_default().to_string_lossy().into_owned();
                let dir = hub.borrow().dir.clone();
                match check_folder(&dir) {
                    Ok(()) => begin(hub, tab, &name, &args, emit.clone()),
                    Err(problem) => {
                        let deferral = args.GetDeferral()?;
                        let id = {
                            let mut hub = hub.borrow_mut();
                            hub.next += 1;
                            let id = hub.next;
                            hub.stuck.insert(id, Stuck { tab, name, args, deferral });
                            id
                        };
                        emit(Notice::NoFolder(id, problem));
                        Ok(())
                    }
                }
            })),
            &mut token,
        )
    }
}

fn begin(
    hub: &SharedHub,
    tab: u64,
    name: &str,
    args: &ICoreWebView2DownloadStartingEventArgs,
    emit: impl Fn(Notice) + 'static,
) -> windows_core::Result<()> {
    let path = hub.borrow().free_path(name);
    let operation = unsafe {
        args.SetResultFilePath(&HSTRING::from(path.as_path()))?;
        args.DownloadOperation()?
    };
    let url = text(|value| unsafe { operation.Uri(value) }).unwrap_or_default();
    let id = {
        let mut hub = hub.borrow_mut();
        hub.next += 1;
        let id = hub.next;
        hub.entries.push(Entry {
            id,
            // Pages can put a whole file into a data: address.
            url: url.chars().take(2000).collect(),
            path: path.to_string_lossy().into_owned(),
            state: "active".into(),
            started: unix_now(),
            ..Entry::default()
        });
        let extra = hub.entries.len().saturating_sub(MAX_ENTRIES);
        let old: Vec<u64> = hub.entries.iter().take(extra).map(|entry| entry.id).collect();
        for id in old {
            hub.remove(id);
        }
        hub.running.insert(id, Running { tab, operation: operation.clone() });
        id
    };
    emit(Notice::Started(id));
    let shared = hub.clone();
    let mut token = 0i64;
    unsafe {
        operation.add_StateChanged(
            &StateChangedEventHandler::create(Box::new(move |operation, _| {
                if let Some(operation) = operation {
                    on_state(&shared, id, &operation)?;
                    emit(Notice::Changed(id));
                }
                Ok(())
            })),
            &mut token,
        )
    }
}

fn on_state(hub: &SharedHub, id: u64, operation: &ICoreWebView2DownloadOperation) -> windows_core::Result<()> {
    let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
    let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
    let mut resumable = BOOL(0);
    unsafe {
        operation.State(&mut state)?;
        operation.InterruptReason(&mut reason)?;
        operation.CanResume(&mut resumable)?;
    }
    let (state, detail) = match state {
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => ("done", ""),
        COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS => ("active", ""),
        _ => match reason {
            COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => ("paused", ""),
            COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => ("cancelled", ""),
            COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN => ("failed", "Tern was closed"),
            COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => ("failed", "The drive is full"),
            COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED => ("failed", "Tern may not write to the folder"),
            COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE => ("failed", "The file is too large for the drive"),
            COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS
            | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY
            | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => ("failed", "Blocked as unsafe"),
            COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED
            | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT
            | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED => ("failed", "The connection was lost"),
            COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED
            | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN => ("failed", "The website refused the download"),
            _ => ("failed", "The download was interrupted"),
        },
    };
    let mut hub = hub.borrow_mut();
    hub.measure();
    if let Some(entry) = hub.entries.iter_mut().find(|entry| entry.id == id) {
        entry.state = state.into();
        entry.detail = detail.into();
        entry.finished = if matches!(state, "active" | "paused") { 0 } else { unix_now() };
    }
    if matches!(state, "done" | "cancelled") || state == "failed" && !resumable.as_bool() {
        hub.running.remove(&id);
    }
    Ok(())
}

/// "pause", "resume" or "cancel".
pub fn control(hub: &SharedHub, id: u64, action: &str) -> Result<(), String> {
    // The engine may report the change before the call returns, so the hub must be free.
    let operation = hub.borrow().running.get(&id).map(|item| item.operation.clone());
    let Some(operation) = operation else { return Err("This download is no longer running.".into()) };
    let result = unsafe {
        match action {
            "pause" => operation.Pause(),
            "resume" => {
                let mut can = BOOL(0);
                let _ = operation.CanResume(&mut can);
                if !can.as_bool() {
                    return Err("The website does not support resuming this download.".into());
                }
                operation.Resume()
            }
            _ => operation.Cancel(),
        }
    };
    result.map_err(|_| format!("The download could not {action}."))?;
    if action == "cancel" {
        // A failed or paused download may not report its end.
        let mut hub = hub.borrow_mut();
        hub.running.remove(&id);
        if let Some(entry) = hub.entries.iter_mut().find(|entry| entry.id == id && entry.state != "done") {
            entry.state = "cancelled".into();
            entry.detail.clear();
            entry.finished = unix_now();
        }
    }
    Ok(())
}

/// Goes on with a download that had no folder, or drops it. Err: the folder still does not work.
pub fn continue_stuck(hub: &SharedHub, id: u64, save: bool, emit: impl Fn(Notice) + 'static) -> Result<(), String> {
    if save {
        let dir = hub.borrow().dir.clone();
        check_folder(&dir)?;
    }
    let item = hub.borrow_mut().stuck.remove(&id);
    if let Some(item) = item {
        let started = save && begin(hub, item.tab, &item.name, &item.args, emit).is_ok();
        unsafe {
            if !started {
                let _ = item.args.SetCancel(true);
            }
            let _ = item.deferral.Complete();
        }
    }
    Ok(())
}

/// Files that run code when they are opened; the page asks once more for these.
pub fn is_program(path: &Path) -> bool {
    let ext = path.extension().map(|ext| ext.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    [
        "exe", "msi", "msix", "appx", "bat", "cmd", "com", "scr", "pif", "ps1", "vbs", "vbe", "js", "jse", "wsf", "hta", "jar",
        "reg", "lnk", "url", "cpl", "msc", "chm", "iso", "img", "vhd", "vhdx", "application", "appinstaller",
    ]
    .contains(&ext.as_str())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Opens a file with its program, as a double click in Explorer would (with the same warnings).
pub fn open(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("The file is no longer there.".into());
    }
    let (verb, file) = (wide("open"), wide(&path.to_string_lossy()));
    let code = unsafe { ShellExecuteW(0, verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    if code > 32 { Ok(()) } else { Err("Windows could not open the file.".into()) }
}

/// Shows the file in Explorer, or its folder if the file is gone.
pub fn reveal(path: &Path) -> Result<(), String> {
    let mut command = std::process::Command::new("explorer.exe");
    if path.exists() {
        command.raw_arg(format!("/select,\"{}\"", path.display()));
    } else {
        let folder = path.parent().filter(|dir| dir.is_dir()).ok_or("The folder is no longer there.")?;
        command.arg(folder);
    }
    command.spawn().map(|_| ()).map_err(|_| "Explorer could not be opened.".into())
}

/// The folder dialog. windows-sys 0.52 has these behind a feature it forgot to declare.
#[repr(C)]
struct BrowseInfo {
    owner: HWND,
    root: *mut c_void,
    display_name: *mut u16,
    title: *const u16,
    flags: u32,
    callback: Option<unsafe extern "system" fn(HWND, u32, LPARAM, LPARAM) -> i32>,
    data: LPARAM,
    image: i32,
}

#[link(name = "shell32")]
extern "system" {
    fn SHBrowseForFolderW(info: *const BrowseInfo) -> *mut c_void;
    fn SHGetPathFromIDListW(list: *const c_void, path: *mut u16) -> i32;
    fn ILFree(list: *mut c_void);
}

/// The Windows folder dialog, starting at `current`.
pub fn choose_folder(owner: HWND, current: &Path) -> Option<PathBuf> {
    unsafe extern "system" fn preselect(hwnd: HWND, message: u32, _: LPARAM, data: LPARAM) -> i32 {
        if message == BFFM_INITIALIZED {
            SendMessageW(hwnd, BFFM_SETSELECTIONW, 1 as WPARAM, data);
        }
        0
    }
    let (title, start) = (wide("Save downloads in this folder:"), wide(&current.to_string_lossy()));
    let mut name = [0u16; 260];
    let info = BrowseInfo {
        owner,
        root: std::ptr::null_mut(),
        display_name: name.as_mut_ptr(),
        title: title.as_ptr(),
        flags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
        callback: Some(preselect),
        data: start.as_ptr() as LPARAM,
        image: 0,
    };
    unsafe {
        let chosen = SHBrowseForFolderW(&info);
        if chosen.is_null() {
            return None;
        }
        let mut path = [0u16; 260];
        let ok = SHGetPathFromIDListW(chosen, path.as_mut_ptr()) != 0;
        ILFree(chosen);
        let length = path.iter().position(|c| *c == 0).unwrap_or(0);
        (ok && length > 0).then(|| String::from_utf16_lossy(&path[..length]).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_and_names() {
        let dir = std::env::temp_dir().join(format!("tern-downloads-{:x}", crate::tools::random_u64()));
        let files = dir.join("new").join("folder");
        check_folder(&files).unwrap();
        assert_eq!(std::fs::read_dir(&files).unwrap().count(), 0);
        assert!(check_folder(Path::new("relative")).is_err());
        std::fs::write(files.join("a.txt"), "x").unwrap();
        // A file where the folder should be.
        assert!(check_folder(&files.join("a.txt")).is_err());

        let mut hub = Hub::load(&dir, &files.to_string_lossy());
        assert_eq!(hub.free_path("b.txt"), files.join("b.txt"));
        assert_eq!(hub.free_path("a.txt"), files.join("a (1).txt"));
        assert_eq!(hub.free_path(r"..\..\evil.exe"), files.join("evil.exe"));
        let entry = |id: u64, name: &str, state: &str| Entry {
            id,
            path: files.join(name).to_string_lossy().into_owned(),
            state: state.into(),
            ..Entry::default()
        };
        hub.entries = vec![entry(1, "a.txt", "done"), entry(2, "c.txt", "active")];
        assert_eq!(hub.free_path("c.txt"), files.join("c (1).txt"));
        hub.clear();
        assert_eq!(hub.entries.len(), 1);
        assert!(files.join("a.txt").exists());
        hub.store(&dir).unwrap();
        let again = Hub::load(&dir, "x");
        assert_eq!((again.entries[0].state.as_str(), again.next), ("failed", 2));
        assert!(is_program(Path::new("a.EXE")) && !is_program(Path::new("a.pdf")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
