//! Connects permissions, downloads, profiles, shortcuts, the privacy page and website exceptions
//! with the window: menus, the question bar, and the messages of the built-in pages.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use wry::{MemoryUsageLevel, WebView, WebViewExtWindows};

use crate::downloads::{self, Hub, Notice, SharedHub};
use crate::config::SilentSettings;
use crate::exceptions::{self, Exception};
use crate::native_menu::{self, Entry};
use crate::permissions::{self, SharedGate, State, KINDS, POPUPS};
use crate::privacy::{self, Stats};
use crate::shortcuts::{Shortcut, Shortcuts};
use crate::util::{
    is_web_url, DOWNLOADS_URL, HISTORY_URL, MEMORY_URL, PASSWORDS_URL, PRIVACY_URL, SETTINGS_URL, SHORTCUTS_URL,
    START_URL, TUTORIAL_URL, UPDATE_URL,
};
use crate::themes;
use crate::view_events::{self, ViewEvent};
use crate::{config, profiles, window_frame, App, Tab, UserEvent};

/// A security check that is still there after this time counts as stuck.
const CHECK_STUCK: Duration = Duration::from_secs(45);
/// So does one that starts again this many times.
const CHECK_REPEATS: u32 = 3;

/// Cloudflare defines this object on its check pages only. It is read, never touched.
const CHECK_PAGE_JS: &str = "!!window._cf_chl_opt";

const PAGE_INFO_JS: &str = r#"(function () {
  var nav = performance.getEntriesByType("navigation")[0] || {}, all = performance.getEntriesByType("resource"), bytes = nav.transferSize || 0;
  all.forEach(function (r) { bytes += r.transferSize || 0; });
  return { title: document.title, url: location.href, type: document.contentType, charset: document.characterSet,
    mode: document.compatMode === "CSS1Compat" ? "Standards" : "Quirks", modified: document.lastModified, lang: document.documentElement.lang,
    protocol: nav.nextHopProtocol || "", status: nav.responseStatus || 0, load: Math.round(nav.loadEventEnd || 0), requests: all.length + 1,
    bytes: bytes, elements: document.getElementsByTagName("*").length, scripts: document.scripts.length, frames: window.length,
    secure: window.isSecureContext };
})()"#;

/// A question in the bar above the page.
pub struct Prompt {
    id: u64,
    tab: u64,
    text: String,
    ask: Ask,
}

enum Ask {
    Permission { request: u64, origin: String, kind: &'static str },
    Popup { origin: String, urls: Vec<String> },
    /// A download has nowhere to go.
    Folder { download: u64 },
    /// Silent Tern: a website is stuck in its security check.
    Stuck { host: String },
}

/// What to start after this window has ended.
pub enum Relaunch {
    Profile(String),
    /// Silent Tern with a new identity.
    Silent,
}

impl Ask {
    fn choices(&self) -> &'static [&'static str] {
        match self {
            Self::Permission { .. } => &["Allow", "Allow once", "Block"],
            Self::Popup { .. } => &["Allow", "Open once", "Block"],
            Self::Folder { .. } => &["Choose folder", "Cancel download"],
            Self::Stuck { .. } => &["New Tor route", "Add to Website Exceptions"],
        }
    }
}

struct Challenge {
    host: String,
    count: u32,
    since: Instant,
    /// When to look again, for checks that never reload.
    look_at: Option<Instant>,
}

/// The state of everything in this file.
pub struct More {
    pub gate: SharedGate,
    pub hub: SharedHub,
    /// True for the normal browser: not Silent Tern, not `--headless` or `--mcp`.
    plain: bool,
    /// `--headless` and `--mcp` never save files.
    cli: bool,
    pub silent: SilentSettings,
    pub shortcuts: Shortcuts,
    /// "Add to shortcuts": the website for the dialog on tern://shortcuts.
    draft: Option<Value>,
    pub stats: Stats,
    pub stats_dirty: bool,
    exceptions: Vec<Exception>,
    prompts: Vec<Prompt>,
    next_prompt: u64,
    /// Closed tabs whose view must live until its downloads are done.
    finishing: Vec<Tab>,
    challenges: HashMap<u64, Challenge>,
    /// Websites the exception was already offered for.
    offered: HashSet<String>,
    pub relaunch: Option<Relaunch>,
}

impl More {
    /// Silent Tern only gets its own settings and the website exceptions; nothing else of the
    /// profile.
    pub fn new(dir: &Path, download_dir: &str, silent: Option<SilentSettings>, cli: bool) -> Self {
        let plain = silent.is_none() && !cli;
        let gate = SharedGate::default();
        let mut hub = Hub::default();
        let (mut shortcuts, mut stats) = (Shortcuts::default(), Stats::default());
        if plain {
            gate.borrow_mut().list = permissions::Permissions::load(dir);
            hub = Hub::load(dir, download_dir);
            shortcuts = Shortcuts::load(dir);
            stats = Stats::load(dir);
        }
        if let Some(silent) = &silent {
            hub.dir = download_dir.into();
            hub.allowed = silent.allow_downloads;
        }
        Self {
            gate,
            hub: Rc::new(RefCell::new(hub)),
            plain,
            cli,
            shortcuts,
            draft: None,
            stats,
            stats_dirty: false,
            exceptions: if silent.is_some() { exceptions::load(dir) } else { Vec::new() },
            silent: silent.unwrap_or_default(),
            prompts: Vec::new(),
            next_prompt: 0,
            finishing: Vec::new(),
            challenges: HashMap::new(),
            offered: HashSet::new(),
            relaunch: None,
        }
    }

    pub fn next_look(&self) -> Option<Instant> {
        self.challenges.values().filter_map(|item| item.look_at).min()
    }

    pub fn has_prompt(&self, tab: u64) -> bool {
        self.prompts.iter().any(|prompt| prompt.tab == tab)
    }
}

/// "example.com" for `https://example.com`, for messages.
fn short(origin: &str) -> &str {
    origin.strip_prefix("https://").unwrap_or(origin)
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or("")
}

fn number(value: &Value, name: &str) -> u64 {
    value.get(name).and_then(Value::as_u64).unwrap_or(0)
}

impl App {
    // ---------------- Question bar ----------------

    pub fn active_prompt(&self) -> Option<&Prompt> {
        // The question of a download outlives its tab and is then shown everywhere.
        self.more.prompts.iter().find(|prompt| prompt.tab == self.active_id || self.index_of(prompt.tab).is_none())
    }

    /// Bars between the toolbar and the page.
    pub fn bars(&self) -> f64 {
        self.find_open as u8 as f64 + self.active_prompt().is_some() as u8 as f64
    }

    pub fn prompt_json(&self) -> Value {
        self.active_prompt().map_or(Value::Null, |prompt| {
            json!({ "id": prompt.id, "text": prompt.text, "choices": prompt.ask.choices() })
        })
    }

    fn ask(&mut self, tab: u64, text: String, ask: Ask) {
        self.more.next_prompt += 1;
        self.more.prompts.push(Prompt { id: self.more.next_prompt, tab, text, ask });
        if tab == self.active_id {
            self.leave_fullscreen();
            self.apply_bounds();
        }
        self.push_state();
    }

    fn answer(&mut self, id: u64, choice: Option<u64>) {
        let Some(at) = self.more.prompts.iter().position(|prompt| prompt.id == id) else { return };
        let Prompt { tab, ask, .. } = self.more.prompts.remove(at);
        match ask {
            Ask::Permission { request, origin, kind } => {
                self.more.prompts.retain(|prompt| {
                    !matches!(&prompt.ask, Ask::Permission { origin: o, kind: k, .. } if *o == origin && *k == kind)
                });
                match choice {
                    Some(0) => self.set_permission(&origin, kind, State::Allow),
                    Some(2) => self.set_permission(&origin, kind, State::Block),
                    _ => {}
                }
                permissions::answer(&self.more.gate, request, matches!(choice, Some(0 | 1)));
            }
            Ask::Popup { origin, urls } => {
                match choice {
                    Some(0) => self.set_permission(&origin, POPUPS, State::Allow),
                    Some(2) => self.set_permission(&origin, POPUPS, State::Block),
                    _ => {}
                }
                if matches!(choice, Some(0 | 1)) {
                    for url in urls {
                        self.open_window(tab, url);
                    }
                }
            }
            Ask::Folder { download } => {
                let chosen = matches!(choice, Some(0)).then(|| self.choose_download_dir());
                let save = match chosen {
                    // The dialog was closed or the folder is no good: ask again.
                    Some(false) => {
                        let text = "The download still needs a folder it can be saved in.".into();
                        self.ask(tab, text, Ask::Folder { download });
                        return;
                    }
                    Some(true) => true,
                    None => false,
                };
                let result = downloads::continue_stuck(&self.more.hub, download, save, self.download_emitter(tab));
                if let Err(problem) = result {
                    self.ask(tab, format!("Cannot save the download: {problem}."), Ask::Folder { download });
                    return;
                }
                self.downloads_changed();
            }
            Ask::Stuck { host } => match choice {
                Some(0) => self.new_route(&host),
                Some(1) => self.add_exception(&host),
                _ => {}
            },
        }
        self.apply_bounds();
        self.push_state();
        self.focus_content();
    }

    /// The page that asked is gone.
    pub fn drop_page_prompts(&mut self, tab: u64) {
        let gone = |prompt: &Prompt| {
            prompt.tab == tab && matches!(prompt.ask, Ask::Permission { .. } | Ask::Popup { .. })
        };
        if !self.more.prompts.iter().any(gone) {
            return;
        }
        let gate = self.more.gate.clone();
        self.more.prompts.retain(|prompt| {
            if gone(prompt) {
                if let Ask::Permission { request, .. } = prompt.ask {
                    permissions::answer(&gate, request, false);
                }
            }
            !gone(prompt)
        });
        if tab == self.active_id {
            self.apply_bounds();
        }
        self.push_state();
    }

    // ---------------- Views ----------------

    /// Connects a new page view with permissions, pop-ups and downloads.
    pub fn attach_features(&self, view: &WebView, tab: u64) {
        let webview = view.webview();
        let proxy = self.proxy.clone();
        let emit = move |event| {
            let _ = proxy.send_event(UserEvent::View { tab, event });
        };
        let windows = view_events::attach_new_window(&webview, emit.clone());
        // Silent Tern refuses every permission on its own (see build_content_view).
        let permissions = if self.silent.is_some() {
            Ok(())
        } else {
            permissions::attach(&webview, self.more.gate.clone(), move |request, origin, kind| {
                emit(ViewEvent::Permission { request, origin, kind });
            })
        };
        let hub = (!self.more.cli).then(|| self.more.hub.clone());
        let downloads = downloads::attach(&webview, tab, hub, self.download_emitter(tab));
        if let Err(err) = windows.and(permissions).and(downloads) {
            eprintln!("tern: view features error: {err}");
        }
    }

    /// Once the chrome exists: bring the engine's own permission list in line.
    pub fn sync_permissions(&self) {
        let Some(chrome) = self.chrome.as_ref().filter(|_| self.more.plain) else { return };
        let proxy = self.proxy.clone();
        let changed = move || {
            let _ = proxy.send_event(UserEvent::PermissionsChanged);
        };
        if let Err(err) = permissions::sync(&chrome.webview(), self.more.gate.clone(), changed) {
            eprintln!("tern: permission sync error: {err}");
        }
    }

    pub fn on_permission(&mut self, tab: u64, request: u64, origin: String, kind: &'static str) {
        // Nobody is there to answer in command line mode.
        if self.index_of(tab).is_none() || self.more.cli {
            permissions::answer(&self.more.gate, request, false);
            return;
        }
        let same = self.more.prompts.iter().any(|prompt| {
            prompt.tab == tab
                && matches!(&prompt.ask, Ask::Permission { origin: o, kind: k, .. } if *o == origin && *k == kind)
        });
        if same {
            // Answered together with the first one.
            return;
        }
        let wish = permissions::by_id(kind).map_or("use a permission", |kind| kind.wish);
        self.ask(tab, format!("{} wants to {wish}", short(&origin)), Ask::Permission { request, origin, kind });
    }

    /// A page wants to open a window. Windows the user clicked for always open.
    pub fn on_new_window(&mut self, tab: u64, url: String, by_user: bool) {
        if url.trim().is_empty() || url == "about:blank" {
            return;
        }
        let page = self.index_of(tab).map(|idx| self.tabs[idx].url.clone()).unwrap_or_default();
        let Some(origin) = permissions::origin_of(&page).filter(|_| !by_user) else {
            return self.open_window(tab, url);
        };
        let state = self.more.gate.borrow().list.get(&origin, POPUPS);
        match state {
            State::Allow => self.open_window(tab, url),
            State::Block => self.toast(&format!("Pop-up of {} blocked", short(&origin))),
            State::Ask => {
                let waiting = self.more.prompts.iter_mut().find_map(|prompt| match &mut prompt.ask {
                    Ask::Popup { origin: o, urls } if prompt.tab == tab && *o == origin => Some(urls),
                    _ => None,
                });
                match waiting {
                    Some(urls) if urls.len() < 10 => urls.push(url),
                    Some(_) => {}
                    None => {
                        let text = format!("{} wants to open a pop-up", short(&origin));
                        self.ask(tab, text, Ask::Popup { origin, urls: vec![url] });
                    }
                }
            }
        }
    }

    fn open_window(&mut self, tab: u64, url: String) {
        let next = self.index_of(tab).or_else(|| self.active_index()).map_or(0, |idx| idx + 1);
        self.insert_tab(next, url);
    }

    pub fn features_on_load(&mut self, idx: usize, started: bool) {
        let tab = self.tabs[idx].id;
        if started {
            self.drop_page_prompts(tab);
        } else if self.silent.is_some() {
            self.look_for_check(idx);
        }
    }

    /// A tab is closed. Its view stays for a while if it has running downloads.
    pub fn features_on_close(&mut self, tab: &mut Tab) {
        self.drop_page_prompts(tab.id);
        self.more.challenges.remove(&tab.id);
        self.more.prompts.retain(|prompt| prompt.tab != tab.id || !matches!(prompt.ask, Ask::Stuck { .. }));
        self.finish_in_background(tab);
    }

    /// Closing a view would end its downloads, so it is kept out of sight until they are done.
    pub fn finish_in_background(&mut self, tab: &mut Tab) {
        if self.more.hub.borrow().active_in(tab.id) == 0 {
            return;
        }
        if let Some(view) = tab.view.take() {
            view_events::set_muted(&view, true);
            view_events::show(&view, false);
            let _ = view.load_url("about:blank");
            let _ = view.set_memory_usage_level(MemoryUsageLevel::Low);
            let mut rest = Tab::new(tab.id, String::new(), String::new(), false);
            rest.view = Some(view);
            self.more.finishing.push(rest);
        }
    }

    // ---------------- Permissions ----------------

    fn set_permission(&mut self, origin: &str, kind: &str, state: State) {
        self.more.gate.borrow_mut().list.set(origin, kind, state);
        if self.silent.is_some() {
            return;
        }
        if let Some(chrome) = &self.chrome {
            permissions::apply(&chrome.webview(), origin, kind, state);
        }
        self.permissions_changed();
    }

    pub fn permissions_changed(&mut self) {
        let result = self.more.gate.borrow().list.store(&self.config_dir);
        if let Err(err) = result {
            self.toast(&err);
        }
        self.push_page(SETTINGS_URL);
        self.push_page(PRIVACY_URL);
    }

    fn permissions_json(&self) -> Value {
        let gate = self.more.gate.borrow();
        json!(gate.list.sites.iter().map(|(site, list)| json!({ "site": site, "list": list })).collect::<Vec<_>>())
    }

    // ---------------- Downloads ----------------

    fn download_emitter(&self, tab: u64) -> impl Fn(Notice) + Clone + 'static {
        let proxy = self.proxy.clone();
        move |notice| {
            let _ = proxy.send_event(UserEvent::View { tab, event: ViewEvent::Download(notice) });
        }
    }

    pub fn on_download(&mut self, tab: u64, notice: Notice) {
        match notice {
            Notice::NoFolder(download, problem) => {
                let tab = if self.index_of(tab).is_some() { tab } else { self.active_id };
                self.ask(tab, format!("Cannot save the download: {problem}."), Ask::Folder { download });
                return;
            }
            Notice::Refused => {
                self.toast("Downloads are off in Silent Tern. Allow them in its settings.");
                return;
            }
            Notice::Started(id) | Notice::Changed(id) => {
                let message = self.more.hub.borrow().entry(id).and_then(|entry| {
                    let name = Path::new(&entry.path).file_name()?.to_string_lossy().into_owned();
                    match entry.state.as_str() {
                        "done" => Some(format!("Downloaded {name}")),
                        "failed" => Some(format!("Download failed: {name}")),
                        "active" if matches!(notice, Notice::Started(_)) => Some(format!("Downloading {name}")),
                        _ => None,
                    }
                });
                if let Some(message) = message {
                    self.toast(&message);
                }
            }
        }
        if let Some(idx) = self.index_of(tab) {
            // The time until a background tab sleeps starts after the download.
            self.tabs[idx].last_active = Instant::now();
        }
        self.downloads_changed();
    }

    fn downloads_changed(&mut self) {
        // Silent Tern forgets its list.
        let result = if self.more.plain { self.more.hub.borrow().store(&self.config_dir) } else { Ok(()) };
        if let Err(err) = result {
            self.toast(&err);
        }
        let hub = self.more.hub.clone();
        self.more.finishing.retain(|tab| hub.borrow().active_in(tab.id) > 0);
        self.push_page(DOWNLOADS_URL);
        self.push_state();
    }

    fn choose_download_dir(&mut self) -> bool {
        let owner = self.window.as_ref().and_then(window_frame::hwnd).unwrap_or(0);
        let current = PathBuf::from(&self.settings.download_dir);
        let Some(dir) = downloads::choose_folder(owner, &current) else { return false };
        self.set_download_dir(&dir)
    }

    fn set_download_dir(&mut self, dir: &Path) -> bool {
        if let Err(problem) = downloads::check_folder(dir) {
            self.message(&format!("This folder cannot be used for downloads: {problem}.\n\nPlease choose another one."));
            return false;
        }
        self.settings.download_dir = dir.to_string_lossy().into_owned();
        self.more.hub.borrow_mut().dir = dir.to_path_buf();
        // Silent Tern works with changed settings and must not write those over the normal ones.
        let mut saved = if self.silent.is_some() { config::load_settings(&self.config_dir) } else { self.settings.clone() };
        saved.download_dir = self.settings.download_dir.clone();
        config::save_settings(&self.config_dir, &saved);
        self.pages_dirty.set(true);
        self.toast("Download folder changed");
        self.push_page(SETTINGS_URL);
        self.push_page(DOWNLOADS_URL);
        true
    }

    fn download_action(&mut self, tab: u64, id: u64, action: &str) -> Result<(), String> {
        let entry = self.more.hub.borrow().entry(id).cloned().ok_or("This entry no longer exists.")?;
        let path = PathBuf::from(&entry.path);
        match action {
            "pause" | "resume" | "cancel" => downloads::control(&self.more.hub, id, action)?,
            "open" if entry.state == "done" => downloads::open(&path)?,
            "reveal" => downloads::reveal(&path)?,
            "remove" => self.more.hub.borrow_mut().remove(id),
            "retry" if is_web_url(&entry.url) => {
                // The address of a file; the page itself stays.
                if let Some(view) = self.index_of(tab).and_then(|idx| self.tabs[idx].view.as_ref()) {
                    let _ = view.load_url(&entry.url);
                }
            }
            _ => return Ok(()),
        }
        self.downloads_changed();
        Ok(())
    }

    /// Running downloads end with Tern, so the user is asked first.
    pub fn may_quit(&self) -> bool {
        let count = self.more.hub.borrow().active();
        if count == 0 {
            return true;
        }
        let what = if count == 1 { "1 download is".to_string() } else { format!("{count} downloads are") };
        self.confirm(&format!("{what} not finished. Close anyway and stop downloading?"))
    }

    fn message(&self, text: &str) {
        let owner = self.window.as_ref().and_then(window_frame::hwnd).unwrap_or(0);
        window_frame::info_box(owner, text);
    }

    fn confirm(&self, text: &str) -> bool {
        let owner = self.window.as_ref().and_then(window_frame::hwnd).unwrap_or(0);
        window_frame::confirm_box(owner, text)
    }

    // ---------------- Silent Tern: website exceptions ----------------

    /// True if Silent Tern reaches this address over the normal connection.
    pub fn is_direct(&self, url: &str) -> bool {
        self.silent.is_some()
            && is_web_url(url)
            && exceptions::find(&self.more.exceptions, &exceptions::host_of(url)).is_some()
    }

    /// Domains that do not use Tor right now, for Silent Tern's start page.
    pub fn direct_domains(&self) -> Vec<&str> {
        self.more.exceptions.iter().filter(|item| item.enabled).map(|item| item.domain.as_str()).collect()
    }

    /// The list changed: here, or in the settings of another Tern (see `Router::watch`).
    pub fn on_exceptions(&mut self, list: Vec<Exception>) {
        if self.silent.is_none() {
            return;
        }
        let before: Vec<bool> = self.tabs.iter().map(|tab| self.is_direct(&tab.url)).collect();
        if let Some(router) = self.silent.as_ref().and_then(|silent| silent.router.as_ref()) {
            router.set_rules(list.clone());
        }
        self.more.exceptions = list;
        self.pages_dirty.set(true);
        for (idx, was_direct) in before.into_iter().enumerate() {
            if self.is_direct(&self.tabs[idx].url) != was_direct && self.tabs[idx].view.is_some() {
                // Loaded again over the new route.
                self.load_into_view(idx);
            }
        }
        self.push_state();
    }

    fn save_exception(&mut self, old: &str, item: Exception) -> Result<(), String> {
        let list = exceptions::save(&self.config_dir, old, item)?;
        self.on_exceptions(list);
        self.push_page(SETTINGS_URL);
        self.push_page(PRIVACY_URL);
        Ok(())
    }

    /// Asks and adds the website of `host`, including its subdomains.
    fn add_exception(&mut self, host: &str) {
        let item = match exceptions::parse(host, true, true) {
            Ok(item) => item,
            Err(err) => return self.message(&err),
        };
        let domain = item.domain.clone();
        let question = format!(
            "Use your normal internet connection for {domain} and its subdomains in Silent Tern?\n\n\
             {domain} will see your real public IP address, and your internet provider can see that you visit it. \
             All other websites keep using Tor.\n\n\
             The exception is kept in the settings of Silent Tern until you remove it."
        );
        if !self.confirm(&question) {
            return;
        }
        // An exception that is only switched off, or without subdomains, is replaced.
        let known = exceptions::load(&self.config_dir).iter().any(|other| other.domain == domain);
        match self.save_exception(if known { &domain } else { "" }, item) {
            Ok(()) => self.toast(&format!("{domain} now uses the normal connection")),
            Err(err) => self.message(&err),
        }
    }

    /// The website gets another way through Tor and loads again.
    fn new_route(&mut self, host: &str) {
        let Some(router) = self.silent.as_ref().and_then(|silent| silent.router.clone()) else {
            return self.toast("This needs a restart of Silent Tern");
        };
        router.new_route(host);
        let site = exceptions::website(host);
        // If the check comes back, it may be offered again.
        self.more.offered.retain(|other| exceptions::website(other) != site);
        for idx in 0..self.tabs.len() {
            let tab = &self.tabs[idx];
            if tab.view.is_some() && exceptions::website(&exceptions::host_of(&tab.url)) == site {
                self.more.challenges.remove(&tab.id);
                self.load_into_view(idx);
            }
        }
        self.toast(&format!("{site} uses a new Tor route"));
    }

    fn new_identity(&mut self) {
        if self.silent.is_some() && self.may_quit() {
            self.more.relaunch = Some(Relaunch::Silent);
            self.quit_soon();
        }
    }

    /// Changes one setting of Silent Tern, at once and for the next time.
    fn set_silent(&mut self, key: &str, value: &Value) -> Result<(), String> {
        if !self.more.silent.set(key, value) {
            return Err("This setting could not be changed.".into());
        }
        self.more.silent.apply(&mut self.settings);
        self.more.hub.borrow_mut().allowed = self.more.silent.allow_downloads;
        let js = format!(
            "window.__ternBars && window.__ternBars({}); window.__ternSetBlocking && window.__ternSetBlocking({});",
            self.settings.show_scrollbars, self.settings.block_trackers
        );
        for view in self.tabs.iter().filter_map(|tab| tab.view.as_ref()) {
            let _ = view.evaluate_script(&js);
        }
        self.pages_dirty.set(true);
        self.push_state();
        if matches!(key, "ui_scale" | "compact_mode") {
            self.apply_bounds();
            self.reload_active_page();
        }
        self.more.silent.store(&self.config_dir)
    }

    /// Picks a custom theme from the themes folder (or "" for none) and applies it at once.
    fn set_custom_theme(&mut self, name: &str) -> Result<(), String> {
        if self.silent.is_some() {
            return Err("Themes are not available in Silent Tern.".into());
        }
        let name = name.trim();
        let theme = if name.is_empty() {
            None
        } else {
            Some(themes::load(name).ok_or("This theme could not be loaded. Check its JSON file and its CSS rules.")?)
        };
        self.settings.custom_theme = name.to_string();
        config::save_settings(&self.config_dir, &self.settings);
        self.theme = theme;
        self.dark = self.resolve_dark();
        self.pages_dirty.set(true);
        self.apply_theme();
        self.reload_active_page();
        self.push_page(SETTINGS_URL);
        self.push_state();
        Ok(())
    }

    /// Back to Tor for whatever exception covers `host`.
    fn disable_exception(&mut self, host: &str) {
        while let Some(item) = exceptions::find(&exceptions::load(&self.config_dir), host).cloned() {
            let domain = item.domain.clone();
            if let Err(err) = self.save_exception(&domain, Exception { enabled: false, ..item }) {
                return self.message(&err);
            }
        }
        self.toast("Uses Tor again");
    }

    /// Asks a finished page whether it is a security check.
    fn look_for_check(&mut self, idx: usize) {
        let tab = &self.tabs[idx];
        if !is_web_url(&tab.url) || self.is_direct(&tab.url) {
            self.more.challenges.remove(&tab.id);
            return;
        }
        let (id, proxy) = (tab.id, self.proxy.clone());
        if let Some(view) = &tab.view {
            let _ = view.evaluate_script_with_callback(CHECK_PAGE_JS, move |answer| {
                let _ = proxy.send_event(UserEvent::CheckPage { tab: id, found: answer.trim() == "true" });
            });
        }
    }

    pub fn on_check_page(&mut self, tab: u64, found: bool) {
        let Some(idx) = self.index_of(tab).filter(|_| found) else {
            self.more.challenges.remove(&tab);
            return;
        };
        let host = exceptions::host_of(&self.tabs[idx].url);
        let now = Instant::now();
        let item = self.more.challenges.entry(tab).or_insert_with(|| Challenge {
            host: host.clone(),
            count: 0,
            since: now,
            look_at: None,
        });
        if item.host != host {
            *item = Challenge { host: host.clone(), count: 0, since: now, look_at: None };
        }
        item.count += 1;
        let stuck = item.count >= CHECK_REPEATS || now - item.since >= CHECK_STUCK;
        item.look_at = (!stuck).then_some(item.since + CHECK_STUCK);
        if stuck && exceptions::parse(&host, true, true).is_ok() && self.more.offered.insert(host.clone()) {
            let text = format!("{host} keeps repeating its security check. Another Tor route often helps. An exception shows it your real IP address.");
            self.ask(tab, text, Ask::Stuck { host });
        }
    }

    pub fn look_again(&mut self) {
        let now = Instant::now();
        let due = |item: &mut Challenge| item.look_at.take_if(|at| *at <= now).is_some();
        let tabs: Vec<u64> = self.more.challenges.iter_mut().filter_map(|(tab, item)| due(item).then_some(*tab)).collect();
        for idx in tabs.into_iter().filter_map(|tab| self.index_of(tab)).collect::<Vec<_>>() {
            self.look_for_check(idx);
        }
    }

    // ---------------- Menus ----------------

    fn popup(&mut self, entries: &[Entry<'_>]) -> Option<u32> {
        let chosen = native_menu::popup(self.window.as_ref()?, self.dark, entries);
        self.focus_content();
        chosen
    }

    /// The symbol left of the address: everything about the current website.
    fn show_site_menu(&mut self) {
        let Some(idx) = self.active_index() else { return };
        let (tab, url) = (self.tabs[idx].id, self.tabs[idx].url.clone());
        let Some(origin) = permissions::origin_of(&url) else { return };
        let host = exceptions::host_of(&url);
        let silent = self.silent.is_some();
        let direct = self.is_direct(&url);
        let secure = if url.starts_with("https://") { "Encrypted connection" } else { "Not encrypted" };
        let route = match (silent, direct) {
            (true, true) => ", normal connection (not Tor)",
            (true, false) => ", through Tor",
            _ => "",
        };
        let mut entries = vec![Entry::Label(short(&origin).to_string()), Entry::Label(format!("{secure}{route}")), Entry::Separator];
        if silent {
            if direct {
                entries.push(Entry::Item(5, "Use Tor for this website again", true));
            } else if exceptions::parse(&host, true, true).is_ok() {
                entries.push(Entry::Item(7, "New Tor route for this website", true));
                entries.push(Entry::Item(4, "Add to Website Exceptions...", true));
            }
            entries.push(Entry::Item(8, "All website exceptions", true));
        } else {
            let gate = self.more.gate.borrow();
            for (k, kind) in KINDS.iter().enumerate() {
                let now = gate.list.get(&origin, kind.id);
                let states = [State::Ask, State::Allow, State::Block];
                let choices = states.iter().enumerate().map(|(s, state)| {
                    Entry::Check((100 + k * 3 + s) as u32, state.label().to_string(), *state == now)
                });
                entries.push(Entry::Sub(format!("{}: {}", kind.label, now.label()), choices.collect()));
            }
            drop(gate);
            entries.push(Entry::Item(3, "All website permissions", true));
            entries.push(Entry::Separator);
            entries.push(Entry::Item(2, "Add to shortcuts...", true));
            entries.push(Entry::Item(1, "Clear data of this website", true));
        }
        entries.push(Entry::Separator);
        entries.push(Entry::Item(6, "Page information", true));
        let Some(chosen) = self.popup(&entries) else { return };
        match chosen {
            1 => {
                let site = privacy::site_of(&host);
                if self.confirm(&format!("Delete all cookies and stored data of {site}?\n\nYou will be signed out there.")) {
                    self.clear_site(None, site);
                }
            }
            2 => self.add_shortcut(),
            3 => self.open_page(&format!("{SETTINGS_URL}#permissions")),
            4 => self.add_exception(&host),
            5 => self.disable_exception(&host),
            6 => self.page_info(tab),
            7 => self.new_route(&host),
            8 => self.open_page(&format!("{SETTINGS_URL}#exceptions")),
            _ => {
                let n = chosen as usize - 100;
                if let Some(kind) = KINDS.get(n / 3) {
                    self.set_permission(&origin, kind.id, [State::Ask, State::Allow, State::Block][n % 3]);
                    self.toast(&format!("{} changed. Reload the page if it is already in use.", kind.label));
                }
            }
        }
    }

    /// The "..." button.
    fn show_app_menu(&mut self) {
        let developer = |entries: &mut Vec<Entry<'static>>| {
            entries.push(Entry::Item(20, "Developer tools", true));
            entries.push(Entry::Item(21, "Page information", true));
            entries.push(Entry::Item(22, "Engine task manager", true));
        };
        let mut entries = Vec::new();
        if self.silent.is_some() {
            entries.push(Entry::Item(23, "New identity", true));
            entries.push(Entry::Separator);
            entries.push(Entry::Item(1, "Downloads", self.more.silent.allow_downloads));
            entries.push(Entry::Item(7, "Memory use", true));
            let mut tools = Vec::new();
            developer(&mut tools);
            entries.push(Entry::Sub("Developer".into(), tools));
            entries.push(Entry::Separator);
            entries.push(Entry::Item(9, "Tutorial", true));
            entries.push(Entry::Item(10, "Settings", true));
        } else {
            for (id, label) in [
                (1, "Downloads"),
                (2, "Shortcuts"),
                (3, "Bookmarks"),
                (4, "History"),
                (5, "Passwords"),
                (6, "Privacy"),
            ] {
                entries.push(Entry::Item(id, label, true));
            }
            entries.push(Entry::Separator);
            entries.push(Entry::Sub("Profile".into(), self.profile_entries()));
            let mut tools = Vec::new();
            developer(&mut tools);
            entries.push(Entry::Sub("Developer".into(), tools));
            entries.push(Entry::Separator);
            for (id, label) in [(7, "Memory use"), (8, "Updates"), (9, "Tutorial"), (10, "Settings")] {
                entries.push(Entry::Item(id, label, true));
            }
        }
        let Some(chosen) = self.popup(&entries) else { return };
        let pages = [
            DOWNLOADS_URL, SHORTCUTS_URL, crate::BOOKMARKS_URL, HISTORY_URL, PASSWORDS_URL, PRIVACY_URL, MEMORY_URL, UPDATE_URL,
            TUTORIAL_URL, SETTINGS_URL,
        ];
        match chosen {
            20 => self.open_devtools(),
            21 => self.page_info(self.active_id),
            22 => {
                if let Some(chrome) = &self.chrome {
                    if view_events::open_task_manager(chrome).is_err() {
                        self.toast("This WebView2 Runtime has no task manager");
                    }
                }
            }
            23 => {
                if self.confirm("Start with a new identity?\n\nAll tabs of Silent Tern are closed and their data is deleted.") {
                    self.new_identity();
                }
            }
            1..=10 => self.open_page(pages[chosen as usize - 1]),
            _ => self.profile_chosen(chosen),
        }
    }

    fn profile_entries(&self) -> Vec<Entry<'static>> {
        let base = config::base_dir();
        let current = profiles::current(&base);
        let mut entries: Vec<Entry> = profiles::load(&base)
            .list
            .into_iter()
            .enumerate()
            .map(|(i, profile)| Entry::Check(1000 + i as u32, profile.name, profile.id == current))
            .collect();
        entries.push(Entry::Separator);
        entries.push(Entry::Item(999, "Manage profiles", true));
        entries
    }

    fn profile_chosen(&mut self, chosen: u32) {
        if chosen == 999 {
            return self.open_page(&format!("{SETTINGS_URL}#profiles"));
        }
        let base = config::base_dir();
        let Some(profile) = profiles::load(&base).list.into_iter().nth(chosen as usize - 1000) else { return };
        if profile.id == profiles::current(&base) {
            return;
        }
        let question = format!("Switch to the profile {}?\n\nTern saves your tabs, closes and opens again with the other data.", profile.name);
        if self.confirm(&question) {
            if let Err(err) = self.switch_profile(&profile.id) {
                self.message(&err);
            }
        }
    }

    fn switch_profile(&mut self, id: &str) -> Result<(), String> {
        let base = config::base_dir();
        if id == profiles::current(&base) {
            return Err("This profile is already open.".into());
        }
        if !self.may_quit() {
            return Ok(());
        }
        profiles::set_active(&base, id)?;
        // `run` starts the other profile after this one has saved everything and closed.
        self.more.relaunch = Some(Relaunch::Profile(id.to_string()));
        self.quit_soon();
        Ok(())
    }

    pub fn profile_name(&self) -> String {
        let base = config::base_dir();
        let current = profiles::current(&base);
        profiles::load(&base).list.into_iter().find(|profile| profile.id == current).map(|profile| profile.name).unwrap_or_default()
    }

    /// Tells the router whose page is in front, so its requests take the right Tor route.
    pub fn route_active(&self) {
        let router = self.silent.as_ref().and_then(|silent| silent.router.as_ref());
        if let (Some(router), Some(idx)) = (router, self.active_index()) {
            if is_web_url(&self.tabs[idx].url) {
                router.visit(&exceptions::host_of(&self.tabs[idx].url));
            }
        }
    }

    /// Shows a built-in page: in the tab that already has it, or in a new one.
    pub fn open_page(&mut self, url: &str) {
        let base = url.split('#').next().unwrap_or(url);
        match self.tabs.iter().find(|tab| tab.url == base).map(|tab| tab.id) {
            Some(id) => {
                self.switch_to(id);
                if let Some(idx) = self.index_of(id).filter(|_| base != url) {
                    self.load_tab_url(idx, url);
                }
            }
            None => self.new_tab(Some(url)),
        }
    }

    pub fn open_devtools(&mut self) {
        if let Some(view) = self.active_view() {
            view_events::open_devtools(view);
        }
    }

    fn page_info(&self, tab: u64) {
        let proxy = self.proxy.clone();
        if let Some(view) = self.index_of(tab).and_then(|idx| self.tabs[idx].view.as_ref()) {
            let _ = view.evaluate_script_with_callback(PAGE_INFO_JS, move |answer| {
                let _ = proxy.send_event(UserEvent::PageInfo(answer));
            });
        }
    }

    pub fn on_page_info(&self, answer: &str) {
        let info: Value = serde_json::from_str(answer).unwrap_or_default();
        if !info.is_object() {
            return self.toast("This page gives no information");
        }
        let t = |name: &str| text(&info, name).chars().take(300).collect::<String>();
        let or = |value: String, other: &str| if value.is_empty() { other.to_string() } else { value };
        let n = |name: &str| info[name].as_f64().unwrap_or(0.0);
        let status = if n("status") > 0.0 { format!(", status {}", n("status")) } else { String::new() };
        self.message(&format!(
            "{}\n{}\n\nType: {}, {}\nRendering: {} mode\nLanguage: {}\nLast changed: {}\n\nProtocol: {}{status}\nSecure context: {}\n\
             Load time: {:.1} s\nRequests: {}\nTransferred: {:.0} KB\n\nElements: {}\nScripts: {}\nFrames: {}\n\n\
             Developer tools (F12) show the details.",
            t("title"),
            from_page(&t("url")),
            t("type"),
            t("charset"),
            t("mode"),
            or(t("lang"), "not given"),
            t("modified"),
            or(t("protocol"), "not reported"),
            if info["secure"] == json!(true) { "yes" } else { "no" },
            n("load") / 1000.0,
            n("requests"),
            n("bytes") / 1024.0,
            n("elements"),
            n("scripts"),
            n("frames"),
        ));
    }

    // ---------------- Shortcuts ----------------

    /// Opens the Add dialog for the current website.
    pub fn add_shortcut(&mut self) {
        if self.silent.is_some() {
            return self.toast("Silent Tern saves nothing, not even shortcuts");
        }
        let Some(tab) = self.active_index().map(|idx| &self.tabs[idx]) else { return };
        if permissions::origin_of(&tab.url).is_none() {
            return self.open_page(SHORTCUTS_URL);
        }
        self.more.draft = Some(json!({ "url": tab.url, "name": tab.title, "icon": if tab.favicon.starts_with("http") { tab.favicon.as_str() } else { "" } }));
        match self.tabs.iter().find(|tab| tab.url == SHORTCUTS_URL && tab.view.is_some()).map(|tab| tab.id) {
            Some(id) => {
                self.switch_to(id);
                self.push_page(SHORTCUTS_URL);
            }
            // The new page asks for its data, and with it the draft.
            None => self.open_page(SHORTCUTS_URL),
        }
    }

    fn shortcuts_changed(&mut self) -> Result<(), String> {
        self.more.shortcuts.store(&self.config_dir)?;
        self.pages_dirty.set(true);
        self.push_page(SHORTCUTS_URL);
        Ok(())
    }

    // ---------------- Privacy ----------------

    /// The engine only reports storage for a given address, so known websites are asked for.
    fn known_origins(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let gate = self.more.gate.borrow();
        self.tabs
            .iter()
            .map(|tab| tab.url.as_str())
            .chain(self.history.iter().map(|entry| entry.url.as_str()))
            .chain(gate.list.sites.keys().map(String::as_str))
            .filter_map(permissions::origin_of)
            .filter(|origin| seen.insert(origin.clone()))
            .collect()
    }

    fn read_site_data(&self, tab: u64) {
        let Some(chrome) = &self.chrome else { return };
        let origins = self.known_origins().into_iter().take(privacy::MAX_ORIGINS).collect();
        let proxy = self.proxy.clone();
        privacy::site_data(&chrome.webview(), origins, move |sites| {
            let _ = proxy.send_event(UserEvent::PageData { tab, data: json!({ "sites": sites }) });
        });
    }

    fn clear_site(&mut self, tab: Option<u64>, site: String) {
        let site = privacy::site_of(&site);
        let Some(chrome) = self.chrome.as_ref().filter(|_| !site.is_empty()) else { return };
        let mut origins = vec![format!("https://{site}"), format!("http://{site}"), format!("https://www.{site}")];
        for origin in self.known_origins() {
            let host = privacy::site_of(&exceptions::host_of(&origin));
            let below = host.strip_suffix(site.as_str()).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
            if below && !origins.contains(&origin) {
                origins.push(origin);
            }
        }
        let proxy = self.proxy.clone();
        let name = site.clone();
        privacy::clear_site(&chrome.webview(), site, origins, move || {
            let _ = proxy.send_event(UserEvent::SiteCleared { tab, site: name });
        });
    }

    pub fn on_site_cleared(&self, tab: Option<u64>, site: &str) {
        self.toast(&format!("Data of {site} cleared. Reload its tabs to sign out there."));
        if let Some(tab) = tab {
            self.read_site_data(tab);
        }
    }

    /// The blocker stopped a request in a page.
    pub fn on_blocked(&mut self, tab: u64, tracker: &str) {
        // Silent Tern counts too, but only for this session (see `save_all`).
        let Some(idx) = self.index_of(tab) else { return };
        let site = privacy::site_of(&exceptions::host_of(&self.tabs[idx].url));
        if self.more.stats.count(tracker, &site) {
            self.more.stats_dirty = true;
            self.save_at.get_or_insert(Instant::now() + crate::SAVE_DELAY);
        }
    }

    // ---------------- Built-in pages ----------------

    /// Live data of a built-in page. Each page only gets its own.
    fn page_data(&mut self, url: &str) -> Value {
        let kinds = || json!(KINDS.iter().map(|kind| json!({ "id": kind.id, "label": kind.label })).collect::<Vec<_>>());
        match url {
            SETTINGS_URL => {
                let dir = Path::new(&self.settings.download_dir);
                // Looked at without creating it; that happens with the first download.
                let missing_drive = dir.ancestors().last().is_some_and(|root| !root.exists());
                let problem = if !dir.is_absolute() || missing_drive || dir.is_file() {
                    "This folder cannot be reached. Choose another one."
                } else {
                    ""
                };
                if self.silent.is_some() {
                    return json!({
                        "settings": self.more.silent,
                        "exceptions": exceptions::load(&self.config_dir),
                        "tor": self.tor_json(),
                        "blocked": self.more.stats.total,
                        "download_dir": self.settings.download_dir,
                        "download_default": downloads::DEFAULT_DIR,
                        "download_problem": problem,
                    });
                }
                let base = config::base_dir();
                let (themes_list, theme_errors) = themes::scan();
                json!({
                    "download_dir": self.settings.download_dir,
                    "download_default": downloads::DEFAULT_DIR,
                    "download_problem": problem,
                    "kinds": kinds(),
                    "permissions": self.permissions_json(),
                    "profile": profiles::current(&base),
                    "profiles": profiles::load(&base).list,
                    "themes": themes_list.iter().map(|theme| json!({ "id": theme.id, "name": theme.name, "dark": theme.dark })).collect::<Vec<_>>(),
                    "theme_custom": self.settings.custom_theme,
                    "themes_dir": themes::dir().to_string_lossy(),
                    "theme_errors": theme_errors.iter().map(|(file, err)| format!("{file}: {err}")).collect::<Vec<_>>(),
                })
            }
            DOWNLOADS_URL => self.more.hub.borrow_mut().json(),
            SHORTCUTS_URL => {
                let mut data = json!(self.more.shortcuts);
                data["draft"] = self.more.draft.take().unwrap_or(Value::Null);
                data
            }
            PRIVACY_URL => json!({
                "profile": self.profile_name(),
                "stats": self.more.stats,
                "kinds": kinds(),
                "permissions": self.permissions_json(),
                "exceptions": exceptions::load(&self.config_dir),
                "history": self.history.len(),
                "settings": {
                    "block_trackers": self.settings.block_trackers,
                    "restore_session": self.settings.restore_session,
                    "assistant_page_access": self.settings.assistant_page_access,
                },
            }),
            _ => Value::Null,
        }
    }

    pub fn send_page_data(&self, tab: u64, data: &Value) {
        if let Some(view) = self.index_of(tab).and_then(|idx| self.tabs[idx].view.as_ref()) {
            let _ = view.evaluate_script(&format!("window.ternData && ternData({data});"));
        }
    }

    /// Draws a built-in page again wherever it is open.
    fn push_page(&mut self, url: &str) {
        let open: Vec<u64> = self.tabs.iter().filter(|tab| tab.url == url && tab.view.is_some()).map(|tab| tab.id).collect();
        for tab in open {
            let data = self.page_data(url);
            self.send_page_data(tab, &data);
        }
    }

    /// Tells the dialog of a page how it went.
    pub fn reply(&self, tab: Option<u64>, result: Result<(), String>) {
        let answer = match &result {
            Ok(()) => json!({ "ok": true }),
            Err(err) => {
                self.toast(err);
                json!({ "error": err })
            }
        };
        if let Some(view) = tab.and_then(|tab| self.index_of(tab)).and_then(|idx| self.tabs[idx].view.as_ref()) {
            let _ = view.evaluate_script(&format!("window.ternReply && ternReply({answer});"));
        }
    }

    /// Messages of the chrome (`tab` None) and of built-in pages. Websites never get here.
    pub fn handle_feature(&mut self, kind: &str, tab: Option<u64>, value: &Value) {
        match (kind, tab) {
            ("prompt", None) => return self.answer(number(value, "id"), value.get("choice").and_then(Value::as_u64)),
            ("site_menu", None) => return self.show_site_menu(),
            ("app_menu", None) => return self.show_app_menu(),
            _ => {}
        }
        let silent = self.silent.is_some();
        if !silent && kind == "silent_settings" {
            // Silent Tern has its own settings page, in its own window.
            self.open_silent(SETTINGS_URL, false);
            return;
        }
        if !silent && (kind, tab) == ("profile_menu", None) {
            let entries = self.profile_entries();
            if let Some(chosen) = self.popup(&entries) {
                self.profile_chosen(chosen);
            }
            return;
        }
        let Some(idx) = tab.and_then(|tab| self.index_of(tab)) else { return };
        let (id, url) = (self.tabs[idx].id, self.tabs[idx].url.clone());
        if kind == "page_data" {
            let data = self.page_data(&url);
            self.send_page_data(id, &data);
            if url == PRIVACY_URL || silent && url == SETTINGS_URL {
                self.read_site_data(id);
            }
            return;
        }
        let shared = matches!(
            (url.as_str(), kind),
            (DOWNLOADS_URL, _)
                | (SETTINGS_URL, "download_dir_choose" | "download_dir_reset")
                | (SETTINGS_URL, "exception_save" | "exception_delete" | "silent_set" | "silent_clear" | "new_identity")
        );
        if silent && !shared {
            return;
        }
        // Every page may only do what its own controls do.
        let result = match (url.as_str(), kind) {
            (SETTINGS_URL, "permission_set") => {
                let typed = text(value, "site").trim();
                let address = if typed.contains("://") { typed.to_string() } else { format!("https://{typed}") };
                match (permissions::origin_of(&address), permissions::by_id(text(value, "id")), State::parse(text(value, "state"))) {
                    (Some(origin), Some(kind), Some(state)) if origin.contains('.') || origin.contains("localhost") => {
                        self.set_permission(&origin, kind.id, state);
                        Ok(())
                    }
                    _ => Err("Type a website address, for example https://example.com.".into()),
                }
            }
            (SETTINGS_URL | PRIVACY_URL, "permission_clear") => {
                let site = text(value, "site").to_string();
                let kinds: Vec<String> =
                    self.more.gate.borrow().list.sites.get(&site).map(|list| list.keys().cloned().collect()).unwrap_or_default();
                for kind in kinds {
                    self.set_permission(&site, &kind, State::Ask);
                }
                Ok(())
            }
            (SETTINGS_URL, "silent_set") if silent => {
                let result = self.set_silent(text(value, "key"), &value["value"]);
                self.push_page(SETTINGS_URL);
                result
            }
            (SETTINGS_URL, "silent_clear") if silent => {
                self.more.stats.reset();
                match self.chrome.as_ref().map(|chrome| chrome.clear_all_browsing_data()) {
                    Some(Ok(())) => {
                        self.toast("Website data of this session deleted");
                        Ok(())
                    }
                    _ => Err("The website data could not be deleted.".into()),
                }
            }
            (SETTINGS_URL, "new_identity") if silent => {
                self.new_identity();
                Ok(())
            }
            (SETTINGS_URL, "exception_save") if silent => {
                let flag = |name: &str| value.get(name).and_then(Value::as_bool).unwrap_or(false);
                exceptions::parse(text(value, "domain"), flag("subdomains"), flag("enabled"))
                    .and_then(|item| self.save_exception(text(value, "old"), item))
            }
            (SETTINGS_URL, "exception_delete") if silent => {
                exceptions::remove(&self.config_dir, text(value, "domain")).map(|list| {
                    self.on_exceptions(list);
                    self.push_page(SETTINGS_URL);
                })
            }
            (SETTINGS_URL, "profile_create") => {
                profiles::create(&config::base_dir(), text(value, "name")).map(|_| self.push_page(SETTINGS_URL))
            }
            (SETTINGS_URL, "profile_rename") => {
                let result = profiles::rename(&config::base_dir(), text(value, "id"), text(value, "name"));
                self.more_profile_changed();
                result
            }
            (SETTINGS_URL, "profile_switch") => self.switch_profile(text(value, "id")),
            (SETTINGS_URL, "profile_delete") => {
                // A profile can hold many files.
                let (profile, proxy) = (text(value, "id").to_string(), self.proxy.clone());
                std::thread::spawn(move || {
                    let result = profiles::delete(&config::base_dir(), &profile);
                    let _ = proxy.send_event(UserEvent::ProfileDeleted { tab: id, result });
                });
                return;
            }
            (SETTINGS_URL, "theme_set") => self.set_custom_theme(text(value, "name")),
            (SETTINGS_URL, "themes_open") => {
                let dir = themes::ensure_dir();
                std::process::Command::new("explorer.exe")
                    .arg(&dir)
                    .spawn()
                    .map(|_| ())
                    .map_err(|_| "Explorer could not be opened.".to_string())
            }
            (SETTINGS_URL, "download_dir_choose") => {
                self.choose_download_dir();
                Ok(())
            }
            (SETTINGS_URL, "download_dir_reset") => {
                self.set_download_dir(Path::new(downloads::DEFAULT_DIR));
                Ok(())
            }
            (DOWNLOADS_URL, "download_action") => self.download_action(id, number(value, "id"), text(value, "action")),
            (DOWNLOADS_URL | PRIVACY_URL, "download_clear") => {
                self.more.hub.borrow_mut().clear();
                self.downloads_changed();
                self.toast("Download list cleared");
                Ok(())
            }
            (SHORTCUTS_URL, "shortcut_save") => {
                let item: Shortcut = serde_json::from_value(value["shortcut"].clone()).unwrap_or_default();
                self.more.shortcuts.save_item(item, &self.settings).and_then(|_| self.shortcuts_changed())
            }
            (SHORTCUTS_URL, "shortcut_delete") => {
                self.more.shortcuts.remove_item(number(value, "id"));
                self.shortcuts_changed()
            }
            (SHORTCUTS_URL, "shortcut_move") => {
                let before = value.get("before").and_then(Value::as_u64);
                self.more.shortcuts.move_item(number(value, "id"), number(value, "group"), before);
                self.shortcuts_changed()
            }
            (SHORTCUTS_URL, "group_save") => {
                self.more.shortcuts.save_group(number(value, "id"), text(value, "name")).and_then(|_| self.shortcuts_changed())
            }
            (SHORTCUTS_URL, "group_delete") => {
                self.more.shortcuts.remove_group(number(value, "id"));
                self.shortcuts_changed()
            }
            (SHORTCUTS_URL, "group_move") => {
                self.more.shortcuts.move_group(number(value, "id"), value["up"] == json!(true));
                self.shortcuts_changed()
            }
            (START_URL, "add_shortcut") => {
                self.open_page(SHORTCUTS_URL);
                Ok(())
            }
            (PRIVACY_URL, "site_clear") => {
                self.clear_site(Some(id), text(value, "site").to_string());
                Ok(())
            }
            (PRIVACY_URL, "stats_reset") => {
                self.more.stats.reset();
                let result = self.more.stats.store(&self.config_dir);
                self.push_page(PRIVACY_URL);
                result
            }
            _ => return,
        };
        self.reply(Some(id), result);
    }

    pub fn more_profile_changed(&mut self) {
        self.last_profile = self.profile_name();
        self.push_page(SETTINGS_URL);
        self.push_page(PRIVACY_URL);
        self.push_state();
    }
}

fn from_page(url: &str) -> String {
    crate::from_webview_url(url)
}
