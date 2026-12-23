//! Memory of the whole application: Tern itself, every WebView2 process and the helper programs.
//!
//! Three numbers per process, because one alone misleads:
//! - working set: everything in RAM right now, including pages shared with other processes.
//!   Adding it up counts shared pages several times.
//! - private working set: RAM that only this process uses. The sum is what Tern really occupies.
//! - commit: private memory Windows has promised, in RAM or in the page file. Trimming a
//!   process lowers the first two but not this one, so it shows genuine savings.

use std::collections::HashMap;

use serde_json::{json, Value};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// PROCESS_MEMORY_COUNTERS_EX2, which windows-sys 0.52 does not have yet (Windows 10 22H2).
#[repr(C)]
struct CountersEx2 {
    ex: PROCESS_MEMORY_COUNTERS_EX,
    private_working_set: usize,
    shared_commit: u64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Usage {
    pub working_set: u64,
    /// None on Windows versions that do not report it.
    pub private: Option<u64>,
    pub commit: u64,
}

/// What WebView2 says about one of its processes.
#[derive(Debug, Clone)]
pub struct EngineProcess {
    pub pid: u32,
    pub kind: &'static str,
    /// Addresses of the pages and frames that live in it.
    pub pages: Vec<String>,
}

struct Entry {
    pid: u32,
    parent: u32,
    exe: String,
}

struct Process(HANDLE);

impl Process {
    fn open(pid: u32) -> Option<Self> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (handle != 0).then_some(Self(handle))
    }

    fn usage(&self) -> Option<Usage> {
        unsafe {
            let mut full: CountersEx2 = std::mem::zeroed();
            let size = std::mem::size_of::<CountersEx2>() as u32;
            let counters = (&raw mut full).cast::<PROCESS_MEMORY_COUNTERS>();
            let mut private = true;
            if K32GetProcessMemoryInfo(self.0, counters, size) == 0 {
                private = false;
                let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
                if K32GetProcessMemoryInfo(self.0, counters, size) == 0 {
                    return None;
                }
            }
            Some(Usage {
                working_set: full.ex.WorkingSetSize as u64,
                private: private.then_some(full.private_working_set as u64),
                commit: full.ex.PrivateUsage as u64,
            })
        }
    }

    fn created(&self) -> u64 {
        unsafe {
            let mut times: [FILETIME; 4] = std::mem::zeroed();
            let [created, exited, kernel, user] = &mut times;
            GetProcessTimes(self.0, created, exited, kernel, user);
            (times[0].dwHighDateTime as u64) << 32 | times[0].dwLowDateTime as u64
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn all_processes() -> Vec<Entry> {
    let mut list = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return list;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            list.push(Entry {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                exe: String::from_utf16_lossy(&entry.szExeFile[..len]),
            });
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    list
}

/// `root` and everything it started, with the parent of each. Windows reuses process numbers, so
/// a "child" that is older than its parent belongs to somebody else.
fn family(root: u32) -> Vec<(Entry, Usage)> {
    let mut children: HashMap<u32, Vec<Entry>> = HashMap::new();
    let mut open = Vec::new();
    for entry in all_processes() {
        if entry.pid == root {
            open.push((entry, 0));
        } else {
            children.entry(entry.parent).or_default().push(entry);
        }
    }
    let mut found = Vec::new();
    while let Some((entry, parent_created)) = open.pop() {
        let Some(process) = Process::open(entry.pid) else { continue };
        let created = process.created();
        if created < parent_created {
            continue;
        }
        open.extend(children.remove(&entry.pid).into_iter().flatten().map(|child| (child, created)));
        if let Some(usage) = process.usage() {
            found.push((entry, usage));
        }
    }
    found
}

/// What the process is for, in the words of the memory page.
fn role(entry: &Entry, root: u32, engine: Option<&EngineProcess>) -> &'static str {
    if entry.pid == root {
        return "Tern";
    }
    if let Some(engine) = engine {
        return engine.kind;
    }
    let exe = entry.exe.to_ascii_lowercase();
    match exe.as_str() {
        "msedgewebview2.exe" => "Other engine process",
        "llama-server.exe" => "Tern Assistant (local AI)",
        "tor.exe" => "Tor",
        _ if exe.starts_with("tern") => "Silent Tern",
        _ => "Helper program",
    }
}

/// The data of the tern://memory page. `describe` names the content of a page process.
pub fn report(engine: &[EngineProcess], describe: impl Fn(&EngineProcess) -> String) -> Value {
    let root = std::process::id();
    let mut processes: Vec<Value> = Vec::new();
    // Processes of a Silent Tern are its children, never this window's engine.
    for (entry, usage) in family(root) {
        let known = engine.iter().find(|process| process.pid == entry.pid);
        processes.push(json!({
            "pid": entry.pid,
            "exe": entry.exe,
            "role": role(&entry, root, known),
            "detail": known.map(&describe).unwrap_or_default(),
            "working_set": usage.working_set,
            "private": usage.private,
            "commit": usage.commit,
        }));
    }
    processes.sort_by_key(|process| std::cmp::Reverse(process["commit"].as_u64()));
    let (total, available) = crate::tools::memory();
    json!({ "processes": processes, "ram_total": total, "ram_available": available })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_this_process() {
        let report = report(&[], |_| String::new());
        let processes = report["processes"].as_array().unwrap();
        let me = processes.iter().find(|p| p["pid"] == std::process::id()).unwrap();
        assert_eq!(me["role"], "Tern");
        let (working_set, commit) = (me["working_set"].as_u64().unwrap(), me["commit"].as_u64().unwrap());
        assert!(working_set > 100_000 && commit > 100_000);
        if let Some(private) = me["private"].as_u64() {
            assert!(private > 0 && private <= working_set, "{private} of {working_set}");
        }
    }

    #[test]
    fn finds_child_processes() {
        let mut child = std::process::Command::new("ping")
            .args(["-n", "20", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let found = family(std::process::id()).iter().any(|(entry, _)| entry.pid == child.id());
        let _ = child.kill();
        let _ = child.wait();
        assert!(found);
    }
}
