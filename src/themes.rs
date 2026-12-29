//! Custom themes: JSON files in `%APPDATA%\Tern\themes` that restyle Tern's window chrome and
//! built-in pages. Themes are visual only. A theme holds colour variables and CSS, never scripts,
//! HTML or anything that can load from the network: every CSS feature that could make a request
//! (`url()`, `@import`, `@font-face`, `image-set()`, ...) is refused, and so are escapes and `<`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::config::base_dir;

/// Longest CSS a theme may carry, in bytes.
pub const MAX_CSS: usize = 100_000;
/// Most colour variables a theme may set.
pub const MAX_COLORS: usize = 200;

#[derive(Debug, Clone, Default)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub dark: bool,
    pub colors: BTreeMap<String, String>,
    pub chrome_css: String,
    pub page_css: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ThemeFile {
    name: String,
    dark: Option<bool>,
    colors: BTreeMap<String, String>,
    chrome_css: String,
    page_css: String,
}

impl Theme {
    /// The colours as CSS declarations for a `:root` block.
    pub fn css_vars(&self) -> String {
        self.colors.iter().map(|(name, value)| format!("{name}:{value};")).collect()
    }

    /// What the window chrome gets: dark/light base, colours and its own CSS.
    pub fn chrome_json(&self) -> serde_json::Value {
        serde_json::json!({ "dark": self.dark, "colors": self.colors, "css": self.chrome_css })
    }
}

/// The themes folder of this user: `%APPDATA%\Tern\themes`.
pub fn dir() -> PathBuf {
    base_dir().join("themes")
}

/// Creates the themes folder if it is missing and returns it.
pub fn ensure_dir() -> PathBuf {
    let path = dir();
    let _ = std::fs::create_dir_all(&path);
    path
}

/// A file name without path parts: the theme's id.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && !id.starts_with('.')
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.'))
}

/// Reads one theme file. `None` if it is missing or not usable.
fn load_in(dir: &Path, id: &str) -> Option<Theme> {
    if !valid_id(id) {
        return None;
    }
    let text = std::fs::read_to_string(dir.join(format!("{id}.json"))).ok()?;
    parse(id, &text).ok()
}

/// Loads the theme called `id` from the themes folder.
pub fn load(id: &str) -> Option<Theme> {
    let id = id.trim();
    if id.is_empty() {
        return None;
    }
    load_in(&dir(), id)
}

/// Reads a themes folder: the usable themes (sorted by name) and the problems of the rest
/// (file name, reason).
fn scan_in(dir: &Path) -> (Vec<Theme>, Vec<(String, String)>) {
    let mut found = Vec::new();
    let mut errors = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (found, errors);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()).map(str::to_string) else {
            continue;
        };
        let file = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| id.clone());
        match std::fs::read_to_string(&path) {
            Ok(text) => match parse(&id, &text) {
                Ok(theme) => found.push(theme),
                Err(err) => errors.push((file, err)),
            },
            Err(err) => errors.push((file, err.to_string())),
        }
    }
    found.sort_by_key(|theme| theme.name.to_lowercase());
    errors.sort();
    (found, errors)
}

/// Lists the themes in the themes folder (creating the folder if it is missing), with the
/// problems of theme files that were refused.
pub fn scan() -> (Vec<Theme>, Vec<(String, String)>) {
    scan_in(&ensure_dir())
}

fn parse(id: &str, text: &str) -> Result<Theme, String> {
    let file: ThemeFile = serde_json::from_str(text).map_err(|err| format!("not valid JSON: {err}"))?;
    if file.colors.len() > MAX_COLORS {
        return Err(format!("more than {MAX_COLORS} colours"));
    }
    let mut colors = BTreeMap::new();
    for (name, value) in &file.colors {
        let name = clean_var(name).ok_or_else(|| format!("bad colour name {name:?}"))?;
        let value = clean_value(value).ok_or_else(|| format!("bad colour value for {name}"))?;
        colors.insert(name, value);
    }
    let chrome_css = clean_css(&file.chrome_css)?;
    let page_css = clean_css(&file.page_css)?;
    let name = file.name.trim();
    let name = if name.is_empty() { id.to_string() } else { name.chars().take(60).collect() };
    Ok(Theme { id: id.to_string(), name, dark: file.dark.unwrap_or(true), colors, chrome_css, page_css })
}

/// `--accent`, `--tab-h` and so on: a CSS custom property name, nothing else.
fn clean_var(name: &str) -> Option<String> {
    let name = name.trim();
    let rest = name.strip_prefix("--")?;
    let ok = !rest.is_empty()
        && name.len() <= 64
        && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| name.to_string())
}

/// A colour value such as `#4c9bff`, `rgba(76, 155, 255, 0.2)` or `transparent`. No `;`, quotes,
/// slashes or anything that could start another declaration or a request.
fn clean_value(value: &str) -> Option<String> {
    let value = value.trim();
    let ok = !value.is_empty()
        && value.len() <= 200
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '#' | '(' | ')' | ',' | '.' | '%' | '-' | '_' | ' '));
    let low = value.to_ascii_lowercase();
    let loads = ["url(", "src(", "image(", "image-set(", "cross-fade(", "element(", "expression("]
        .iter()
        .any(|needle| low.contains(needle));
    (ok && !loads).then(|| value.to_string())
}

/// Refuses CSS that could load something from the network or break out of its `<style>`.
/// Comments are removed first, so nothing can hide behind them.
fn clean_css(css: &str) -> Result<String, String> {
    if css.len() > MAX_CSS {
        return Err(format!("CSS is longer than {MAX_CSS} bytes"));
    }
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => rest = "",
        }
    }
    out.push_str(rest);
    let low = out.to_ascii_lowercase();
    for (needle, what) in [
        ("<", "HTML tags"),
        ("\\", "backslash escapes"),
        ("url(", "url()"),
        ("src(", "src()"),
        ("image-set(", "image-set()"),
        ("image(", "image()"),
        ("cross-fade(", "cross-fade()"),
        ("element(", "element()"),
        ("@import", "@import"),
        ("@font-face", "@font-face"),
        ("@namespace", "@namespace"),
        ("@document", "@document"),
        ("expression(", "expression()"),
        ("javascript:", "javascript:"),
        ("vbscript:", "vbscript:"),
        ("-moz-binding", "-moz-binding"),
        ("behavior:", "behavior"),
        ("http:", "http:"),
        ("https:", "https:"),
        ("ftp:", "ftp:"),
        ("file:", "file:"),
        ("data:", "data:"),
        ("//", "//"),
    ] {
        if low.contains(needle) {
            return Err(format!("CSS may not contain {what}"));
        }
    }
    Ok(out.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_cannot_reach_the_network() {
        for bad in [
            "body { background: url(https://example.com/x.png) }",
            "body { background: URL('https://example.com/x.png') }",
            "@import 'https://example.com/a.css';",
            "@font-face { font-family: x; src: url(https://example.com/f.woff2) }",
            "body { background: image-set('https://example.com/x.png' 1x) }",
            "body { background: -webkit-image-set(url(x) 1x) }",
            "body { content: '</style><script>alert(1)</script>' }",
            "body { background: u\\72 l(https://example.com/x.png) }",
            "body { behavior: url(x.htc) }",
            "body { background: /* x */ url(//example.com/x) }",
            "body { width: expression(alert(1)) }",
            "body { background: cross-fade(url(a), url(b), 50%) }",
        ] {
            assert!(clean_css(bad).is_err(), "{bad}");
        }
        for good in [
            ":root { --tab-h: 38px !important; }",
            "#tabbar { box-shadow: inset 0 -1px 0 #000; }",
            ".tab.active { background: linear-gradient(#222, #111); }",
            "@media (max-width: 800px) { #status-tabs { display: none; } }",
            "/* a comment */ .card { border: 1px solid #333; }",
        ] {
            assert!(clean_css(good).is_ok(), "{good}");
        }
        assert_eq!(clean_css("/* only */").unwrap(), "");
        assert_eq!(clean_css("a { color: red; } /* tail").unwrap(), "a { color: red; }");
    }

    #[test]
    fn colours_are_checked() {
        assert_eq!(clean_var("--accent").as_deref(), Some("--accent"));
        assert_eq!(clean_var("--tab-h").as_deref(), Some("--tab-h"));
        for bad in ["accent", "--", "--a b", "--a;color:red", "--a:url(x)", "--a{b}"] {
            assert_eq!(clean_var(bad), None, "{bad}");
        }
        for good in ["#4c9bff", "#4c9bff80", "rgba(76, 155, 255, 0.2)", "red", "transparent", "var(--x)"] {
            assert_eq!(clean_value(good).as_deref(), Some(good));
        }
        for bad in ["red; } body { background: url(x)", "url(x)", "expression(1)", "#fff!important", "\"red\""] {
            assert_eq!(clean_value(bad), None, "{bad}");
        }
    }

    #[test]
    fn reads_themes_from_a_folder() {
        let dir = std::env::temp_dir().join(format!("tern-themes-{:x}", crate::tools::random_u64()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("aurora.json"),
            r##"{
                "name": "Aurora", "dark": false,
                "colors": { "--accent": "#0a7", "--frame": "#101820" },
                "chrome_css": "#tabbar { background: #101820; }",
                "page_css": ".card { border-color: #0a7; }"
            }"##,
        )
        .unwrap();
        std::fs::write(dir.join("broken.json"), "{ not json").unwrap();
        std::fs::write(dir.join("bad-color.json"), r##"{"name":"Bad","colors":{"--accent":"url(x)"}}"##).unwrap();
        std::fs::write(dir.join("evil.json"), r##"{"name":"Evil","chrome_css":"body{background:url(https://example.com/x.png)}"}"##).unwrap();
        std::fs::write(dir.join("notes.txt"), "not a theme").unwrap();
        let (list, errors) = scan_in(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(errors.len(), 3);
        assert!(errors.iter().any(|(file, err)| file == "evil.json" && err.contains("url()")));
        let theme = load_in(&dir, "aurora").unwrap();
        assert_eq!((theme.name.as_str(), theme.dark), ("Aurora", false));
        assert_eq!(theme.colors["--accent"], "#0a7");
        assert_eq!(theme.chrome_css, "#tabbar { background: #101820; }");
        assert_eq!(theme.page_css, ".card { border-color: #0a7; }");
        assert_eq!(theme.css_vars(), "--accent:#0a7;--frame:#101820;");
        assert!(load_in(&dir, "broken").is_none() && load_in(&dir, "evil").is_none());
        assert!(load_in(&dir, "../aurora").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_theme_can_restyle_the_ui() {
        let dir = std::env::temp_dir().join(format!("tern-themes-{:x}", crate::tools::random_u64()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("ember.json"),
            r##"{
                "name": "Ember",
                "colors": { "--accent": "#ff5500", "--frame": "#101010" },
                "chrome_css": ":root { --tab-h: 36px !important; } #tabbar { box-shadow: inset 0 -2px 0 var(--accent); }",
                "page_css": ".head h1 { color: var(--accent); } .card { border-left: 3px solid var(--accent); }"
            }"##,
        )
        .unwrap();
        let (list, errors) = scan_in(&dir);
        assert!(errors.is_empty() && list.len() == 1);
        let theme = load_in(&dir, "ember").unwrap();
        // Colours reach both the window and the built-in pages.
        assert!(theme.css_vars().contains("--accent:#ff5500;"));
        // The window gets its colours, base look and its own CSS.
        let chrome = theme.chrome_json();
        assert_eq!(chrome["dark"].as_bool(), Some(true));
        assert_eq!(chrome["colors"]["--accent"], "#ff5500");
        assert!(chrome["css"].as_str().unwrap().contains("--tab-h: 36px !important;"));
        assert!(chrome["css"].as_str().unwrap().contains("#tabbar"));
        // Built-in pages get their own CSS.
        assert!(theme.page_css.contains(".head h1") && theme.page_css.contains(".card"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
