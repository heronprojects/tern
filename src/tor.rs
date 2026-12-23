//! Silent Tern's connection: a private Tor process. Websites see the address of a Tor exit.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::tools::{self, TOR};

#[derive(Debug, Clone, PartialEq)]
pub struct TorStatus {
    /// "download", "connect", "ready" or "error"
    pub phase: &'static str,
    pub progress: u32,
    pub detail: String,
}

impl TorStatus {
    pub fn new(phase: &'static str, progress: u32, detail: &str) -> Self {
        Self { phase, progress, detail: detail.into() }
    }
}

/// Installs Tor if needed and keeps it running on `port` until Tern ends.
/// `routed`: our router is in front and names a route for every connection.
pub fn start(port: u16, private_dir: PathBuf, routed: bool, emit: impl Fn(TorStatus) + Send + 'static) {
    std::thread::spawn(move || {
        let tools = tools::tools_dir();
        let installed = tools::install(&TOR, &tools, &|p| {
            emit(TorStatus::new("download", p, "Getting Tor, only needed once"));
        });
        if let Err(err) = installed {
            emit(TorStatus::new("error", 0, &err));
            return;
        }
        // Tor remembers its entry servers here (nothing about websites), which is safer and faster
        // than new ones every time. A second window cannot share the folder and uses its own.
        for data in [tools.join("tor-data"), private_dir] {
            emit(TorStatus::new("connect", 0, "Connecting to Tor"));
            if run(&tools, &data, port, routed, &emit) {
                // It worked and then ended.
                break;
            }
        }
        emit(TorStatus::new("error", 0, "Tor is not running. Nothing is sent without it. Close Silent Tern and open it again."));
    });
}

/// Runs until Tor ends. True if the connection was ready at some point.
fn run(tools: &Path, data: &Path, port: u16, routed: bool, emit: &impl Fn(TorStatus)) -> bool {
    // With names, everything of one website shares a route and keeps it while it is in use, like
    // in Tor Browser. A route per address made a website and its security check see two different
    // visitors, so the check never ended. Without names, better too many routes than one for all.
    let isolation = if routed { "KeepAliveIsolateSOCKSAuth" } else { "IsolateDestAddr" };
    let mut command = Command::new(tools.join(TOR.name).join("tor").join("tor.exe"));
    command
        .arg("--ignore-missing-torrc")
        .args(["-f", "none", "--defaults-torrc", "none"])
        .arg("--DataDirectory")
        .arg(data)
        .args(["--SocksPort", &format!("127.0.0.1:{port} {isolation}")])
        .args(["--ClientOnly", "1", "--AvoidDiskWrites", "1", "--SafeLogging", "1"])
        .args(["--__OwningControllerProcess", &std::process::id().to_string()])
        .args(["--Log", "notice stdout"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(mut child) = tools::spawn_hidden(&mut command) else {
        return false;
    };
    let mut ready = false;
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let percent = line
                .split_once("Bootstrapped ")
                .and_then(|(_, rest)| rest.split('%').next()?.parse::<u32>().ok());
            match percent {
                Some(100) => {
                    ready = true;
                    emit(TorStatus::new("ready", 100, "Connected through Tor"));
                }
                Some(percent) => emit(TorStatus::new("connect", percent, "Connecting to Tor")),
                None => {}
            }
        }
    }
    let _ = child.wait();
    ready
}
