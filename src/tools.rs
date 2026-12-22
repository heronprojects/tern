//! Helper programs (Tor, llama.cpp, the AI model): download, verify, unpack, run.
//!
//! Every file has a fixed SHA-256 checksum. Anything else is deleted and never started.

use std::fs;
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
    BCryptGenRandom, BCryptHashData, BCryptOpenAlgorithmProvider, BCRYPT_SHA256_ALGORITHM,
    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub struct Download {
    /// File or folder name inside the tools folder.
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    /// Unpack into a folder called `name`.
    pub archive: bool,
}

pub const TOR: Download = Download {
    name: "tor-16.0.4",
    url: "https://dist.torproject.org/torbrowser/16.0.4/tor-expert-bundle-windows-x86_64-16.0.4.tar.gz",
    sha256: "a604c095282582fb7a466a47c945715f0ea148cbe8bbfe71a070970c702dbbd9",
    size: 23_887_396,
    archive: true,
};

pub const LLAMA: Download = Download {
    name: "llama-b13368",
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13368/llama-b13368-bin-win-cpu-x64.zip",
    sha256: "6ddc1b22f4d41c191097cb1474e6ccc64d76f006c2b178cb04c61e64cddc103f",
    size: 27_446_602,
    archive: true,
};

/// IBM Granite 4.2, 3 billion parameters, Apache 2.0 licence.
pub const MODEL: Download = Download {
    name: "granite-4.2-3b-Q4_K_M.gguf",
    url: "https://huggingface.co/ibm-granite/granite-4.2-3b-GGUF/resolve/c40945d71cd90f249a56985e8155551a9188dc30/granite-4.2-3b-Q4_K_M.gguf",
    sha256: "e0406663965846ae22a403456eb826ccce5f450840491f71952f18a7cb78e7d5",
    size: 2_244_011_552,
    archive: false,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Next to the exe if possible (portable, and usually the drive with space), else in the profile.
pub fn tools_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TERN_TOOLS_DIR") {
        return dir.into();
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("tern-data")));
    if let Some(dir) = beside {
        if fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
    }
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from);
    base.join("Tern").join("tools")
}

pub fn is_installed(item: &Download, dir: &Path) -> bool {
    let path = dir.join(item.name);
    if item.archive {
        path.join(".ok").exists()
    } else {
        path.exists()
    }
}

fn system_tool(name: &str) -> Command {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let mut command = Command::new(root.join("System32").join(name));
    command.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

/// Starts a program without a window. It ends together with Tern, even if Tern crashes.
pub fn spawn_hidden(command: &mut Command) -> std::io::Result<Child> {
    let child = command.creation_flags(CREATE_NO_WINDOW).spawn()?;
    tie_to_us(&child);
    Ok(child)
}

fn tie_to_us(child: &Child) {
    use std::sync::OnceLock;
    static JOB: OnceLock<HANDLE> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of_val(&info) as u32,
        );
        job
    });
    unsafe { AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) };
}

/// Downloads, verifies and unpacks `item` unless that already happened. `progress` gets 0..=100.
pub fn install(item: &Download, dir: &Path, progress: &dyn Fn(u32)) -> Result<(), String> {
    if is_installed(item, dir) {
        return Ok(());
    }
    fs::create_dir_all(dir).map_err(|err| format!("Cannot create {}: {err}", dir.display()))?;
    let part = dir.join(format!("{}.part", item.name));
    let done = || fs::metadata(&part).map_or(0, |meta| meta.len());

    // An interrupted download continues where it stopped.
    if done() != item.size {
        let child = system_tool("curl.exe")
            .args(["--location", "--fail", "--silent", "--proto", "=https", "--proto-redir", "=https"])
            .args(["--retry", "5", "--connect-timeout", "20", "--speed-time", "60", "--speed-limit", "100"])
            .args(["--continue-at", "-", "--output"])
            .arg(&part)
            .arg(item.url)
            .spawn();
        let mut child = child.map_err(|err| format!("Cannot start the download: {err}"))?;
        tie_to_us(&child);
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|err| err.to_string())? {
                break status;
            }
            progress((done() * 100 / item.size.max(1)).min(99) as u32);
            std::thread::sleep(Duration::from_millis(300));
        };
        if !status.success() {
            return Err("The download failed. Check your internet connection and try again.".into());
        }
    }
    if sha256(&part).as_deref() != Some(item.sha256) {
        let _ = fs::remove_file(&part);
        return Err("The downloaded file is not the expected one, so it was deleted.".into());
    }
    let target = dir.join(item.name);
    if item.archive {
        let _ = fs::remove_dir_all(&target);
        fs::create_dir_all(&target).map_err(|err| err.to_string())?;
        let status = system_tool("tar.exe").arg("-xmf").arg(&part).arg("-C").arg(&target).status();
        if !status.is_ok_and(|status| status.success()) {
            return Err("The download could not be unpacked.".into());
        }
        fs::write(target.join(".ok"), item.sha256).map_err(|err| err.to_string())?;
        let _ = fs::remove_file(&part);
    } else {
        fs::rename(&part, &target).map_err(|err| err.to_string())?;
    }
    progress(100);
    Ok(())
}

pub fn sha256(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut buffer = vec![0u8; 1 << 20];
    let mut digest = [0u8; 32];
    unsafe {
        let (mut algorithm, mut hash) = (std::ptr::null_mut(), std::ptr::null_mut());
        if BCryptOpenAlgorithmProvider(&mut algorithm, BCRYPT_SHA256_ALGORITHM, std::ptr::null(), 0) != 0 {
            return None;
        }
        let mut ok = BCryptCreateHash(algorithm, &mut hash, std::ptr::null_mut(), 0, std::ptr::null(), 0, 0) == 0;
        while ok {
            match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => ok = BCryptHashData(hash, buffer.as_ptr(), n as u32, 0) == 0,
                Err(_) => ok = false,
            }
        }
        ok = ok && BCryptFinishHash(hash, digest.as_mut_ptr(), 32, 0) == 0;
        BCryptDestroyHash(hash);
        BCryptCloseAlgorithmProvider(algorithm, 0);
        ok.then(|| digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

pub fn random_u64() -> u64 {
    let mut bytes = [0u8; 8];
    let status = unsafe {
        BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), 8, BCRYPT_USE_SYSTEM_PREFERRED_RNG)
    };
    assert_eq!(status, 0, "no random numbers available");
    u64::from_le_bytes(bytes)
}

/// A port on this computer that is free right now.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .map_or(0, |addr| addr.port())
}

/// (total, available) memory in bytes.
pub fn memory() -> (u64, u64) {
    unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut status);
        (status.ullTotalPhys, status.ullAvailPhys)
    }
}

pub fn free_space(dir: &Path) -> u64 {
    let _ = fs::create_dir_all(dir);
    let wide: Vec<u16> = dir.to_string_lossy().encode_utf16().chain(Some(0)).collect();
    let mut free = 0u64;
    unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    free
}

#[cfg(test)]
mod tests {
    #[test]
    fn checksum() {
        let path = std::env::temp_dir().join(format!("tern-test-{}", super::random_u64()));
        std::fs::write(&path, "abc").unwrap();
        let sum = super::sha256(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(sum.unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
