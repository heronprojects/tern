//! Silent Tern: what is drawn anew at every start. Only the time zone: everything else websites
//! see (screen, processor, graphics card, ...) is the real one. Inventing those was what
//! security checks kept looping on.

use serde_json::{json, Value};

use crate::tools::random_u64;

const PAGE_SCRIPT: &str = include_str!("../ui/silent.js");

pub struct Persona {
    timezone: &'static str,
}

impl Persona {
    /// A fresh time zone from a fixed list, so two visits are not tied together by the clock.
    pub fn random() -> Self {
        const ZONES: &[&str] = &[
            "Europe/Berlin", "Europe/London", "Europe/Paris", "Europe/Madrid", "Europe/Stockholm",
            "Europe/Warsaw", "America/New_York", "America/Chicago", "America/Los_Angeles",
            "America/Toronto", "America/Sao_Paulo", "Asia/Tokyo", "Asia/Singapore", "Australia/Sydney",
        ];
        Self { timezone: ZONES[(random_u64() % ZONES.len() as u64) as usize] }
    }

    /// Browser switches: everything goes through Tor on `port`, or nowhere.
    pub fn browser_args(&self, port: u16) -> String {
        [
            format!("--proxy-server=socks5://127.0.0.1:{port}"),
            // Not even addresses on this computer may skip the proxy.
            "--proxy-bypass-list=<-loopback>".into(),
            // Any name lookup outside the proxy fails instead of leaking.
            "--host-resolver-rules=\"MAP * ~NOTFOUND , EXCLUDE 127.0.0.1\"".into(),
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into(),
            "--disable-quic".into(),
            "--disable-background-networking".into(),
            "--disable-component-update".into(),
            "--disable-domain-reliability".into(),
            "--disable-sync".into(),
            "--dns-prefetch-disable".into(),
            "--no-pings".into(),
            // No website may reuse a connection, and with it the Tor route, of another one.
            "--enable-features=PartitionConnectionsByNetworkIsolationKey".into(),
            // SmartScreen would send every address to Microsoft.
            "--disable-features=msSmartScreenProtection,msWebOOUI,msPdfOOUI,WebGPU,Translate".into(),
            "--lang=en-US".into(),
            format!("--time-zone-for-testing={}", self.timezone),
        ]
        .join(" ")
    }

    /// Engine-level overrides (DevTools protocol), sent to every page, frame and worker.
    pub fn overrides(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("Emulation.setTimezoneOverride", json!({ "timezoneId": self.timezone })),
            ("Emulation.setLocaleOverride", json!({ "locale": "en-US" })),
        ]
    }

    /// Runs before the scripts of every page, frame and worker.
    pub fn script(&self) -> String {
        PAGE_SCRIPT.to_string()
    }

    /// Label and value pairs for the start page.
    pub fn summary(&self) -> Vec<(&'static str, String)> {
        vec![
            ("PC", "Your real one".into()),
            ("Time zone", self.timezone.replace('_', " ")),
            ("Language", "English (en-US)".into()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_time_zone_each_start() {
        let list: Vec<Persona> = (0..60).map(|_| Persona::random()).collect();
        let distinct: std::collections::HashSet<&str> = list.iter().map(|p| p.timezone).collect();
        assert!(distinct.len() > 5);
        for p in &list {
            let args = p.browser_args(1);
            assert!(args.contains("socks5://127.0.0.1:1") && args.contains("webrtc"));
            assert!(!args.contains("--user-agent"));
            assert!(args.contains(&format!("--time-zone-for-testing={}", p.timezone)));
            let names: Vec<&str> = p.overrides().iter().map(|(name, _)| *name).collect();
            assert_eq!(names, ["Emulation.setTimezoneOverride", "Emulation.setLocaleOverride"]);
            // The page script only closes the ways around the proxy, nothing else.
            assert!(p.script().contains("RTCPeerConnection") && !p.script().contains("__PERSONA__"));
            assert_eq!(p.summary()[0].0, "PC");
            assert_eq!(p.summary()[1].1, p.timezone.replace('_', " "));
        }
    }
}
