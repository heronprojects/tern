use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const KEY_ACTIONS: &[(&str, &str)] = &[
    ("new_tab", "New tab"),
    ("close_tab", "Close tab"),
    ("reopen_tab", "Reopen last closed tab"),
    ("focus_url", "Focus URL bar"),
    ("reload", "Reload page"),
    ("copy_url", "Copy current URL"),
    ("back", "Go back"),
    ("forward", "Go forward"),
    ("next_tab", "Next tab"),
    ("prev_tab", "Previous tab"),
    ("find", "Find in page"),
    ("zoom_in", "Zoom in"),
    ("zoom_out", "Zoom out"),
    ("zoom_reset", "Reset zoom"),
    ("toggle_bookmark", "Bookmark current page"),
    ("fullscreen", "Fullscreen"),
    ("silent", "Open Silent Tern"),
    ("assistant", "Tern Assistant"),
    ("downloads", "Downloads"),
    ("add_shortcut", "Add website to shortcuts"),
    ("devtools", "Developer tools"),
    ("quit", "Quit Tern"),
];

pub fn default_keybindings() -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for (action, combo) in [
        ("new_tab", "ctrl+t"),
        ("close_tab", "ctrl+w"),
        ("reopen_tab", "ctrl+shift+t"),
        ("focus_url", "ctrl+l"),
        ("reload", "ctrl+r"),
        ("copy_url", "yy"),
        ("back", "alt+left"),
        ("forward", "alt+right"),
        ("next_tab", "ctrl+tab"),
        ("prev_tab", "ctrl+shift+tab"),
        ("find", "ctrl+f"),
        ("zoom_in", "ctrl+plus"),
        ("zoom_out", "ctrl+minus"),
        ("zoom_reset", "ctrl+0"),
        ("toggle_bookmark", "ctrl+d"),
        ("fullscreen", "f11"),
        ("silent", "ctrl+shift+n"),
        ("assistant", "ctrl+shift+a"),
        ("downloads", "ctrl+j"),
        ("add_shortcut", "ctrl+shift+d"),
        ("devtools", "f12"),
        ("quit", "ctrl+q"),
    ] {
        map.insert(action.to_string(), combo.to_string());
    }
    map
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub search_engine: String,
    pub custom_search_url: String,
    pub homepage: String,
    /// A background tab is frozen after this time. Its page stays as it is. 0 = never.
    pub sleep_timeout_secs: u64,
    /// A background tab is unloaded after this time, unless something in it is unsaved. 0 = never.
    pub suspend_timeout_secs: u64,
    pub keep_audio_tabs: bool,
    pub restore_session: bool,
    pub font_family: String,
    pub ui_scale: f64,
    pub compact_mode: bool,
    pub block_trackers: bool,
    /// Show a scrollbar on pages. Off by default: the mouse wheel scrolls.
    pub show_scrollbars: bool,
    /// Tick the "I am human" box of Turnstile / reCAPTCHA / hCaptcha when one appears.
    pub captcha_helper: bool,
    /// Where downloads are saved.
    pub download_dir: String,
    /// Open tern://tutorial at every start.
    pub show_tutorial: bool,
    pub keybindings: BTreeMap<String, String>,
    /// Tern Assistant may read the text of the website in the active tab.
    pub assistant_page_access: bool,
    /// The assistant already asked "Give Tern Assistant access to the websites you're viewing?".
    pub assistant_asked: bool,
    /// File name (without `.json`) of the custom theme in the themes folder. Empty: none.
    pub custom_theme: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "system".to_string(),
            search_engine: "duckduckgo".to_string(),
            custom_search_url: "https://duckduckgo.com/?q={query}".to_string(),
            homepage: "tern://start".to_string(),
            sleep_timeout_secs: 60,
            suspend_timeout_secs: 300,
            keep_audio_tabs: true,
            restore_session: true,
            font_family: String::new(),
            ui_scale: 1.0,
            compact_mode: false,
            block_trackers: true,
            show_scrollbars: false,
            captcha_helper: true,
            download_dir: crate::downloads::DEFAULT_DIR.to_string(),
            show_tutorial: true,
            keybindings: default_keybindings(),
            assistant_page_access: false,
            assistant_asked: false,
            custom_theme: String::new(),
        }
    }
}

impl Settings {
    pub fn sanitize(&mut self) {
        let defaults = Settings::default();
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            self.theme = defaults.theme;
        }
        if !matches!(
            self.search_engine.as_str(),
            "duckduckgo" | "google" | "brave" | "custom"
        ) {
            self.search_engine = defaults.search_engine;
        }
        if self.custom_search_url.trim().is_empty() {
            self.custom_search_url = defaults.custom_search_url;
        }
        if self.homepage.trim().is_empty() {
            self.homepage = defaults.homepage;
        }
        self.homepage = current_url(&self.homepage);
        self.sleep_timeout_secs = self.sleep_timeout_secs.min(86_400);
        self.suspend_timeout_secs = self.suspend_timeout_secs.min(86_400);
        self.download_dir = self.download_dir.trim().to_string();
        if self.download_dir.is_empty() {
            self.download_dir = defaults.download_dir;
        }
        if !self.ui_scale.is_finite() {
            self.ui_scale = 1.0;
        }
        self.ui_scale = self.ui_scale.clamp(0.75, 1.5);
        self.font_family = self.font_family.trim().to_string();
        let theme = self.custom_theme.trim().to_string();
        self.custom_theme = if crate::themes::valid_id(&theme) { theme } else { String::new() };
        let default_keys = default_keybindings();
        for (action, combo) in default_keys {
            match self.keybindings.get(&action) {
                Some(value) if !value.trim().is_empty() => {}
                _ => {
                    self.keybindings.insert(action, combo);
                }
            }
        }
        self.keybindings
            .retain(|action, _| KEY_ACTIONS.iter().any(|(name, _)| name == action));
    }
}

/// Settings of Silent Tern. The only thing it keeps, together with the website exceptions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SilentSettings {
    /// "duckduckgo" or "brave"; the others do not work through Tor.
    pub search_engine: String,
    pub ui_scale: f64,
    pub compact_mode: bool,
    pub show_scrollbars: bool,
    pub show_tutorial: bool,
    pub block_trackers: bool,
    pub allow_downloads: bool,
}

impl Default for SilentSettings {
    fn default() -> Self {
        Self {
            search_engine: "duckduckgo".into(),
            ui_scale: 1.0,
            compact_mode: false,
            show_scrollbars: false,
            show_tutorial: true,
            block_trackers: true,
            allow_downloads: false,
        }
    }
}

impl SilentSettings {
    fn path(dir: &Path) -> PathBuf {
        dir.join("silent.json")
    }

    /// Until something is changed, the look follows the normal Tern.
    pub fn load(dir: &Path, normal: &Settings) -> Self {
        let mut silent = if Self::path(dir).exists() {
            load_json(&Self::path(dir))
        } else {
            Self {
                search_engine: normal.search_engine.clone(),
                ui_scale: normal.ui_scale,
                compact_mode: normal.compact_mode,
                show_scrollbars: normal.show_scrollbars,
                ..Self::default()
            }
        };
        silent.sanitize();
        silent
    }

    pub fn store(&self, dir: &Path) -> Result<(), String> {
        save_json(&Self::path(dir), self)
    }

    fn sanitize(&mut self) {
        if !matches!(self.search_engine.as_str(), "duckduckgo" | "brave") {
            self.search_engine = "duckduckgo".into();
        }
        self.ui_scale = if self.ui_scale.is_finite() { self.ui_scale.clamp(0.75, 1.5) } else { 1.0 };
    }

    /// Changes one setting from the page. False if there is no such setting or value.
    pub fn set(&mut self, key: &str, value: &serde_json::Value) -> bool {
        let Ok(mut all) = serde_json::to_value(&*self) else { return false };
        match all.get_mut(key) {
            Some(slot) => *slot = value.clone(),
            None => return false,
        }
        let Ok(next) = serde_json::from_value(all) else { return false };
        *self = next;
        self.sanitize();
        true
    }

    /// Puts them over the settings of the normal Tern, which Silent Tern starts with.
    pub fn apply(&self, settings: &mut Settings) {
        settings.search_engine = self.search_engine.clone();
        settings.ui_scale = self.ui_scale;
        settings.compact_mode = self.compact_mode;
        settings.show_scrollbars = self.show_scrollbars;
        settings.show_tutorial = self.show_tutorial;
        settings.block_trackers = self.block_trackers;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub time: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SessionFile {
    pub tabs: Vec<SessionTab>,
    pub active: usize,
}

/// Built-in addresses were called rqute:// before the rename.
pub fn current_url(url: &str) -> String {
    match url.strip_prefix("rqute://") {
        Some(rest) => format!("tern://{rest}"),
        None => url.to_string(),
    }
}

/// The data folder of the active profile.
pub fn config_dir() -> PathBuf {
    let base = base_dir();
    crate::profiles::dir(&base, crate::profiles::current(&base))
}

/// The data folder of Tern itself: the first profile, and the list of the others.
pub fn base_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TERN_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    profile_root(&base)
}

/// The data folder under `base` is `Tern`. A folder from before the rename (`rqute`) is moved
/// to `Tern`, so tabs, history, logins and themes survive. If the move fails, the old folder is
/// used for this start.
fn profile_root(base: &Path) -> PathBuf {
    let (dir, old) = (base.join("Tern"), base.join("rqute"));
    if old.exists() && !dir.exists() {
        if std::fs::rename(&old, &dir).is_err() {
            return old;
        }
    }
    dir
}

pub fn load_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => T::default(),
    }
}

pub fn save_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let text = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    // Write a new file and swap it in, so a crash never leaves half a file behind.
    let temp = path.with_extension("tmp");
    fs::write(&temp, text)
        .and_then(|_| fs::rename(&temp, path))
        .map_err(|err| format!("Could not save {}: {err}", path.display()))
}

fn log_error(result: Result<(), String>) {
    if let Err(err) = result {
        eprintln!("tern: {err}");
    }
}

pub fn settings_path(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}
pub fn history_path(dir: &Path) -> PathBuf {
    dir.join("history.json")
}
pub fn bookmarks_path(dir: &Path) -> PathBuf {
    dir.join("bookmarks.json")
}
pub fn session_path(dir: &Path) -> PathBuf {
    dir.join("session.json")
}

pub fn load_settings(dir: &Path) -> Settings {
    let mut settings: Settings = load_json(&settings_path(dir));
    settings.sanitize();
    settings
}

pub fn save_settings(dir: &Path, settings: &Settings) {
    log_error(save_json(&settings_path(dir), settings));
}

pub fn load_history(dir: &Path) -> Vec<HistoryEntry> {
    load_json::<Vec<HistoryEntry>>(&history_path(dir))
}

pub fn save_history(dir: &Path, history: &[HistoryEntry]) {
    log_error(save_json(&history_path(dir), &history));
}

pub fn load_bookmarks(dir: &Path) -> Vec<Bookmark> {
    load_json::<Vec<Bookmark>>(&bookmarks_path(dir))
}

pub fn save_bookmarks(dir: &Path, bookmarks: &[Bookmark]) {
    log_error(save_json(&bookmarks_path(dir), bookmarks));
}

pub fn load_session(dir: &Path) -> SessionFile {
    let mut session: SessionFile = load_json(&session_path(dir));
    for tab in &mut session.tabs {
        tab.url = current_url(&tab.url);
    }
    session
}

pub fn save_session(dir: &Path, session: &SessionFile) {
    log_error(save_json(&session_path(dir), session));
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn silent_settings() {
        let dir = std::env::temp_dir().join(format!("tern-silent-settings-{:x}", crate::tools::random_u64()));
        let normal = Settings { ui_scale: 1.25, search_engine: "google".into(), ..Settings::default() };
        let mut silent = SilentSettings::load(&dir, &normal);
        assert_eq!((silent.ui_scale, silent.search_engine.as_str(), silent.allow_downloads), (1.25, "duckduckgo", false));
        assert!(silent.set("allow_downloads", &json!(true)) && silent.set("ui_scale", &json!(9)));
        // The old "Made-up PC" switch is gone; an old silent.json that still has it is read fine.
        assert!(!silent.set("nonsense", &json!(true)) && !silent.set("disguise", &json!(true)));
        assert_eq!(silent.ui_scale, 1.5);
        silent.store(&dir).unwrap();
        assert_eq!(SilentSettings::load(&dir, &Settings::default()), silent);
        // A silent.json from before the switch was removed still loads.
        let raw = std::fs::read_to_string(SilentSettings::path(&dir)).unwrap().replacen('{', "{\"disguise\":true,", 1);
        std::fs::write(SilentSettings::path(&dir), raw).unwrap();
        assert_eq!(SilentSettings::load(&dir, &Settings::default()), silent);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_folder_is_moved_to_tern() {
        let base = std::env::temp_dir().join(format!("tern-root-{:x}", crate::tools::random_u64()));
        let old = base.join("rqute");
        std::fs::create_dir_all(old.join("themes")).unwrap();
        std::fs::write(old.join("settings.json"), "{}").unwrap();
        std::fs::write(old.join("themes").join("t.json"), "{}").unwrap();
        assert_eq!(profile_root(&base), base.join("Tern"));
        assert!(!old.exists());
        assert!(base.join("Tern").join("settings.json").exists());
        assert!(base.join("Tern").join("themes").join("t.json").exists());
        // The next start finds Tern already there and leaves it alone.
        assert_eq!(profile_root(&base), base.join("Tern"));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
