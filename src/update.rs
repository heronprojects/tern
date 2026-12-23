//! Built-in updater: asks GitHub for the newest release of Tern and downloads its `tern.exe`.
//!
//! Only two hosts are ever contacted: api.github.com (release information) and github.com with
//! its download host (the file itself, over HTTPS through WinHTTP). Nothing about the computer
//! or the user is sent.

use std::ffi::c_void;
use std::fs::File;
use std::io::Write;
use std::path::Path;

use serde::Serialize;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

/// GitHub repository the releases come from (`owner/name`).
pub const REPO: &str = "heronprojects/tern";
/// The file every release carries.
const ASSET: &str = "tern.exe";

const REACH: &str = "Could not reach GitHub. Check your internet connection and try again.";

/// The version this copy of Tern is.
pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// A newer version, as GitHub describes it. Only `version`, `notes` and `size` go to the page.
#[derive(Debug, Clone, Serialize)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub size: u64,
    #[serde(skip)]
    url: String,
    #[serde(skip)]
    sha256: String,
}

/// `remote` is a newer version than `local`? Compares the numbers before any `-`/`+` part.
pub fn is_newer(remote: &str, local: &str) -> bool {
    fn parts(version: &str) -> Vec<u64> {
        version
            .trim()
            .trim_start_matches(['v', 'V'])
            .split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect()
    }
    let (remote, local) = (parts(remote), parts(local));
    for index in 0..remote.len().max(local.len()) {
        let (a, b) = (
            remote.get(index).copied().unwrap_or(0),
            local.get(index).copied().unwrap_or(0),
        );
        if a != b {
            return a > b;
        }
    }
    false
}

/// Asks GitHub for the newest release. `Ok(None)` means this Tern is already the newest.
pub fn check() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let mut body = Vec::new();
    let status = get(
        &url,
        "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n",
        |chunk| {
            if body.len() < 4 * 1024 * 1024 {
                body.extend_from_slice(chunk);
            }
            Ok(())
        },
    )?;
    if status == 404 {
        return Err("No release has been published yet.".into());
    }
    if status != 200 {
        return Err(format!("GitHub answered with status {status}. Try again later."));
    }
    let value: serde_json::Value =
        serde_json::from_slice(&body).map_err(|_| "GitHub sent something unexpected.".to_string())?;
    let version = value["tag_name"]
        .as_str()
        .unwrap_or("")
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    if version.is_empty() {
        return Err("The latest release has no version.".into());
    }
    if !is_newer(&version, current()) {
        return Ok(None);
    }
    let notes = value["body"].as_str().unwrap_or("").trim().to_string();
    let asset = value["assets"]
        .as_array()
        .and_then(|assets| assets.iter().find(|asset| asset["name"].as_str() == Some(ASSET)))
        .cloned();
    let Some(asset) = asset else {
        return Err(format!("Tern {version} is out, but its download file is missing."));
    };
    let url = asset["browser_download_url"].as_str().unwrap_or("").to_string();
    if !url.starts_with("https://") {
        return Err("The release has no usable download link.".into());
    }
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .unwrap_or("")
        .to_ascii_lowercase();
    Ok(Some(Release {
        version,
        notes,
        size: asset["size"].as_u64().unwrap_or(0),
        url,
        sha256,
    }))
}

/// Downloads the release's `tern.exe` to `dest`. `progress` gets (done, total) in bytes.
pub fn download(release: &Release, dest: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let part = dest.with_extension("part");
    let mut file = File::create(&part).map_err(|err| format!("Could not save the update: {err}"))?;
    let (mut done, total) = (0u64, release.size);
    let status = get(&release.url, "", |chunk| {
        file.write_all(chunk).map_err(|err| format!("Could not save the update: {err}"))?;
        done += chunk.len() as u64;
        progress(done, total);
        Ok(())
    })?;
    drop(file);
    let failed = |reason: &str| {
        let _ = std::fs::remove_file(&part);
        Err(reason.to_string())
    };
    if status != 200 {
        return failed(&format!("GitHub answered with status {status}. Try again later."));
    }
    if total > 0 && done != total {
        return failed("The download was cut short. Please try again.");
    }
    if !release.sha256.is_empty() && crate::tools::sha256(&part).as_deref() != Some(release.sha256.as_str()) {
        return failed("The downloaded update is not the expected file, so it was deleted.");
    }
    std::fs::rename(&part, dest).map_err(|err| format!("Could not save the update: {err}"))
}

/// A WinHTTP handle that closes itself.
struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self, String> {
        if handle.is_null() {
            Err(REACH.into())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// One HTTPS GET through WinHTTP (redirects followed, certificate checked). `sink` receives the
/// body in chunks. Returns the HTTP status; every failure is a plain sentence for the page.
fn get(url: &str, headers: &str, mut sink: impl FnMut(&[u8]) -> Result<(), String>) -> Result<u32, String> {
    let rest = url.strip_prefix("https://").ok_or("Only https links are supported.")?;
    let (host, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    if host.is_empty() {
        return Err("The update address is not valid.".into());
    }
    let agent = wide(&format!("Tern/{}", current()));
    let host_w = wide(host);
    let path_w = wide(path);
    let verb_w = wide("GET");
    let headers_w = wide(headers);
    unsafe {
        let session = Handle::new(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        ))
        .or_else(|_| {
            // Older Windows 10 builds do not know automatic proxy detection.
            Handle::new(WinHttpOpen(agent.as_ptr(), 0, std::ptr::null(), std::ptr::null(), 0))
        })?;
        WinHttpSetTimeouts(session.0, 10_000, 15_000, 15_000, 30_000);
        let connect = Handle::new(WinHttpConnect(session.0, host_w.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connect.0,
            verb_w.as_ptr(),
            path_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        // A release download answers with a redirect to GitHub's file host.
        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            &policy as *const u32 as *const c_void,
            4,
        );
        let (header_ptr, header_len) = if headers.is_empty() {
            (std::ptr::null(), 0)
        } else {
            (headers_w.as_ptr(), u32::MAX)
        };
        if WinHttpSendRequest(request.0, header_ptr, header_len, std::ptr::null(), 0, 0, 0) == 0 {
            return Err(REACH.into());
        }
        if WinHttpReceiveResponse(request.0, std::ptr::null_mut()) == 0 {
            return Err(REACH.into());
        }
        let mut status: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut size,
            std::ptr::null_mut(),
        );
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let mut read: u32 = 0;
            if WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut read) == 0 {
                return Err(REACH.into());
            }
            if read == 0 {
                break;
            }
            sink(&buffer[..read as usize])?;
        }
        Ok(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_order() {
        assert!(is_newer("0.4.0", "0.3.0"));
        assert!(is_newer("v0.3.10", "0.3.9"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("v0.2.9", "0.3.0"));
        assert!(!is_newer("0.3.0-beta", "0.3.0"));
        assert!(is_newer("0.3.1-beta.2", "0.3.0"));
    }
}
