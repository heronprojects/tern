//! Data for tern://privacy: blocked trackers as counted by the blocker itself, and cookies and
//! storage as reported by the engine.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{take_pwstr, GetCookiesCompletedHandler};
use windows_core::{Interface, HSTRING, PWSTR};

use crate::config::{load_json, save_json, unix_now};
use crate::view_events::call_devtools;

/// Hosts (with their subdomains) that "Block common trackers" stops.
pub const TRACKERS: &[&str] = &[
    "doubleclick.net", "google-analytics.com", "googletagmanager.com", "googlesyndication.com", "googleadservices.com",
    "adservice.google.com", "connect.facebook.net", "facebook.net", "scorecardresearch.com", "hotjar.com", "segment.io",
    "mixpanel.com", "amplitude.com", "taboola.com", "outbrain.com", "criteo.com", "quantserve.com", "yieldmo.com",
    "adsrvr.org", "pubmatic.com", "rubiconproject.com",
];

const MAX_SITES: usize = 300;
/// Checking the storage of a website takes a call each.
pub const MAX_ORIGINS: usize = 150;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub since: u64,
    pub total: u64,
    pub trackers: BTreeMap<String, u64>,
    /// The websites on which they were blocked.
    pub sites: BTreeMap<String, u64>,
}

impl Stats {
    fn file(dir: &Path) -> PathBuf {
        dir.join("privacy.json")
    }

    pub fn load(dir: &Path) -> Self {
        let mut stats: Self = load_json(&Self::file(dir));
        if stats.since == 0 {
            stats.since = unix_now();
        }
        stats
    }

    pub fn store(&self, dir: &Path) -> Result<(), String> {
        save_json(&Self::file(dir), self)
    }

    /// One blocked request. The report comes from the page, so only known trackers count.
    pub fn count(&mut self, tracker: &str, site: &str) -> bool {
        if !TRACKERS.contains(&tracker) || site.is_empty() {
            return false;
        }
        self.total += 1;
        *self.trackers.entry(tracker.into()).or_default() += 1;
        if self.sites.len() < MAX_SITES || self.sites.contains_key(site) {
            *self.sites.entry(site.into()).or_default() += 1;
        }
        true
    }

    pub fn reset(&mut self) {
        *self = Self { since: unix_now(), ..Self::default() };
    }
}

/// The name a website is listed under: its host without "www.".
pub fn site_of(host: &str) -> String {
    let host = host.trim_start_matches('.').to_ascii_lowercase();
    host.strip_prefix("www.").unwrap_or(&host).to_string()
}

fn cookies(view: &ICoreWebView2, done: impl FnOnce(Option<ICoreWebView2CookieManager>, Vec<(ICoreWebView2Cookie, String)>) + 'static) {
    let manager = unsafe { view.cast::<ICoreWebView2_2>().and_then(|view| view.CookieManager()) };
    let Ok(manager) = manager else { return done(None, Vec::new()) };
    let keep = manager.clone();
    let handler = GetCookiesCompletedHandler::create(Box::new(move |_, list| {
        let mut count = 0;
        if let Some(list) = &list {
            unsafe { list.Count(&mut count)? };
        }
        let all = (0..count)
            .filter_map(|i| unsafe {
                let cookie = list.as_ref()?.GetValueAtIndex(i).ok()?;
                let mut domain = PWSTR::null();
                cookie.Domain(&mut domain).ok()?;
                Some((cookie, take_pwstr(domain)))
            })
            .collect();
        done(Some(keep), all);
        Ok(())
    }));
    if let Err(err) = unsafe { manager.GetCookies(&HSTRING::new(), &handler) } {
        eprintln!("tern: cookie list error: {err}");
    }
}

/// Cookies per website, and the storage used by each of `origins` ("https://example.com").
pub fn site_data(view: &ICoreWebView2, origins: Vec<String>, done: impl FnOnce(Value) + 'static) {
    let engine = view.clone();
    cookies(view, move |_, list| {
        let mut sites: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for (_, domain) in &list {
            sites.entry(site_of(domain)).or_default().0 += 1;
        }
        let finish = move |sites: &BTreeMap<String, (u64, u64)>| {
            let rows: Vec<Value> = sites
                .iter()
                .filter(|(_, (cookies, bytes))| cookies + bytes > 0)
                .map(|(site, (cookies, bytes))| json!({ "site": site, "cookies": cookies, "bytes": bytes }))
                .collect();
            done(json!(rows));
        };
        if origins.is_empty() {
            return finish(&sites);
        }
        let (sites, finish) = (Rc::new(RefCell::new(sites)), Rc::new(Cell::new(Some(finish))));
        let left = Rc::new(Cell::new(origins.len()));
        for origin in origins {
            let (sites, finish, left) = (sites.clone(), finish.clone(), left.clone());
            let site = site_of(&crate::exceptions::host_of(&origin));
            call_devtools(&engine, "Storage.getUsageAndQuota", &json!({ "origin": origin }), move |answer| {
                let answer: Value = serde_json::from_str(&answer).unwrap_or_default();
                sites.borrow_mut().entry(site).or_default().1 += answer["usage"].as_f64().unwrap_or(0.0) as u64;
                left.set(left.get() - 1);
                if left.get() == 0 {
                    if let Some(finish) = finish.take() {
                        finish(&sites.borrow());
                    }
                }
            });
        }
    });
}

/// Deletes the cookies of a website (with subdomains) and everything `origins` have stored.
pub fn clear_site(view: &ICoreWebView2, site: String, origins: Vec<String>, done: impl FnOnce() + 'static) {
    let engine = view.clone();
    cookies(view, move |manager, list| {
        for (cookie, domain) in list {
            let host = site_of(&domain);
            if host == site || host.strip_suffix(site.as_str()).is_some_and(|rest| rest.ends_with('.')) {
                if let Some(manager) = &manager {
                    let _ = unsafe { manager.DeleteCookie(&cookie) };
                }
            }
        }
        let last = origins.len().saturating_sub(1);
        let mut done = Some(done);
        for (i, origin) in origins.iter().enumerate() {
            // Answered in order, so the last one means all are done.
            let done = if i == last { done.take() } else { None };
            let params = json!({ "origin": origin, "storageTypes": "all" });
            call_devtools(&engine, "Storage.clearDataForOrigin", &params, move |_| {
                if let Some(done) = done {
                    done();
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_trackers_count() {
        let mut stats = Stats::default();
        assert!(stats.count("doubleclick.net", "news.com"));
        assert!(stats.count("doubleclick.net", "news.com"));
        assert!(!stats.count("invented.com", "news.com"));
        assert!(!stats.count("hotjar.com", ""));
        assert_eq!((stats.total, stats.trackers["doubleclick.net"], stats.sites["news.com"]), (2, 2, 2));
        stats.reset();
        assert_eq!(stats.total, 0);
        assert_eq!(site_of(".www.Example.com"), "example.com");
    }
}
