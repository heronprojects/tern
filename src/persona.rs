//! Silent Tern: the made-up computer that websites see. A new one is drawn at every start.

use serde_json::{json, Value};

use crate::tools::random_u64;

const PAGE_SCRIPT: &str = include_str!("../ui/silent.js");

pub struct Persona {
    os: &'static str,
    /// What navigator.platform says.
    platform: &'static str,
    /// The OS part of the user agent.
    ua_os: &'static str,
    os_version: &'static str,
    /// Major version of the real engine; a wrong one would break websites.
    engine: String,
    cores: u32,
    memory: u32,
    screen: (u32, u32),
    gpu_vendor: &'static str,
    gpu: &'static str,
    timezone: &'static str,
    /// False: websites see the real engine and hardware. Tor, time zone and language stay.
    disguise: bool,
    /// Seed for the tiny changes to canvas and audio fingerprints.
    seed: u32,
}

fn pick<T: Copy>(list: &[T]) -> T {
    list[(random_u64() % list.len() as u64) as usize]
}

impl Persona {
    /// `real_screen` is the smallest believable screen, since windows can be that big.
    ///
    /// Always a Windows PC: the engine behaves like one everywhere (fonts, graphics, sound), and a
    /// "Mac" that does not is what security checks look for.
    pub fn random(engine: &str, real_screen: (u32, u32), disguise: bool) -> Self {
        type Os = (&'static str, &'static str, &'static str, &'static [&'static str], &'static [(&'static str, &'static str)]);
        const SYSTEMS: &[Os] = &[
            (
                "Windows", "Win32", "Windows NT 10.0; Win64; x64", &["10.0.0", "15.0.0", "19.0.0"],
                &[
                    ("Google Inc. (Intel)", "ANGLE (Intel, Intel(R) UHD Graphics 630 (0x00003E92) Direct3D11 vs_5_0 ps_5_0, D3D11)"),
                    ("Google Inc. (Intel)", "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)"),
                    ("Google Inc. (NVIDIA)", "ANGLE (NVIDIA, NVIDIA GeForce GTX 1650 (0x00001F82) Direct3D11 vs_5_0 ps_5_0, D3D11)"),
                    ("Google Inc. (NVIDIA)", "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)"),
                    ("Google Inc. (NVIDIA)", "ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 (0x00002882) Direct3D11 vs_5_0 ps_5_0, D3D11)"),
                    ("Google Inc. (AMD)", "ANGLE (AMD, AMD Radeon RX 6600 (0x000073FF) Direct3D11 vs_5_0 ps_5_0, D3D11)"),
                ],
            ),
        ];
        const ZONES: &[&str] = &[
            "Europe/Berlin", "Europe/London", "Europe/Paris", "Europe/Madrid", "Europe/Stockholm",
            "Europe/Warsaw", "America/New_York", "America/Chicago", "America/Los_Angeles",
            "America/Toronto", "America/Sao_Paulo", "Asia/Tokyo", "Asia/Singapore", "Australia/Sydney",
        ];
        const SCREENS: &[(u32, u32)] = &[
            (1536, 864), (1600, 900), (1680, 1050), (1920, 1080), (1920, 1200), (2048, 1152),
            (2560, 1080), (2560, 1440), (2560, 1600), (3440, 1440), (3840, 2160),
        ];
        let screens: Vec<(u32, u32)> = SCREENS
            .iter()
            .copied()
            .filter(|(w, h)| *w >= real_screen.0 && *h >= real_screen.1)
            .collect();
        let (os, platform, ua_os, versions, gpus) = pick(SYSTEMS);
        let (gpu_vendor, gpu) = pick(gpus);
        Self {
            os,
            platform,
            ua_os,
            os_version: pick(versions),
            engine: engine.split('.').next().unwrap_or("140").to_string(),
            cores: pick(&[4, 6, 8, 10, 12, 16]),
            memory: pick(&[4, 8, 16, 32]),
            screen: if screens.is_empty() { real_screen } else { pick(&screens) },
            gpu_vendor,
            gpu,
            timezone: pick(ZONES),
            disguise,
            seed: random_u64() as u32,
        }
    }

    fn user_agent(&self) -> String {
        format!(
            "Mozilla/5.0 ({}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{}.0.0.0 Safari/537.36",
            self.ua_os, self.engine
        )
    }

    fn metadata(&self) -> Value {
        let full = format!("{}.0.0.0", self.engine);
        let brands = |version: &str| {
            json!([
                { "brand": "Chromium", "version": version },
                { "brand": "Google Chrome", "version": version },
                { "brand": "Not?A_Brand", "version": "24" },
            ])
        };
        json!({
            "brands": brands(&self.engine),
            "fullVersionList": brands(&full),
            "platform": self.os,
            "platformVersion": self.os_version,
            "architecture": "x86",
            "bitness": "64",
            "model": "",
            "mobile": false,
            "wow64": false,
        })
    }

    /// Browser switches: everything goes through Tor on `port`, or nowhere.
    pub fn browser_args(&self, port: u16) -> String {
        let mut args = vec![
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
        ];
        if self.disguise {
            args.push(format!("--user-agent=\"{}\"", self.user_agent()));
        }
        args.join(" ")
    }

    /// Engine-level overrides (DevTools protocol), sent to every page, frame and worker.
    pub fn overrides(&self) -> Vec<(&'static str, Value)> {
        let mut list = vec![
            ("Emulation.setTimezoneOverride", json!({ "timezoneId": self.timezone })),
            ("Emulation.setLocaleOverride", json!({ "locale": "en-US" })),
        ];
        if !self.disguise {
            return list;
        }
        list.extend([
            (
                "Emulation.setUserAgentOverride",
                json!({
                    "userAgent": self.user_agent(),
                    "acceptLanguage": "en-US,en",
                    "platform": self.platform,
                    "userAgentMetadata": self.metadata(),
                }),
            ),
            ("Emulation.setHardwareConcurrencyOverride", json!({ "hardwareConcurrency": self.cores })),
            (
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": 0, "height": 0, "deviceScaleFactor": 0, "mobile": false,
                    "screenWidth": self.screen.0, "screenHeight": self.screen.1,
                }),
            ),
        ]);
        list
    }

    /// Runs before the scripts of every page, frame and worker.
    pub fn script(&self) -> String {
        let data = json!({
            "platform": self.platform,
            "cores": self.cores,
            // Browsers never report more than 8
            "memory": self.memory.min(8),
            "width": self.screen.0,
            "height": self.screen.1,
            "gpuVendor": self.gpu_vendor,
            "gpu": self.gpu,
            "seed": self.seed,
            "plain": !self.disguise,
        });
        PAGE_SCRIPT.replace("__PERSONA__", &data.to_string())
    }

    /// Label and value pairs for the start page.
    pub fn summary(&self) -> Vec<(&'static str, String)> {
        if !self.disguise {
            return vec![
                ("PC", "Your real one (the made-up PC is off)".into()),
                ("Time zone", self.timezone.replace('_', " ")),
            ];
        }
        vec![
            ("System", format!("{} {}", self.os, self.os_version)),
            ("Processor", format!("{} cores", self.cores)),
            ("Graphics", self.gpu.split(',').nth(1).unwrap_or(self.gpu).split(" (0x").next().unwrap_or("").trim().to_string()),
            ("Screen", format!("{} x {}", self.screen.0, self.screen.1)),
            ("Time zone", self.timezone.replace('_', " ")),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personas_differ_and_stay_believable() {
        let list: Vec<Persona> = (0..40).map(|_| Persona::random("143.0.1.2", (1440, 1080), true)).collect();
        let distinct: std::collections::HashSet<String> = list.iter().map(|p| format!("{:?}", p.summary())).collect();
        assert!(distinct.len() > 30);
        for p in &list {
            assert!(p.screen.0 >= 1440 && p.screen.1 >= 1080);
            assert!(p.user_agent().contains("Chrome/143.0.0.0"));
            assert!(!p.script().contains("__PERSONA__"));
            assert_eq!(p.platform, "Win32");
        }
        let plain = Persona::random("143.0.1.2", (1440, 1080), false);
        let args = plain.browser_args(1);
        assert!(!args.contains("--user-agent") && args.contains("socks5://127.0.0.1:1") && args.contains("webrtc"));
        assert_eq!(plain.overrides().len(), 2);
        assert!(plain.script().contains("\"plain\":true"));
    }
}
