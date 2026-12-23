use crate::config::Settings;

pub const START_URL: &str = "tern://start";
pub const SETTINGS_URL: &str = "tern://settings";
pub const HISTORY_URL: &str = "tern://history";
pub const BOOKMARKS_URL: &str = "tern://bookmarks";
pub const PASSWORDS_URL: &str = "tern://passwords";
pub const UPDATE_URL: &str = "tern://update";
pub const MEMORY_URL: &str = "tern://memory";
pub const BRAND: &str = "Tern";
pub const DOWNLOADS_URL: &str = "tern://downloads";
pub const SHORTCUTS_URL: &str = "tern://shortcuts";
pub const PRIVACY_URL: &str = "tern://privacy";
pub const TUTORIAL_URL: &str = "tern://tutorial";
pub const INTERNAL_URLS: [&str; 11] = [
    START_URL, SETTINGS_URL, HISTORY_URL, BOOKMARKS_URL, PASSWORDS_URL, UPDATE_URL, MEMORY_URL, DOWNLOADS_URL,
    SHORTCUTS_URL, PRIVACY_URL, TUTORIAL_URL,
];

/// The built-in pages of Silent Tern. The others belong to things it does not have.
pub const SILENT_URLS: [&str; 5] = [START_URL, SETTINGS_URL, TUTORIAL_URL, DOWNLOADS_URL, MEMORY_URL];

/// WebView2 cannot load custom schemes, so tern://start is served as http://ternui.start/ by a
/// handler inside the app. Nothing goes over the network.
pub const PAGE_SCHEME: &str = "ternui";
const PAGE_PREFIX: &str = "http://ternui.";

pub fn to_webview_url(url: &str) -> String {
    match url.strip_prefix("tern://") {
        Some(name) => match name.split_once('#') {
            Some((name, place)) => format!("{PAGE_PREFIX}{name}/#{place}"),
            None => format!("{PAGE_PREFIX}{name}/"),
        },
        None => url.to_string(),
    }
}

pub fn from_webview_url(url: &str) -> String {
    match url.strip_prefix(PAGE_PREFIX) {
        Some(rest) => format!("tern://{}", rest.split('/').next().unwrap_or("start")),
        None => url.to_string(),
    }
}

pub fn is_internal_url(url: &str) -> bool {
    url.starts_with("tern://")
}

pub fn is_web_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file://")
}

pub fn search_url(settings: &Settings, query: &str) -> String {
    let encoded = url_encode(query);
    match settings.search_engine.as_str() {
        "google" => format!("https://www.google.com/search?q={encoded}"),
        "brave" => format!("https://search.brave.com/search?q={encoded}"),
        "custom" => {
            let template = settings.custom_search_url.trim();
            if template.contains("{query}") {
                template.replace("{query}", &encoded)
            } else if template.contains("%s") {
                template.replace("%s", &encoded)
            } else {
                format!("{template}{encoded}")
            }
        }
        _ => format!("https://duckduckgo.com/?q={encoded}"),
    }
}

pub fn resolve_url(input: &str, settings: &Settings) -> String {
    let text = input.trim();
    if text.is_empty() {
        return START_URL.to_string();
    }
    let lower = text.to_lowercase();
    if let Some(rest) = lower.strip_prefix("tern:").or_else(|| lower.strip_prefix("rqute:")) {
        // tern://settings#downloads opens a page at one of its sections.
        let (name, place) = rest.split_once('#').unwrap_or((rest, ""));
        let url = format!("tern://{}", name.trim_matches('/'));
        let known = INTERNAL_URLS.into_iter().find(|known| *known == url).unwrap_or(START_URL);
        let named = known == url && !place.is_empty() && place.chars().all(|c| c.is_ascii_lowercase() || c == '-');
        return if named { format!("{known}#{place}") } else { known.to_string() };
    }
    if lower == "about:blank" {
        return lower;
    }
    if let Some((scheme, rest)) = text.split_once("://") {
        let scheme = scheme.to_lowercase();
        if matches!(scheme.as_str(), "http" | "https" | "file") {
            return format!("{scheme}://{rest}");
        }
    }
    let bytes = text.as_bytes();
    if bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/') {
        return format!("file:///{}", text.replace('\\', "/"));
    }
    if !text.contains(char::is_whitespace) {
        let host = lower.split(['/', '?', '#']).next().unwrap_or("");
        let host = host.split(':').next().unwrap_or("");
        let is_ip = host.split('.').count() == 4 && host.split('.').all(|part| part.parse::<u8>().is_ok());
        let last = host.rsplit('.').next().unwrap_or("");
        if host == "localhost" || host.ends_with(".localhost") || is_ip {
            // Local servers and routers rarely speak https.
            return format!("http://{text}");
        }
        if host.contains('.') && last.len() > 1 && !last.starts_with(|c: char| c.is_ascii_digit()) {
            return format!("https://{text}");
        }
    }
    search_url(settings, text)
}

pub fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string())
}

#[cfg(windows)]
pub fn copy_to_clipboard(text: &str) -> bool {
    clipboard_win::set_clipboard_string(text).is_ok()
}

#[cfg(not(windows))]
pub fn copy_to_clipboard(_text: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_searches() {
        let settings = Settings::default();
        for (input, url) in [
            ("example.com", "https://example.com"),
            ("HTTP://Example.com/A", "http://Example.com/A"),
            ("localhost:3000/x", "http://localhost:3000/x"),
            ("192.168.0.1", "http://192.168.0.1"),
            ("rqute://settings", SETTINGS_URL),
            ("tern:history", HISTORY_URL),
            ("tern://settings#exceptions", "tern://settings#exceptions"),
            ("tern://settings/#\"x", SETTINGS_URL),
            ("C:\\a b.html", "file:///C:/a b.html"),
            ("3.14", "https://duckduckgo.com/?q=3.14"),
            ("what is a.b", "https://duckduckgo.com/?q=what%20is%20a.b"),
            ("localhostess", "https://duckduckgo.com/?q=localhostess"),
        ] {
            assert_eq!(resolve_url(input, &settings), url, "{input}");
        }
        assert_eq!(to_webview_url("tern://settings#a"), "http://ternui.settings/#a");
        assert_eq!(from_webview_url("http://ternui.settings/#a"), SETTINGS_URL);
        for url in INTERNAL_URLS {
            assert_eq!(from_webview_url(&to_webview_url(url)), url);
        }
    }
}
