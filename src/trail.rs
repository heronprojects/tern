//! Back/Forward addresses of a tab whose page view was unloaded. WebView2 cannot restore the
//! history of a closed view, so Tern remembers the addresses and walks them itself.

use serde_json::Value;

use crate::util::{from_webview_url, is_internal_url, is_web_url};

/// More steps than anyone goes back.
const MAX: usize = 50;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Trail {
    /// Older pages, the nearest one last.
    pub back: Vec<String>,
    /// Newer pages, the nearest one last.
    pub forward: Vec<String>,
}

/// The pages before and after the current one, both in the order they were visited, from the
/// answer to `Page.getNavigationHistory`. None if the answer is not usable.
pub fn neighbours(answer: &str) -> Option<(Vec<String>, Vec<String>)> {
    let value: Value = serde_json::from_str(answer).ok()?;
    let current = value["currentIndex"].as_u64()? as usize;
    let entries = value["entries"].as_array()?;
    if current >= entries.len() {
        return None;
    }
    let urls = |list: &[Value]| -> Vec<String> {
        list.iter()
            .filter_map(|entry| entry["url"].as_str())
            .map(from_webview_url)
            .filter(|url| is_web_url(url) || is_internal_url(url))
            .collect()
    };
    Some((urls(&entries[..current]), urls(&entries[current + 1..])))
}

impl Trail {
    pub fn is_empty(&self) -> bool {
        self.back.is_empty() && self.forward.is_empty()
    }

    /// Takes over the history of a view that is about to be closed. It lies between the pages
    /// remembered from earlier views.
    pub fn absorb(&mut self, before: Vec<String>, after: Vec<String>) {
        self.back.extend(before);
        self.forward.extend(after.into_iter().rev());
        for list in [&mut self.back, &mut self.forward] {
            let extra = list.len().saturating_sub(MAX);
            list.drain(..extra);
        }
    }

    /// One step back or forward from `current`; returns the address to open.
    pub fn step(&mut self, back: bool, current: &str) -> Option<String> {
        let (from, to) = if back {
            (&mut self.back, &mut self.forward)
        } else {
            (&mut self.forward, &mut self.back)
        };
        let url = from.pop()?;
        to.push(current.to_string());
        Some(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_back_and_forward() {
        let answer = r#"{"currentIndex":2,"entries":[{"url":"http://ternui.start/"},{"url":"https://a.com/"},
            {"url":"https://b.com/"},{"url":"about:blank"},{"url":"https://c.com/"},{"url":"https://d.com/"}]}"#;
        let (before, after) = neighbours(answer).unwrap();
        assert_eq!(before, ["tern://start", "https://a.com/"]);
        assert_eq!(after, ["https://c.com/", "https://d.com/"]);

        let mut trail = Trail::default();
        trail.absorb(before, after);
        assert_eq!(trail.step(true, "https://b.com/").as_deref(), Some("https://a.com/"));
        assert_eq!(trail.step(true, "https://a.com/").as_deref(), Some("tern://start"));
        assert_eq!(trail.step(true, "tern://start"), None);
        for next in ["https://a.com/", "https://b.com/", "https://c.com/", "https://d.com/"] {
            assert_eq!(trail.step(false, "x").as_deref(), Some(next));
        }
        assert_eq!(trail.step(false, "x"), None);
    }

    #[test]
    fn unusable_answers() {
        for bad in ["", "null", "{}", r#"{"currentIndex":3,"entries":[]}"#] {
            assert_eq!(neighbours(bad), None, "{bad}");
        }
    }
}
