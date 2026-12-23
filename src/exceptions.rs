//! Silent Tern -> Website Exceptions: websites that use the normal connection instead of Tor.
//! The list belongs to the profile; `router.rs` applies it to every single connection.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{load_json, save_json};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exception {
    pub domain: String,
    #[serde(default)]
    pub subdomains: bool,
    #[serde(default)]
    pub enabled: bool,
}

/// Endings under which strangers register their own names. "Include subdomains" on one of these
/// would send unrelated websites around Tor.
const SHARED: &[&str] = &[
    "github.io", "gitlab.io", "pages.dev", "workers.dev", "vercel.app", "netlify.app", "web.app", "firebaseapp.com",
    "herokuapp.com", "blogspot.com", "wordpress.com", "tumblr.com", "cloudfront.net", "amazonaws.com",
    "azurewebsites.net", "windows.net", "appspot.com", "fly.dev", "onrender.com", "glitch.me", "neocities.org",
    "myshopify.com", "wixsite.com", "weebly.com", "surge.sh", "duckdns.org", "ngrok.io", "ngrok-free.app",
    "trycloudflare.com", "r2.dev", "eu.org", "uk.com", "us.com", "de.com",
];

fn is_registry(labels: &[&str]) -> bool {
    labels.len() == 2
        && labels[1].len() == 2
        && matches!(labels[0], "co" | "com" | "net" | "org" | "gov" | "edu" | "ac" | "gob" | "or" | "ne" | "go" | "gouv" | "mil")
}

/// The website a host belongs to: www.example.com and login.example.com are example.com.
pub fn website(host: &str) -> String {
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() <= 2 || host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
        return host.to_string();
    }
    let end = &labels[labels.len() - 2..];
    let keep = if is_registry(end) || SHARED.contains(&end.join(".").as_str()) { 3 } else { 2 };
    labels[labels.len().saturating_sub(keep)..].join(".")
}

impl Exception {
    pub fn covers(&self, host: &str) -> bool {
        host == self.domain
            || self.subdomains
                && host.strip_suffix(self.domain.as_str()).is_some_and(|rest| rest.len() > 1 && rest.ends_with('.'))
    }
}

/// The enabled exception that covers `host` (lower case, no port), if any.
pub fn find<'a>(list: &'a [Exception], host: &str) -> Option<&'a Exception> {
    list.iter().find(|item| item.enabled && item.covers(host))
}

/// The host of a web address in lower case, exactly as the engine asks the proxy for it.
pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = if host.starts_with('[') { host } else { host.split(':').next().unwrap_or("") };
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// Checks a typed domain or address.
pub fn parse(input: &str, subdomains: bool, enabled: bool) -> Result<Exception, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Type a website, for example example.com.".into());
    }
    if input.split_once("://").is_some_and(|(scheme, _)| !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")) {
        return Err("Only http and https websites can be exceptions.".into());
    }
    let mut host = host_of(input);
    if subdomains {
        // example.com and everything below it, also when www.example.com was typed.
        host = host.strip_prefix("www.").map_or(host.clone(), str::to_string);
    }
    let labels: Vec<&str> = host.split('.').collect();
    let valid = labels.len() >= 2
        && host.len() <= 253
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    let top = labels.last().copied().unwrap_or("");
    if !valid || !top.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Err(format!("\"{input}\" is not a website domain."));
    }
    if matches!(top, "onion") {
        return Err("Onion sites only exist inside Tor.".into());
    }
    if matches!(top, "local" | "localhost" | "internal" | "intranet" | "lan" | "home" | "corp" | "arpa" | "invalid" | "test") {
        return Err("Only public websites can be exceptions.".into());
    }
    if is_registry(&labels) || subdomains && SHARED.contains(&host.as_str()) {
        return Err(format!("{host} is shared by many unrelated websites. Add the exact website instead."));
    }
    Ok(Exception { domain: host, subdomains, enabled })
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join("exceptions.json")
}

/// Broken or hand-edited entries are dropped: a rule that is not understood must not route
/// anything around Tor.
pub fn load(dir: &Path) -> Vec<Exception> {
    load_json::<Vec<Exception>>(&path(dir))
        .into_iter()
        .filter_map(|item| parse(&item.domain, item.subdomains, item.enabled).ok())
        .collect()
}

/// Adds an exception or replaces the one for `old`. Reads the file again first, because Tern and
/// Silent Tern may both have it open.
pub fn save(dir: &Path, old: &str, item: Exception) -> Result<Vec<Exception>, String> {
    let mut list = load(dir);
    if item.domain != old && list.iter().any(|other| other.domain == item.domain) {
        return Err(format!("{} is already in the list.", item.domain));
    }
    match list.iter_mut().find(|other| other.domain == old) {
        Some(slot) => *slot = item,
        None => list.push(item),
    }
    save_json(&path(dir), &list)?;
    Ok(list)
}

pub fn remove(dir: &Path, domain: &str) -> Result<Vec<Exception>, String> {
    let mut list = load(dir);
    list.retain(|item| item.domain != domain);
    save_json(&path(dir), &list)?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_is_exact() {
        let with = parse("https://www.Example.com/path?q=1", true, true).unwrap();
        assert_eq!(with.domain, "example.com");
        for host in ["example.com", "www.example.com", "a.b.example.com"] {
            assert!(with.covers(host), "{host}");
        }
        for host in ["evil-example.com", "example.com.evil.net", "example.org", "com", "xample.com", ".example.com", ""] {
            assert!(!with.covers(host), "{host}");
        }
        let without = parse("www.example.com", false, true).unwrap();
        assert!(without.covers("www.example.com") && !without.covers("example.com") && !without.covers("a.www.example.com"));

        let off = [Exception { enabled: false, ..with }];
        assert!(find(&off, "example.com").is_none());
    }

    #[test]
    fn dangerous_domains_are_refused() {
        for bad in [
            "", "com", "co.uk", "com.au", "github.io", "localhost", "127.0.0.1", "https://[::1]/", "router.local",
            "abc.onion", "file:///c:/x", "a b.com", "*.example.com", "example..com", "-a.com", "javascript:alert(1)",
        ] {
            assert!(parse(bad, true, true).is_err(), "{bad}");
        }
        assert!(parse("someone.github.io", true, true).is_ok());
        assert!(parse("bbc.co.uk", true, true).is_ok());
    }

    #[test]
    fn hosts() {
        assert_eq!(host_of("https://user:pw@WWW.a.com:8443/x@b.com"), "www.a.com");
        assert_eq!(host_of("https://a.com\\@b.com/"), "a.com");
        assert_eq!(host_of("a.com."), "a.com");
        for (host, site) in [
            ("a.com", "a.com"), ("www.login.a.com", "a.com"), ("news.bbc.co.uk", "bbc.co.uk"), ("co.uk", "co.uk"),
            ("x.someone.github.io", "someone.github.io"), ("1.2.3.4", "1.2.3.4"), ("www.abc.onion", "abc.onion"), ("", ""),
        ] {
            assert_eq!(website(host), site, "{host}");
        }
    }

    #[test]
    fn list_on_disk() {
        let dir = std::env::temp_dir().join(format!("tern-exceptions-{:x}", crate::tools::random_u64()));
        let rule = |domain: &str| parse(domain, true, true).unwrap();
        save(&dir, "", rule("a.com")).unwrap();
        save(&dir, "", rule("b.com")).unwrap();
        assert!(save(&dir, "", rule("a.com")).is_err());
        assert!(save(&dir, "b.com", rule("a.com")).is_err());
        save(&dir, "b.com", rule("c.com")).unwrap();
        remove(&dir, "a.com").unwrap();
        assert_eq!(load(&dir), [rule("c.com")]);
        std::fs::write(path(&dir), r#"[{"domain":"com","subdomains":true,"enabled":true}]"#).unwrap();
        assert!(load(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
